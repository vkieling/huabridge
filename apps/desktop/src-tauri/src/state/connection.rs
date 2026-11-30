//! Link snapshots and the startup check that fills them.

use super::*;

impl AppState {
    /// The current link snapshot.
    #[must_use]
    pub fn connection(&self) -> ConnectionSnapshot {
        self.lock().connection.clone()
    }

    /// The startup setting and this session's check result.
    #[must_use]
    pub fn startup_status(&self) -> StartupStatus {
        self.lock().startup.status()
    }

    /// The watch the startup setting remembers.
    #[must_use]
    pub fn startup_watch(&self) -> Option<RememberedWatch> {
        self.lock().startup.watch().cloned()
    }

    /// Replaces the session-local startup phase for one remembered watch.
    ///
    /// A result for a watch that is no longer remembered is ignored, so a late check cannot
    /// describe a different watch than the one the user last authenticated.
    pub fn set_startup_phase(
        &self,
        address: &str,
        phase: StartupPhase,
        detail: impl Into<String>,
    ) -> bool {
        let mut inner = self.lock();
        if !inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            return false;
        }
        inner.startup.set_phase(phase, detail);
        true
    }

    /// Replaces the link snapshot after a startup transition without clearing the saved history.
    pub fn set_startup_connection(
        &self,
        watch: &RememberedWatch,
        phase: ConnectionPhase,
        detail: impl Into<String>,
    ) {
        let name = if watch.name.trim().is_empty() {
            self.lock().device_name.clone()
        } else {
            watch.name.clone()
        };
        self.set_connection(ConnectionSnapshot {
            phase,
            device_id: Some(watch.address.clone()),
            device_name: name,
            since: time::now_iso(),
            detail: detail.into(),
            battery_percent: self.battery(),
            charging: false,
            pairing: PairingStatus::Unpaired,
            last_sync: None,
            model: None,
        });
    }

    /// Marks the remembered watch as the one being checked.
    pub fn set_startup_checking(&self, address: &str) {
        let _ = self.set_startup_phase(
            address,
            StartupPhase::Checking,
            "Checking the saved watch over one read-only connection. Cached screens stay available.",
        );
        if let Some(watch) = self.startup_watch()
            && watch.address.eq_ignore_ascii_case(address)
        {
            self.set_startup_connection(
                &watch,
                ConnectionPhase::Connecting,
                "Checking the saved watch; the Bluetooth link is only open for this one check",
            );
        }
    }

    /// Marks whether the automatic check may still run for one remembered watch.
    pub fn set_startup_automatic_check(&self, address: &str, allowed: bool) {
        let mut inner = self.lock();
        if inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            inner.startup.set_automatic_check(allowed);
        }
    }

    /// Claims the watch-operation slot for one startup check.
    ///
    /// A manual operation that already owns the watch makes this a no-op: the startup check must
    /// never interrupt a sync, upload, delete or pairing. The returned lease releases the slot on
    /// every return path.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] only if the state cannot be read; expected busy states are `None`.
    pub fn try_begin_startup_check(
        self: &Arc<Self>,
        address: &str,
    ) -> CommandResult<Option<StartupCheckLease>> {
        let mut inner = self.lock();
        if inner.mode != Mode::Live {
            return Ok(None);
        }
        if !inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            return Ok(None);
        }
        if inner.active_operation.is_some() {
            return Ok(None);
        }
        inner.active_operation = Some(ActiveOperation {
            kind: WatchOperationKind::StartupCheck,
            cancel: None,
        });
        Ok(Some(StartupCheckLease {
            state: Arc::clone(self),
            address: address.to_ascii_uppercase(),
            generation: inner.selection_generation,
        }))
    }

    /// Applies a successful startup check atomically, if the lease is still current.
    ///
    /// The marker, the user setting file and the link snapshot are updated under one lock, so a
    /// selection or a newer pairing cannot land between the stale-result check and the write.
    pub fn complete_startup_success(
        &self,
        lease: &StartupCheckLease,
        name: &str,
        at: &str,
    ) -> bool {
        let mut inner = self.lock();
        if !startup_lease_is_current(&inner, lease) {
            return false;
        }
        inner
            .startup
            .remember_authenticated(&lease.address, name, at);
        if let Some(store) = inner.startup_store.clone()
            && let Err(error) = store.save(inner.startup.record())
        {
            tracing::warn!(%error, "the startup setting could not be saved");
        }
        if inner.device_address.eq_ignore_ascii_case(&lease.address) {
            inner.pairing = PairingStatus::Paired;
            inner.connection.pairing = PairingStatus::Paired;
            inner.connection.phase = ConnectionPhase::Disconnected;
            inner.connection.detail = inner.startup.status().detail;
            inner.connection.since = time::now_iso();
        }
        true
    }

    /// Applies a failed startup check atomically, if the lease is still current.
    ///
    /// `rejected` also records the watch's rejection in the link state; the cache marker itself is
    /// written by the caller while the operation lease still excludes another app action.
    pub fn complete_startup_failure(
        &self,
        lease: &StartupCheckLease,
        phase: StartupPhase,
        detail: &str,
        rejected: bool,
    ) -> bool {
        let mut inner = self.lock();
        if !startup_lease_is_current(&inner, lease) {
            return false;
        }
        if rejected {
            inner.startup.set_pairing(PairingStatus::Attention);
        }
        inner.startup.set_phase(phase, detail.to_owned());
        inner.startup.set_automatic_check(false);
        if inner.device_address.eq_ignore_ascii_case(&lease.address) {
            inner.connection.phase = ConnectionPhase::Disconnected;
            inner.connection.detail = detail.to_owned();
            inner.connection.since = time::now_iso();
            if rejected {
                inner.pairing = PairingStatus::Attention;
                inner.connection.pairing = PairingStatus::Attention;
            }
        }
        true
    }

    /// Turns the automatic startup check on or off and persists the choice.
    ///
    /// The current session phase is preserved: toggling the setting is not a new restore, so an
    /// unanswered or failed check keeps its words and a Ready watch stays Ready.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when the setting file cannot be written.
    pub fn set_startup_check_enabled(&self, enabled: bool) -> CommandResult<StartupStatus> {
        let (mode, store, record) = {
            let inner = self.lock();
            (
                inner.mode,
                inner.startup_store.clone(),
                inner.startup.record().clone(),
            )
        };
        let Some(watch) = record.watch.as_ref() else {
            return Ok(self.startup_status());
        };
        if mode != Mode::Live {
            return Ok(self.startup_status());
        }
        let address = watch.address.clone();
        let mut inner = self.lock();
        if inner.mode != Mode::Live
            || !inner
                .startup
                .watch()
                .is_some_and(|current| current.address.eq_ignore_ascii_case(&address))
        {
            return Ok(inner.startup.status());
        }
        inner.startup.set_check_on_open(enabled);
        if let Some(store) = store
            && let Err(error) = store.save(inner.startup.record())
        {
            return Err(CommandError::Store(format!(
                "the startup setting could not be saved: {error}"
            )));
        }
        Ok(inner.startup.status())
    }

    /// Remembers the watch that just completed a pairing or authenticated a read.
    ///
    /// This is the explicit evidence startup uses; it is never written from a device listing, a
    /// selection change or a failed attempt. Demo mode never writes the live setting. The record
    /// and file update happen under one lock so two completions cannot interleave.
    pub fn record_authenticated_watch(&self, address: &str, name: &str, at: &str) {
        let mut inner = self.lock();
        if inner.mode != Mode::Live {
            return;
        }
        inner.startup.remember_authenticated(address, name, at);
        if let Some(store) = inner.startup_store.clone()
            && let Err(error) = store.save(inner.startup.record())
        {
            tracing::warn!(%error, "the startup setting could not be saved");
        }
    }

    /// Recomputes the startup description when the saved pairing state changes.
    pub(super) fn set_startup_pairing(&self, address: &str, pairing: PairingStatus) {
        let mut inner = self.lock();
        if inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            inner.startup.set_pairing(pairing);
        }
    }

    /// Replaces the link snapshot, keeping the current pairing and last-sync evidence.
    ///
    /// Callers own the phase, the detail and the device fields; the local credential state and the
    /// last finished sync are cross-cutting and stay in [`AppState`] so a closing link or a failed
    /// attempt cannot silently erase them. The snapshot never changes the selected watch: every
    /// real caller selects first (`select_device`), so a snapshot for another address is stale and
    /// is ignored rather than mixing one watch's name with another watch's battery and pairing.
    /// For the same watch, an address-like legacy name cannot replace a known name.
    pub fn set_connection(&self, mut snapshot: ConnectionSnapshot) {
        let Some(target) = snapshot
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(str::to_owned)
        else {
            return;
        };
        let (selected_address, current_name) = {
            let inner = self.lock();
            (inner.device_address.clone(), inner.device_name.clone())
        };
        if selected_address.is_empty() || !selected_address.eq_ignore_ascii_case(&target) {
            return;
        }
        let identity = self.settled_identity(&selected_address, &snapshot.device_name);
        let name = if Self::should_adopt_identity(&current_name, &identity) {
            identity.text
        } else {
            current_name.clone()
        };
        snapshot.device_id = Some(selected_address.clone());
        snapshot.device_name = name.clone();
        let mut inner = self.lock();
        if !inner.device_address.eq_ignore_ascii_case(&selected_address) {
            // The selected watch changed while the name was settled.
            return;
        }
        if snapshot.battery_percent.is_none() {
            snapshot.battery_percent = inner.battery;
        }
        if !snapshot.charging {
            snapshot.charging = inner.charging;
        }
        snapshot.pairing = inner.pairing;
        snapshot.last_sync = inner.last_sync.clone();
        snapshot.model = inner.model.clone();
        inner.device_name = name;
        inner.connection = snapshot;
    }
}
