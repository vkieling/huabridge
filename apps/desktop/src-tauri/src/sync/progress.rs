//! Trace and progress-sink plumbing for a running sync.

use super::*;

/// Publishes redacted trace lines to the state ring and the frontend.
///
/// Sync, pairing's progress path and the music upload all publish through it, so the diagnostics
/// ring sees the same lines whichever command is running.
pub(crate) struct TraceEmitter {
    pub(super) state: Arc<AppState>,
    pub(super) observer: Arc<dyn SyncObserver>,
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
pub(super) struct ProgressSink {
    pub(super) state: Arc<AppState>,
    pub(super) observer: Arc<dyn SyncObserver>,
    pub(super) run_id: String,
    pub(super) started_at: String,
    pub(super) areas: Arc<Mutex<Vec<AreaProgress>>>,
    pub(super) stage: Arc<Mutex<String>>,
    /// The area between `AreaStarted` and `AreaFinished`; its line carries the record messages.
    pub(super) running: Option<Area>,
    pub(super) throttle: ProgressThrottle,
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

pub(super) fn fraction(areas: &[AreaProgress]) -> f64 {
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
