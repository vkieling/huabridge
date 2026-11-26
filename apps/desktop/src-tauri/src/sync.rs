//! Sync orchestration: `huawei_session::fetch` → `huawei-store` → the UI's refetch.
//!
//! One run opens a fresh authenticated connection per area (`WatchOpener`), forwards the fetch
//! progress to the sync dialog and the trace ring, persists every successful area document, and
//! writes one `sync_runs` row per area plus a `SyncRun` for the history.
//!
//! Cancellation is cooperative between areas: dropping the fetch future closes the session
//! (the simulator aborts its task, the Swift helper is killed when its owner drops), and the run
//! reports the areas that finished before the cancel.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use chrono::Utc;

use huawei_proto::policy::Area;
use huawei_session::fetch::{
    AreaOutcome, AreaStatus, FetchEvent, FetchOptions, FetchProgressSink, FetchReport, FetchWindow,
    SYNC_TIMING_TARGET, fetch_areas, sync_timing_enabled,
};
use huawei_store::records::SyncOutcome;
use huawei_transport::Discovery as _;

use crate::dto::{
    AreaProgress, AreaState, CANCELLED_AREA_SKIP, CANCELLED_READING_AREA, ConnectionPhase,
    ConnectionSnapshot, PairingStatus, SyncProgress, SyncRequest, SyncRun, SyncTrigger,
    TraceDirection, UNREACHABLE_SYNC_NOTE,
};
use crate::error::{CommandError, CommandResult};
use crate::opener::WatchOpener;
use crate::persist::{persist_report, record_area};
use crate::queries;
use crate::state::{AppState, LIVE_AREA_PAUSE};
use crate::time;

/// Receives the run's UI-facing updates.
pub trait SyncObserver: Send + Sync {
    /// One progress snapshot.
    fn sync_progress(&self, progress: &SyncProgress);
    /// One link snapshot.
    fn connection(&self, snapshot: &ConnectionSnapshot);
    /// One redacted trace line.
    fn trace(&self, event: &crate::dto::TraceEvent);
}

/// Shortest spacing between two per-record progress events of one sync.
///
/// Readers emit one message per record, which is hundreds of events per area; the dialog only needs
/// a handful per second. Area boundaries and reconnect notices always go through.
pub const PROGRESS_THROTTLE: Duration = Duration::from_millis(100);

/// Rate limit for the per-record progress events one sync sends to the frontend.
///
/// Only [`FetchEvent::Message`] goes through it: `AreaStarted`/`AreaFinished` change the area list
/// and messages containing `reconnecting` explain a pause, so both bypass it. The rule is pure and
/// takes the instant as a parameter, which keeps the unit test independent of wall-clock timing.
struct ProgressThrottle {
    interval: Duration,
    last: Option<Instant>,
}

impl ProgressThrottle {
    fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: None,
        }
    }

    /// Records `now` and returns whether a message may be published.
    fn allow(&mut self, now: Instant) -> bool {
        match self.last {
            Some(last) if now.saturating_duration_since(last) < self.interval => false,
            _ => {
                self.last = Some(now);
                true
            }
        }
    }
}

