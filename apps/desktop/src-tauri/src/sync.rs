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

use chrono::Utc;

use huawei_proto::policy::Area;
use huawei_session::fetch::{
    AreaOutcome, AreaStatus, FetchEvent, FetchOptions, FetchProgressSink, FetchReport, FetchWindow,
    fetch_areas,
};
use huawei_store::records::SyncOutcome;

use crate::dto::{
    AreaProgress, AreaState, ConnectionPhase, ConnectionSnapshot, SyncProgress, SyncRequest,
    SyncRun, SyncTrigger, TraceDirection,
};
use crate::error::{CommandError, CommandResult};
use crate::opener::WatchOpener;
use crate::persist::{persist_report, record_area};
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

/// Runs one sync and returns its history row.
///
/// # Errors
///
/// [`CommandError::SyncAlreadyRunning`], [`CommandError::UnknownArea`], an account or store
/// error. A per-area failure is reported in the returned run, never as an error.
pub async fn start_sync(
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
    request: SyncRequest,
    trigger: SyncTrigger,
) -> CommandResult<SyncRun> {
    let areas = requested_areas(&request.areas)?;
    let demo = state.is_demo();
    let (current_address, current_name) = state.current_device();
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
    let stored_name = state
        .with_database(|database| Ok(database.device(&address)?.and_then(|record| record.name)))
        .ok()
        .flatten()
        .or_else(|| {
            (!current_name.is_empty() && current_name != "No watch").then(|| current_name.clone())
        })
        .unwrap_or_else(|| time::mask_address(&address));
    let device_name = if demo {
        crate::demo::DEMO_DEVICE_NAME.to_owned()
    } else {
        stored_name
    };
    state.select_device(&address, &device_name);

    let setup = state.session_setup(&address, &device_name)?;
    let database = state.database()?;
    let cancel = state.begin_sync()?;

    let run_id = format!("sync-{}", Utc::now().timestamp_millis());
    let started = Utc::now();
    let started_at = time::local_iso(started.timestamp());
    let window = window_for(state.demo_now(), started, request.since_days)?;
    let options = if demo {
        FetchOptions::new(window).with_pause(std::time::Duration::ZERO)
    } else {
        FetchOptions::new(window)
            .with_pause(LIVE_AREA_PAUSE)
            .with_session_budget(Some(huawei_session::LIVE_SESSION_BUDGET))
    };
    let trace = Arc::new(TraceEmitter {
        state: Arc::clone(&state),
        observer: Arc::clone(&observer),
    });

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
    };
    state.set_connection(running.clone());
    observer.connection(&running);
    trace.event("link", "session open requested");

    let mut sink = ProgressSink {
        state: Arc::clone(&state),
        observer: Arc::clone(&observer),
        run_id: run_id.clone(),
        started_at: started_at.clone(),
        areas: Arc::clone(&areas_state),
        stage: Arc::clone(&stage),
    };

    let mut opener = WatchOpener::new(setup);
    let mut cancel = cancel;
    let fetched = tokio::select! {
        report = fetch_areas(&mut opener, &areas, &options, &mut sink) => Some(report),
        _ = &mut cancel => None,
    };
    for line in opener.take_traces() {
        trace.connect_trace(line.area.name(), &line.event);
    }

    let finished = Utc::now();
    let finished_at = time::local_iso(finished.timestamp());
    let mut note = None;
    let mut persistence_failed = false;

    if let Some(report) = fetched {
        match persist_report_to_store(&state, &database, &address, &report, finished.timestamp()) {
            Ok((records, areas_written)) => trace.event(
                "store",
                format!("stored {records} records from {areas_written} areas"),
            ),
            Err(error) => {
                persistence_failed = true;
                note = Some(format!("The store rejected the read: {error}"));
                trace.event("store", "the store rejected the read");
            }
        }
        for (name, outcome) in &report.results {
            if let Some(area) = Area::from_name(name) {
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
        if note.is_none() {
            note = report.results.values().find_map(|outcome| match outcome {
                AreaOutcome::Error(message) => Some(message.clone()),
                _ => None,
            });
        }
    } else {
        {
            let mut areas = lock(&areas_state);
            for area in areas.iter_mut() {
                if area.state == AreaState::Running || area.state == AreaState::Pending {
                    area.state = AreaState::Failed;
                    area.message = Some("Cancelled".to_owned());
                }
            }
        }
        note = Some("The sync was cancelled between areas.".to_owned());
        trace.event("link", "sync cancelled");
    }

    if let Some((level, charging)) = stored_battery(&state, &address) {
        state.set_battery(level, charging);
        trace.event("device", "battery read");
    }

    let areas = lock(&areas_state).clone();
    let records: i64 = areas.iter().filter_map(|area| area.records).sum();
    let ok = !persistence_failed && areas.iter().all(|area| area.state != AreaState::Failed);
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
    };

    if let Ok(cache) = state.cache(&address) {
        let _ = cache.append_sync_run(&run);
    }

    let final_connection = if demo {
        let mut connected = running;
        connected.phase = ConnectionPhase::Connected;
        connected.since = finished_at;
        connected.detail = "Demo mode · in-process simulator".to_owned();
        connected.battery_percent = state.battery();
        connected
    } else {
        ConnectionSnapshot {
            phase: if ok {
                ConnectionPhase::Disconnected
            } else {
                ConnectionPhase::Failed
            },
            device_id: Some(address),
            device_name,
            since: time::local_iso(finished.timestamp()),
            detail: if ok {
                "Sync finished; the link is closed".to_owned()
            } else {
                "Sync finished with a failed area".to_owned()
            },
            battery_percent: state.battery(),
            charging: false,
        }
    };
    state.set_connection(final_connection.clone());
    observer.connection(&final_connection);
    state.finish_sync();
    Ok(run)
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
struct TraceEmitter {
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
}

impl TraceEmitter {
    fn event(&self, area: &str, label: impl Into<String>) {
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

    fn connect_trace(&self, area: &str, event: &huawei_session::connect::ProgressEvent) {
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

    fn emit(&mut self, stage: String) {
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
        self.observer.sync_progress(&self.snapshot(stage));
    }

    fn set_area(&self, area: Area, state: AreaState, message: Option<String>) {
        let mut areas = lock(&self.areas);
        if let Some(entry) = areas.iter_mut().find(|entry| entry.area == area.name()) {
            entry.state = state;
            entry.message = message;
        }
    }
}

impl FetchProgressSink for ProgressSink {
    fn event(&mut self, event: FetchEvent) {
        match event {
            FetchEvent::AreaStarted(area) => {
                self.set_area(area, AreaState::Running, None);
                self.emit(format!("Reading {}", time::area_label(area.name())));
            }
            FetchEvent::Message(message) => {
                self.emit(message);
            }
            FetchEvent::AreaFinished { area, status } => {
                let state = match status {
                    AreaStatus::Ok => AreaState::Done,
                    AreaStatus::Skipped => AreaState::Skipped,
                    AreaStatus::Error => AreaState::Failed,
                };
                self.set_area(area, state, None);
                self.emit(format!("Finished {}", time::area_label(area.name())));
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
