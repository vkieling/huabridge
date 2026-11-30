//! Startup-watch restoration, credential fallback and history candidates.

use super::*;

impl AppState {
    /// Loads the remembered watch and selects it before any Bluetooth helper starts.
    ///
    /// The identity, saved pairing, last sync and cached area documents all come from local files,
    /// so every screen can render while the watch is out of range or the check is still pending.
    ///
    /// When there is no explicit record yet (an older CLI or desktop pairing), a single
    /// unambiguous watch is restored locally: the only verified credential for the configured
    /// account, or, when no persistent credential exists at all, a single watch with a successful
    /// local read. Multiple candidates never select anything, and a watch with a mismatched
    /// credential is left alone. A history-only restore is offline and cannot start the automatic
    /// check. The inferred watch is not written to `startup.json`; the next successful pairing or
    /// authenticated read makes it explicit.
    pub(super) fn restore_startup_watch(&self) {
        let (mode, store) = {
            let inner = self.lock();
            (inner.mode, inner.startup_store.clone())
        };
        if mode != Mode::Live {
            return;
        }
        let Some(store) = store else {
            return;
        };
        let mut record = store.load();
        let mut source = RestoreSource::Remembered;
        if record.watch.is_none()
            && let Some((watch, inferred)) = self.infer_startup_watch()
        {
            record.watch = Some(watch);
            source = inferred;
        }
        let watch = record.watch.clone();
        let pairing = if let Some(watch) = watch.as_ref() {
            let pairing = self.pairing_for(&watch.address);
            self.select_device(&watch.address, &watch.name);
            pairing
        } else {
            PairingStatus::Unpaired
        };
        let mut inner = self.lock();
        inner.startup = StartupState::from_record_source(record, pairing, source);
    }

    /// Finds one conservative local restore candidate, or none.
    pub(super) fn infer_startup_watch(&self) -> Option<(RememberedWatch, RestoreSource)> {
        match self.credential_fallback() {
            CredentialFallback::Verified(watch) => {
                return Some((watch, RestoreSource::VerifiedCredential));
            }
            CredentialFallback::NoCredentials => {}
            CredentialFallback::Ambiguous
            | CredentialFallback::AccountMismatch
            | CredentialFallback::Unreadable => return None,
        }
        let candidates = self.history_candidates();
        if candidates.len() != 1 {
            return None;
        }
        Some((
            self.remembered_watch_for(&candidates[0]),
            RestoreSource::History,
        ))
    }

    /// The verified credential state for the configured account.
    pub(super) fn credential_fallback(&self) -> CredentialFallback {
        let Some(store) = self.lock().live_credentials.clone() else {
            return CredentialFallback::NoCredentials;
        };
        let entries = match store.load_entries() {
            Ok(entries) => entries,
            Err(error) => {
                tracing::warn!(%error, "the credential file could not be read for startup restore");
                return CredentialFallback::Unreadable;
            }
        };
        let Some(expected) = configured_account_fingerprint() else {
            return CredentialFallback::AccountMismatch;
        };
        let mut matched = BTreeSet::new();
        let mut any_persistent = false;
        for key in entries.keys() {
            let Some((slot_name, address)) = key.split_once(':') else {
                continue;
            };
            if CredentialSlot::parse_name(slot_name)
                != Some(CredentialSlot::PersistentAuthCredential)
            {
                continue;
            }
            let address = address.trim();
            if !is_bluetooth_address(address) {
                continue;
            }
            any_persistent = true;
            let record = store
                .read(CredentialSlot::PersistentAuthCredential, Some(address))
                .ok()
                .flatten()
                .and_then(|bytes| AuthCredentialRecord::decode(&bytes).ok());
            if record.is_some_and(|record| record.account_fingerprint == expected) {
                matched.insert(address.to_ascii_uppercase());
            }
        }
        if matched.len() == 1 {
            let address = matched.into_iter().next().unwrap_or_default();
            return CredentialFallback::Verified(self.remembered_watch_for(&address));
        }
        if !matched.is_empty() {
            return CredentialFallback::Ambiguous;
        }
        if any_persistent {
            return CredentialFallback::AccountMismatch;
        }
        CredentialFallback::NoCredentials
    }

    /// Addresses with at least one successful local read, from the desktop cache log.
    ///
    /// This is deliberately not the device row's `last_seen`: a listing or a failed attempt is not
    /// a reliable read. The cache log is only written when a run finished, and only an `ok` run
    /// counts here.
    pub(super) fn history_candidates(&self) -> Vec<String> {
        let Ok(database) = self.database() else {
            return Vec::new();
        };
        let data_dir = {
            let guard = database
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.data_dir().to_path_buf()
        };
        let Ok(entries) = fs::read_dir(data_dir.join(CACHE_DIRECTORY)) else {
            return Vec::new();
        };
        let mut candidates = BTreeSet::new();
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let name = entry.file_name();
            let Some(cache_address) = cache_address_from_directory(&name.to_string_lossy()) else {
                continue;
            };
            let cache = AreaCache::new(&data_dir, &cache_address);
            if cache.sync_log().iter().any(|run| run.ok) {
                candidates.insert(cache_address.to_ascii_uppercase());
            }
        }
        candidates.into_iter().collect()
    }

    /// Builds the offline identity for a locally inferred address.
    pub(super) fn remembered_watch_for(&self, address: &str) -> RememberedWatch {
        RememberedWatch {
            address: address.to_ascii_uppercase(),
            name: self.display_name_for(address),
            last_authenticated_at: String::new(),
        }
    }
}
