//! Devices, startup, demo mode, the account and the device screens.

use std::time::Duration;

use huabridge_transport::DeviceRef;

use super::*;

/// Deadline the desktop gives the nearby search.
///
/// The helper reports no separate flag for it, so this is the only bound on the inquiry
/// (`docs/helper-protocol.md`, "Requests").
pub const SCAN_TIMEOUT: Duration = Duration::from_secs(10);

/// The synthetic demo watch, the only row the simulator's list can offer.
fn demo_device_summary(state: &AppState) -> DeviceSummary {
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
    DeviceSummary {
        id: address.clone(),
        name: name.clone(),
        model: state.demo_model().to_owned(),
        firmware: crate::demo::demo_firmware(state.demo_sim_model()).to_owned(),
        address_masked: crate::time::mask_address(&address),
        pairing: PairingStatus::Paired,
        account_mismatch: false,
        last_seen,
    }
}

/// One device row for the picker, shared by the paired list and the nearby search.
///
/// The advertised name is remembered even for a watch neither macOS nor this app has paired: that
/// is the one discovery fact pairing cannot derive from the store, and the model lookup needs it.
fn device_summary(
    state: &AppState,
    device: DeviceRef,
    pairing: PairingStatus,
    account_mismatch: bool,
) -> DeviceSummary {
    let record = state
        .with_database(|database| Ok(database.device(&device.address)?))
        .ok()
        .flatten();
    let advertised = device.name;
    if let Some(name) = advertised.as_deref() {
        state.remember_discovered_name(&device.address, name);
    }
    let stored_name = record.as_ref().and_then(|record| record.name.as_deref());
    let stored_model = record.as_ref().and_then(|record| record.model.as_deref());
    let name = crate::queries::device_name(
        advertised.as_deref(),
        stored_name,
        stored_model,
        &device.address,
    );
    let model = stored_model
        .map(str::to_owned)
        .or_else(|| advertised.as_deref().map(crate::queries::model_name))
        .unwrap_or_else(|| "Unknown".to_owned());
    DeviceSummary {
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
    }
}

/// The state a nearby search result gets.
///
/// A saved credential still describes this computer's pairing, so it wins. Only a watch with no
/// credential at all becomes [`PairingStatus::Nearby`], which means "found now, bond on the first
/// pairing attempt"; an already paired Bluetooth device never reaches this, because the search's
/// duplicate row is dropped in the merge.
fn nearby_pairing(saved: PairingStatus) -> PairingStatus {
    match saved {
        PairingStatus::Unpaired => PairingStatus::Nearby,
        saved => saved,
    }
}

/// Whether the device registry can name this watch from the advertised name.
fn is_registry_model(name: &str) -> bool {
    huabridge_devices::Registry::global().lookup(name).is_some()
}

/// Combines this computer's paired watches with the ones a nearby search found.
///
/// A watch both paired and searched stays one row, with the paired state and its credential. Known
/// registry models sort first, then by name, so a watch this build can name is not buried under an
/// unknown one.
fn merge_nearby_devices(
    paired: Vec<DeviceSummary>,
    scanned: Vec<DeviceSummary>,
) -> Vec<DeviceSummary> {
    let mut merged = paired;
    for row in scanned {
        if merged
            .iter()
            .any(|existing| existing.id.eq_ignore_ascii_case(&row.id))
        {
            continue;
        }
        merged.push(row);
    }
    merged.sort_by(|left, right| {
        is_registry_model(&right.name)
            .cmp(&is_registry_model(&left.name))
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
            .then_with(|| left.id.cmp(&right.id))
    });
    merged
}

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
        return Ok(vec![demo_device_summary(&state)]);
    }
    let helper = huabridge_transport::platform::LiveHelper::spawn_resolved().await?;
    let discovery = helper.discovery();
    let devices = discovery.paired_devices().await?;
    let mut summaries = Vec::with_capacity(devices.len());
    for device in devices {
        // The helper lists macOS-paired devices. Only a saved, verified Huawei credential makes
        // one paired here; a Bluetooth pairing alone would overstate what this app can read.
        // A recorded rejection turns that into "pairing rejected" instead of claiming Paired.
        let pairing = state.pairing_for_listing(&device.address);
        let account_mismatch = state.account_mismatch_for(&device.address);
        summaries.push(device_summary(&state, device, pairing, account_mismatch));
    }
    Ok(summaries)
}

