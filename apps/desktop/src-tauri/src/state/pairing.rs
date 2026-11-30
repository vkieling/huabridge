//! Pairing state per watch and the credential rejection marker.

use super::*;

impl AppState {
    /// The locally saved pairing state for one watch.
    ///
    /// This reads this app's credential file plus the rejection marker a previous sync, upload or
    /// pair recorded. A device that macOS lists as Bluetooth-paired is still
    /// [`PairingStatus::Unpaired`] until a Huawei bind completed, and a stored credential the watch
    /// rejected is [`PairingStatus::Attention`] even though the slot is still present.
    #[must_use]
    pub fn pairing_for(&self, address: &str) -> PairingStatus {
        if self.pairing_rejection(address).is_some() {
            return PairingStatus::Attention;
        }
        if self.account_mismatch_for(address) {
            // The credential is still on disk, but the configured account cannot use it. Pairing
            // again after setting the right id is the repair, so "attention" is the honest state.
            return PairingStatus::Attention;
        }
        let (demo, credentials) = {
            let inner = self.lock();
            (inner.mode == Mode::Demo, inner.live_credentials.clone())
        };
        if demo {
            return PairingStatus::Paired;
        }
        credentials
            .as_ref()
            .map_or(PairingStatus::Unpaired, |store| {
                store
                    .present_slots(Some(address))
                    .map_or(PairingStatus::Unpaired, |slots| pairing_from_slots(&slots))
            })
    }

    /// The recorded rejection for one watch, if a sync, upload or pair saw one.
    #[must_use]
    pub fn pairing_rejection(&self, address: &str) -> Option<String> {
        let cache = self.cache(address).ok()?;
        cache
            .pairing_rejection()
            .map(|rejection| rejection.rejected_at)
    }

    /// Records that the watch rejected the saved pairing for `address`.
    ///
    /// The marker lives in the watch's cache directory, so the device list and the shell keep
    /// reporting [`PairingStatus::Attention`] after a relaunch. It is cleared by a successful pair
    /// or by any successful authenticated read or upload.
    pub fn mark_credential_rejected(&self, address: &str) -> PairingStatus {
        if let Ok(cache) = self.cache(address)
            && let Err(error) = cache.record_pairing_rejection(&time::now_iso())
        {
            tracing::warn!(%error, "could not record the rejected pairing");
        }
        {
            let mut inner = self.lock();
            if inner.device_address.eq_ignore_ascii_case(address) {
                inner.pairing = PairingStatus::Attention;
                inner.connection.pairing = PairingStatus::Attention;
            }
        }
        self.set_startup_pairing(address, PairingStatus::Attention);
        PairingStatus::Attention
    }

    /// Clears a recorded rejection after the watch accepted this Mac's credential again.
    pub fn clear_credential_rejection(&self, address: &str) {
        if let Ok(cache) = self.cache(address)
            && let Err(error) = cache.clear_pairing_rejection()
        {
            tracing::warn!(%error, "could not clear the rejected pairing");
        }
    }

    /// The pairing state the device list may claim for one watch.
    ///
    /// A recorded rejection is per address, so it already wins in [`pairing_for`]. The in-memory
    /// state is kept as a fallback for an attempt that has not written its marker yet.
    #[must_use]
    pub fn pairing_for_listing(&self, address: &str) -> PairingStatus {
        let (current_address, current_pairing) = {
            let inner = self.lock();
            (inner.device_address.clone(), inner.pairing)
        };
        if current_pairing == PairingStatus::Attention
            && current_address.eq_ignore_ascii_case(address)
        {
            return PairingStatus::Attention;
        }
        self.pairing_for(address)
    }

    /// Sets the current watch's saved pairing state.
    pub fn set_pairing(&self, pairing: PairingStatus) {
        let address = {
            let inner = self.lock();
            inner.device_address.clone()
        };
        {
            let mut inner = self.lock();
            inner.pairing = pairing;
            inner.connection.pairing = pairing;
        }
        if !address.is_empty() {
            self.set_startup_pairing(&address, pairing);
        }
    }

    /// Re-reads the saved pairing state for one watch after a bind attempt.
    pub fn refresh_pairing(&self, address: &str) -> PairingStatus {
        let pairing = self.pairing_for(address);
        {
            let mut inner = self.lock();
            if inner.device_address.eq_ignore_ascii_case(address) {
                inner.pairing = pairing;
                inner.connection.pairing = pairing;
            }
        }
        self.set_startup_pairing(address, pairing);
        pairing
    }

    /// Records that the watch accepted the stored credential again.
    ///
    /// A completed read or upload proves the saved pairing works, so a previous rejection marker is
    /// wrong now. The slot state still decides between paired, pending and unpaired.
    pub fn mark_credential_accepted(&self, address: &str) -> PairingStatus {
        self.clear_credential_rejection(address);
        let pairing = self.refresh_pairing(address);
        let name = {
            let inner = self.lock();
            if inner.device_address.eq_ignore_ascii_case(address) {
                inner.device_name.clone()
            } else {
                inner
                    .startup
                    .watch()
                    .filter(|watch| watch.address.eq_ignore_ascii_case(address))
                    .map(|watch| watch.name.clone())
                    .unwrap_or_default()
            }
        };
        if !name.trim().is_empty() {
            self.record_authenticated_watch(address, &name, &time::now_iso());
        }
        pairing
    }
}
