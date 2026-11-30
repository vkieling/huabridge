//! Sync orchestration: `huabridge_session::fetch` → `huabridge-store` → the UI's refetch.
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

use huabridge_proto::parsers::stress::StressCompleteness;
use huabridge_proto::policy::Area;
use huabridge_session::areas::files::RawFile;
use huabridge_session::fetch::{
    AreaCheckpoint, AreaOutcome, AreaStatus, FetchEvent, FetchOptions, FetchProgressSink,
    FetchReport, FetchWindow, SYNC_TIMING_TARGET, SyncTiming, fetch_areas_with_checkpoint,
    sync_timing_enabled,
};
use huabridge_store::records::{
    SOURCE_ACTIVITY, SOURCE_FILES_SLEEP, SOURCE_SLEEP_BASIC, SOURCE_STRESS, SOURCE_TRAJECTORIES,
    SourceState, SourceStatusUpdate, SyncOutcome,
};
use huabridge_store::schema::Database;
use huabridge_transport::Discovery as _;

use crate::dto::{
    AreaProgress, AreaState, CANCELLED_AREA_SKIP, CANCELLED_READING_AREA, ConnectionPhase,
    ConnectionSnapshot, PairingStatus, SyncProgress, SyncRequest, SyncRun, SyncTrigger,
    TraceDirection, UNREACHABLE_SYNC_NOTE,
};
use crate::error::{CommandError, CommandResult};
use crate::opener::WatchOpener;
use crate::persist::{import_legacy_documents, persist_area, persist_report_skipping, record_area};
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
        huabridge_sim::transport::SIM_ADDRESS.to_owned()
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
    // Recover the pre-upgrade cache documents and derive the incremental starts before the one-run
    // slot is claimed: a store failure here must leave the slot and the watch untouched. Recovery
    // happens before the first per-area checkpoint can replace the cache document it reads.
    let cache = state.cache(&address)?;
    let (plan, legacy_records) = {
        let guard = lock(&database);
        let legacy = import_legacy_documents(&guard, &cache, &address)?;
        let plan = incremental_plan(&guard, &address, &window, request.full_resync)?;
        (plan, i64::try_from(legacy.total()).unwrap_or(i64::MAX))
    };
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
        let mut record = huabridge_store::records::DeviceRecord::new(address.clone());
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
            .with_ecg_file(false)
            .with_pdr_files(false)
            .with_workout_completeness(true)
    } else {
        FetchOptions::new(window)
            .with_pause(LIVE_AREA_PAUSE)
            .with_capture_capabilities(true)
            .with_stop_when_unreachable(true)
            .with_ecg_file(false)
            .with_pdr_files(false)
            .with_workout_completeness(true)
    };
    let options = plan.apply(options);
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
    let mut checkpoint = StoreCheckpoint::new(
        Arc::clone(&state),
        Arc::clone(&database),
        &address,
        started.timestamp(),
        options.clone(),
        Arc::clone(&areas_state),
    );
    let mut timing = SyncTiming::new(sync_timing_enabled());
    let fetch_started = Instant::now();
    let fetched = tokio::select! {
        report = fetch_areas_with_checkpoint(
            &mut opener,
            &areas,
            &options,
            &mut sink,
            &mut timing,
            &mut checkpoint,
        ) => Some(report),
        _ = &mut cancel => None,
    };
    let fetch_elapsed = fetch_started.elapsed();
    if demo {
        state.record_demo_requests(
            opener
                .take_demo_requests()
                .into_iter()
                .map(|(area, commands)| (area.name().to_owned(), commands))
                .collect(),
        );
    }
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
        let written = checkpoint.written().to_vec();
        let skip_raw_files = written.contains(&Area::Files);
        let mut stored_records = checkpoint.records() + legacy_records;
        let mut stored_areas = checkpoint.areas();
        if let Some(error) = checkpoint.failure() {
            trace.event("store", format!("an area checkpoint failed: {error}"));
        }
        let mut bulk_ok = false;
        match persist_report_to_store(
            &state,
            &database,
            &address,
            &report,
            finished.timestamp(),
            &written,
            skip_raw_files,
        ) {
            Ok((records, areas_written)) => {
                bulk_ok = true;
                stored_records += records;
                stored_areas += areas_written;
                trace.event(
                    "store",
                    format!("stored {stored_records} records from {stored_areas} areas"),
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
                // A checkpoint already wrote this area's `sync_runs` row; writing it again would
                // duplicate the history entry.
                if written.contains(&area) {
                    continue;
                }
                let row_outcome = match state_kind {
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
                    row_outcome,
                    records,
                    message.as_deref(),
                );
                // The checkpoint records coverage for the areas it wrote; this covers an area that
                // only the final bulk write stored. A bulk failure records none, so the next run
                // reads the full window instead of skipping data the store never received.
                if bulk_ok {
                    let _ = record_area_coverage(
                        &guard,
                        &address,
                        area,
                        outcome,
                        options.window_for(area),
                        finished.timestamp(),
                    );
                    let _ = record_area_source_status(
                        &guard,
                        &address,
                        area,
                        outcome,
                        options.window_for(area),
                        finished.timestamp(),
                    );
                }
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
    // A completed area is stored by its checkpoint even when the user cancels later, so the count
    // comes from the areas that settled; an area cut mid-read has no count. The run still reports
    // `ok = false` for a cancellation below.
    let records: i64 = areas.iter().filter_map(|area| area.records).sum();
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
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas,
            since_days: 30,
            full_resync: false,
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
                .device(huabridge_sim::transport::SIM_ADDRESS)?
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
    let helper = huabridge_transport::swift_helper::process::SwiftHelper::spawn_resolved()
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

/// Safety overlap for the per-minute activity window.
///
/// The watch backfills the current hour while it is still being recorded, and a minute that was
/// read just before the previous sync finished can be completed afterwards. Three hours covers the
/// hourly flush plus the overlap of one `07/0B` container without asking for days again.
const ACTIVITY_WINDOW_OVERLAP: chrono::Duration = chrono::Duration::hours(3);

/// Safety overlap for sleep (both `07/0D` and the Files dictionary), stress and the Files window.
///
/// A night spans midnight and is finalised in the morning after the last sleep sample; the
/// sleep/stress file read therefore starts at the newest sleep timestamp. 36 hours always covers
/// the last complete night plus the
/// night in progress, so a record read near midnight is not frozen in its partial form.
const SLEEP_WINDOW_OVERLAP: chrono::Duration = chrono::Duration::hours(36);

/// The per-area starts and workout skip sets one desktop sync uses.
#[derive(Debug, Default)]
struct IncrementalPlan {
    /// Areas whose start is later than the run's shared `since`.
    windows: Vec<(Area, FetchWindow)>,
    /// Workouts whose detail this run need not read again.
    skip_details: Vec<i64>,
    /// Workouts whose trajectory files this run need not read again.
    skip_trajectories: Vec<i64>,
}

impl IncrementalPlan {
    /// Adds its windows and skip sets to a fresh [`FetchOptions`].
    fn apply(self, mut options: FetchOptions) -> FetchOptions {
        for (area, window) in self.windows {
            options = options.with_area_window(area, window);
        }
        options
            .with_skip_workout_details(self.skip_details)
            .with_skip_workout_trajectories(self.skip_trajectories)
    }
}

/// Builds the desktop's per-area windows from durable history.
///
/// `full_resync` (the Sync menu's recovery action) returns an empty plan: every area reads the full
/// `base` window and every detail/trajectory is fetched again.
///
/// Narrowing needs durable proof that the requested window's older part was already stored: the
/// source's continuous coverage must start at or before `base.since`. Without that proof — a first
/// sync, a database migrated from an older build, a wider `since_days` than any previous run, or a
/// source whose last read failed or is still partial — the area reads the full window. A source
/// with a successful but empty/unsupported read has coverage, so it narrows from that run's end;
/// coverage is recorded per source, so basic sleep, the Files sleep document, stress and the
/// trajectories never advance one another's start.
///
/// Areas without a durable source (device, alarms, watchfaces, apps, music, contacts, capabilities)
/// keep the shared window; P2P does too because its dictionary query has no documented per-record
/// start other than this window, and the desktop does not offer it.
fn incremental_plan(
    database: &Database,
    address: &str,
    base: &FetchWindow,
    full_resync: bool,
) -> CommandResult<IncrementalPlan> {
    if full_resync {
        return Ok(IncrementalPlan::default());
    }
    let mut plan = IncrementalPlan::default();

    let activity_start = covered_start(
        database,
        address,
        SOURCE_ACTIVITY,
        database.latest_activity_timestamp(address)?,
        ACTIVITY_WINDOW_OVERLAP,
        base,
    )?;
    plan.push_window(Area::Activity, activity_start, base)?;

    // The basic sleep stream is its own source; a Files dictionary night never narrows it.
    let sleep_start = covered_start(
        database,
        address,
        SOURCE_SLEEP_BASIC,
        database.latest_sleep_basic_timestamp(address)?,
        SLEEP_WINDOW_OVERLAP,
        base,
    )?;
    plan.push_window(Area::Sleep, sleep_start, base)?;

    // Files carries the sleep document, stress and the workout trajectories. One `2C/01` window
    // covers all of them, so it starts at the earliest source start. An uncovered source keeps the
    // whole Files window open, which protects a first/backfilled sleep or stress document.
    let files_sleep_start = covered_start(
        database,
        address,
        SOURCE_FILES_SLEEP,
        database.latest_truesleep_timestamp(address)?,
        SLEEP_WINDOW_OVERLAP,
        base,
    )?;
    let stress_start = covered_start(
        database,
        address,
        SOURCE_STRESS,
        database.latest_stress_timestamp(address)?,
        SLEEP_WINDOW_OVERLAP,
        base,
    )?;
    let trajectory_start = covered_trajectory_start(database, address, base)?;
    let files_start = files_sleep_start.min(stress_start).min(trajectory_start);
    plan.push_window(Area::Files, files_start, base)?;

    // The workout list stays on the full window: `17/07` is cheap and is the source of the numbers
    // the Files area needs. Only the per-workout detail is skipped, and only when a successful
    // detail read marked the workout complete.
    plan.skip_details = database.workout_numbers_with_detail(address)?;
    plan.skip_trajectories = database.workout_numbers_with_trajectory(address)?;
    Ok(plan)
}

impl IncrementalPlan {
    /// Adds `area`'s narrowed window, or nothing when it equals the shared one.
    fn push_window(
        &mut self,
        area: Area,
        start: chrono::DateTime<Utc>,
        base: &FetchWindow,
    ) -> CommandResult<()> {
        let start = start.clamp(base.since, base.until - chrono::Duration::milliseconds(1));
        if start <= base.since {
            return Ok(());
        }
        let window = FetchWindow::new(start, base.until, base.max_records)
            .map_err(|error| CommandError::Session(error.to_string()))?;
        self.windows.push((area, window));
        Ok(())
    }
}

/// A source's narrow start: its newest stored point minus `overlap`, when coverage proves the
/// requested older part was already read.
///
/// `None` (or missing/incomplete coverage) keeps the full `base` window. `latest` is the newest
/// stored point of this source only; a source proven successfully empty has `latest = None` and
/// anchors on the last covered window end instead.
fn covered_start(
    database: &Database,
    address: &str,
    source: &str,
    latest: Option<i64>,
    overlap: chrono::Duration,
    base: &FetchWindow,
) -> CommandResult<chrono::DateTime<Utc>> {
    let Some(coverage) = database.coverage(address, source)? else {
        return Ok(base.since);
    };
    if coverage.continuous_from > base.since.timestamp() {
        return Ok(base.since);
    }
    if latest.is_some_and(|latest| coverage.covered_to < latest) {
        // Data beyond the last proven window (a partial read or an imported document) is not
        // covered: read the full window rather than skipping the gap in front of it.
        return Ok(base.since);
    }
    let anchor = latest.unwrap_or(coverage.covered_to);
    let stored = chrono::DateTime::from_timestamp(anchor, 0).unwrap_or(base.since);
    Ok((stored - overlap).max(base.since))
}

/// The Files trajectory start: recent once the listing has durable coverage, widened to the oldest
/// stored route that is still incomplete.
fn covered_trajectory_start(
    database: &Database,
    address: &str,
    base: &FetchWindow,
) -> CommandResult<chrono::DateTime<Utc>> {
    let Some(coverage) = database.coverage(address, SOURCE_TRAJECTORIES)? else {
        return Ok(base.since);
    };
    if coverage.continuous_from > base.since.timestamp() {
        return Ok(base.since);
    }
    let covered_to = chrono::DateTime::from_timestamp(coverage.covered_to, 0).unwrap_or(base.since);
    let mut start = (covered_to - SLEEP_WINDOW_OVERLAP).max(base.since);
    if let Some(seconds) = database.oldest_incomplete_trajectory_start(address)?
        && let Some(stored) = chrono::DateTime::from_timestamp(seconds, 0)
    {
        start = start.min(stored.max(base.since));
    }
    Ok(start)
}

/// Sources one successful area outcome proves was stored over the window it read.
///
/// Only an `Ok` area document counts. Within Files, each sub-read counts only when it parsed or was
/// skipped by a capability gate; an `error` sub-read (a failed transfer or parse) must not advance
/// coverage, so a later run reads that source again. A parsed payload whose records all fall
/// outside the requested window is not proof of that window either: the raw bytes are kept, but the
/// source's coverage does not move.
fn covered_sources(
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
) -> Vec<&'static str> {
    let AreaOutcome::Ok(value) = outcome else {
        return Vec::new();
    };
    match area {
        // A capped report stored the first `max_records` items only; its window is not covered.
        Area::Activity if untruncated_records(value) => vec![SOURCE_ACTIVITY],
        Area::Sleep if untruncated_records(value) => vec![SOURCE_SLEEP_BASIC],
        Area::Files => files_covered_sources(value, window),
        _ => Vec::new(),
    }
}

/// True when an area document carries a complete, untruncated record list.
fn untruncated_records(value: &serde_json::Value) -> bool {
    value
        .get("records")
        .is_some_and(serde_json::Value::is_array)
        && value
            .get("recordsTruncated")
            .and_then(serde_json::Value::as_bool)
            == Some(false)
}

/// What a parsed record list says about the requested window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowEvidence {
    /// The watch answered with no records at all: a proven-empty window.
    Empty,
    /// At least one record overlaps the requested window.
    InWindow,
    /// Records exist, but every one with bounds ends before or starts after the window.
    Stale,
    /// The records carried no usable bounds, so the window cannot be proven.
    Unknown,
}

/// Judge a parsed record list against the requested window.
fn window_evidence(records: &[serde_json::Value], window: &FetchWindow) -> WindowEvidence {
    if records.is_empty() {
        return WindowEvidence::Empty;
    }
    let since = window.since.timestamp();
    let until = window.until.timestamp();
    let mut saw_bounds = false;
    for record in records {
        let Some(start) = record.get("start").and_then(serde_json::Value::as_i64) else {
            continue;
        };
        let Some(end) = record.get("end").and_then(serde_json::Value::as_i64) else {
            continue;
        };
        saw_bounds = true;
        if end > since && start < until {
            return WindowEvidence::InWindow;
        }
    }
    if saw_bounds {
        WindowEvidence::Stale
    } else {
        WindowEvidence::Unknown
    }
}

/// Read the parser's completeness metadata from a Files stress document.
///
/// The parser owns the actual-length comparison; this only maps its explicit string into the enum.
/// A document without the key (an older cache) is `Unknown`, never assumed complete.
fn stress_completeness(document: &serde_json::Value) -> StressCompleteness {
    match document
        .get("completeness")
        .and_then(serde_json::Value::as_str)
    {
        Some("complete") => StressCompleteness::Complete,
        Some("incomplete") => StressCompleteness::Incomplete,
        _ => StressCompleteness::Unknown,
    }
}

/// The Files sources a parsed document covers.
///
/// Only a consumed payload counts. A capability skip is not coverage: it would mask a later
/// supported first backfill, and there is no durable proof that the current capability map still
/// matches the one that skipped the read. The legacy sleep file is also not coverage: its periods
/// are cached but not in the durable store, so it cannot prove the dictionary source's history.
/// A stale-only payload and a partial stress series are not coverage of the requested window.
fn files_covered_sources(value: &serde_json::Value, window: &FetchWindow) -> Vec<&'static str> {
    let mut sources = Vec::new();
    if let Some(sleeps) = value
        .get("sleep")
        .and_then(|sleep| sleep.get("sleeps"))
        .and_then(serde_json::Value::as_array)
        && !matches!(
            window_evidence(sleeps, window),
            WindowEvidence::Stale | WindowEvidence::Unknown
        )
    {
        sources.push(SOURCE_FILES_SLEEP);
    }
    // Only parsed version-3 entries are consumed and stored. An unsupported version carries a
    // `note`, and a partial series keeps a trailing fragment; neither is proof of a covered stress
    // window.
    if let Some(stress) = value.get("stress")
        && let Some(entries) = stress.get("entries").and_then(serde_json::Value::as_array)
        && stress
            .get("unrecognized")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
        && stress_completeness(stress) == StressCompleteness::Complete
        && !matches!(
            window_evidence(entries, window),
            WindowEvidence::Stale | WindowEvidence::Unknown
        )
    {
        sources.push(SOURCE_STRESS);
    }
    if value
        .get("workoutFiles")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|files| files.iter().all(trajectory_file_complete))
    {
        sources.push(SOURCE_TRAJECTORIES);
    }
    sources
}

