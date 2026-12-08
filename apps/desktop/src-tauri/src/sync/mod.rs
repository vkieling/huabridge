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
use crate::state::AppState;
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
    // use its neutral fallback. A watch the nearby search found but macOS has not paired yet has no
    // paired-device entry, so the advertised name the search remembered is the next best evidence.
    // The product model stays in the record's `model` field and never stands in for the name;
    // neither does the address.
    let advertised = if demo {
        None
    } else {
        match paired_device_name(&address).await {
            Some(name) => Some(name),
            None => {
                let remembered = state.profile_name_for(&address);
                (!remembered.trim().is_empty()).then_some(remembered)
            }
        }
    };
    if let Some(advertised) = advertised.as_deref() {
        state.remember_discovered_name(&address, advertised);
    }
    let identity = if demo {
        None
    } else {
        Some(queries::resolve_device_name(
            advertised.as_deref(),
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
            advertised.as_deref(),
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
            .with_pause(crate::state::live_area_pause(&setup.profile))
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
    // Biased: a pending cancel is seen before the fetch resumes (it yields between areas).
    let fetched = tokio::select! {
        biased;
        _ = &mut cancel => None,
        report = fetch_areas_with_checkpoint(
            &mut opener,
            &areas,
            &options,
            &mut sink,
            &mut timing,
            &mut checkpoint,
        ) => Some(report),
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

/// The Bluetooth name the platform's paired-device list reports for `address`.
///
/// The system list is where the OS keeps the name the user sees (`HUAWEI WATCH FIT 4-…`), which the
/// device document does not carry. A front-end failure is not a sync failure: the caller falls back
/// to the stored name, then the recognized model label, then a neutral `Huawei watch` — never the
/// address.
async fn paired_device_name(address: &str) -> Option<String> {
    let helper = huabridge_transport::platform::LiveHelper::spawn_resolved()
        .await
        .ok()?;
    let devices = helper.discovery().paired_devices().await.ok()?;
    devices
        .into_iter()
        .find(|device| device.address.eq_ignore_ascii_case(address))
        .and_then(|device| device.name)
}

mod checkpoint;
mod plan;
mod progress;
mod status;

#[cfg(test)]
mod tests;

pub(crate) use progress::TraceEmitter;

use checkpoint::*;
use plan::*;
use progress::*;
use status::*;
