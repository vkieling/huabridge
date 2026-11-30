//! Last-sync status, battery and the trace ring.

use super::*;

impl AppState {
    /// The last finished sync stored for the current watch.
    #[must_use]
    pub fn last_sync(&self) -> Option<LastSyncStatus> {
        self.lock().last_sync.clone()
    }

    /// Replaces the last-sync evidence kept in the snapshot.
    pub fn set_last_sync(&self, last_sync: Option<LastSyncStatus>) {
        let mut inner = self.lock();
        inner.last_sync = last_sync.clone();
        inner.connection.last_sync = last_sync;
    }

    /// Records a finished run's own finish time and outcome.
    ///
    /// The timestamp comes from the run (which derives it from when the watch work ended), never
    /// from the moment this method is called and never from the next phase's `since`.
    pub fn set_last_sync_from_run(&self, run: &SyncRun) {
        self.set_last_sync(Some(last_sync_status(run)));
    }

    /// Marks a successful pair: the credential is stored, any rejected marker is gone and the link
    /// is closed.
    pub fn mark_paired_idle(&self, device_id: &str, device_name: &str) {
        self.clear_credential_rejection(device_id);
        self.set_pairing(PairingStatus::Paired);
        self.set_connection(ConnectionSnapshot {
            phase: ConnectionPhase::Disconnected,
            device_id: Some(device_id.to_owned()),
            device_name: device_name.to_owned(),
            since: time::now_iso(),
            detail: "Paired; the credential is stored and the link is closed".to_owned(),
            battery_percent: None,
            charging: false,
            pairing: PairingStatus::Paired,
            last_sync: None,
            model: None,
        });
        self.record_authenticated_watch(device_id, device_name, &time::now_iso());
    }

    /// Records the last battery level the watch reported.
    pub fn set_battery(&self, level: Option<u32>, charging: bool) {
        let mut inner = self.lock();
        inner.battery = level;
        inner.charging = charging;
        inner.connection.battery_percent = level;
        inner.connection.charging = charging;
    }

    /// The last known battery level.
    #[must_use]
    pub fn battery(&self) -> Option<u32> {
        self.lock().battery
    }

    /// Appends one redacted trace line and returns it.
    pub fn push_trace(&self, line: TraceLine<'_>) -> TraceEvent {
        let mut inner = self.lock();
        inner.trace_seq += 1;
        let event = TraceEvent {
            seq: inner.trace_seq,
            at: time::now_iso(),
            direction: line.direction,
            area: line.area.to_owned(),
            service: line.service,
            command: line.command,
            label: line.label,
            length: line.length,
            tags: line.tags,
            keys: line.keys,
        };
        inner.trace.push_back(event.clone());
        while inner.trace.len() > TRACE_LIMIT {
            inner.trace.pop_front();
        }
        event
    }

    /// Trace lines with a sequence greater than `after`.
    #[must_use]
    pub fn trace_since(&self, after: u64) -> Vec<TraceEvent> {
        self.lock()
            .trace
            .iter()
            .filter(|event| event.seq > after)
            .cloned()
            .collect()
    }
}
