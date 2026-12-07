//! Devices, startup, demo mode, the account and the device screens.

use super::*;

/// Lists the watches the system reports, or the synthetic demo watch.
///
/// # Errors
///
/// [`CommandError`] when the Bluetooth helper or the store cannot be used.
#[tauri::command]
#[specta::specta]
pub(crate) async fn list_devices(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<Vec<DeviceSummary>> {
    let state = shared(&state);
    if state.is_demo() {
        let (address, name) = state.current_device();
        let last_seen = state
            .with_database(|database| {
                Ok(database
                    .device(&address)?
                    .and_then(|record| record.last_seen))
            })
            .ok()
            .flatten()
            .map(crate::time::local_iso);
        return Ok(vec![DeviceSummary {
            id: address.clone(),
            name: name.clone(),
            model: state.demo_model().to_owned(),
            firmware: crate::demo::demo_firmware(state.demo_sim_model()).to_owned(),
            address_masked: crate::time::mask_address(&address),
            pairing: PairingStatus::Paired,
            account_mismatch: false,
            last_seen,
        }]);
    }
    let helper = huabridge_transport::platform::LiveHelper::spawn_resolved().await?;
    let discovery = helper.discovery();
    let devices = discovery.paired_devices().await?;
    let mut summaries = Vec::with_capacity(devices.len());
    for device in devices {
        let record = state
            .with_database(|database| Ok(database.device(&device.address)?))
            .ok()
            .flatten();
        let paired_name = device.name;
        if let Some(advertised) = paired_name.as_deref() {
            state.remember_discovered_name(&device.address, advertised);
        }
        let stored_name = record.as_ref().and_then(|record| record.name.as_deref());
        let stored_model = record.as_ref().and_then(|record| record.model.as_deref());
        let name = crate::queries::device_name(
            paired_name.as_deref(),
            stored_name,
            stored_model,
            &device.address,
        );
        let model = stored_model
            .map(str::to_owned)
            .or_else(|| paired_name.as_deref().map(crate::queries::model_name))
            .unwrap_or_else(|| "Unknown".to_owned());
        // The helper lists macOS-paired devices. Only a saved, verified Huawei credential makes
        // one paired here; a Bluetooth pairing alone would overstate what this app can read.
        // A recorded rejection turns that into "pairing rejected" instead of claiming Paired.
        let pairing = state.pairing_for_listing(&device.address);
        let account_mismatch = state.account_mismatch_for(&device.address);
        summaries.push(DeviceSummary {
            address_masked: crate::time::mask_address(&device.address),
            id: device.address,
            name,
            model,
            firmware: record
                .as_ref()
                .and_then(|record| record.firmware.clone())
                .unwrap_or_default(),
            pairing,
            account_mismatch,
            last_seen: record
                .and_then(|record| record.last_seen)
                .map(crate::time::local_iso),
        });
    }
    Ok(summaries)
}

/// The current link snapshot.
#[tauri::command]
#[specta::specta]
pub(crate) fn connection(state: State<'_, Arc<AppState>>) -> ConnectionSnapshot {
    state.connection()
}

/// The remembered live watch, its startup setting and this session's check result.
#[tauri::command]
#[specta::specta]
pub(crate) fn startup_status(state: State<'_, Arc<AppState>>) -> StartupStatus {
    state.startup_status()
}

/// Runs the one read-only authenticated check for the remembered watch.
///
/// `manual` is an explicit recovery action from the UI: it runs even when the automatic setting is
/// off. The command never pairs, reads an area, keeps the link open or retries, and returns the
/// status the shell should show afterwards.
///
/// # Errors
///
/// Only when the resulting status cannot be read back; expected transport and credential failures
/// are reported in the returned status.
#[tauri::command]
#[specta::specta]
pub(crate) async fn startup_check(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    manual: bool,
) -> CommandResult<StartupStatus> {
    let state = shared(&state);
    let observer: Arc<dyn SyncObserver> = Arc::new(AppObserver { app });
    crate::startup::check_saved_watch(state, observer, manual).await
}

/// Turns the automatic startup check on or off.
///
/// # Errors
///
/// [`CommandError::Store`] when the setting file cannot be written.
#[tauri::command]
#[specta::specta]
pub(crate) fn set_startup_check(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> CommandResult<StartupStatus> {
    state.set_startup_check_enabled(enabled)
}

/// Demo-mode status.
#[tauri::command]
#[specta::specta]
pub(crate) fn demo_status(state: State<'_, Arc<AppState>>) -> DemoStatus {
    state.demo_status()
}

/// The simulator models the demo source can play.
///
/// The picker's options come from the simulator itself, so a new model is one row in its spec
/// table rather than a second list here.
#[tauri::command]
#[specta::specta]
pub(crate) fn demo_models() -> Vec<DemoModelOption> {
    huabridge_sim::SimModel::ALL
        .iter()
        .map(|model| DemoModelOption {
            value: model.name().to_owned(),
            label: model.spec().label.to_owned(),
        })
        .collect()
}

/// The configured Huawei account, masked, with the source and how many saved pairings it affects.
///
/// # Errors
///
/// [`CommandError::Account`] when the app setting file is malformed, and
/// [`CommandError::Credentials`] when the credential file cannot be read.
#[tauri::command]
#[specta::specta]
pub(crate) fn account_status(state: State<'_, Arc<AppState>>) -> CommandResult<AccountStatus> {
    let state = shared(&state);
    account_status_from(&state, account_source::resolve_desktop())
}

/// Stores the app's Huawei account id, replacing any previous app value.
///
/// The change is refused while a sync, upload or delete owns the watch. When a saved credential
/// belongs to another id, the caller must pass `confirmed`, because the watch will have to be
/// paired again.
///
/// # Errors
///
/// [`CommandError::Account`] for an invalid id, [`CommandError::AccountConfirmationRequired`]
/// without the confirmation, the busy error from [`AppState::ensure_watch_idle`], or
/// [`CommandError::Account`] when the file cannot be written.
#[tauri::command]
#[specta::specta]
pub(crate) fn set_account_id(
    state: State<'_, Arc<AppState>>,
    user_id: String,
    confirmed: bool,
) -> CommandResult<AccountStatus> {
    let state = shared(&state);
    state.ensure_watch_idle()?;
    let account = Account::new(user_id.trim()).map_err(|_| {
        CommandError::Account("The Huawei account ID must be 1–64 digits.".to_owned())
    })?;
    let path = account_source::default_account_file_path().map_err(account_error)?;
    apply_account_change(&state, &account, &path, confirmed)
}

/// Removes the app's account id so the environment or nearest `.env` applies again.
///
/// # Errors
///
/// The busy error from [`AppState::ensure_watch_idle`], or [`CommandError::Account`] when the file
/// cannot be removed.
#[tauri::command]
#[specta::specta]
pub(crate) fn clear_account_id(state: State<'_, Arc<AppState>>) -> CommandResult<AccountStatus> {
    let state = shared(&state);
    state.ensure_watch_idle()?;
    let path = account_source::default_account_file_path().map_err(account_error)?;
    account_source::clear_account_file_at(&path).map_err(account_error)?;
    tracing::info!("Huawei account setting removed");
    refresh_selected_pairing(&state);
    account_status_from(&state, account_source::resolve_desktop())
}

/// Turns a resolver failure into the command error the UI prints (never the id).
pub(crate) fn account_error(error: AccountError) -> CommandError {
    CommandError::Account(error.to_string())
}

/// The UI's source name for a resolver source.
pub(crate) fn desktop_source_label(kind: AccountSourceKind) -> &'static str {
    match kind {
        AccountSourceKind::ConfigFile => "app",
        AccountSourceKind::Environment => "environment",
        AccountSourceKind::DotEnv => "dotenv",
    }
}

/// Builds the status DTO from one resolution, counting pairings against the current fingerprint.
pub(crate) fn account_status_from(
    state: &AppState,
    resolved: Result<ResolvedAccount, AccountError>,
) -> CommandResult<AccountStatus> {
    match resolved {
        Ok(resolved) => {
            let pairings_affected = state.pairings_affected_by(resolved.account.id())?;
            Ok(AccountStatus {
                configured: true,
                masked: Some(resolved.account.masked()),
                source: desktop_source_label(resolved.kind()).to_owned(),
                pairings_affected,
            })
        }
        Err(AccountError::NotConfigured) => Ok(AccountStatus {
            configured: false,
            masked: None,
            source: "none".to_owned(),
            pairings_affected: 0,
        }),
        Err(error) => Err(account_error(error)),
    }
}

/// Validates the confirmation, writes the app value and reports the refreshed status.
pub(crate) fn apply_account_change(
    state: &AppState,
    account: &Account,
    path: &std::path::Path,
    confirmed: bool,
) -> CommandResult<AccountStatus> {
    let pairings_affected = state.pairings_affected_by(account.id())?;
    if pairings_affected > 0 && !confirmed {
        return Err(CommandError::AccountConfirmationRequired);
    }
    account_source::save_account_to(path, account).map_err(account_error)?;
    tracing::info!("Huawei account setting updated");
    refresh_selected_pairing(state);
    Ok(AccountStatus {
        configured: true,
        masked: Some(account.masked()),
        source: "app".to_owned(),
        pairings_affected,
    })
}

/// Re-reads the selected watch's pairing state after the account changed.
pub(crate) fn refresh_selected_pairing(state: &AppState) {
    let (address, _) = state.current_device();
    if !address.is_empty() {
        state.refresh_pairing(&address);
    }
}

/// Switches demo mode and seeds the throwaway store when it is empty.
///
/// # Errors
///
/// [`CommandError`] when the workspace, store or a seed read fails.
#[tauri::command]
#[specta::specta]
pub(crate) async fn set_demo_mode(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    enabled: bool,
    model: Option<String>,
) -> CommandResult<DemoStatus> {
    let state = shared(&state);
    let model = match model.as_deref() {
        Some(name) => huabridge_sim::SimModel::from_name(name).ok_or_else(|| {
            let names = huabridge_sim::SimModel::ALL
                .map(huabridge_sim::SimModel::name)
                .join(", ");
            CommandError::Demo(format!(
                "unknown simulator model {name}; use one of {names}"
            ))
        })?,
        None => huabridge_sim::SimModel::WatchFit4,
    };
    state.set_demo(enabled, model)?;
    if enabled && demo_store_is_empty(&state) {
        let observer: Arc<dyn SyncObserver> = Arc::new(AppObserver { app });
        let _ = seed_demo(Arc::clone(&state), observer).await;
    }
    Ok(state.demo_status())
}

/* --------------------------------------------------------------------- sync */

/// The device screen's and watch-settings screen's data.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first device sync.
#[tauri::command]
#[specta::specta]
pub(crate) fn device_info(state: State<'_, Arc<AppState>>) -> CommandResult<DeviceInfo> {
    let (address, name) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| crate::queries::device_info(database, &cache, &address, &name))
}

/// The capability screen's report.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first capability read.
#[tauri::command]
#[specta::specta]
pub(crate) fn capabilities(state: State<'_, Arc<AppState>>) -> CommandResult<CapabilityReport> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    crate::queries::capability_report(&cache)
}

/// The Music screen's stored capabilities, tracks and playlists.
///
/// A missing music cache file is not an error: `synced` is false so the screen can offer a sync.
///
/// # Errors
///
/// [`CommandError::Cache`] when the cached music document cannot be read or parsed.
#[tauri::command]
#[specta::specta]
pub(crate) fn music(state: State<'_, Arc<AppState>>) -> CommandResult<MusicLibrary> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    crate::queries::music_library(&cache)
}
