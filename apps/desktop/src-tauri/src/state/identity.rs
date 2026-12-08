//! The selected and remembered watch identities.

use super::*;

impl AppState {
    /// The watch the dashboard commands read.
    #[must_use]
    pub fn current_device(&self) -> (String, String) {
        let inner = self.lock();
        (inner.device_address.clone(), inner.device_name.clone())
    }

    /// The safe name for one watch, including its source.
    ///
    /// Used by pairing, which knows only the address the user chose. The same-device current name
    /// and the name remembered from the system list are captured under one lock, so a selection
    /// change cannot pair one address's name with another address. It must not borrow the name of
    /// whichever watch happens to be selected.
    #[must_use]
    pub fn identity_for(&self, address: &str) -> queries::DisplayName {
        let (current_name, discovered_name) = {
            let inner = self.lock();
            let same_device =
                !address.trim().is_empty() && inner.device_address.eq_ignore_ascii_case(address);
            let current = same_device.then(|| inner.device_name.clone());
            let discovered = inner.discovered_names.get(&address_key(address)).cloned();
            (current, discovered)
        };
        let record = self
            .with_database(|database| Ok(database.device(address)?))
            .ok()
            .flatten();
        let stored_name = record.as_ref().and_then(|record| record.name.clone());
        let stored_model = record.and_then(|record| record.model);
        queries::resolve_device_name(
            discovered_name.as_deref().or(current_name.as_deref()),
            stored_name.as_deref(),
            stored_model.as_deref(),
            address,
        )
    }

    /// Remembers the Bluetooth name the system list reported for one address.
    ///
    /// This is the one discovery fact pairing cannot derive from the store: a freshly listed watch
    /// has no record and no selection yet. A genuine Bluetooth name is evidence even when it is
    /// identical to a registry label, so only addresses and the shell's placeholders are rejected
    /// here. Whether the name selects a wire profile is decided later by the registry's original
    /// matching rules, not by this cache.
    pub fn remember_discovered_name(&self, address: &str, name: &str) {
        let name = name.trim();
        if address.trim().is_empty() || !queries::is_usable_device_name(name) {
            return;
        }
        self.lock()
            .discovered_names
            .insert(address_key(address), name.to_owned());
    }

    /// The advertised name to use as the profile input for one address, if one was discovered or
    /// stored.
    ///
    /// Kept separate from the display name so a display fallback is never mistaken for discovery.
    /// A genuine name that equals a registry label is still passed through; `profile_for` then uses
    /// the registry's original matching rules, not a display alias.
    #[must_use]
    pub fn profile_name_for(&self, address: &str) -> String {
        let discovered = self
            .lock()
            .discovered_names
            .get(&address_key(address))
            .cloned();
        let record = self
            .with_database(|database| Ok(database.device(address)?))
            .ok()
            .flatten();
        let stored = record.as_ref().and_then(|record| record.name.as_deref());
        queries::profile_input_name(discovered.as_deref(), stored).unwrap_or_default()
    }

    /// The safe display name for one watch.
    #[must_use]
    pub fn display_name_for(&self, address: &str) -> String {
        self.identity_for(address).text
    }

    /// Settles a candidate name for one address against what is already known about it.
    ///
    /// A registry label is a cosmetic fallback, not a learned name: it never outranks a stored last
    /// known name. A name the system list actually reported for this address is different evidence,
    /// even when it is textually identical to a registry label, so that one is not stripped. The
    /// label is still kept when nothing better exists, so a selected model does not lose its label
    /// just because the address has no record yet.
    pub(super) fn settled_identity(&self, address: &str, candidate: &str) -> queries::DisplayName {
        let record = self
            .with_database(|database| Ok(database.device(address)?))
            .ok()
            .flatten();
        let stored_name = record.as_ref().and_then(|record| record.name.as_deref());
        let stored_model = record.as_ref().and_then(|record| record.model.as_deref());
        let discovered = {
            let inner = self.lock();
            inner
                .discovered_names
                .get(&address_key(address))
                .is_some_and(|remembered| remembered.eq_ignore_ascii_case(candidate.trim()))
        };
        let cosmetic = !discovered
            && queries::is_cosmetic_label(candidate)
            && queries::is_usable_device_name(candidate);
        let identity = queries::resolve_device_name(
            (!cosmetic).then_some(candidate),
            stored_name,
            stored_model,
            address,
        );
        if cosmetic && identity.source == queries::NameSource::Generic {
            queries::DisplayName {
                text: candidate.trim().to_owned(),
                source: queries::NameSource::RegistryModel,
            }
        } else {
            identity
        }
    }

    /// True when `identity` is a better name than the one the sidebar already shows.
    ///
    /// A fresh advertised name always wins, including one textually equal to a registry label. A
    /// last known stored name upgrades a cosmetic label or a placeholder but never replaces another
    /// real name. A registry label or the neutral fallback is adopted only when the current value is
    /// not even usable.
    pub(super) fn should_adopt_identity(current: &str, identity: &queries::DisplayName) -> bool {
        let resolved_real = queries::is_usable_device_name(&identity.text)
            && (identity.source == queries::NameSource::Bluetooth
                || !queries::is_cosmetic_label(&identity.text));
        let current_real =
            queries::is_usable_device_name(current) && !queries::is_cosmetic_label(current);
        match identity.source {
            queries::NameSource::Bluetooth if resolved_real => true,
            queries::NameSource::LastKnown if resolved_real => !current_real,
            _ => !queries::is_usable_device_name(current),
        }
    }

    /// Chooses the watch the dashboard reads.
    ///
    /// A different watch resets the link, battery and last-sync evidence and reloads the pairing
    /// state stored for that address. Selecting the same watch keeps a known name: a later run may
    /// resolve only a placeholder (an address-like legacy record, or no name at all), and that must
    /// not overwrite the name the sidebar already shows. Only a fresh Bluetooth name replaces it.
    pub fn select_device(&self, address: &str, name: &str) {
        let identity = self.settled_identity(address, name);
        let (same_device, demo) = {
            let inner = self.lock();
            (
                inner.device_address.eq_ignore_ascii_case(address),
                inner.mode == Mode::Demo,
            )
        };
        if same_device {
            let mut inner = self.lock();
            if Self::should_adopt_identity(&inner.device_name, &identity) {
                inner.device_name = identity.text.clone();
                inner.connection.device_name = identity.text;
            }
            return;
        }
        let pairing = if demo {
            PairingStatus::Paired
        } else {
            self.pairing_for(address)
        };
        let last_sync = self.cached_last_sync(address);
        let name = identity.text;
        // Demo resolves exactly like a live watch: the Fit 4 keeps its verified profile and every
        // other simulator model (the MagicWatch 2) gets its own verified registry row, so the
        // shell can name the model and apply the same tier rules.
        let profile = if demo {
            demo_profile(self.lock().demo_model)
        } else {
            self.profile_for(address, &name)
        };
        let model = DeviceModel::from(&profile);
        let mut inner = self.lock();
        inner.selection_generation = inner.selection_generation.wrapping_add(1);
        inner.device_address = address.to_owned();
        inner.device_name = name.clone();
        inner.pairing = pairing;
        inner.last_sync = last_sync.clone();
        inner.battery = None;
        inner.charging = false;
        inner.model = Some(model.clone());
        inner.connection = ConnectionSnapshot {
            phase: ConnectionPhase::Disconnected,
            device_id: Some(address.to_owned()),
            device_name: name,
            since: time::now_iso(),
            detail: idle_detail(pairing).to_owned(),
            battery_percent: None,
            charging: false,
            pairing,
            last_sync,
            model: Some(model),
        };
    }
}
