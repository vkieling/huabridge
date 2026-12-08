//! Building a session setup and resolving the watch profile.

use super::*;

impl AppState {
    /// Builds the session setup for one watch.
    ///
    /// `profile_name` is the advertised name used to choose a registry profile; it is deliberately
    /// separate from the shell's display name, which may be a cosmetic fallback. Pass the empty
    /// string when no real name was discovered.
    ///
    /// # Errors
    ///
    /// [`CommandError::Account`] when a live build has no `HUABRIDGE_USER_ID`, or a store error.
    pub fn session_setup(
        &self,
        device_address: &str,
        profile_name: &str,
    ) -> CommandResult<SessionSetup> {
        let (mode, demo) = {
            let inner = self.lock();
            (inner.mode, inner.demo.is_some())
        };
        if mode == Mode::Demo && demo {
            let inner = self.lock();
            let workspace = inner
                .demo
                .as_ref()
                .ok_or_else(|| CommandError::Demo("the demo workspace is missing".to_owned()))?;
            return SessionSetup::demo(workspace);
        }
        let account = resolve_account()?;
        let credentials =
            self.lock().live_credentials.clone().ok_or_else(|| {
                CommandError::Helper("the credential file is not open".to_owned())
            })?;
        let account_credentials: Arc<dyn CredentialStore> = credentials;
        let profile = self.profile_for(device_address, profile_name);
        Ok(SessionSetup::live(
            device_address,
            profile,
            account,
            account_credentials,
        ))
    }

    /// The model profile for one live watch, resolved from the same table the shell's model label
    /// uses.
    ///
    /// Precedence, highest first:
    ///
    /// 1. the advertised Bluetooth name, through the registry's original wire matching rules;
    /// 2. a stored model that positively identifies a row: an exact registry id or display label,
    ///    a documented product-model alias (`SYA-B19`), or an advertised name;
    /// 3. `DeviceProfile::unverified` for everything else.
    ///
    /// Step 2 is [`queries::profile_for_model`], the table [`queries::model_label`] also uses, so a
    /// watch's displayed model and its protocol profile cannot disagree. `watch_fit_4()` is only
    /// returned when one of those inputs positively identifies the Fit 4 row; there is no blanket
    /// Fit 4 fallback any more. The stored model is read from this exact address, so a profile for
    /// a watch that has not been selected yet cannot come from the previously selected watch.
    ///
    /// An unrecognised watch keeps pairing, connecting and read-only reads, with `Quirks::NONE`,
    /// and every front end refuses watch writes for it until its registry row is verified.
    pub(super) fn profile_for(&self, device_address: &str, profile_name: &str) -> DeviceProfile {
        if !profile_name.trim().is_empty()
            && let Some(profile) = huabridge_devices::Registry::global().lookup(profile_name)
        {
            return profile.clone();
        }
        if !profile_name.trim().is_empty()
            && let Some(profile) = queries::profile_for_model(profile_name)
        {
            return profile;
        }
        let stored = self
            .database()
            .ok()
            .and_then(|database| {
                database
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .device(device_address)
                    .ok()
                    .flatten()
            })
            .and_then(|record| record.model);
        if let Some(model) = stored.as_deref()
            && let Some(profile) = queries::profile_for_model(model)
        {
            return profile;
        }
        DeviceProfile::unverified(if !profile_name.trim().is_empty() {
            profile_name
        } else {
            stored.as_deref().unwrap_or_default()
        })
    }

    /// Refuses a watch write the selected model's support tier or this platform does not allow.
    ///
    /// Music upload/delete and watchface activation/deletion change the watch. A verified model
    /// writes only where live writes have been verified on this platform
    /// ([`crate::opener::LIVE_WATCH_WRITES_VERIFIED`]); on Linux every live write is refused with
    /// [`CommandError::WatchWriteUnverified`] until the BlueZ runbook is complete. An experimental
    /// model writes only when the caller passes `experimental_confirmed`, the value the screen sets
    /// after its one-time-per-operation warning dialog; an unverified or unknown model never writes.
    /// Reads, sync, fetch and pairing stay available, and demo mode keeps writing to the simulator.
    /// The front end shows the returned message verbatim.
    ///
    /// # Errors
    ///
    /// [`CommandError::WatchWriteUnverified`] when the platform has no verified live write path,
    /// [`CommandError::ExperimentalModelConfirmationRequired`] when an experimental model was not
    /// confirmed, or [`CommandError::UnverifiedModel`] when the profile has no write support.
    pub(crate) fn require_write_support(&self, experimental_confirmed: bool) -> CommandResult<()> {
        let (address, name, demo, demo_model) = {
            let inner = self.lock();
            (
                inner.device_address.clone(),
                inner.device_name.clone(),
                inner.mode == Mode::Demo,
                inner.demo_model,
            )
        };
        // Demo is a real simulator model, not a blanket pass: the MagicWatch 2 row carries its own
        // verified tier, so its writes follow the same gate they would live.
        let profile = if demo {
            demo_profile(demo_model)
        } else {
            self.profile_for(&address, &name)
        };
        match profile.support {
            // The simulator never reaches a watch, so its writes are not tied to a verified live
            // link; a verified model still writes there on every platform.
            Support::Verified if demo || crate::opener::LIVE_WATCH_WRITES_VERIFIED => Ok(()),
            Support::Verified => Err(CommandError::WatchWriteUnverified),
            Support::Experimental if experimental_confirmed => Ok(()),
            Support::Experimental => Err(CommandError::ExperimentalModelConfirmationRequired(
                profile.display_name,
            )),
            Support::Unverified => Err(CommandError::UnverifiedModel),
        }
    }

    /// The sync log for one watch.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when the store cannot be opened.
    pub fn sync_log(&self, device_address: &str, limit: usize) -> CommandResult<Vec<SyncRun>> {
        let cache = self.cache(device_address)?;
        Ok(queries::sync_log(&cache, limit))
    }

    /// The demo workspace's simulated clock, when in demo mode.
    #[must_use]
    pub fn demo_now(&self) -> Option<chrono::DateTime<Utc>> {
        self.lock().demo.as_ref().map(DemoWorkspace::now)
    }

    /// The model string the device list shows for the demo watch.
    #[must_use]
    pub fn demo_model(&self) -> &'static str {
        demo_model(self.lock().demo_model)
    }

    /// The simulator model the demo workspace serves.
    #[must_use]
    pub fn demo_sim_model(&self) -> SimModel {
        self.lock().demo_model
    }
}