/// True when one `workoutFiles` entry stored its whole trajectory.
///
/// A `gpsError` or `pdrError` means the file was not consumed: the workout is still retried by the
/// per-workout marker, but claiming window coverage here would narrow the listing past it on the
/// next run (a failed GPS file is not proof that the requested window was read).
fn trajectory_file_complete(file: &serde_json::Value) -> bool {
    file.get("gpsError").is_none() && file.get("pdrError").is_none()
}

/// Records the coverage a successfully persisted area proves.
///
/// Call it only after the area's data reached the store; a read that was not stored must not narrow
/// the next run.
fn record_area_coverage(
    database: &Database,
    address: &str,
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    updated_at: i64,
) -> CommandResult<()> {
    for source in covered_sources(area, outcome, window) {
        database.record_coverage(
            address,
            source,
            window.since.timestamp(),
            window.until.timestamp(),
            updated_at,
        )?;
    }
    Ok(())
}

/// Records the durable read status of the sleep and stress sources in one area outcome.
///
/// This is deliberately separate from [`record_area_coverage`]: coverage says what the next sync may
/// skip, while this says what the last attempt produced. An `Ok` area can still have a failed or
/// unreadable sub-source, and a failed area must keep an earlier success. Call it only after the
/// area reached the store.
fn record_area_source_status(
    database: &Database,
    address: &str,
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> CommandResult<()> {
    for (source, update) in source_status_updates(area, outcome, window, attempted_at) {
        database.record_source_status(address, source, &update)?;
    }
    Ok(())
}

/// The status updates one area outcome proves.
///
/// Basic sleep has one source; Files has the detailed-sleep and stress sources. Every other area
/// leaves both absent, so a run that excludes Files does not overwrite its last status.
fn source_status_updates(
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> Vec<(&'static str, SourceStatusUpdate)> {
    match area {
        Area::Sleep => vec![(
            SOURCE_SLEEP_BASIC,
            basic_sleep_status(outcome, window, attempted_at),
        )],
        Area::Files => vec![
            (
                SOURCE_FILES_SLEEP,
                files_sleep_status(outcome, window, attempted_at),
            ),
            (
                SOURCE_STRESS,
                files_stress_status(outcome, window, attempted_at),
            ),
        ],
        _ => Vec::new(),
    }
}

/// The status of the basic `07/0D` sleep source.
fn basic_sleep_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    match outcome {
        AreaOutcome::Ok(value) => {
            if value
                .get("recordsTruncated")
                .and_then(serde_json::Value::as_bool)
                != Some(false)
            {
                return status_update(
                    SourceState::Failed,
                    Some("The sleep read was truncated or incomplete."),
                    None,
                    window,
                    attempted_at,
                );
            }
            match basic_sleep_has_periods(value) {
                Some(true) => {
                    status_update(SourceState::Ok, None, Some("07/0D"), window, attempted_at)
                }
                Some(false) => status_update(
                    SourceState::Empty,
                    Some("No sleep periods in this window."),
                    Some("07/0D"),
                    window,
                    attempted_at,
                ),
                None => status_update(
                    SourceState::Failed,
                    Some("The sleep read returned no period list."),
                    None,
                    window,
                    attempted_at,
                ),
            }
        }
        AreaOutcome::Skipped(reason)
            if reason == huabridge_session::fetch::UNREACHABLE_AREA_SKIP =>
        {
            status_update(
                SourceState::NotSynced,
                Some(reason),
                None,
                window,
                attempted_at,
            )
        }
        AreaOutcome::Skipped(reason) => status_update(
            SourceState::Unsupported,
            Some(reason),
            None,
            window,
            attempted_at,
        ),
        AreaOutcome::Error(message) => status_update(
            SourceState::Failed,
            Some(message),
            None,
            window,
            attempted_at,
        ),
    }
}

/// True when the basic sleep document holds at least one period with a documented sleep code.
///
/// `isSleep` is written by the session for every period; the `typeCode` fallback keeps an older
/// document readable without inventing a value for codes the Fit 4 uses for daytime watch states.
fn basic_sleep_has_periods(value: &serde_json::Value) -> Option<bool> {
    if let Some(periods) = value.get("periods").and_then(serde_json::Value::as_array) {
        return Some(periods.iter().any(is_sleep_period));
    }
    let records = value.get("records").and_then(serde_json::Value::as_array)?;
    Some(records.iter().any(|record| {
        record
            .get("periods")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|periods| periods.iter().any(is_sleep_period))
    }))
}

