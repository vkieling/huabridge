//! Shared fixtures for the sync test modules.

use std::sync::Mutex as StdMutex;

use super::super::*;

/// Obviously fake address used by the store-level plan tests.
pub(super) const DEVICE: &str = "AA:BB:CC:DD:EE:FF";

/// Keeps every progress snapshot and trace line a sink publishes.
pub(super) struct Recorder {
    progress: StdMutex<Vec<SyncProgress>>,
    connections: StdMutex<Vec<ConnectionSnapshot>>,
    traces: StdMutex<Vec<crate::dto::TraceEvent>>,
}

impl Recorder {
    pub(super) fn new() -> Self {
        Self {
            progress: StdMutex::new(Vec::new()),
            connections: StdMutex::new(Vec::new()),
            traces: StdMutex::new(Vec::new()),
        }
    }

    pub(super) fn progress(&self) -> Vec<SyncProgress> {
        self.progress
            .lock()
            .expect("progress recorder")
            .iter()
            .cloned()
            .collect()
    }

    pub(super) fn last(&self) -> SyncProgress {
        self.progress().pop().expect("one published snapshot")
    }

    pub(super) fn published(&self) -> usize {
        self.progress().len()
    }

    pub(super) fn last_connection(&self) -> ConnectionSnapshot {
        self.connections
            .lock()
            .expect("connection recorder")
            .last()
            .cloned()
            .expect("one published connection snapshot")
    }

    pub(super) fn traces(&self) -> usize {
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
pub(super) fn sink(interval: Duration) -> (ProgressSink, Arc<Recorder>) {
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

pub(super) fn area(progress: &SyncProgress, name: Area) -> &AreaProgress {
    progress
        .areas
        .iter()
        .find(|entry| entry.area == name.name())
        .expect("the area is listed")
}

pub(super) fn progress_for(state: AreaState, message: Option<&str>) -> AreaProgress {
    AreaProgress {
        area: Area::Device.name().to_owned(),
        label: "Device".to_owned(),
        state,
        records: None,
        message: message.map(str::to_owned),
    }
}

/// Counts one command header in the last run's demo request log.
pub(super) fn demo_commands(state: &AppState, area: &str, service: u8, command: u8) -> usize {
    state
        .demo_requests()
        .into_iter()
        .filter(|(name, _)| name == area)
        .flat_map(|(_, commands)| commands)
        .filter(|(seen_service, seen_command)| (*seen_service, *seen_command) == (service, command))
        .count()
}

/// One row count from the demo store.
pub(super) fn stored_rows(state: &AppState, table: &str) -> i64 {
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
pub(super) struct CancelAfterAreas {
    state: Arc<AppState>,
    after: usize,
    cancelled: std::sync::atomic::AtomicBool,
}

impl CancelAfterAreas {
    pub(super) fn new(state: Arc<AppState>, after: usize) -> Self {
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