/// Runs one sync and returns its history row.
///
/// # Errors
///
/// [`CommandError::SyncAlreadyRunning`], [`CommandError::UploadAlreadyRunning`],
/// [`CommandError::UnknownArea`], an account or store error. A per-area failure is reported in the
/// returned run, never as an error.
pub async fn start_sync(
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
    request: SyncRequest,
    trigger: SyncTrigger,
) -> CommandResult<SyncRun> {
    let areas = requested_areas(&request.areas)?;
    let demo = state.is_demo();
    let (current_address, _) = state.current_device();
    let address = if demo {
        huawei_sim::transport::SIM_ADDRESS.to_owned()
    } else if request.device_id.is_empty() {
        current_address
    } else {
        request.device_id.clone()
    };
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    let stored = state
        .with_database(|database| Ok(database.device(&address)?))
        .ok()
        .flatten();
    // The helper's paired-device name is what the user sees in macOS, the stored name is the last
    // one a run resolved, the registry label names a recognized model and only then does the shell
    // use its neutral fallback. The product model stays in the record's `model` field and never
    // stands in for the name; neither does the address.
    let paired = if demo {
        None
    } else {
        paired_device_name(&address).await
    };
    if let Some(advertised) = paired.as_deref() {
        state.remember_discovered_name(&address, advertised);
    }
    let identity = if demo {
        None
    } else {
        Some(queries::resolve_device_name(
            paired.as_deref(),
            stored.as_ref().and_then(|record| record.name.as_deref()),
            stored.as_ref().and_then(|record| record.model.as_deref()),
            &address,
        ))
    };
    let device_name = identity.as_ref().map_or_else(
        || crate::demo::demo_device_name(state.demo_sim_model()).to_owned(),
        |identity| identity.text.clone(),
    );
    // The profile input is the learned name, not the cosmetic display fallback. A registry label
    // or `Huawei watch` must never select a capability profile.
    let profile_name = if demo {
        String::new()
    } else {
        queries::profile_input_name(
            paired.as_deref(),
            stored.as_ref().and_then(|record| record.name.as_deref()),
        )
        .unwrap_or_default()
    };
    // Complete every fallible preflight before taking the one-run slot: a rejected busy request
    // must not touch the selected watch, and a preflight failure must not leave the slot claimed.
    let started = Utc::now();
    let started_at = time::local_iso(started.timestamp());
    let window = window_for(state.demo_now(), started, request.since_days)?;
    let setup = state.session_setup(&address, &profile_name)?;
    let database = state.database()?;
    let cancel = state.begin_sync()?;

    // Only the run that owns the slot changes the shared selected watch and its record.
    state.select_device(&address, &device_name);
    if !demo
        && identity
            .as_ref()
            .is_some_and(queries::DisplayName::persistable)
    {
        // Keep the record's name in step with what the shell shows, and record a first sighting. A
        // registry label or the neutral fallback is not a learned name and is never stored.
        let mut record = huawei_store::records::DeviceRecord::new(address.clone());
        record.name = Some(device_name.clone());
        record.last_seen = Some(Utc::now().timestamp());
        let guard = database
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = guard.upsert_device(&record);
    }

    let run_id = format!("sync-{}", Utc::now().timestamp_millis());
    // One connection per area with no host-imposed budget: every connection submits the account,
    // which is what keeps the Fit 4 from cutting it at about 26 s (`docs/data/fit4-observed.md`
    // quirk 8). The resume path stays for a genuine link drop.
    //
    // The standard sync lists `device` but not `capabilities` (the UI's `DEFAULT_SYNC_AREAS`), so
    // the capability panel would stay unread forever. The session already discovers the map while
    // it authenticates the device connection; this copies it into the report with no request and
    // no second connection.
    let options = if demo {
        FetchOptions::new(window)
            .with_pause(std::time::Duration::ZERO)
            .with_capture_capabilities(true)
            .with_stop_when_unreachable(true)
    } else {
        FetchOptions::new(window)
            .with_pause(LIVE_AREA_PAUSE)
            .with_capture_capabilities(true)
            .with_stop_when_unreachable(true)
    };
    let trace = Arc::new(TraceEmitter::new(Arc::clone(&state), Arc::clone(&observer)));

    let areas_state = Arc::new(Mutex::new(
        areas
            .iter()
            .map(|area| AreaProgress {
                area: area.name().to_owned(),
                label: time::area_label(area.name()).to_owned(),
                state: AreaState::Pending,
                records: None,
                message: None,
            })
            .collect::<Vec<_>>(),
    ));
    let stage = Arc::new(Mutex::new("Opening a session".to_owned()));

    let running = ConnectionSnapshot {
        phase: ConnectionPhase::Connecting,
        device_id: Some(address.clone()),
        device_name: device_name.clone(),
        since: started_at.clone(),
        detail: if demo {
            "Demo mode · opening the simulator".to_owned()
        } else {
            "Opening the Bluetooth link".to_owned()
        },
        battery_percent: state.battery(),
        charging: false,
        pairing: PairingStatus::Unpaired,
        last_sync: None,
        model: None,
    };
    state.set_connection(running.clone());
    observer.connection(&state.connection());
    trace.event("link", "session open requested");

    let mut sink = ProgressSink {
        state: Arc::clone(&state),
        observer: Arc::clone(&observer),
        run_id: run_id.clone(),
        started_at: started_at.clone(),
        areas: Arc::clone(&areas_state),
        stage: Arc::clone(&stage),
        running: None,
        throttle: ProgressThrottle::new(PROGRESS_THROTTLE),
    };

    let mut opener = WatchOpener::new(setup);
    let mut cancel = cancel;
    let fetch_started = Instant::now();
    let fetched = tokio::select! {
        report = fetch_areas(&mut opener, &areas, &options, &mut sink) => Some(report),
        _ = &mut cancel => None,
    };
    let fetch_elapsed = fetch_started.elapsed();
    for line in opener.take_traces() {
        trace.connect_trace(line.area.name(), &line.event);
    }
    let credential_rejected = opener.take_credential_rejected();

    let finished = Utc::now();
    let finished_at = time::local_iso(finished.timestamp());
    let mut note = None;
    let mut persistence_failed = false;
    let cancelled = fetched.is_none();
    let mut unreachable = false;
    let mut stopped_unreachable = false;

    if let Some(report) = fetched {
        // Any area whose link never opened (even one the run rode out) is evidence for the
        // Huawei-Health hint; only a stopped run stores that hint as its note.
        unreachable = !report.unreachable_areas.is_empty();
        stopped_unreachable = report.stopped.is_some();
        let store_started = Instant::now();
        let mut stored_records = 0_i64;
        let mut stored_areas = 0_u32;
        match persist_report_to_store(&state, &database, &address, &report, finished.timestamp()) {
            Ok((records, areas_written)) => {
                stored_records = records;
                stored_areas = areas_written;
                trace.event(
                    "store",
                    format!("stored {records} records from {areas_written} areas"),
                );
            }
            Err(error) => {
                persistence_failed = true;
                note = Some(format!("The store rejected the read: {error}"));
                trace.event("store", "the store rejected the read");
            }
        }
        let store_elapsed = store_started.elapsed();
        let rows_started = Instant::now();
        for (name, outcome) in &report.results {
            if let Some(area) = Area::from_name(name) {
                // `FetchOptions::capture_capabilities` adds a capability document taken from the
                // device session. `persist_report` caches it (the Device screen reads it), but it
                // is not an area this run requested: without this guard it would create a dialog
                // row and a `sync_runs` entry for an area the user never asked for.
                if area == Area::Capabilities && !areas.contains(&Area::Capabilities) {
                    continue;
                }
                let (state_kind, records, message) = outcome_summary(outcome);
                {
                    let mut areas = lock(&areas_state);
                    if let Some(entry) = areas.iter_mut().find(|entry| entry.area == *name) {
                        entry.state = state_kind;
                        entry.records = Some(records);
                        entry.message = message.clone();
                    }
                }
                let outcome = match state_kind {
                    AreaState::Done => SyncOutcome::Ok,
                    AreaState::Skipped => SyncOutcome::Skipped,
                    _ => SyncOutcome::Error,
                };
                let guard = database
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let _ = record_area(
                    &guard,
                    &address,
                    area,
                    (started.timestamp(), finished.timestamp()),
                    outcome,
                    records,
                    message.as_deref(),
                );
            }
        }
        let rows_elapsed = rows_started.elapsed();
        if sync_timing_enabled() {
            let line = persist_timing_line(
                !persistence_failed,
                stored_records,
                stored_areas,
                store_elapsed,
                rows_elapsed,
                fetch_elapsed,
            );
            tracing::debug!(target: SYNC_TIMING_TARGET, "{line}");
        }
        if note.is_none() {
            note = report.results.values().find_map(|outcome| match outcome {
                AreaOutcome::Error(message) => Some(message.clone()),
                _ => None,
            });
        }
        // The typed stop wins over the first area's technical text ("transport timed out"): the
        // run note is where the user reads what happened and what to try
        // (`docs/debugging.md`, "Unreachable watch / Huawei Health holding the link").
        if unreachable && stopped_unreachable && !persistence_failed {
            note = Some(UNREACHABLE_SYNC_NOTE.to_owned());
        }
    } else {
        {
            let mut areas = lock(&areas_state);
            mark_cancelled_areas(&mut areas);
        }
        note = Some(crate::dto::CANCELLED_SYNC_NOTE.to_owned());
        trace.event("link", "sync cancelled");
    }

    if let Some((level, charging)) = stored_battery(&state, &address) {
        state.set_battery(level, charging);
        trace.event("device", "battery read");
    }

    let areas = lock(&areas_state).clone();
    // A cancelled run persists nothing (`fetch`'s future is dropped before `persist_report`), so a
    // stored record count would claim rows the store never received.
    let records: i64 = if cancelled {
        0
    } else {
        areas.iter().filter_map(|area| area.records).sum()
    };
    let done_areas = areas
        .iter()
        .filter(|area| area.state == AreaState::Done)
        .count();
    let failed_areas = areas
        .iter()
        .filter(|area| area.state == AreaState::Failed)
        .count();
    // A cancellation is never a successful run, even when it landed between two areas that had
    // already finished: nothing was saved.
    let ok = run_is_ok(cancelled, persistence_failed, &areas);
    let run = SyncRun {
        id: run_id,
        started_at,
        finished_at: finished_at.clone(),
        ok,
        trigger,
        device_name: device_name.clone(),
        areas,
        records,
        duration_ms: (finished - started).num_milliseconds(),
        note,
        unreachable,
    };

    if let Ok(cache) = state.cache(&address) {
        let _ = cache.append_sync_run(&run);
    }
    // The status comes from the finished run's own timestamp and area outcomes, not from the
    // snapshot's `since`, so an attempt that never produced a run leaves the previous sync intact.
    state.set_last_sync_from_run(&run);
    if credential_rejected {
        state.mark_credential_rejected(&address);
    } else if done_areas > 0 {
        // A successful area proves the stored credential is still accepted; clear a previous
        // "needs attention" without inventing a state the credential file does not support.
        state.mark_credential_accepted(&address);
    }

    let final_connection = if demo {
        let mut connected = running;
        connected.phase = ConnectionPhase::Connected;
        connected.since = finished_at;
        connected.detail = "Demo mode · in-process simulator".to_owned();
        connected.battery_percent = state.battery();
        connected
    } else {
        let (phase, detail) = finished_phase(
            ok,
            done_areas,
            failed_areas,
            cancelled,
            persistence_failed,
            stopped_unreachable,
        );
        ConnectionSnapshot {
            phase,
            device_id: Some(address),
            device_name,
            since: time::local_iso(finished.timestamp()),
            detail: detail.to_owned(),
            battery_percent: state.battery(),
            charging: false,
            pairing: PairingStatus::Unpaired,
            last_sync: None,
            model: None,
        }
    };
    state.set_connection(final_connection);
    let final_connection = state.connection();
    observer.connection(&final_connection);
    state.finish_sync();
    Ok(run)
}