/// True for a period the session marked as sleep, or one carrying a documented sleep type code.
fn is_sleep_period(period: &serde_json::Value) -> bool {
    period
        .get("isSleep")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or_else(|| {
            matches!(
                period.get("typeCode").and_then(serde_json::Value::as_i64),
                Some(0x06 | 0x07)
            )
        })
}

/// The status of the Files detailed-sleep source (dictionary or legacy fallback).
fn files_sleep_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    let AreaOutcome::Ok(value) = outcome else {
        return files_common_status(outcome, window, attempted_at);
    };
    let sleep = value.get("sleep");
    let legacy = value.get("sleepLegacy");

    if let Some(document) = sleep {
        if let Some(sleeps) = document.get("sleeps").and_then(serde_json::Value::as_array) {
            return parsed_records_status(
                sleeps,
                "TruSleep dictionary",
                "No detailed sleep records in this window.",
                "The watch returned only detailed sleep records older than this window.",
                window,
                attempted_at,
            );
        }
        if let Some(periods) = document
            .get("periods")
            .and_then(serde_json::Value::as_array)
        {
            return parsed_records_status(
                periods,
                "sleep_state.bin",
                "No legacy sleep periods in this window.",
                "The watch returned only legacy sleep periods older than this window.",
                window,
                attempted_at,
            );
        }
    }

    if let Some(document) = legacy {
        if let Some(periods) = document
            .get("periods")
            .and_then(serde_json::Value::as_array)
        {
            return parsed_records_status(
                periods,
                "sleep_state.bin",
                "No legacy sleep periods in this window.",
                "The watch returned only legacy sleep periods older than this window.",
                window,
                attempted_at,
            );
        }
        if let Some(error) = document.get("error").and_then(serde_json::Value::as_str) {
            return status_update(SourceState::Failed, Some(error), None, window, attempted_at);
        }
    }

    if let Some(error) = sleep
        .and_then(|document| document.get("error"))
        .and_then(serde_json::Value::as_str)
    {
        let state = if error.starts_with("Malformed Huawei data:") {
            SourceState::Unrecognized
        } else {
            SourceState::Failed
        };
        return status_update(state, Some(error), None, window, attempted_at);
    }
    if let Some(skipped) = sleep
        .and_then(|document| document.get("skipped"))
        .and_then(serde_json::Value::as_str)
    {
        return status_update(
            SourceState::Unsupported,
            Some(skipped),
            None,
            window,
            attempted_at,
        );
    }
    if let Some(skipped) = legacy
        .and_then(|document| document.get("skipped"))
        .and_then(serde_json::Value::as_str)
    {
        return status_update(
            SourceState::Unsupported,
            Some(skipped),
            None,
            window,
            attempted_at,
        );
    }
    status_update(
        SourceState::Failed,
        Some("The files read returned no detailed sleep document."),
        None,
        window,
        attempted_at,
    )
}

/// The status of the Files stress source.
fn files_stress_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    let AreaOutcome::Ok(value) = outcome else {
        return files_common_status(outcome, window, attempted_at);
    };
    let Some(document) = value.get("stress") else {
        return status_update(
            SourceState::Failed,
            Some("The files read returned no stress document."),
            None,
            window,
            attempted_at,
        );
    };
    if let Some(entries) = document
        .get("entries")
        .and_then(serde_json::Value::as_array)
    {
        if document
            .get("unrecognized")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            return status_update(
                SourceState::Unrecognized,
                Some("Some stress files use a format the app does not decode."),
                None,
                window,
                attempted_at,
            );
        }
        match stress_completeness(document) {
            StressCompleteness::Complete => {}
            StressCompleteness::Incomplete => {
                return status_update(
                    SourceState::Failed,
                    Some("The stress file ended before its last record; the series is incomplete."),
                    None,
                    window,
                    attempted_at,
                );
            }
            StressCompleteness::Unknown => {
                return status_update(
                    SourceState::Failed,
                    Some("The stress file did not report enough to prove it is complete."),
                    None,
                    window,
                    attempted_at,
                );
            }
        }
        let origin = if document.get("version").is_some() {
            "rrisqi_data.bin"
        } else {
            "RRI files"
        };
        return parsed_records_status(
            entries,
            origin,
            "No stress intervals in this window.",
            "The watch returned only stress intervals older than this window.",
            window,
            attempted_at,
        );
    }
    if document.get("version").is_some()
        && let Some(note) = document.get("note").and_then(serde_json::Value::as_str)
    {
        return status_update(
            SourceState::Unrecognized,
            Some(note),
            None,
            window,
            attempted_at,
        );
    }
    if let Some(error) = document.get("error").and_then(serde_json::Value::as_str) {
        return status_update(SourceState::Failed, Some(error), None, window, attempted_at);
    }
    if let Some(skipped) = document.get("skipped").and_then(serde_json::Value::as_str) {
        return status_update(
            SourceState::Unsupported,
            Some(skipped),
            None,
            window,
            attempted_at,
        );
    }
    status_update(
        SourceState::Failed,
        Some("The files read returned no stress document."),
        None,
        window,
        attempted_at,
    )
}

/// The status an unread files area proves for both of its sources.
fn files_common_status(
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    match outcome {
        AreaOutcome::Skipped(reason)
            if reason == huabridge_session::fetch::UNREACHABLE_AREA_SKIP =>
        {
            status_update(
                SourceState::NotSynced,
                Some(reason),
                None,
                window,
                attempted_at,
            )
        }
        AreaOutcome::Skipped(reason) => status_update(
            SourceState::Unsupported,
            Some(reason),
            None,
            window,
            attempted_at,
        ),
        AreaOutcome::Error(message) => status_update(
            SourceState::Failed,
            Some(message),
            None,
            window,
            attempted_at,
        ),
        // The caller already parsed a Files document.
        AreaOutcome::Ok(_) => status_update(
            SourceState::Failed,
            Some("The files read returned no document."),
            None,
            window,
            attempted_at,
        ),
    }
}