/// Lists the paired watches plus one nearby search, so a new watch can be paired.
///
/// A watch macOS has paired keeps its normal row. One the search finds but macOS has not paired is
/// [`PairingStatus::Nearby`]; choosing it starts the ordinary pair flow, whose first step bonds the
/// watch. The search runs only when the user asks: it wakes the radio, and its results replace the
/// paired list for this view.
///
/// # Errors
///
/// [`CommandError`] when the Bluetooth helper or the store cannot be used.
#[tauri::command]
#[specta::specta]
pub(crate) async fn scan_nearby_devices(
    state: State<'_, Arc<AppState>>,
) -> CommandResult<Vec<DeviceSummary>> {
    let state = shared(&state);
    if state.is_demo() {
        return Ok(vec![demo_device_summary(&state)]);
    }
    let helper = huabridge_transport::platform::LiveHelper::spawn_resolved().await?;
    let discovery = helper.discovery();
    let devices = discovery.paired_devices().await?;
    let nearby = discovery.scan(SCAN_TIMEOUT).await?;
    helper.shutdown().await;
    let paired = devices
        .into_iter()
        .map(|device| {
            let pairing = state.pairing_for_listing(&device.address);
            let account_mismatch = state.account_mismatch_for(&device.address);
            device_summary(&state, device, pairing, account_mismatch)
        })
        .collect();
    let scanned = nearby
        .into_iter()
        .map(|device| {
            let pairing = nearby_pairing(state.pairing_for_listing(&device.address));
            let account_mismatch = state.account_mismatch_for(&device.address);
            device_summary(&state, device, pairing, account_mismatch)
        })
        .collect();
    Ok(merge_nearby_devices(paired, scanned))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str, pairing: PairingStatus) -> DeviceSummary {
        DeviceSummary {
            id: id.to_owned(),
            name: name.to_owned(),
            model: "Unknown".to_owned(),
            firmware: String::new(),
            address_masked: crate::time::mask_address(id),
            pairing,
            account_mismatch: false,
            last_seen: None,
        }
    }

    /// One merge case: its label, the system list, the search result and the expected rows.
    struct Case {
        what: &'static str,
        paired: Vec<DeviceSummary>,
        scanned: Vec<DeviceSummary>,
        expected: Vec<(&'static str, PairingStatus)>,
    }

    fn merged_order(rows: &[DeviceSummary]) -> Vec<(&str, PairingStatus)> {
        rows.iter()
            .map(|row| (row.id.as_str(), row.pairing))
            .collect()
    }

    #[test]
    fn a_nearby_search_merges_into_one_list_with_known_models_first() {
        let cases = [
            Case {
                what: "a watch both paired and found nearby stays one paired row",
                paired: vec![row(
                    "AA:BB:CC:DD:EE:01",
                    "HUAWEI WATCH FIT 4-A1B2",
                    PairingStatus::Paired,
                )],
                scanned: vec![row(
                    "aa:bb:cc:dd:ee:01",
                    "HUAWEI WATCH FIT 4-A1B2",
                    PairingStatus::Nearby,
                )],
                expected: vec![("AA:BB:CC:DD:EE:01", PairingStatus::Paired)],
            },
            Case {
                what: "a searched watch this computer has no credential for is nearby",
                paired: vec![],
                scanned: vec![
                    row(
                        "AA:BB:CC:DD:EE:02",
                        "HONOR MagicWatch 2-C0FF",
                        nearby_pairing(PairingStatus::Unpaired),
                    ),
                    row(
                        "AA:BB:CC:DD:EE:03",
                        "HUAWEI WATCH FIT 3-EXAMPLE",
                        nearby_pairing(PairingStatus::Attention),
                    ),
                ],
                expected: vec![
                    ("AA:BB:CC:DD:EE:02", PairingStatus::Nearby),
                    ("AA:BB:CC:DD:EE:03", PairingStatus::Attention),
                ],
            },
            Case {
                what: "known registry models sort first, then by name",
                paired: vec![],
                scanned: vec![
                    row(
                        "FF:FF:FF:00:00:03",
                        "Alpha Unknown Watch",
                        PairingStatus::Nearby,
                    ),
                    row(
                        "FF:FF:FF:00:00:02",
                        "ZZZ HONOR MagicWatch 2-C0FF",
                        PairingStatus::Nearby,
                    ),
                    row(
                        "FF:FF:FF:00:00:01",
                        "HUAWEI WATCH FIT 4-A1B2",
                        PairingStatus::Nearby,
                    ),
                ],
                expected: vec![
                    ("FF:FF:FF:00:00:01", PairingStatus::Nearby),
                    ("FF:FF:FF:00:00:02", PairingStatus::Nearby),
                    ("FF:FF:FF:00:00:03", PairingStatus::Nearby),
                ],
            },
            Case {
                what: "unknown names stay in the list, after the known models",
                paired: vec![row(
                    "AA:BB:CC:DD:EE:04",
                    "Mystery Band 9",
                    PairingStatus::Unpaired,
                )],
                scanned: vec![row(
                    "AA:BB:CC:DD:EE:05",
                    "HONOR MagicWatch 2-C0FF",
                    PairingStatus::Nearby,
                )],
                expected: vec![
                    ("AA:BB:CC:DD:EE:05", PairingStatus::Nearby),
                    ("AA:BB:CC:DD:EE:04", PairingStatus::Unpaired),
                ],
            },
        ];

        for case in cases {
            let merged = merge_nearby_devices(case.paired, case.scanned);
            assert_eq!(merged_order(&merged), case.expected, "{}", case.what);
        }
    }

    #[test]
    fn only_a_watch_with_no_credential_becomes_nearby() {
        for (saved, expected) in [
            (PairingStatus::Unpaired, PairingStatus::Nearby),
            (PairingStatus::Pending, PairingStatus::Pending),
            (PairingStatus::Paired, PairingStatus::Paired),
            (PairingStatus::Attention, PairingStatus::Attention),
        ] {
            assert_eq!(nearby_pairing(saved), expected, "{saved:?}");
        }
    }
}