/// A run succeeds when the store accepted the report, no area failed and the user did not cancel.
///
/// A skipped area is a settled read, not a failure: `fetch` uses it for an unsupported area such as
/// music on a watch that does not advertise `0x25`, and the rest of the run continues. A cancelled
/// run never succeeds, even when it stopped between two areas that had already finished: nothing
/// was persisted.
fn run_is_ok(cancelled: bool, persistence_failed: bool, areas: &[AreaProgress]) -> bool {
    !cancelled && !persistence_failed && areas.iter().all(|area| area.state != AreaState::Failed)
}

/// The phase and sentence one finished sync ends with.
///
/// A partly failed run is a completed read with holes, not a dead link: the RFCOMM channel is gone
/// because the run ended. Only a run where no area answered keeps [`ConnectionPhase::Failed`], so
/// the shell can tell a transport/session failure from a partial sync.
fn finished_phase(
    ok: bool,
    done_areas: usize,
    failed_areas: usize,
    cancelled: bool,
    persistence_failed: bool,
    stopped_unreachable: bool,
) -> (ConnectionPhase, &'static str) {
    if cancelled {
        (
            ConnectionPhase::Disconnected,
            "Sync cancelled; the link is closed",
        )
    } else if ok {
        (
            ConnectionPhase::Disconnected,
            "Sync finished; the link is closed",
        )
    } else if failed_areas > 0 && done_areas == 0 && stopped_unreachable {
        // The opt-in stop already knows why no area answered; the shell can name it.
        (
            ConnectionPhase::Failed,
            "The watch did not accept a connection; the link is closed",
        )
    } else if failed_areas > 0 && done_areas == 0 {
        (ConnectionPhase::Failed, "Sync failed; no area answered")
    } else if failed_areas > 0 {
        (
            ConnectionPhase::Disconnected,
            "Sync finished with failed areas; the link is closed",
        )
    } else if persistence_failed {
        (
            ConnectionPhase::Disconnected,
            "Sync finished; the store rejected the read",
        )
    } else {
        (
            ConnectionPhase::Disconnected,
            "Sync finished; the link is closed",
        )
    }
}