/// A parsed source judged against the requested window.
///
/// An empty list is a successful empty window; any overlapping record is a success; records that
/// exist only outside the window are `Stale`; records without usable bounds cannot prove the
/// window and are `Failed`.
fn parsed_records_status(
    records: &[serde_json::Value],
    origin: &str,
    empty_detail: &str,
    stale_detail: &str,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    match window_evidence(records, window) {
        WindowEvidence::Empty => status_update(
            SourceState::Empty,
            Some(empty_detail),
            Some(origin),
            window,
            attempted_at,
        ),
        WindowEvidence::InWindow => {
            status_update(SourceState::Ok, None, Some(origin), window, attempted_at)
        }
        WindowEvidence::Stale => status_update(
            SourceState::Stale,
            Some(stale_detail),
            Some(origin),
            window,
            attempted_at,
        ),
        WindowEvidence::Unknown => status_update(
            SourceState::Failed,
            Some("The records carried no usable window bounds."),
            None,
            window,
            attempted_at,
        ),
    }
}

/// One status update with the window and attempt time already attached.
fn status_update(
    state: SourceState,
    detail: Option<&str>,
    origin: Option<&str>,
    window: &FetchWindow,
    attempted_at: i64,
) -> SourceStatusUpdate {
    SourceStatusUpdate {
        state,
        detail: detail.map(str::to_owned),
        origin: origin.map(str::to_owned),
        window_since: Some(window.since.timestamp()),
        window_until: Some(window.until.timestamp()),
        attempted_at,
    }
}

/// Persists each finished area as soon as the fetch loop reports it.
///
/// A crash or cancel after area N leaves areas 1..=N in the store and the cache; the final bulk
/// write then skips exactly those areas. Every write is idempotent, so a repeated area (a resumed
/// run) cannot create a second row or a second raw file.
struct StoreCheckpoint {
    state: Arc<AppState>,
    database: Arc<Mutex<Database>>,
    address: String,
    started_at: i64,
    /// The exact per-area windows this run reads, so coverage records what was actually read.
    options: FetchOptions,
    /// The dialog's per-area list, so a cancelled run still shows what its checkpoints stored.
    progress: Arc<Mutex<Vec<AreaProgress>>>,
    written: Vec<Area>,
    records: i64,
    areas: u32,
    failure: Option<String>,
}

impl StoreCheckpoint {
    fn new(
        state: Arc<AppState>,
        database: Arc<Mutex<Database>>,
        address: &str,
        started_at: i64,
        options: FetchOptions,
        progress: Arc<Mutex<Vec<AreaProgress>>>,
    ) -> Self {
        Self {
            state,
            database,
            address: address.to_owned(),
            started_at,
            options,
            progress,
            written: Vec::new(),
            records: 0,
            areas: 0,
            failure: None,
        }
    }

    fn written(&self) -> &[Area] {
        &self.written
    }

    fn records(&self) -> i64 {
        self.records
    }

    fn areas(&self) -> u32 {
        self.areas
    }

    fn failure(&self) -> Option<&str> {
        self.failure.as_deref()
    }
}