/// Marks the areas a cancelled run left alone, without claiming they failed.
///
/// A cancellation is cooperative between areas, so the run can stop with one area mid-read and the
/// rest never started. Neither is a failure: nothing was read, so they read `skipped` with a
/// sentence that says why. An area that had already failed keeps its state but never an empty
/// message (the 10:05 live run showed `device: failed` with no reason because its connect failed
/// before any progress line; the failed run's own report is discarded on cancellation).
fn mark_cancelled_areas(areas: &mut [AreaProgress]) {
    for area in areas {
        match area.state {
            AreaState::Pending => {
                area.state = AreaState::Skipped;
                area.message = Some(CANCELLED_AREA_SKIP.to_owned());
            }
            AreaState::Running => {
                area.state = AreaState::Skipped;
                area.message = Some(CANCELLED_READING_AREA.to_owned());
            }
            AreaState::Failed => {
                if area
                    .message
                    .as_deref()
                    .is_none_or(|message| message.trim().is_empty())
                {
                    area.message = Some("Cancelled before this area reported a reason.".to_owned());
                }
            }
            AreaState::Done | AreaState::Skipped => {}
        }
    }
}

/// The startup seed for demo mode: one full read into the throwaway store.
///
/// # Errors
///
/// As [`start_sync`].
pub async fn seed_demo(
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
) -> CommandResult<SyncRun> {
    let areas: Vec<String> = Area::ALL
        .iter()
        .map(|area| area.name().to_owned())
        .collect();
    start_sync(
        state,
        observer,
        SyncRequest {
            device_id: huawei_sim::transport::SIM_ADDRESS.to_owned(),
            areas,
            since_days: 30,
        },
        SyncTrigger::Connect,
    )
    .await
}

/// True when the demo store has no device row yet.
#[must_use]
pub fn demo_store_is_empty(state: &AppState) -> bool {
    state
        .with_database(|database| {
            Ok(database
                .device(huawei_sim::transport::SIM_ADDRESS)?
                .is_none())
        })
        .unwrap_or(true)
}

/// The Bluetooth name the helper's paired-device list reports for `address`.
///
/// The system list is where macOS keeps the name the user sees (`HUAWEI WATCH FIT 4-…`), which the
/// device document does not carry. A helper failure is not a sync failure: the caller falls back to
/// the stored name, then the recognized model label, then a neutral `Huawei watch` — never the
/// address.
async fn paired_device_name(address: &str) -> Option<String> {
    let helper = huawei_transport::swift_helper::process::SwiftHelper::spawn_resolved()
        .await
        .ok()?;
    let devices = helper.discovery().paired_devices().await.ok()?;
    devices
        .into_iter()
        .find(|device| device.address.eq_ignore_ascii_case(address))
        .and_then(|device| device.name)
}

fn window_for(
    demo_now: Option<chrono::DateTime<Utc>>,
    started: chrono::DateTime<Utc>,
    since_days: u32,
) -> CommandResult<FetchWindow> {
    let days = i64::from(if since_days == 0 { 7 } else { since_days });
    let now = demo_now.unwrap_or(started);
    let since = now - chrono::Duration::days(days);
    let until = now + chrono::Duration::hours(1);
    FetchWindow::new(since, until, 2_000).map_err(|error| CommandError::Session(error.to_string()))
}

fn requested_areas(names: &[String]) -> CommandResult<Vec<Area>> {
    if names.is_empty() {
        return Ok(Area::ALL.to_vec());
    }
    names
        .iter()
        .map(|name| Area::from_name(name).ok_or_else(|| CommandError::UnknownArea(name.clone())))
        .collect()
}

fn outcome_summary(outcome: &AreaOutcome<serde_json::Value>) -> (AreaState, i64, Option<String>) {
    match outcome {
        AreaOutcome::Ok(value) => (AreaState::Done, document_records(value), None),
        AreaOutcome::Skipped(reason) => (AreaState::Skipped, 0, Some(reason.clone())),
        AreaOutcome::Error(message) => (AreaState::Failed, 0, Some(message.clone())),
    }
}

/// Counts the arrays in one area document, which is how many rows the store writes.
fn document_records(value: &serde_json::Value) -> i64 {
    let Some(object) = value.as_object() else {
        return 0;
    };
    let mut records = 0i64;
    for (key, value) in object {
        if let Some(rows) = value.as_array() {
            records += i64::try_from(rows.len()).unwrap_or(i64::MAX);
            if key == "records" {
                for row in rows {
                    records += row
                        .get("periods")
                        .and_then(serde_json::Value::as_array)
                        .map_or(0, |periods| {
                            i64::try_from(periods.len()).unwrap_or(i64::MAX)
                        });
                }
            }
        }
    }
    // A device or capability document has no array at the top level but is still one read.
    if records == 0 && !object.is_empty() {
        1
    } else {
        records
    }
}

/// The opt-in persistence timing line: durations, counts and no device address.
///
/// `store` is the report write (area documents, rows and raw files);
/// `rows` is the per-area `sync_runs` loop; `fetch_ms` is the monotonic span around the
/// `fetch_areas` call. It is emitted only when `HUAWEI_FIT_SYNC_TIMING=1`.
fn persist_timing_line(
    ok: bool,
    records: i64,
    areas: u32,
    store: Duration,
    rows: Duration,
    fetch: Duration,
) -> String {
    format!(
        "sync timing persist outcome={} records={records} areas={areas} store_ms={:.1} \
         rows_ms={:.1} fetch_ms={:.1}",
        if ok { "ok" } else { "error" },
        store.as_secs_f64() * 1_000.0,
        rows.as_secs_f64() * 1_000.0,
        fetch.as_secs_f64() * 1_000.0,
    )
}

fn persist_report_to_store(
    state: &AppState,
    database: &Arc<Mutex<huawei_store::schema::Database>>,
    address: &str,
    report: &FetchReport,
    captured_at: i64,
) -> CommandResult<(i64, u32)> {
    let cache = state.cache(address)?;
    let guard = database
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let persisted = persist_report(&guard, &cache, address, captured_at, report)?;
    Ok((persisted.records, persisted.areas))
}

fn stored_battery(state: &AppState, address: &str) -> Option<(Option<u32>, bool)> {
    let cache = state.cache(address).ok()?;
    let value = cache.read("device").ok()??;
    let level = value
        .get("battery")
        .and_then(|battery| battery.get("level"))
        .and_then(serde_json::Value::as_u64)
        .and_then(|level| u32::try_from(level).ok());
    let charging = value
        .get("battery")
        .and_then(|battery| battery.get("componentStatus"))
        .and_then(serde_json::Value::as_array)
        .is_some_and(|status| status.iter().any(|value| value.as_u64() == Some(1)));
    Some((level, charging))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Publishes redacted trace lines to the state ring and the frontend.
///
/// Sync, pairing's progress path and the music upload all publish through it, so the diagnostics
/// ring sees the same lines whichever command is running.
pub(crate) struct TraceEmitter {
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
}

impl TraceEmitter {
    /// Wraps the state ring and the frontend observer.
    pub(crate) fn new(state: Arc<AppState>, observer: Arc<dyn SyncObserver>) -> Self {
        Self { state, observer }
    }

    /// Publishes one local event line.
    pub(crate) fn event(&self, area: &str, label: impl Into<String>) {
        let event = self.state.push_trace(crate::state::TraceLine {
            direction: TraceDirection::Event,
            area,
            service: None,
            command: None,
            label: label.into(),
            length: None,
            tags: Vec::new(),
            keys: Vec::new(),
        });
        self.observer.trace(&event);
    }

    /// Publishes one connect-stage line.
    pub(crate) fn connect_trace(&self, area: &str, event: &huawei_session::connect::ProgressEvent) {
        use huawei_session::connect::ProgressEvent;
        let label = match event {
            ProgressEvent::Started(stage) => Some(format!("{} started", stage.as_str())),
            ProgressEvent::Finished(stage) => Some(format!("{} finished", stage.as_str())),
            ProgressEvent::Failed { stage, .. } => Some(format!("{} failed", stage.as_str())),
        };
        if let Some(label) = label {
            self.event(area, label);
        }
    }
}

/// Receives the session's area boundaries and per-record messages.
struct ProgressSink {
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
    run_id: String,
    started_at: String,
    areas: Arc<Mutex<Vec<AreaProgress>>>,
    stage: Arc<Mutex<String>>,
    /// The area between `AreaStarted` and `AreaFinished`; its line carries the record messages.
    running: Option<Area>,
    throttle: ProgressThrottle,
}

impl ProgressSink {
    fn snapshot(&self, stage: String) -> SyncProgress {
        let areas = lock(&self.areas).clone();
        SyncProgress {
            id: self.run_id.clone(),
            started_at: self.started_at.clone(),
            stage,
            fraction: fraction(&areas),
            areas,
        }
    }

    /// Publishes one stage line. The trace ring always sees it; the dialog only when `force`, or
    /// when the throttle allows another per-record update.
    fn emit(&mut self, stage: String, force: bool) {
        *lock(&self.stage) = stage.clone();
        let event = self.state.push_trace(crate::state::TraceLine {
            direction: TraceDirection::Event,
            area: "sync",
            service: None,
            command: None,
            label: stage.clone(),
            length: None,
            tags: Vec::new(),
            keys: Vec::new(),
        });
        self.observer.trace(&event);
        if force || self.throttle.allow(Instant::now()) {
            self.observer.sync_progress(&self.snapshot(stage));
        }
    }

    fn set_area(&self, area: Area, state: AreaState, message: Option<String>) {
        let mut areas = lock(&self.areas);
        if let Some(entry) = areas.iter_mut().find(|entry| entry.area == area.name()) {
            entry.state = state;
            entry.message = message;
        }
    }

    /// Replaces the running area's message, keeping its state.
    fn set_message(&self, area: Area, message: Option<String>) {
        let mut areas = lock(&self.areas);
        if let Some(entry) = areas.iter_mut().find(|entry| entry.area == area.name()) {
            entry.message = message;
        }
    }

    /// The running area's latest line, kept when the area fails.
    fn area_message(&self, area: Area) -> Option<String> {
        lock(&self.areas)
            .iter()
            .find(|entry| entry.area == area.name())
            .and_then(|entry| entry.message.clone())
    }
}

impl FetchProgressSink for ProgressSink {
    fn event(&mut self, event: FetchEvent) {
        match event {
            FetchEvent::AreaStarted(area) => {
                self.running = Some(area);
                self.set_area(area, AreaState::Running, None);
                self.emit(format!("Reading {}", time::area_label(area.name())), true);
            }
            FetchEvent::Message(message) => {
                if let Some(area) = self.running {
                    self.set_message(area, Some(message.clone()));
                }
                // A reconnect explains a stall; it must not wait for the throttle window.
                let reconnect = message.contains("reconnecting");
                self.emit(message, reconnect);
            }
            FetchEvent::AreaFinished { area, status } => {
                self.running = None;
                let state = match status {
                    AreaStatus::Ok => AreaState::Done,
                    AreaStatus::Skipped => AreaState::Skipped,
                    AreaStatus::Error => AreaState::Failed,
                };
                // A finished area keeps its last line only as the failure reason.
                let message = if state == AreaState::Failed {
                    self.area_message(area)
                } else {
                    None
                };
                self.set_area(area, state, message);
                self.emit(format!("Finished {}", time::area_label(area.name())), true);
            }
        }
    }
}

fn fraction(areas: &[AreaProgress]) -> f64 {
    if areas.is_empty() {
        return 0.0;
    }
    let score: f64 = areas
        .iter()
        .map(|area| match area.state {
            AreaState::Done | AreaState::Skipped | AreaState::Failed => 1.0,
            AreaState::Running => 0.5,
            AreaState::Pending => 0.0,
        })
        .sum();
    (score / areas.len() as f64).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    /// Keeps every progress snapshot and trace line a sink publishes.
    struct Recorder {
        progress: StdMutex<Vec<SyncProgress>>,
        connections: StdMutex<Vec<ConnectionSnapshot>>,
        traces: StdMutex<Vec<crate::dto::TraceEvent>>,
    }

    impl Recorder {
        fn new() -> Self {
            Self {
                progress: StdMutex::new(Vec::new()),
                connections: StdMutex::new(Vec::new()),
                traces: StdMutex::new(Vec::new()),
            }
        }

        fn progress(&self) -> Vec<SyncProgress> {
            self.progress
                .lock()
                .expect("progress recorder")
                .iter()
                .cloned()
                .collect()
        }

        fn last(&self) -> SyncProgress {
            self.progress().pop().expect("one published snapshot")
        }

        fn published(&self) -> usize {
            self.progress().len()
        }

        fn last_connection(&self) -> ConnectionSnapshot {
            self.connections
                .lock()
                .expect("connection recorder")
                .last()
                .cloned()
                .expect("one published connection snapshot")
        }

        fn traces(&self) -> usize {
            self.traces.lock().expect("trace recorder").len()
        }
    }

    impl SyncObserver for Recorder {
        fn sync_progress(&self, progress: &SyncProgress) {
            self.progress
                .lock()
                .expect("progress recorder")
                .push(progress.clone());
        }

        fn connection(&self, snapshot: &ConnectionSnapshot) {
            self.connections
                .lock()
                .expect("connection recorder")
                .push(snapshot.clone());
        }

        fn trace(&self, event: &crate::dto::TraceEvent) {
            self.traces
                .lock()
                .expect("trace recorder")
                .push(event.clone());
        }
    }

    /// A sink over a demo state, with the throttle interval the test needs.
    fn sink(interval: Duration) -> (ProgressSink, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::new());
        let observer: Arc<dyn SyncObserver> = recorder.clone();
        let areas = Area::ALL
            .iter()
            .map(|area| AreaProgress {
                area: area.name().to_owned(),
                label: time::area_label(area.name()).to_owned(),
                state: AreaState::Pending,
                records: None,
                message: None,
            })
            .collect::<Vec<_>>();
        let sink = ProgressSink {
            state: Arc::new(AppState::demo().expect("demo state")),
            observer,
            run_id: "sync-test".to_owned(),
            started_at: "2026-11-22T16:00:00+01:00".to_owned(),
            areas: Arc::new(Mutex::new(areas)),
            stage: Arc::new(Mutex::new(String::new())),
            running: None,
            throttle: ProgressThrottle::new(interval),
        };
        (sink, recorder)
    }

    fn area(progress: &SyncProgress, name: Area) -> &AreaProgress {
        progress
            .areas
            .iter()
            .find(|entry| entry.area == name.name())
            .expect("the area is listed")
    }

    #[test]
    fn record_messages_land_on_the_running_area_and_are_throttled() {
        // An hour between publications: the second message cannot pass the throttle in this test.
        let (mut sink, recorder) = sink(Duration::from_secs(3_600));

        sink.event(FetchEvent::AreaStarted(Area::Activity));
        let after_start = recorder.published();
        assert_eq!(after_start, 1, "the area change is always published");
        assert_eq!(
            area(&recorder.last(), Area::Activity).state,
            AreaState::Running
        );
        assert_eq!(area(&recorder.last(), Area::Activity).message, None);

        sink.event(FetchEvent::Message("step record 1/321".to_owned()));
        assert_eq!(recorder.published(), after_start + 1);
        let first = recorder.last();
        assert_eq!(
            area(&first, Area::Activity).message.as_deref(),
            Some("step record 1/321")
        );
        assert_eq!(first.stage, "step record 1/321");

        sink.event(FetchEvent::Message("step record 2/321".to_owned()));
        assert_eq!(
            recorder.published(),
            after_start + 1,
            "the second record inside the window is not published"
        );
        assert_eq!(
            area(&recorder.last(), Area::Activity).message.as_deref(),
            Some("step record 1/321"),
            "the published snapshot still holds the last allowed line"
        );
        // The sink itself moved on, so the next allowed snapshot shows record 2.
        assert_eq!(
            sink.areas
                .lock()
                .expect("areas")
                .iter()
                .find(|entry| entry.area == Area::Activity.name())
                .and_then(|entry| entry.message.as_deref()),
            Some("step record 2/321")
        );
        assert_eq!(recorder.traces(), 3, "the trace ring still sees every line");
    }

    #[test]
    fn a_reconnect_message_bypasses_the_throttle() {
        let (mut sink, recorder) = sink(Duration::from_secs(3_600));
        sink.event(FetchEvent::AreaStarted(Area::Activity));
        sink.event(FetchEvent::Message("step record 1/9".to_owned()));
        let before = recorder.published();

        sink.event(FetchEvent::Message(
            "connection ended after 12 items (budget); reconnecting to resume".to_owned(),
        ));

        assert_eq!(
            recorder.published(),
            before + 1,
            "a reconnect notice is published even inside the window"
        );
        assert_eq!(
            area(&recorder.last(), Area::Activity).message.as_deref(),
            Some("connection ended after 12 items (budget); reconnecting to resume")
        );
    }

    #[test]
    fn a_finished_area_keeps_its_last_line_only_when_it_failed() {
        let (mut sink, recorder) = sink(Duration::from_secs(3_600));

        sink.event(FetchEvent::AreaStarted(Area::Files));
        sink.event(FetchEvent::Message("file GPS_2026_11_21.fit".to_owned()));
        let before = recorder.published();
        sink.event(FetchEvent::AreaFinished {
            area: Area::Files,
            status: AreaStatus::Error,
        });
        assert_eq!(
            recorder.published(),
            before + 1,
            "the area change is published despite the throttle"
        );
        let failed = recorder.last();
        assert_eq!(area(&failed, Area::Files).state, AreaState::Failed);
        assert_eq!(
            area(&failed, Area::Files).message.as_deref(),
            Some("file GPS_2026_11_21.fit"),
            "a failed area keeps its last line as the reason"
        );

        sink.event(FetchEvent::AreaStarted(Area::Sleep));
        sink.event(FetchEvent::Message("sleep record 1/2".to_owned()));
        sink.event(FetchEvent::AreaFinished {
            area: Area::Sleep,
            status: AreaStatus::Ok,
        });
        let done = recorder.last();
        assert_eq!(area(&done, Area::Sleep).state, AreaState::Done);
        assert_eq!(
            area(&done, Area::Sleep).message,
            None,
            "a finished area drops its progress line"
        );
    }

    #[test]
    fn an_unsupported_music_area_is_skipped_without_failing_the_run() {
        let (state, records, message) =
            outcome_summary(&AreaOutcome::Skipped("service 0x25/0x10".to_owned()));
        assert_eq!(state, AreaState::Skipped);
        assert_eq!(records, 0);
        assert_eq!(message.as_deref(), Some("service 0x25/0x10"));

        let areas = vec![
            AreaProgress {
                area: Area::Device.name().to_owned(),
                label: "Device".to_owned(),
                state: AreaState::Done,
                records: Some(1),
                message: None,
            },
            AreaProgress {
                area: Area::Music.name().to_owned(),
                label: "Music".to_owned(),
                state,
                records: Some(records),
                message,
            },
        ];

        assert!(
            run_is_ok(false, false, &areas),
            "a skipped music area is not a failure"
        );
        assert!(
            !run_is_ok(false, true, &areas),
            "a rejected store still fails the run"
        );
        assert!(
            !run_is_ok(true, false, &areas),
            "a cancelled run never succeeds, even when every listed area settled"
        );
    }

    #[test]
    fn a_completed_read_ends_idle_but_a_dead_session_ends_failed() {
        assert_eq!(
            finished_phase(true, 4, 0, false, false, false),
            (
                ConnectionPhase::Disconnected,
                "Sync finished; the link is closed"
            )
        );
        // Some areas answered: a partial read, not a dead link.
        assert_eq!(
            finished_phase(false, 3, 1, false, false, false),
            (
                ConnectionPhase::Disconnected,
                "Sync finished with failed areas; the link is closed"
            )
        );
        // No area answered: the session or transport failed.
        assert_eq!(
            finished_phase(false, 0, 2, false, false, false),
            (ConnectionPhase::Failed, "Sync failed; no area answered")
        );
        // The typed stop says what the shell can tell the user.
        assert_eq!(
            finished_phase(false, 0, 1, false, false, true),
            (
                ConnectionPhase::Failed,
                "The watch did not accept a connection; the link is closed"
            )
        );
        assert_eq!(
            finished_phase(false, 0, 1, true, false, false),
            (
                ConnectionPhase::Disconnected,
                "Sync cancelled; the link is closed"
            )
        );
        assert_eq!(
            finished_phase(false, 2, 0, false, true, false),
            (
                ConnectionPhase::Disconnected,
                "Sync finished; the store rejected the read"
            )
        );
    }

    fn progress_for(state: AreaState, message: Option<&str>) -> AreaProgress {
        AreaProgress {
            area: Area::Device.name().to_owned(),
            label: "Device".to_owned(),
            state,
            records: None,
            message: message.map(str::to_owned),
        }
    }

    #[test]
    fn a_cancelled_run_skips_the_areas_it_never_started() {
        let mut areas = vec![
            progress_for(AreaState::Done, None),
            progress_for(AreaState::Running, Some("step record 4/20")),
            progress_for(AreaState::Pending, None),
            progress_for(AreaState::Failed, None),
            progress_for(AreaState::Skipped, Some("service 0x03")),
        ];
        mark_cancelled_areas(&mut areas);

        assert_eq!(
            areas[0].state,
            AreaState::Done,
            "a read area is not a failure"
        );
        assert_eq!(areas[1].state, AreaState::Skipped);
        assert_eq!(areas[1].message.as_deref(), Some(CANCELLED_READING_AREA));
        assert_eq!(areas[2].state, AreaState::Skipped);
        assert_eq!(areas[2].message.as_deref(), Some(CANCELLED_AREA_SKIP));
        // The 10:05 live bug: a failed area kept an empty message.
        assert_eq!(areas[3].state, AreaState::Failed);
        assert_eq!(
            areas[3].message.as_deref(),
            Some("Cancelled before this area reported a reason.")
        );
        assert_eq!(
            areas[4].state,
            AreaState::Skipped,
            "a gate skip stays a skip"
        );
        assert_eq!(areas[4].message.as_deref(), Some("service 0x03"));
        assert!(
            areas
                .iter()
                .all(|area| area.state != AreaState::Running && area.state != AreaState::Pending),
            "no area is still marked as running after the cancel"
        );
    }

    #[test]
    fn the_persist_timing_line_keeps_addresses_and_health_values_out() {
        let line = persist_timing_line(
            true,
            7,
            5,
            Duration::from_millis(12),
            Duration::from_millis(3),
            Duration::from_millis(4_200),
        );
        assert_eq!(
            line,
            "sync timing persist outcome=ok records=7 areas=5 store_ms=12.0 rows_ms=3.0 fetch_ms=4200.0"
        );
        // The line is built from counts and durations only: no address and no message text.
        assert!(!line.contains("AA:BB"));
        assert!(!line.contains("timed out"));
        assert!(
            persist_timing_line(false, 0, 0, Duration::ZERO, Duration::ZERO, Duration::ZERO)
                .contains("outcome=error")
        );
    }

    #[test]
    fn the_throttle_allows_one_event_per_window() {
        let start = Instant::now();
        let mut throttle = ProgressThrottle::new(PROGRESS_THROTTLE);

        assert!(throttle.allow(start), "the first message always goes out");
        assert!(!throttle.allow(start + Duration::from_millis(99)));
        assert!(throttle.allow(start + Duration::from_millis(100)));
        assert!(!throttle.allow(start + Duration::from_millis(150)));
        assert!(throttle.allow(start + Duration::from_millis(200)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_rejected_busy_request_does_not_switch_the_selected_watch() {
        let state = Arc::new(AppState::demo().expect("demo state"));
        state.select_device("FF:FF:FF:00:00:01", "Another watch");
        let before = state.current_device();
        let _held = state.begin_sync().expect("first claim");
        let observer: Arc<dyn SyncObserver> = Arc::new(Recorder::new());

        let result = start_sync(
            Arc::clone(&state),
            observer,
            SyncRequest {
                device_id: huawei_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec!["activity".to_owned()],
                since_days: 7,
            },
            SyncTrigger::Manual,
        )
        .await;

        assert!(matches!(result, Err(CommandError::SyncAlreadyRunning)));
        assert_eq!(
            state.current_device(),
            before,
            "the rejected request must not change the watch the running sync reads"
        );
        state.finish_sync();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_upload_claim_blocks_a_sync_before_it_touches_the_watch() {
        let state = Arc::new(AppState::demo().expect("demo state"));
        state.select_device("FF:FF:FF:00:00:01", "Another watch");
        let before = state.current_device();
        let _upload = state.begin_upload().expect("upload claim");
        let observer: Arc<dyn SyncObserver> = Arc::new(Recorder::new());

        let result = start_sync(
            Arc::clone(&state),
            observer,
            SyncRequest {
                device_id: huawei_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec!["activity".to_owned()],
                since_days: 7,
            },
            SyncTrigger::Manual,
        )
        .await;

        assert!(matches!(result, Err(CommandError::UploadAlreadyRunning)));
        assert_eq!(
            state.current_device(),
            before,
            "the refused sync must not change the watch the upload is using"
        );
        drop(_upload);
        assert!(
            state.begin_sync().is_ok(),
            "the upload lease released the slot"
        );
        state.finish_sync();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_preflight_error_does_not_claim_the_sync_slot() {
        let state = Arc::new(AppState::demo().expect("demo state"));
        let observer: Arc<dyn SyncObserver> = Arc::new(Recorder::new());

        let result = start_sync(
            Arc::clone(&state),
            observer,
            SyncRequest {
                device_id: huawei_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec!["not-an-area".to_owned()],
                since_days: 7,
            },
            SyncTrigger::Manual,
        )
        .await;

        assert!(matches!(result, Err(CommandError::UnknownArea(_))));
        let _held = state
            .begin_sync()
            .expect("the rejected preflight kept no slot");
        state.finish_sync();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_demo_sync_still_finishes_every_area() {
        let recorder = Arc::new(Recorder::new());
        let observer: Arc<dyn SyncObserver> = recorder.clone();
        let state = Arc::new(AppState::demo().expect("demo state"));

        let run = seed_demo(Arc::clone(&state), observer)
            .await
            .expect("demo seed");

        assert!(run.ok, "every area must settle in the demo: {run:?}");
        assert_eq!(run.areas.len(), Area::ALL.len());
        for area in &run.areas {
            // The synthetic Fit 4 has no contacts service, so that area is skipped with a reason;
            // every other area must finish.
            if area.area == Area::Contacts.name() {
                assert_eq!(area.state, AreaState::Skipped, "area {area:?}");
                assert!(area.message.is_some(), "a skipped area explains itself");
            } else {
                assert_eq!(area.state, AreaState::Done, "area {area:?}");
            }
            assert!(area.records.is_some(), "area {area:?} has no record count");
        }
        assert!(
            run.areas
                .iter()
                .filter(|area| area.state == AreaState::Done)
                .count()
                > Area::ALL.len() - 2
        );
        assert!(run.records > 0);
        // The area list the dialog watched reached every area too.
        let last = recorder.last();
        assert!(last.fraction >= 1.0, "fraction {}", last.fraction);
        assert!(recorder.published() > Area::ALL.len());

        let connection = state.connection();
        let last_sync = connection.last_sync.expect("the finished run is kept");
        assert_eq!(last_sync.finished_at, run.finished_at);
        assert_eq!(last_sync.outcome, crate::dto::LastSyncOutcome::Ok);
        assert_eq!(connection.pairing, PairingStatus::Paired);
        let published = recorder.last_connection();
        assert_eq!(
            published.last_sync.as_ref().map(|last| &last.finished_at),
            Some(&run.finished_at),
            "the event carries the same last-sync evidence as the polled snapshot"
        );
    }
}