impl AreaCheckpoint for StoreCheckpoint {
    fn area_finished(
        &mut self,
        area: Area,
        outcome: &AreaOutcome<serde_json::Value>,
        raw_files: &[RawFile],
    ) {
        if self.written.contains(&area) {
            return;
        }
        let started = Instant::now();
        let captured_at = Utc::now().timestamp();
        let result = (|| -> CommandResult<(i64, u32)> {
            let cache = self.state.cache(&self.address)?;
            let guard = lock(&self.database);
            let persisted = persist_area(
                &guard,
                &cache,
                &self.address,
                captured_at,
                area,
                outcome,
                raw_files,
            )?;
            let (state_kind, records, message) = outcome_summary(outcome);
            let sync_outcome = match state_kind {
                AreaState::Done => SyncOutcome::Ok,
                AreaState::Skipped => SyncOutcome::Skipped,
                _ => SyncOutcome::Error,
            };
            record_area(
                &guard,
                &self.address,
                area,
                (self.started_at, captured_at),
                sync_outcome,
                records,
                message.as_deref(),
            )?;
            // Only after the area document/rows are in the store: coverage is the proof a later
            // run may narrow against, so a failed write must not create it.
            record_area_coverage(
                &guard,
                &self.address,
                area,
                outcome,
                self.options.window_for(area),
                captured_at,
            )?;
            record_area_source_status(
                &guard,
                &self.address,
                area,
                outcome,
                self.options.window_for(area),
                captured_at,
            )?;
            Ok((persisted.records, persisted.areas))
        })();
        match result {
            Ok((records, areas)) => {
                self.records = self.records.saturating_add(records);
                self.areas = self.areas.saturating_add(areas);
                self.written.push(area);
            }
            Err(error) => {
                if self.failure.is_none() {
                    self.failure = Some(error.to_string());
                }
            }
        }
        // The dialog reads this list when the fetch is cancelled and no report returns; record the
        // document's own row count and message now, exactly as the final report loop would.
        let (state_kind, records, message) = outcome_summary(outcome);
        {
            let mut entries = lock(&self.progress);
            if let Some(entry) = entries.iter_mut().find(|entry| entry.area == area.name()) {
                entry.records = Some(records);
                if state_kind == AreaState::Failed {
                    entry.message = message;
                }
            }
        }
        if sync_timing_enabled() {
            let line = checkpoint_timing_line(area, started.elapsed());
            tracing::debug!(target: SYNC_TIMING_TARGET, "{line}");
        }
    }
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
/// `fetch_areas` call. It is emitted only when `HUABRIDGE_SYNC_TIMING=1`.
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

/// The opt-in per-area checkpoint line: the area name and its write time only.
fn checkpoint_timing_line(area: Area, persist: Duration) -> String {
    format!(
        "sync timing checkpoint area={} persist_ms={:.1}",
        area.name(),
        persist.as_secs_f64() * 1_000.0,
    )
}

fn persist_report_to_store(
    state: &AppState,
    database: &Arc<Mutex<Database>>,
    address: &str,
    report: &FetchReport,
    captured_at: i64,
    skip_areas: &[Area],
    skip_raw_files: bool,
) -> CommandResult<(i64, u32)> {
    let cache = state.cache(address)?;
    let guard = database
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let persisted = persist_report_skipping(
        &guard,
        &cache,
        address,
        captured_at,
        report,
        skip_areas,
        skip_raw_files,
    )?;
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
    pub(crate) fn connect_trace(
        &self,
        area: &str,
        event: &huabridge_session::connect::ProgressEvent,
    ) {
        use huabridge_session::connect::ProgressEvent;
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

    /// Obviously fake address used by the store-level plan tests.
    const DEVICE: &str = "AA:BB:CC:DD:EE:FF";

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
                device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec!["activity".to_owned()],
                since_days: 7,
                full_resync: false,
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
                device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec!["activity".to_owned()],
                since_days: 7,
                full_resync: false,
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
                device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec!["not-an-area".to_owned()],
                since_days: 7,
                full_resync: false,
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

    #[tokio::test(flavor = "multi_thread")]
    async fn a_desktop_sync_still_stores_sleep_and_routes_with_the_phase_two_flags_off() {
        let state = Arc::new(AppState::demo().expect("demo state"));
        let run = seed_demo(Arc::clone(&state), Arc::new(Recorder::new()))
            .await
            .expect("demo sync");
        assert!(run.ok);

        let cache = state
            .cache(huabridge_sim::transport::SIM_ADDRESS)
            .expect("cache");
        let files = cache
            .read("files")
            .expect("files cache")
            .expect("the files area was cached");
        assert!(
            files["sleep"]["sleeps"]
                .as_array()
                .is_some_and(|sleeps| !sleeps.is_empty()),
            "the dictionary sleep still populates the cache: {files}"
        );
        assert!(
            cache
                .read("sleep")
                .expect("sleep cache")
                .is_some_and(|sleep| sleep["records"]
                    .as_array()
                    .is_some_and(|records| !records.is_empty())),
            "the 07/0D sleep document still populates"
        );
        assert!(
            stored_rows(&state, "track_points") > 0,
            "the decoded GPS routes are still stored"
        );
        assert_eq!(
            stored_rows(
                &state,
                "raw_files WHERE name LIKE '%_pdr.bin' OR name = 'ecg_analysis_data.bin'"
            ),
            0,
            "the desktop does not store the PDR or ECG payload"
        );
    }

    /// Counts one command header in the last run's demo request log.
    fn demo_commands(state: &AppState, area: &str, service: u8, command: u8) -> usize {
        state
            .demo_requests()
            .into_iter()
            .filter(|(name, _)| name == area)
            .flat_map(|(_, commands)| commands)
            .filter(|(seen_service, seen_command)| {
                (*seen_service, *seen_command) == (service, command)
            })
            .count()
    }

    /// One row count from the demo store.
    fn stored_rows(state: &AppState, table: &str) -> i64 {
        let database = state.database().expect("demo database");
        let guard = lock(&database);
        guard
            .connection()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("row count")
    }

    /// Cancels the run as soon as `after` areas report Done.
    struct CancelAfterAreas {
        state: Arc<AppState>,
        after: usize,
        cancelled: std::sync::atomic::AtomicBool,
    }

    impl CancelAfterAreas {
        fn new(state: Arc<AppState>, after: usize) -> Self {
            Self {
                state,
                after,
                cancelled: std::sync::atomic::AtomicBool::new(false),
            }
        }
    }

    impl SyncObserver for CancelAfterAreas {
        fn sync_progress(&self, progress: &SyncProgress) {
            let done = progress
                .areas
                .iter()
                .filter(|area| area.state == AreaState::Done)
                .count();
            if done >= self.after
                && !self
                    .cancelled
                    .swap(true, std::sync::atomic::Ordering::SeqCst)
            {
                let _ = self.state.cancel_sync();
            }
        }

        fn connection(&self, _snapshot: &ConnectionSnapshot) {}
        fn trace(&self, _event: &crate::dto::TraceEvent) {}
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_cancelled_sync_keeps_the_areas_stored_before_it_and_a_rerun_does_not_duplicate() {
        let state = Arc::new(AppState::demo().expect("demo state"));
        let observer: Arc<dyn SyncObserver> =
            Arc::new(CancelAfterAreas::new(Arc::clone(&state), 3));
        let request = |areas: Vec<&str>| SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: areas.into_iter().map(str::to_owned).collect(),
            since_days: 7,
            full_resync: false,
        };

        let cancelled = start_sync(
            Arc::clone(&state),
            observer,
            request(vec!["device", "activity", "sleep", "workouts"]),
            SyncTrigger::Manual,
        )
        .await
        .expect("cancelled sync returns its partial run");

        assert!(!cancelled.ok, "a cancelled run is never ok");
        assert_eq!(
            cancelled.note.as_deref(),
            Some(crate::dto::CANCELLED_SYNC_NOTE)
        );
        // The first three areas finished before the cancel and their checkpoints stored them.
        assert!(
            stored_rows(&state, "activity_minutes") > 0,
            "activity was checkpointed before the cancel"
        );
        assert!(
            stored_rows(&state, "sleep_periods") > 0,
            "sleep was checkpointed before the cancel"
        );
        assert_eq!(
            stored_rows(
                &state,
                "sync_runs WHERE area = 'activity' AND finished_at IS NOT NULL"
            ),
            1,
            "the checkpoint wrote exactly one activity row"
        );
        let activity_rows = stored_rows(&state, "activity_minutes");
        let sleep_rows = stored_rows(&state, "sleep_periods");

        // A complete rerun upserts the same days instead of appending them.
        let _ = start_sync(
            Arc::clone(&state),
            Arc::new(Recorder::new()),
            request(vec!["device", "activity", "sleep", "workouts"]),
            SyncTrigger::Manual,
        )
        .await
        .expect("rerun");
        assert_eq!(
            stored_rows(&state, "activity_minutes"),
            activity_rows,
            "a rerun must not duplicate activity minutes"
        );
        assert_eq!(
            stored_rows(&state, "sleep_periods"),
            sleep_rows,
            "a rerun must not duplicate sleep periods"
        );
        assert_eq!(
            stored_rows(
                &state,
                "sync_runs WHERE area = 'activity' AND finished_at IS NOT NULL"
            ),
            2,
            "each run records its own history row once"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_second_sync_requests_narrower_windows_and_keeps_the_same_history() {
        let state = Arc::new(AppState::demo().expect("demo state"));
        // A complete first read of every area populates the durable history.
        let _first = seed_demo(Arc::clone(&state), Arc::new(Recorder::new()))
            .await
            .expect("first sync");
        let activity_before = demo_commands(&state, "activity", 0x07, 0x0b);
        let sleep_before = demo_commands(&state, "sleep", 0x07, 0x0d);
        let workout_samples_before = demo_commands(&state, "workouts", 0x17, 0x0a);
        let file_inits_before = demo_commands(&state, "files", 0x2c, 0x01);
        assert!(activity_before > 0 && sleep_before > 0);
        assert!(
            workout_samples_before > 0,
            "the first sync reads workout samples"
        );
        {
            let database = state.database().expect("demo database");
            let guard = lock(&database);
            for source in [SOURCE_ACTIVITY, SOURCE_SLEEP_BASIC, SOURCE_TRAJECTORIES] {
                assert!(
                    guard
                        .coverage(huabridge_sim::transport::SIM_ADDRESS, source)
                        .expect("coverage")
                        .is_some(),
                    "the first sync must record {source} coverage"
                );
            }
            // The simulator's dictionary contains only stale nights and its stress file is an
            // unsupported version. Both are stored, but neither proves this window.
            for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS] {
                assert!(
                    guard
                        .coverage(huabridge_sim::transport::SIM_ADDRESS, source)
                        .expect("coverage")
                        .is_none(),
                    "stale or unsupported {source} data is not durable coverage"
                );
            }
        }

        let history: Vec<(&str, i64)> = [
            "activity_minutes",
            "sleep_periods",
            "workouts",
            "workout_samples",
            "track_points",
            "truesleep_nights",
            "stress_intervals",
        ]
        .into_iter()
        .map(|table| (table, stored_rows(&state, table)))
        .collect();

        let second = start_sync(
            Arc::clone(&state),
            Arc::new(Recorder::new()),
            SyncRequest {
                device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                areas: ["activity", "sleep", "workouts", "files"]
                    .into_iter()
                    .map(str::to_owned)
                    .collect(),
                since_days: 7,
                full_resync: false,
            },
            SyncTrigger::Manual,
        )
        .await
        .expect("second sync");
        assert!(second.ok);

        assert!(
            demo_commands(&state, "activity", 0x07, 0x0b) < activity_before,
            "the second activity read must be narrower"
        );
        assert!(
            demo_commands(&state, "sleep", 0x07, 0x0d) < sleep_before,
            "the second sleep read must be narrower"
        );
        assert_eq!(
            demo_commands(&state, "workouts", 0x17, 0x0a),
            0,
            "stored-complete workouts must not fetch sample pages again"
        );
        assert!(
            demo_commands(&state, "files", 0x2c, 0x01) < file_inits_before,
            "stored trajectories must not be downloaded again"
        );
        for (table, rows) in history {
            assert_eq!(
                stored_rows(&state, table),
                rows,
                "the second, narrower sync changed {table}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_full_resync_ignores_the_incremental_starts_and_workout_markers() {
        let state = Arc::new(AppState::demo().expect("demo state"));
        let _first = seed_demo(Arc::clone(&state), Arc::new(Recorder::new()))
            .await
            .expect("first sync");
        let incremental = start_sync(
            Arc::clone(&state),
            Arc::new(Recorder::new()),
            SyncRequest {
                device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec![
                    "activity".to_owned(),
                    "workouts".to_owned(),
                    "files".to_owned(),
                ],
                since_days: 7,
                full_resync: false,
            },
            SyncTrigger::Manual,
        )
        .await
        .expect("incremental sync");
        assert!(incremental.ok);
        let narrow_activity = demo_commands(&state, "activity", 0x07, 0x0b);
        let narrow_workout_samples = demo_commands(&state, "workouts", 0x17, 0x0a);
        assert_eq!(
            narrow_workout_samples, 0,
            "an incremental sync skips stored-complete workout details"
        );
        let narrow_file_inits = demo_commands(&state, "files", 0x2c, 0x01);

        let full = start_sync(
            Arc::clone(&state),
            Arc::new(Recorder::new()),
            SyncRequest {
                device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                areas: vec![
                    "activity".to_owned(),
                    "workouts".to_owned(),
                    "files".to_owned(),
                ],
                since_days: 7,
                full_resync: true,
            },
            SyncTrigger::Manual,
        )
        .await
        .expect("full resync");
        assert!(full.ok);
        assert!(
            demo_commands(&state, "activity", 0x07, 0x0b) > narrow_activity,
            "a full resync reads the whole activity window"
        );
        assert!(
            demo_commands(&state, "workouts", 0x17, 0x0a) > 0,
            "a full resync re-reads workout samples"
        );
        assert!(
            demo_commands(&state, "files", 0x2c, 0x01) > narrow_file_inits,
            "a full resync re-downloads the stored trajectories"
        );
    }

    #[test]
    fn a_gap_clamps_each_area_to_the_run_window() {
        let database = Database::open_in_memory().expect("database");
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let base = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("base window");
        database
            .record_coverage(
                DEVICE,
                SOURCE_ACTIVITY,
                base.since.timestamp(),
                base.until.timestamp(),
                0,
            )
            .expect("coverage");
        // Ten days old: older than the 7-day window, so every start clamps to `since`.
        database
            .connection()
            .execute(
                &format!(
                    "INSERT INTO activity_minutes (device_address, ts, steps) \
                     VALUES ('{DEVICE}', {}, 1)",
                    (now - chrono::Duration::days(10)).timestamp()
                ),
                [],
            )
            .expect("old activity row");
        let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
        assert!(
            plan.windows.iter().all(|(area, _)| *area != Area::Activity),
            "a 10-day gap must not narrow activity past the run window"
        );

        // A recent point narrows to the stored end minus the 3-hour overlap.
        let recent = now - chrono::Duration::hours(1);
        database
            .connection()
            .execute(
                &format!(
                    "INSERT INTO activity_minutes (device_address, ts, steps) \
                     VALUES ('{DEVICE}', {}, 1)",
                    recent.timestamp()
                ),
                [],
            )
            .expect("recent activity row");
        let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
        let (_, window) = plan
            .windows
            .iter()
            .find(|(area, _)| *area == Area::Activity)
            .expect("activity window");
        assert_eq!(
            window.since,
            recent - ACTIVITY_WINDOW_OVERLAP,
            "activity starts at the newest minute minus the overlap"
        );
    }

    #[test]
    fn recent_rows_without_coverage_keep_the_full_window() {
        let database = Database::open_in_memory().expect("database");
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let base = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("base window");
        let recent = (now - chrono::Duration::hours(1)).timestamp();
        database
            .connection()
            .execute_batch(&format!(
                "INSERT INTO activity_minutes (device_address, ts, steps)
                     VALUES ('{DEVICE}', {recent}, 1);
                 INSERT INTO sleep_periods
                     (device_address, start_ts, end_ts, minutes, type_code, type_name,
                      record_index)
                     VALUES ('{DEVICE}', {recent}, {recent}, 60, 6, 'light', 0);
                 INSERT INTO truesleep_nights
                     (device_address, start_ts, end_ts, summary_json, captured_at)
                     VALUES ('{DEVICE}', {recent}, {recent}, '{{}}', 0);
                 INSERT INTO stress_intervals
                     (device_address, start_ts, end_ts, score, level, algorithm, type_code,
                      payload_json, captured_at)
                     VALUES ('{DEVICE}', {recent}, {recent}, 40, 1, NULL, NULL, NULL, 0);
                 INSERT INTO workouts
                     (device_address, workout_number, start_ts, detail_json,
                      has_trajectory_file, trajectory_complete)
                     VALUES ('{DEVICE}', 1, {recent}, '{{}}', 1, 0);"
            ))
            .expect("recent rows");
        let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
        assert!(
            plan.windows.is_empty(),
            "a first run, a migration or a wider lookback must not narrow just because recent \
             rows exist: {:?}",
            plan.windows
        );
    }

    #[test]
    fn basic_and_dictionary_sleep_coverage_are_independent() {
        let database = Database::open_in_memory().expect("database");
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let base = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("base window");
        let basic_end = (now - chrono::Duration::hours(2)).timestamp();
        let dictionary_end = (now - chrono::Duration::hours(3)).timestamp();
        database
            .connection()
            .execute_batch(&format!(
                "INSERT INTO sleep_periods
                     (device_address, start_ts, end_ts, minutes, type_code, type_name,
                      record_index)
                     VALUES ('{DEVICE}', {basic_end}, {basic_end}, 60, 6, 'light', 0);
                 INSERT INTO truesleep_nights
                     (device_address, start_ts, end_ts, summary_json, captured_at)
                     VALUES ('{DEVICE}', {dictionary_end}, {dictionary_end}, '{{}}', 0);"
            ))
            .expect("sleep rows");

        // Only the basic stream has coverage: Sleep narrows, Files stays full.
        database
            .record_coverage(
                DEVICE,
                SOURCE_SLEEP_BASIC,
                base.since.timestamp(),
                base.until.timestamp(),
                0,
            )
            .expect("basic coverage");
        let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
        let (_, sleep_window) = plan
            .windows
            .iter()
            .find(|(area, _)| *area == Area::Sleep)
            .expect("sleep window");
        assert_eq!(
            sleep_window.since,
            chrono::DateTime::from_timestamp(basic_end, 0).expect("end") - SLEEP_WINDOW_OVERLAP
        );
        assert!(
            plan.windows.iter().all(|(area, _)| *area != Area::Files),
            "the Files sleep document has no coverage yet and must not narrow"
        );

        // Give the Files sources their own coverage: Files now narrows from the dictionary end,
        // independently of the basic stream's later point.
        for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES] {
            database
                .record_coverage(
                    DEVICE,
                    source,
                    base.since.timestamp(),
                    base.until.timestamp(),
                    0,
                )
                .expect("files coverage");
        }
        let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
        let (_, sleep_window) = plan
            .windows
            .iter()
            .find(|(area, _)| *area == Area::Sleep)
            .expect("sleep window");
        let (_, files_window) = plan
            .windows
            .iter()
            .find(|(area, _)| *area == Area::Files)
            .expect("files window");
        assert_eq!(
            sleep_window.since,
            chrono::DateTime::from_timestamp(basic_end, 0).expect("end") - SLEEP_WINDOW_OVERLAP
        );
        assert_eq!(
            files_window.since,
            chrono::DateTime::from_timestamp(dictionary_end, 0).expect("end")
                - SLEEP_WINDOW_OVERLAP
        );
    }

    #[test]
    fn a_truncated_or_malformed_report_is_stored_without_claiming_coverage() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open_in_memory().expect("database");
        let cache = crate::cache::AreaCache::new(directory.path(), DEVICE);
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let window = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("window");

        let activity = serde_json::json!({
            "records": [{
                "index": 0,
                "baseTimestamp": 1_700_000_000,
                "samples": [{ "t": 1_700_000_000, "steps": 10 }]
            }],
            "recordsTruncated": true
        });
        let activity_outcome = AreaOutcome::Ok(activity);
        persist_area(
            &database,
            &cache,
            DEVICE,
            1_700_000_100,
            Area::Activity,
            &activity_outcome,
            &[],
        )
        .expect("persist truncated activity");
        record_area_coverage(
            &database,
            DEVICE,
            Area::Activity,
            &activity_outcome,
            &window,
            1_700_000_100,
        )
        .expect("coverage");
        let minutes: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM activity_minutes", [], |row| {
                row.get(0)
            })
            .expect("minutes");
        assert_eq!(minutes, 1, "the read rows are still stored");
        assert!(
            database
                .coverage(DEVICE, SOURCE_ACTIVITY)
                .expect("coverage")
                .is_none(),
            "a capped activity read must not claim its window is covered"
        );

        let sleep = serde_json::json!({
            "records": [{
                "index": 0,
                "periods": [{
                    "type": "light",
                    "typeCode": 6,
                    "start": 1_700_000_000,
                    "startISO": "2023-11-14T22:13:20Z",
                    "minutes": 60,
                    "end": 1_700_003_600,
                    "endISO": "2023-11-14T23:13:20Z"
                }]
            }],
            "recordsTruncated": true
        });
        let sleep_outcome = AreaOutcome::Ok(sleep);
        persist_area(
            &database,
            &cache,
            DEVICE,
            1_700_000_200,
            Area::Sleep,
            &sleep_outcome,
            &[],
        )
        .expect("persist truncated sleep");
        record_area_coverage(
            &database,
            DEVICE,
            Area::Sleep,
            &sleep_outcome,
            &window,
            1_700_000_200,
        )
        .expect("coverage");
        let periods: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM sleep_periods", [], |row| row.get(0))
            .expect("periods");
        assert_eq!(periods, 1, "the read periods are still stored");
        assert!(
            database
                .coverage(DEVICE, SOURCE_SLEEP_BASIC)
                .expect("coverage")
                .is_none(),
            "a capped sleep read must not claim its window is covered"
        );

        // A missing/odd truncation flag is not proof either; an explicit false one is.
        for value in [
            serde_json::json!({ "records": [] }),
            serde_json::json!({ "records": [], "recordsTruncated": true }),
        ] {
            let outcome = AreaOutcome::Ok(value);
            assert!(covered_sources(Area::Activity, &outcome, &window).is_empty());
            assert!(covered_sources(Area::Sleep, &outcome, &window).is_empty());
        }
        let complete = AreaOutcome::Ok(serde_json::json!({
            "records": [],
            "recordsTruncated": false
        }));
        assert_eq!(
            covered_sources(Area::Activity, &complete, &window),
            vec![SOURCE_ACTIVITY]
        );
        assert_eq!(
            covered_sources(Area::Sleep, &complete, &window),
            vec![SOURCE_SLEEP_BASIC]
        );
    }

    #[test]
    fn a_partial_or_failed_read_does_not_cover_the_failed_source() {
        let window = FetchWindow::new(
            chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
            chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
            2_000,
        )
        .expect("window");
        let partial = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "error": "2C/01 failed" },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(partial), &window),
            vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
            "a failed stress sub-read must not advance stress coverage"
        );

        // A workout trajectory that failed is not a consumed payload: a later incremental run must
        // still list its workout, so the trajectory window may not advance.
        let partial_trajectory = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "skipped": "20/09 auto stress is not advertised" },
            "workoutFiles": [
                { "workoutNumber": 7, "gpsError": "2C/04 timed out" },
                { "workoutNumber": 8, "gps": { "points": [] }, "pdrError": "2C/01 no data" }
            ]
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(partial_trajectory), &window),
            vec![SOURCE_FILES_SLEEP],
            "a partial trajectory must not advance the trajectory coverage"
        );

        let gated = serde_json::json!({
            "sleep": { "skipped": "07/16 TruSleep is not advertised" },
            "stress": { "skipped": "20/09 auto stress is not advertised" },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(gated), &window),
            vec![SOURCE_TRAJECTORIES],
            "a capability skip is not coverage: a later supported read must backfill"
        );

        let legacy = serde_json::json!({
            "sleep": { "error": "empty dictionary" },
            "sleepLegacy": { "periods": [], "files": ["sleep_state.bin"] },
            "stress": { "version": 1, "note": "only version 3 is parsed", "entries": null },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(legacy), &window),
            vec![SOURCE_TRAJECTORIES],
            "the legacy sleep file and an unsupported stress version are not durable coverage"
        );

        let empty = serde_json::json!({
            "sleep": {},
            "stress": {},
            "workoutFiles": {}
        });
        assert!(
            covered_sources(Area::Files, &AreaOutcome::Ok(empty), &window).is_empty(),
            "an empty object is not proof that a source was read"
        );

        // A parsed payload whose records all fall outside the requested window is not coverage of
        // that window. This is the Fit 4's stale TruSleep dictionary shape.
        let stale = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [
                { "start": 1_600_000_000, "end": 1_600_028_800 }
            ] },
            "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
                { "start": 1_600_000_000, "end": 1_600_003_600 }
            ] },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(stale), &window),
            vec![SOURCE_TRAJECTORIES],
            "stale sleep and stress records must not cover the requested window"
        );

        // The same records covering the window are coverage. Empty lists are a proven-empty window.
        let current = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [
                { "start": 1_700_010_000, "end": 1_700_030_000 }
            ] },
            "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(current), &window),
            vec![SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES]
        );

        // A partial stress series is stored raw but not proof of a complete stress window; the
        // in-window sleep document in the same area still covers its own source.
        let incomplete = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [
                { "start": 1_700_010_000, "end": 1_700_030_000 }
            ] },
            "stress": { "version": 3, "fileSize": 124, "bitmap": 0, "completeness": "incomplete", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(incomplete), &window),
            vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
            "a partially parsed stress series must not advance stress coverage"
        );

        // Unknown completeness (a zero declared size) is not proof either, even when the actual
        // length happens to be aligned.
        let unknown = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "version": 3, "fileSize": 0, "bitmap": 0, "completeness": "unknown", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(unknown), &window),
            vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
            "unknown stress completeness must not advance stress coverage"
        );

        // Legacy evidence is conservative too: readable entries do not hide one invalid file or
        // one unsupported file.
        let legacy_incomplete = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "completeness": "incomplete", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(legacy_incomplete), &window),
            vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
            "a legacy merge with an invalid file must not advance stress coverage"
        );
        let legacy_unrecognized = serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "completeness": "complete", "unrecognized": true, "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        });
        assert_eq!(
            covered_sources(Area::Files, &AreaOutcome::Ok(legacy_unrecognized), &window),
            vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
            "a legacy merge with an unsupported file must not advance stress coverage"
        );

        assert!(
            covered_sources(
                Area::Sleep,
                &AreaOutcome::Error("the watch closed the connection".to_owned()),
                &window,
            )
            .is_empty(),
            "a failed area never advances coverage"
        );
        assert!(
            covered_sources(
                Area::Files,
                &AreaOutcome::Error("the connection was cut during the stress file".to_owned()),
                &window,
            )
            .is_empty(),
            "an interrupted Files area never advances either source"
        );
    }

    #[test]
    fn stale_or_partial_files_documents_do_not_record_coverage() {
        let database = Database::open_in_memory().expect("database");
        let window = FetchWindow::new(
            chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
            chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
            2_000,
        )
        .expect("window");
        let stale = AreaOutcome::Ok(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [
                { "start": 1_600_000_000, "end": 1_600_028_800 }
            ] },
            "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
                { "start": 1_600_000_000, "end": 1_600_003_600 }
            ] },
            "workoutFiles": []
        }));
        record_area_coverage(&database, DEVICE, Area::Files, &stale, &window, 1)
            .expect("stale coverage");
        assert!(
            database
                .coverage(DEVICE, SOURCE_FILES_SLEEP)
                .expect("sleep")
                .is_none(),
            "a stale dictionary must not cover the requested window"
        );
        assert!(
            database
                .coverage(DEVICE, SOURCE_STRESS)
                .expect("stress")
                .is_none(),
            "stale stress intervals must not cover the requested window"
        );
        assert!(
            database
                .coverage(DEVICE, SOURCE_TRAJECTORIES)
                .expect("trajectories")
                .is_some(),
            "the same document still proves the workout listing it carried"
        );

        let partial = AreaOutcome::Ok(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "version": 3, "fileSize": 124, "bitmap": 0, "completeness": "incomplete", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        }));
        record_area_coverage(&database, DEVICE, Area::Files, &partial, &window, 2)
            .expect("partial coverage");
        assert!(
            database
                .coverage(DEVICE, SOURCE_FILES_SLEEP)
                .expect("sleep")
                .is_some(),
            "the empty dictionary is still a proven-empty sleep window"
        );
        assert!(
            database
                .coverage(DEVICE, SOURCE_STRESS)
                .expect("stress")
                .is_none(),
            "a partial stress series must not cover the requested window"
        );

        let unknown = AreaOutcome::Ok(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "version": 3, "fileSize": 0, "bitmap": 0, "completeness": "unknown", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        }));
        record_area_coverage(&database, DEVICE, Area::Files, &unknown, &window, 3)
            .expect("unknown coverage");
        assert!(
            database
                .coverage(DEVICE, SOURCE_STRESS)
                .expect("stress")
                .is_none(),
            "unknown stress completeness must not cover the requested window"
        );
    }

    #[test]
    fn basic_sleep_status_separates_empty_success_from_unsupported_and_failed_reads() {
        let window = FetchWindow::new(
            chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
            chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
            2_000,
        )
        .expect("window");
        let update = |value: serde_json::Value| {
            basic_sleep_status(&AreaOutcome::Ok(value), &window, 1_700_200_000)
        };

        let no_periods = update(serde_json::json!({
            "records": [],
            "periods": [],
            "recordsTruncated": false
        }));
        assert_eq!(no_periods.state, SourceState::Empty);
        assert!(no_periods.state.is_success());
        assert_eq!(no_periods.origin.as_deref(), Some("07/0D"));
        assert_eq!(no_periods.window_since, Some(1_700_000_000));

        // The Fit 4's daytime codes are not sleep; a successful read of them is still empty.
        let daytime = update(serde_json::json!({
            "records": [],
            "periods": [{ "typeCode": 1, "isSleep": false }],
            "recordsTruncated": false
        }));
        assert_eq!(daytime.state, SourceState::Empty);

        let sleep = update(serde_json::json!({
            "records": [],
            "periods": [{ "typeCode": 6, "isSleep": true }],
            "recordsTruncated": false
        }));
        assert_eq!(sleep.state, SourceState::Ok);
        assert_eq!(sleep.origin.as_deref(), Some("07/0D"));

        let truncated = update(serde_json::json!({
            "records": [],
            "periods": [],
            "recordsTruncated": true
        }));
        assert_eq!(truncated.state, SourceState::Failed);
        assert!(!truncated.state.is_success());

        let unreachable = basic_sleep_status(
            &AreaOutcome::Skipped(huabridge_session::fetch::UNREACHABLE_AREA_SKIP.to_owned()),
            &window,
            1,
        );
        assert_eq!(unreachable.state, SourceState::NotSynced);
        let unsupported = basic_sleep_status(
            &AreaOutcome::Skipped("This watch does not advertise service 0x07.".to_owned()),
            &window,
            1,
        );
        assert_eq!(unsupported.state, SourceState::Unsupported);
        let failed = basic_sleep_status(
            &AreaOutcome::Error("the watch closed the connection".to_owned()),
            &window,
            1,
        );
        assert_eq!(failed.state, SourceState::Failed);
    }

    #[test]
    fn files_source_status_keeps_empty_unrecognized_and_failed_apart() {
        let window = FetchWindow::new(
            chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
            chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
            2_000,
        )
        .expect("window");
        let files = |value: serde_json::Value| {
            source_status_updates(Area::Files, &AreaOutcome::Ok(value), &window, 1_700_200_000)
        };

        // A parsed dictionary with no records and a recognised-but-empty stress entry list are
        // successful reads, not failures and not zero values.
        let empty = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "version": 3, "fileSize": 48, "bitmap": 0, "completeness": "complete", "entries": [] },
            "workoutFiles": []
        }));
        assert_eq!(empty[0].0, SOURCE_FILES_SLEEP);
        assert_eq!(empty[0].1.state, SourceState::Empty);
        assert_eq!(empty[0].1.origin.as_deref(), Some("TruSleep dictionary"));
        assert_eq!(empty[1].0, SOURCE_STRESS);
        assert_eq!(empty[1].1.state, SourceState::Empty);
        assert_eq!(empty[1].1.origin.as_deref(), Some("rrisqi_data.bin"));

        // Records that overlap the requested window are the only nonempty success.
        let in_window = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [
                { "start": 1_700_010_000, "end": 1_700_030_000 }
            ] },
            "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        }));
        assert_eq!(in_window[0].1.state, SourceState::Ok);
        assert_eq!(in_window[1].1.state, SourceState::Ok);

        // The Fit 4 dictionary can hold only older nights. That is not a read of this window and
        // must stay distinct from an empty answer.
        let stale = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [
                { "start": 1_600_000_000, "end": 1_600_028_800 }
            ] },
            "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
                { "start": 1_600_000_000, "end": 1_600_003_600 }
            ] },
            "workoutFiles": []
        }));
        assert_eq!(stale[0].1.state, SourceState::Stale);
        assert!(!stale[0].1.state.is_success());
        assert_eq!(
            stale[0].1.detail.as_deref(),
            Some("The watch returned only detailed sleep records older than this window.")
        );
        assert_eq!(stale[1].1.state, SourceState::Stale);
        assert!(!stale[1].1.state.is_success());

        // The reference fixture's `fileSize: 0` means the header did not carry a usable size.
        // It is unknown, not complete; the entries stay in the store but the source earns no
        // successful status or coverage from it.
        let fixture_shape = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "version": 3, "fileSize": 0, "bitmap": 0, "completeness": "unknown", "entries": [
                { "start": 1_600_000_000, "end": 1_600_003_600 }
            ] },
            "workoutFiles": []
        }));
        assert_eq!(fixture_shape[1].1.state, SourceState::Failed);
        assert!(
            fixture_shape[1]
                .1
                .detail
                .as_deref()
                .is_some_and(|detail| detail.contains("prove it is complete"))
        );

        // A version-3 file whose header announces a trailing fragment is a partial series, even
        // when one complete entry parsed. It must not be reported as a complete stress read.
        let partial_stress = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "version": 3, "fileSize": 124, "bitmap": 0, "completeness": "incomplete", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        }));
        assert_eq!(partial_stress[1].1.state, SourceState::Failed);
        assert!(!partial_stress[1].1.state.is_success());

        // The Fit 4's version 3584 is a file-format gap, not an empty stress window.
        let unrecognized = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "version": 3584, "fileSize": 48, "bitmap": 0, "note": "only version 3 is parsed" },
            "workoutFiles": []
        }));
        assert_eq!(unrecognized[1].1.state, SourceState::Unrecognized);
        assert!(!unrecognized[1].1.state.is_success());
        assert_eq!(
            unrecognized[1].1.detail.as_deref(),
            Some("only version 3 is parsed")
        );

        // An explicit NoData dictionary answer followed by a successful but empty legacy read is a
        // proven-empty window, named by the legacy origin.
        let legacy = files(serde_json::json!({
            "sleep": { "error": "The watch reported an empty file." },
            "sleepLegacy": { "source": "sleep_state.bin", "periods": [], "files": ["sleep_state.bin"] },
            "stress": { "completeness": "complete", "entries": [] },
            "workoutFiles": []
        }));
        assert_eq!(legacy[0].1.state, SourceState::Empty);
        assert_eq!(legacy[0].1.origin.as_deref(), Some("sleep_state.bin"));
        assert_eq!(legacy[1].1.origin.as_deref(), Some("RRI files"));

        // A legacy merge with readable entries but a truncated/invalid file is not complete, and
        // one unsupported file keeps the source unrecognized despite the readable entries.
        let legacy_incomplete = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "completeness": "incomplete", "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        }));
        assert_eq!(legacy_incomplete[1].1.state, SourceState::Failed);
        assert!(!legacy_incomplete[1].1.state.is_success());
        let legacy_unrecognized = files(serde_json::json!({
            "sleep": { "source": "sequence_data", "sleeps": [] },
            "stress": { "completeness": "complete", "unrecognized": true, "entries": [
                { "start": 1_700_010_000, "end": 1_700_012_000 }
            ] },
            "workoutFiles": []
        }));
        assert_eq!(legacy_unrecognized[1].1.state, SourceState::Unrecognized);
        assert!(!legacy_unrecognized[1].1.state.is_success());

        // A dictionary rejection followed by an unreadable legacy fallback is a failure, not empty:
        // the primary source said no data, but the fallback could not complete the answer.
        let failed_legacy = files(serde_json::json!({
            "sleep": { "error": "The watch rejected 2C/01 (0x00023281)." },
            "sleepLegacy": { "error": "0A/05 packet number mismatch" },
            "stress": { "error": "2C/01 failed" },
            "workoutFiles": []
        }));
        assert_eq!(failed_legacy[0].1.state, SourceState::Failed);
        assert_eq!(failed_legacy[1].1.state, SourceState::Failed);

        // A malformed sequence document is a format gap; a capability skip is unsupported.
        let malformed = files(serde_json::json!({
            "sleep": { "error": "Malformed Huawei data: sequence file is shorter than its header" },
            "stress": { "skipped": "20/09 auto stress is not advertised" },
            "workoutFiles": []
        }));
        assert_eq!(malformed[0].1.state, SourceState::Unrecognized);
        assert_eq!(malformed[1].1.state, SourceState::Unsupported);

        // The whole Files area was not read: both sources are not synced, not failures.
        let skipped = source_status_updates(
            Area::Files,
            &AreaOutcome::Skipped(huabridge_session::fetch::UNREACHABLE_AREA_SKIP.to_owned()),
            &window,
            1,
        );
        assert!(
            skipped
                .iter()
                .all(|(_, update)| update.state == SourceState::NotSynced)
        );

        // A later failed area never claims success for either source.
        let interrupted = source_status_updates(
            Area::Files,
            &AreaOutcome::Error("the connection was cut during the stress file".to_owned()),
            &window,
            1,
        );
        assert!(
            interrupted.iter().all(
                |(_, update)| update.state == SourceState::Failed && !update.state.is_success()
            )
        );
    }

    #[test]
    fn a_wider_since_days_keeps_the_full_window_until_it_is_covered() {
        let database = Database::open_in_memory().expect("database");
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let narrow = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("narrow window");
        let wide = FetchWindow::new(
            now - chrono::Duration::days(30),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("wide window");
        database
            .record_coverage(
                DEVICE,
                SOURCE_ACTIVITY,
                narrow.since.timestamp(),
                narrow.until.timestamp(),
                0,
            )
            .expect("7-day coverage");
        database
            .connection()
            .execute(
                &format!(
                    "INSERT INTO activity_minutes (device_address, ts, steps) \
                     VALUES ('{DEVICE}', {}, 1)",
                    (now - chrono::Duration::hours(1)).timestamp()
                ),
                [],
            )
            .expect("recent activity");
        let plan = incremental_plan(&database, DEVICE, &wide, false).expect("plan");
        assert!(
            plan.windows.iter().all(|(area, _)| *area != Area::Activity),
            "a 30-day request must backfill even though recent rows exist"
        );

        database
            .record_coverage(
                DEVICE,
                SOURCE_ACTIVITY,
                wide.since.timestamp(),
                wide.until.timestamp(),
                0,
            )
            .expect("30-day backfill");
        let plan = incremental_plan(&database, DEVICE, &wide, false).expect("plan");
        assert!(
            plan.windows.iter().any(|(area, _)| *area == Area::Activity),
            "once the wide window is covered, activity narrows again"
        );
    }

    #[test]
    fn a_proven_empty_files_source_still_narrows() {
        let database = Database::open_in_memory().expect("database");
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let base = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("base window");
        for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES] {
            database
                .record_coverage(
                    DEVICE,
                    source,
                    base.since.timestamp(),
                    base.until.timestamp(),
                    0,
                )
                .expect("coverage");
        }
        let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
        let (_, window) = plan
            .windows
            .iter()
            .find(|(area, _)| *area == Area::Files)
            .expect("files window");
        assert_eq!(
            window.since,
            base.until - SLEEP_WINDOW_OVERLAP,
            "a successful empty Files read still narrows from its covered end"
        );
    }

    #[test]
    fn a_full_resync_plan_has_no_overrides_and_no_skip_sets() {
        let database = Database::open_in_memory().expect("database");
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let base = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("base window");
        let plan =
            incremental_plan(&database, "AA:BB:CC:DD:EE:FF", &base, true).expect("full plan");
        assert!(plan.windows.is_empty());
        assert!(plan.skip_details.is_empty());
        assert!(plan.skip_trajectories.is_empty());
    }

    #[test]
    fn a_missing_trajectory_widens_the_files_window_to_its_workout() {
        let database = Database::open_in_memory().expect("database");
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
        let base = FetchWindow::new(
            now - chrono::Duration::days(7),
            now + chrono::Duration::hours(1),
            2_000,
        )
        .expect("base window");
        let workout_start = (now - chrono::Duration::days(4)).timestamp();
        let night_end = (now - chrono::Duration::hours(1)).timestamp();
        database
            .connection()
            .execute(
                &format!(
                    "INSERT INTO truesleep_nights
                         (device_address, start_ts, end_ts, summary_json, captured_at)
                     VALUES ('AA:BB:CC:DD:EE:FF', {}, {night_end}, '{{}}', 0)",
                    night_end - 8 * 3_600
                ),
                [],
            )
            .expect("recent sleep");
        database
            .connection()
            .execute(
                &format!(
                    "INSERT INTO workouts
                         (device_address, workout_number, start_ts, detail_json,
                          has_trajectory_file, trajectory_complete)
                     VALUES ('AA:BB:CC:DD:EE:FF', 1, {workout_start}, '{{}}', 1, 0)"
                ),
                [],
            )
            .expect("pending trajectory");
        for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES] {
            database
                .record_coverage(
                    DEVICE,
                    source,
                    base.since.timestamp(),
                    base.until.timestamp(),
                    0,
                )
                .expect("coverage");
        }
        let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
        let (_, window) = plan
            .windows
            .iter()
            .find(|(area, _)| *area == Area::Files)
            .expect("files window");
        assert_eq!(
            window.since,
            chrono::DateTime::from_timestamp(workout_start, 0).expect("start"),
            "a missing route must keep the files window open to its workout"
        );
        assert!(
            plan.skip_details.is_empty(),
            "a workout without the detail marker is read again"
        );
    }

    #[test]
    fn the_checkpoint_timing_line_keeps_values_and_addresses_out() {
        let line = checkpoint_timing_line(Area::Sleep, Duration::from_millis(12));
        assert_eq!(line, "sync timing checkpoint area=sleep persist_ms=12.0");
        assert!(!line.contains("AA:BB"));
    }
}
