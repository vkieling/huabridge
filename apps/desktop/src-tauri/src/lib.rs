//! Tauri commands, events and the application builder.
//!
//! The backend is deliberately thin: `huabridge-session` opens and reads, `huabridge-store` persists
//! and queries, and this crate only maps those results onto the DTOs in [`dto`] and emits the
//! events the screens listen to. No command writes a health value to the trace, the log or an
//! error string.
//!
//! Command and event names are the contract with `apps/desktop/ui/src/data/tauri.ts`; the
//! TypeScript bindings are regenerated from `collect_commands!`/`collect_events!` by a debug
//! build.

#![forbid(unsafe_code)]

pub mod cache;
pub mod demo;
pub mod dto;
pub mod error;
pub mod links;
pub mod opener;
pub mod pair;
pub mod persist;
pub mod providers;
pub mod queries;
pub mod startup;
pub mod state;
pub mod sync;
pub mod time;

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager as _, State};
use tauri_specta::{Builder, Event as _};

use huabridge_session::account::{
    self as account_source, Account, AccountError, AccountSourceKind, ResolvedAccount,
};
use huabridge_session::connect::ConnectError;
use huabridge_session::music_upload::UploadSessions as _;
use huabridge_transport::Discovery as _;

use dto::{
    AccountStatus, AlarmManageResult, AlarmSettings, AreaSyncStatus, CapabilityReport,
    ConnectionSnapshot, DayDetail, DayMetric, DaySummary, DemoStatus, DeviceInfo, DeviceSummary,
    ExportFile, ExportFormat, MusicDeleteResult, MusicLibrary, MusicUploadProgress,
    MusicUploadResult, PairOutcome, PairProgress, PairingStatus, ProviderDownloadProgress,
    SleepNight, SourceStatus, StartupStatus, SyncProgress, SyncRequest, SyncRun, SyncTrigger,
    TraceEvent, WatchfaceInfo, WatchfaceManageResult, WatchfaceOperation, WorkoutDetailPayload,
    WorkoutSummary,
};
use error::{CommandError, CommandResult};
use huabridge_store::export::{
    DailyMetricRow, ExportError, daily_metric_csv, workout_gpx_from_store, workout_tcx_from_store,
};
use opener::{OpenerUpload, WatchOpener};
use pair::{PairObserver, pair as run_pair};
use providers::apple_music::{
    AppleMusic, AppleMusicDownloadRequest, AppleMusicDownloadResult, AppleMusicResolveProgress,
    AppleMusicResolveResult,
};
use providers::spotify::{
    Spotify, SpotifyDownloadRequest, SpotifyDownloadResult, SpotifyResolveProgress,
    SpotifyResolveResult, SpotifyResolves, SpotifyToolStatus,
};
use providers::youtube::{
    LibrarySummary, Youtube, YoutubeDownloadProgress, YoutubeDownloadRequest,
    YoutubeDownloadResult, YoutubeDownloads, YoutubePlaylist, YoutubeToolStatus,
};
use providers::{
    DOWNLOAD_DIRECTORY, ProviderArchiveItem, ProviderItem, ProviderKind, ProviderPlaylist,
    ProviderStatus, ProviderUploadRequest, Providers, TempDownload, demo as provider_demo,
    download, episode_file_name, extension_from, temporary_episode_path,
};
use state::AppState;
use sync::{SyncObserver, TraceEmitter, demo_store_is_empty, seed_demo, start_sync as run_sync};

/// Liveness reply kept from the first desktop skeleton, so an old bundle can prove the IPC path
/// still works.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Pong {
    /// Always `true` when the command ran.
    pub ok: bool,
    /// Build profile of the running backend.
    pub profile: &'static str,
}

/// Returns a liveness reply.
#[tauri::command]
#[specta::specta]
fn ping() -> Pong {
    Pong {
        ok: true,
        profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
    }
}

/* -------------------------------------------------------------------- about */

/// App name shown on the About screen and in `--version`-style output.
pub const ABOUT_NAME: &str = "HuaBridge";
/// One-line description; the same sentence the CLI and the README use.
pub const ABOUT_TAGLINE: &str = "An unofficial desktop and CLI companion for Huawei watches";
/// The project licence; `Cargo.toml` carries the same expression.
pub const ABOUT_LICENSE: &str = "AGPL-3.0-or-later";
/// Canonical source repository.
pub const ABOUT_SOURCE_URL: &str = "https://github.com/vkieling/huabridge";
/// The notice file shipped in the bundle's resource directory.
pub const NOTICES_FILE: &str = "THIRD_PARTY_NOTICES.md";

/// Identity, licence and source details for the About screen.
///
/// The version comes from Tauri's package info, so it follows `tauri.conf.json` rather than a
/// second copy in the front end.
#[derive(Debug, Clone, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AboutInfo {
    /// Product name.
    pub name: &'static str,
    /// One-line description.
    pub tagline: &'static str,
    /// Version reported by the running bundle.
    pub version: String,
    /// SPDX licence expression.
    pub license: &'static str,
    /// Source repository.
    pub source_url: &'static str,
}

/// The app's identity and licence details.
#[tauri::command]
#[specta::specta]
fn about(app: AppHandle) -> AboutInfo {
    AboutInfo {
        name: ABOUT_NAME,
        tagline: ABOUT_TAGLINE,
        version: app.package_info().version.to_string(),
        license: ABOUT_LICENSE,
        source_url: ABOUT_SOURCE_URL,
    }
}

/// The third-party notices shipped with this bundle.
///
/// The command takes no path: the only file it can read is the bundled resource, with a
/// development fallback to the repository checkout when the resource directory has not been
/// populated (for example a `cargo run` debug build).
///
/// # Errors
///
/// [`CommandError::About`] when neither the bundled file nor the development fallback can be read.
#[tauri::command]
#[specta::specta]
fn third_party_notices(app: AppHandle) -> CommandResult<String> {
    let bundled = app
        .path()
        .resolve(NOTICES_FILE, tauri::path::BaseDirectory::Resource)
        .ok();
    read_notices(bundled.as_deref()).map_err(CommandError::About)
}

/// Reads the notices from the first usable candidate.
///
/// `bundled` is the resolved `$RESOURCE/THIRD_PARTY_NOTICES.md`; the development fallback is the
/// repository root next to `LICENSE` and `NOTICE.md`. Both are fixed paths, never caller input.
fn read_notices(bundled: Option<&std::path::Path>) -> Result<String, String> {
    if let Some(path) = bundled
        && path.is_file()
    {
        return std::fs::read_to_string(path).map_err(|error| error.to_string());
    }
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join(NOTICES_FILE);
    std::fs::read_to_string(&checkout).map_err(|error| error.to_string())
}

/* --------------------------------------------------------------------- link */

/// Opens one external HTTPS link in the system browser.
///
/// The webview never navigates away from the app bundle; [`links::navigation_guard`] denies any
/// other origin and this command is the explicit route the UI uses for a link the user clicks.
///
/// # Errors
///
/// [`CommandError::ExternalLink`] for a non-HTTPS or malformed URL, or when the browser cannot be
/// started.
#[tauri::command]
#[specta::specta]
fn open_external_url(url: String) -> CommandResult<()> {
    let url = links::validate_external_url(&url)?;
    links::open_in_system_browser(&url)
}

/// Lists the watches the system reports, or the synthetic demo watch.
///
/// # Errors
///
/// [`CommandError`] when the Bluetooth helper or the store cannot be used.
#[tauri::command]
#[specta::specta]
async fn list_devices(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<DeviceSummary>> {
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
            .map(time::local_iso);
        return Ok(vec![DeviceSummary {
            id: address.clone(),
            name: name.clone(),
            model: state.demo_model().to_owned(),
            firmware: demo::demo_firmware(state.demo_sim_model()).to_owned(),
            address_masked: time::mask_address(&address),
            pairing: PairingStatus::Paired,
            account_mismatch: false,
            last_seen,
        }]);
    }
    let helper = huabridge_transport::swift_helper::process::SwiftHelper::spawn_resolved().await?;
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
        let name = queries::device_name(
            paired_name.as_deref(),
            stored_name,
            stored_model,
            &device.address,
        );
        let model = stored_model
            .map(str::to_owned)
            .or_else(|| paired_name.as_deref().map(queries::model_name))
            .unwrap_or_else(|| "Unknown".to_owned());
        // The helper lists macOS-paired devices. Only a saved, verified Huawei credential makes
        // one paired here; a Bluetooth pairing alone would overstate what this app can read.
        // A recorded rejection turns that into "pairing rejected" instead of claiming Paired.
        let pairing = state.pairing_for_listing(&device.address);
        let account_mismatch = state.account_mismatch_for(&device.address);
        summaries.push(DeviceSummary {
            address_masked: time::mask_address(&device.address),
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
                .map(time::local_iso),
        });
    }
    Ok(summaries)
}

/// The current link snapshot.
#[tauri::command]
#[specta::specta]
fn connection(state: State<'_, Arc<AppState>>) -> ConnectionSnapshot {
    state.connection()
}

/// The remembered live watch, its startup setting and this session's check result.
#[tauri::command]
#[specta::specta]
fn startup_status(state: State<'_, Arc<AppState>>) -> StartupStatus {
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
async fn startup_check(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    manual: bool,
) -> CommandResult<StartupStatus> {
    let state = shared(&state);
    let observer: Arc<dyn SyncObserver> = Arc::new(AppObserver { app });
    startup::check_saved_watch(state, observer, manual).await
}

/// Turns the automatic startup check on or off.
///
/// # Errors
///
/// [`CommandError::Store`] when the setting file cannot be written.
#[tauri::command]
#[specta::specta]
fn set_startup_check(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> CommandResult<StartupStatus> {
    state.set_startup_check_enabled(enabled)
}

/// Demo-mode status.
#[tauri::command]
#[specta::specta]
fn demo_status(state: State<'_, Arc<AppState>>) -> DemoStatus {
    state.demo_status()
}

/// The configured Huawei account, masked, with the source and how many saved pairings it affects.
///
/// # Errors
///
/// [`CommandError::Account`] when the app setting file is malformed, and
/// [`CommandError::Credentials`] when the credential file cannot be read.
#[tauri::command]
#[specta::specta]
fn account_status(state: State<'_, Arc<AppState>>) -> CommandResult<AccountStatus> {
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
fn set_account_id(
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
fn clear_account_id(state: State<'_, Arc<AppState>>) -> CommandResult<AccountStatus> {
    let state = shared(&state);
    state.ensure_watch_idle()?;
    let path = account_source::default_account_file_path().map_err(account_error)?;
    account_source::clear_account_file_at(&path).map_err(account_error)?;
    tracing::info!("Huawei account setting removed");
    refresh_selected_pairing(&state);
    account_status_from(&state, account_source::resolve_desktop())
}

/// Turns a resolver failure into the command error the UI prints (never the id).
fn account_error(error: AccountError) -> CommandError {
    CommandError::Account(error.to_string())
}

/// The UI's source name for a resolver source.
fn desktop_source_label(kind: AccountSourceKind) -> &'static str {
    match kind {
        AccountSourceKind::ConfigFile => "app",
        AccountSourceKind::Environment => "environment",
        AccountSourceKind::DotEnv => "dotenv",
    }
}

/// Builds the status DTO from one resolution, counting pairings against the current fingerprint.
fn account_status_from(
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
fn apply_account_change(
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
fn refresh_selected_pairing(state: &AppState) {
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
async fn set_demo_mode(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    enabled: bool,
    model: Option<String>,
) -> CommandResult<DemoStatus> {
    let state = shared(&state);
    let model = match model.as_deref() {
        Some(name) => huabridge_sim::SimModel::from_name(name).ok_or_else(|| {
            CommandError::Demo(format!(
                "unknown simulator model {name}; use watch-fit-4, fit3, fit4pro, fit5, fit5pro or \
                 magicwatch2"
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

/// Starts one sync of the requested areas.
///
/// # Errors
///
/// [`CommandError`] for a second concurrent run, an unknown area and the session's own errors.
#[tauri::command]
#[specta::specta]
async fn start_sync(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    request: SyncRequest,
) -> CommandResult<SyncRun> {
    let state = shared(&state);
    let observer: Arc<dyn SyncObserver> = Arc::new(AppObserver { app });
    run_sync(state, observer, request, SyncTrigger::Manual).await
}

/// Cancels the running sync between two areas.
///
/// # Errors
///
/// Never; a run that already finished is a no-op.
#[tauri::command]
#[specta::specta]
fn cancel_sync(state: State<'_, Arc<AppState>>) -> CommandResult<()> {
    state.cancel_sync()
}

/// The recent sync log, newest first.
///
/// # Errors
///
/// [`CommandError::Store`] when the store cannot be opened.
#[tauri::command]
#[specta::specta]
fn sync_log(state: State<'_, Arc<AppState>>, limit: u32) -> CommandResult<Vec<SyncRun>> {
    let (address, _) = state.current_device();
    state.sync_log(&address, usize::try_from(limit).unwrap_or(usize::MAX))
}

/// The last finished run of every area, from the store.
///
/// # Errors
///
/// [`CommandError::Store`] when the store cannot be opened.
#[tauri::command]
#[specta::specta]
fn sync_status(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<AreaSyncStatus>> {
    let (address, _) = state.current_device();
    state.with_database(|database| queries::area_sync_status(database, &address))
}

/// The durable read status of the basic-sleep, detailed-sleep and stress sources.
///
/// # Errors
///
/// [`CommandError::Store`] when the store cannot be opened.
#[tauri::command]
#[specta::specta]
fn source_status(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<SourceStatus>> {
    let (address, _) = state.current_device();
    state.with_database(|database| queries::source_statuses(database, &address))
}

/* ------------------------------------------------------------------- health */

/// One day's headline numbers.
///
/// # Errors
///
/// [`CommandError`] for a malformed date or a store/cache failure.
#[tauri::command]
#[specta::specta]
fn day_summary(state: State<'_, Arc<AppState>>, date: String) -> CommandResult<DaySummary> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| queries::day_summary(database, &cache, &address, &date))
}

/// One day at minute resolution for the Day details screen.
///
/// # Errors
///
/// [`CommandError`] for a malformed date or a store/cache failure.
#[tauri::command]
#[specta::specta]
fn day_detail(state: State<'_, Arc<AppState>>, date: String) -> CommandResult<DayDetail> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| queries::day_detail(database, &cache, &address, &date))
}

/// One value per day for the trends window.
///
/// # Errors
///
/// [`CommandError`] for a malformed date or a store/cache failure.
#[tauri::command]
#[specta::specta]
fn daily_metrics(
    state: State<'_, Arc<AppState>>,
    from: String,
    to: String,
) -> CommandResult<Vec<DayMetric>> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| queries::daily_metrics(database, &cache, &address, &from, &to))
}

/// The last nights, newest first.
///
/// # Errors
///
/// [`CommandError`] for a store/cache failure.
#[tauri::command]
#[specta::specta]
fn sleep_nights(state: State<'_, Arc<AppState>>, limit: u32) -> CommandResult<Vec<SleepNight>> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    state.with_database(|database| queries::sleep_nights(database, &cache, &address, limit))
}

/// One night.
///
/// # Errors
///
/// [`CommandError::SleepNightNotFound`] when the watch has no record for that date.
#[tauri::command]
#[specta::specta]
fn sleep_night(state: State<'_, Arc<AppState>>, date: String) -> CommandResult<SleepNight> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| queries::sleep_night(database, &cache, &address, &date))
}

/// The workouts in the store, newest first.
///
/// # Errors
///
/// [`CommandError`] for a cache or store failure.
#[tauri::command]
#[specta::specta]
fn workouts(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<WorkoutSummary>> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| queries::workouts_durable(database, &cache, &address))
}

/// One workout's summary, samples, route and derived baselines.
///
/// # Errors
///
/// [`CommandError`] for a cache or store failure.
#[tauri::command]
#[specta::specta]
fn workout(state: State<'_, Arc<AppState>>, id: String) -> CommandResult<WorkoutDetailPayload> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| queries::workout_detail(database, &cache, &address, &id))
}

/// Saves one stored workout as GPX or TCX in HuaBridge's private exports folder.
///
/// The command builds the path itself; the caller names a workout and a format, never a folder.
/// GPX refuses a workout without GPS points. TCX also handles an indoor workout, with time,
/// laps and heart rate where the watch recorded them.
///
/// # Errors
///
/// [`CommandError::Export`] for an unknown workout, an unusable route or timestamp, or a file that
/// cannot be written, and [`CommandError::Store`] for a store failure.
#[tauri::command]
#[specta::specta]
fn export_workout(
    state: State<'_, Arc<AppState>>,
    id: String,
    format: ExportFormat,
) -> CommandResult<ExportFile> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    let number = id
        .parse::<i64>()
        .map_err(|_| CommandError::Export("That workout id is not a number.".to_owned()))?;
    state.with_database(|database| {
        persist::ensure_durable_documents(database, &cache, &address)?;
        let detail = database.workout_detail(&address, number)?.ok_or_else(|| {
            CommandError::Export("That workout is no longer in the local store.".to_owned())
        })?;
        let contents = match format {
            ExportFormat::Gpx => workout_gpx_from_store(database, &address, number),
            ExportFormat::Tcx => workout_tcx_from_store(database, &address, number),
        }
        .map_err(export_error)?;
        let file_name = workout_export_name(&detail.summary, number, format);
        let path = export_directory(database).join(&file_name);
        huabridge_store::export::write_file(&path, &contents).map_err(export_error)?;
        Ok(ExportFile {
            path: path.to_string_lossy().into_owned(),
            file_name,
            byte_count: u64::try_from(contents.len()).unwrap_or(u64::MAX),
        })
    })
}

/// Saves the selected Trends date range as a daily CSV in HuaBridge's private exports folder.
///
/// The rows come from the same `daily_metrics` query the Trends screen reads, for the inclusive
/// `from`/`to` days the caller names. Missing measurements stay empty cells; the header carries
/// every unit.
///
/// # Errors
///
/// [`CommandError::BadDate`] for a malformed date, [`CommandError::Export`] when the file cannot
/// be written, and [`CommandError::Store`] for a store failure.
#[tauri::command]
#[specta::specta]
fn export_daily_metrics(
    state: State<'_, Arc<AppState>>,
    from: String,
    to: String,
) -> CommandResult<ExportFile> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| {
        let days = queries::daily_metrics(database, &cache, &address, &from, &to)?;
        let contents = daily_metric_csv(&daily_export_rows(days));
        let file_name = daily_export_name(&from, &to);
        let path = export_directory(database).join(&file_name);
        huabridge_store::export::write_file(&path, &contents).map_err(export_error)?;
        Ok(ExportFile {
            path: path.to_string_lossy().into_owned(),
            file_name,
            byte_count: u64::try_from(contents.len()).unwrap_or(u64::MAX),
        })
    })
}

/// Reveals HuaBridge's private exports folder in the system file manager.
///
/// The command takes no path: the folder is always the one the export commands write.
///
/// # Errors
///
/// [`CommandError::Export`] when the folder cannot be created or opened.
#[tauri::command]
#[specta::specta]
fn reveal_exports(state: State<'_, Arc<AppState>>) -> CommandResult<()> {
    state.with_database(|database| {
        let directory = export_directory(database);
        std::fs::create_dir_all(&directory).map_err(|_| {
            CommandError::Export("The exports folder could not be created.".to_owned())
        })?;
        reveal_folder(&directory)
    })
}

/// The exports folder under the store's private data directory.
fn export_directory(database: &huabridge_store::schema::Database) -> std::path::PathBuf {
    database.data_dir().join("exports")
}

/// `<date>-<kind>-<number>.<extension>`, built only from stored values.
fn workout_export_name(
    workout: &huabridge_proto::codec::workout::WorkoutSummary,
    number: i64,
    format: ExportFormat,
) -> String {
    let date = workout
        .start
        .map_or_else(|| "unknown-date".to_owned(), time::local_date);
    let kind = workout
        .type_name
        .as_deref()
        .map(export_slug)
        .filter(|slug| !slug.is_empty())
        .unwrap_or_else(|| "workout".to_owned());
    let extension = match format {
        ExportFormat::Gpx => "gpx",
        ExportFormat::Tcx => "tcx",
    };
    format!("{date}-{kind}-{number}.{extension}")
}

/// `huabridge-daily-<from>-to-<to>.csv`, with the parsed dates as its only inputs.
fn daily_export_name(from: &str, to: &str) -> String {
    format!("huabridge-daily-{from}-to-{to}.csv")
}

/// Turns the Trends rows into CSV rows without turning a missing measure into a zero.
fn daily_export_rows(days: Vec<DayMetric>) -> Vec<DailyMetricRow> {
    days.into_iter()
        .map(|day| DailyMetricRow {
            date: day.date,
            steps: day.steps_recorded.then_some(day.steps),
            calories: day.kcal_recorded.then_some(day.kcal),
            distance_meters: day.distance_recorded.then_some(day.distance_meters),
            heart_rate_average: day.heart_rate_avg,
            resting_heart_rate: day.resting_heart_rate,
            stress_average: day.stress_avg,
            spo2_average: day.spo2_avg,
            sleep_score: day.sleep_score,
        })
        .collect()
}

/// Keeps a stored label from becoming a path or an empty file stem.
fn export_slug(text: &str) -> String {
    let mut slug = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if matches!(character, '-' | '_') {
            slug.push(character);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

/// A message that does not repeat coordinates, timestamps or a filesystem path.
fn export_error(error: ExportError) -> CommandError {
    match error {
        ExportError::WorkoutNotFound(_) => {
            CommandError::Export("That workout is no longer in the local store.".to_owned())
        }
        ExportError::NoGps(_) => CommandError::Export(
            "This workout has no usable GPS track, so GPX was not written.".to_owned(),
        ),
        ExportError::TcxUnavailable { issue, .. } => {
            CommandError::Export(format!("TCX was not written because {}.", issue.reason()))
        }
        ExportError::InvalidCoordinate(_) => CommandError::Export(
            "The stored route has a point the file format cannot place.".to_owned(),
        ),
        ExportError::InvalidTimestamp(_) => CommandError::Export(
            "The stored workout has a time the file format cannot represent.".to_owned(),
        ),
        ExportError::Io { .. } => CommandError::Export(
            "The file could not be written to HuaBridge's exports folder.".to_owned(),
        ),
        ExportError::Store(message) => CommandError::Store(message),
    }
}

#[cfg(target_os = "macos")]
fn reveal_folder(path: &std::path::Path) -> CommandResult<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(path)
        .status()
        .map_err(|_| CommandError::Export("The exports folder could not be opened.".to_owned()))?;
    if status.success() {
        Ok(())
    } else {
        Err(CommandError::Export(
            "The exports folder could not be opened.".to_owned(),
        ))
    }
}

#[cfg(not(target_os = "macos"))]
fn reveal_folder(_path: &std::path::Path) -> CommandResult<()> {
    Err(CommandError::Export(
        "Opening the exports folder is only wired on macOS in this build.".to_owned(),
    ))
}

/* ------------------------------------------------------------------- watch */

/// The device screen's and watch-settings screen's data.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first device sync.
#[tauri::command]
#[specta::specta]
fn device_info(state: State<'_, Arc<AppState>>) -> CommandResult<DeviceInfo> {
    let (address, name) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| queries::device_info(database, &cache, &address, &name))
}

/// The capability screen's report.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first capability read.
#[tauri::command]
#[specta::specta]
fn capabilities(state: State<'_, Arc<AppState>>) -> CommandResult<CapabilityReport> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    queries::capability_report(&cache)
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
fn music(state: State<'_, Arc<AppState>>) -> CommandResult<MusicLibrary> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    queries::music_library(&cache)
}

/// Whether a watch write may start: the simulator needs no confirmation, a real watch does.
#[must_use]
fn watch_write_confirmed(demo: bool, confirmed: bool) -> bool {
    demo || confirmed
}

/// Whether alarm editing may reach a real watch.
///
/// The simulator is available immediately; live editing waits for the hardware verification
/// described in `docs/data/other.md`. There is no environment switch: flipping the session constant
/// is a deliberate code change after that run.
#[must_use]
fn live_alarm_edit_allowed(demo: bool) -> bool {
    demo || huabridge_session::areas::alarms::LIVE_ALARM_EDIT_VERIFIED
}

/// Message when the music area has never been read, so the local check has no capabilities.
pub use huabridge_session::music_upload::MUSIC_NOT_READ;

/// The capability values the shared pre-upload check needs, from the cached music library.
///
/// The check itself lives in `huabridge_session::music_upload::upload_problem` so the CLI, this
/// command and the screen's TypeScript copy give the same answer.
#[must_use]
fn upload_capabilities(
    library: &MusicLibrary,
) -> huabridge_session::music_upload::UploadCapabilities {
    huabridge_session::music_upload::UploadCapabilities {
        synced: library.synced,
        formats: library.formats.clone(),
        available_space_mb: library
            .available_space_mb
            .and_then(|value| u64::try_from(value).ok()),
        max_tracks: library
            .max_tracks
            .and_then(|value| u64::try_from(value).ok()),
        track_count: u64::try_from(library.tracks.len()).unwrap_or(u64::MAX),
    }
}

/// The local pre-upload check performed before a transfer opens.
///
/// The free-space check is this
/// port's own addition: `25/04` tag `02` is megabytes (`music_huawei_device_info`,
/// "Watch storage: %2$d MB"), so the comparison scales it to bytes.
#[must_use]
fn music_upload_problem(file_name: &str, file_size: u64, library: &MusicLibrary) -> Option<String> {
    huabridge_session::music_upload::upload_problem(
        file_name,
        file_size,
        &upload_capabilities(library),
    )
}

/// Uploads one music file to the watch, or to the simulator in demo mode.
///
/// The webview has no native file-dialog plugin in this app, so the screen passes the selected
/// file's bytes rather than a path. `title` and `artist` fall back to the file stem and
/// "Unknown artist", which is the fallback when a file has no tags.
///
/// A real watch needs `confirmed` from the screen's "This writes to your watch" dialog. Demo mode
/// targets the in-process simulator and needs no confirmation. This command is never run against a
/// live watch by the offline gate.
///
/// # Errors
///
/// [`CommandError::UploadConfirmationRequired`] for an unconfirmed live upload,
/// [`CommandError::SyncAlreadyRunning`] or [`CommandError::UploadAlreadyRunning`] when the watch is
/// already busy, [`CommandError::UnknownDevice`] when no watch is selected, a session error, or the
/// upload's own failure.
#[tauri::command]
#[specta::specta]
#[expect(
    clippy::too_many_arguments,
    reason = "the command mirrors the upload request fields"
)]
async fn upload_music(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    file_name: String,
    data: Vec<u8>,
    title: Option<String>,
    artist: Option<String>,
    confirmed: bool,
    experimental_confirmed: bool,
) -> CommandResult<MusicUploadResult> {
    let demo = state.is_demo();
    if !watch_write_confirmed(demo, confirmed) {
        return Err(CommandError::UploadConfirmationRequired);
    }
    let file_name = file_name.trim().to_owned();
    if file_name.is_empty() {
        return Err(CommandError::Upload("the file name is empty".to_owned()));
    }
    let title = title
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            file_name
                .rsplit_once('.')
                .map_or_else(|| file_name.clone(), |(stem, _)| stem.to_owned())
        });
    let artist = artist
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "Unknown artist".to_owned());
    let state = shared(&state);
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    state.require_write_support(experimental_confirmed)?;
    let cache = state.cache(&address)?;
    let library = queries::music_library(&cache)?;
    if let Some(problem) = music_upload_problem(
        &file_name,
        u64::try_from(data.len()).unwrap_or(u64::MAX),
        &library,
    ) {
        return Err(CommandError::Upload(problem));
    }
    // A sync or another upload that already owns the watch blocks this one before a Bluetooth
    // connection opens. The lease releases the slot on every return path, including a failed
    // connect and a refused file.
    let _operation = state.begin_upload()?;
    perform_music_upload(
        state,
        app,
        file_name,
        data,
        title,
        artist,
        experimental_confirmed,
    )
    .await
}

/// The shared upload body, run while the caller holds the watch-operation lease.
///
/// The Files command and the Pocket Casts command both end here, so the wire sequence, trace lines,
/// progress events and result are identical. Callers have already checked the format, size and
/// track limit and confirmed a live write.
async fn perform_music_upload(
    state: Arc<AppState>,
    app: AppHandle,
    file_name: String,
    data: Vec<u8>,
    title: String,
    artist: String,
    experimental_confirmed: bool,
) -> CommandResult<MusicUploadResult> {
    // Every provider path ends here, so the support-tier gate covers all of them.
    state.require_write_support(experimental_confirmed)?;
    let (address, _) = state.current_device();
    let total = u32::try_from(data.len())
        .map_err(|_| CommandError::Upload("the file is larger than 4 GiB".to_owned()))?;
    let profile_name = state.profile_name_for(&address);
    let setup = state.session_setup(&address, &profile_name)?;
    // The upload reports into the Diagnostics trace ring like a sync does: one line for the
    // session, one per connect stage, one per progress event and one for the failure or finish.
    let trace = TraceEmitter::new(
        Arc::clone(&state),
        Arc::new(AppObserver { app: app.clone() }),
    );
    trace.event("music", "upload session requested");
    // Profile-driven pacing: the verified Fit 4 has no limit, so this is the old live behaviour;
    // a model whose profile documents a connection limit gets it as the per-connection budget.
    let options = huabridge_session::music_upload::UploadOptions::for_profile(&setup.profile);
    let mut opener = WatchOpener::new(setup);
    let session = match opener.open_upload().await {
        Ok(session) => session,
        Err(error) => {
            if opener.take_credential_rejected() {
                state.mark_credential_rejected(&address);
            }
            trace.event("music", "the upload session could not be opened");
            return Err(error.into());
        }
    };
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Music.name(), &line.event);
    }
    let metadata = huabridge_session::music_upload::MusicUploadMetadata {
        file_name: file_name.clone(),
        title: title.clone(),
        artist: artist.clone(),
    };
    let max_connections = options.max_connections;
    let mut progress = |event: huabridge_session::music_upload::UploadProgress| {
        let transfer = event.transfer();
        trace.event(
            "music",
            format!(
                "connection {} of {} · {} {} ({:.1} KB/s)",
                event.connection,
                max_connections,
                event.stage.as_str(),
                transfer,
                transfer.kibibytes_per_second()
            ),
        );
        let sent = u32::try_from(event.sent).unwrap_or(u32::MAX);
        let elapsed_ms = u32::try_from(event.elapsed.as_millis()).unwrap_or(u32::MAX);
        let _ = MusicUploadProgress {
            stage: event.stage.as_str().to_owned(),
            sent,
            total,
            elapsed_ms,
            connection: event.connection,
            max_connections,
            fraction: if total == 0 {
                1.0
            } else {
                f64::from(sent) / f64::from(total)
            },
        }
        .emit(&app);
    };
    let mut sessions = OpenerUpload::new(&mut opener, session);
    let uploaded = huabridge_session::music_upload::upload_music(
        &mut sessions,
        &options,
        &data,
        &metadata,
        &mut progress,
    )
    .await;
    let outcome = match uploaded {
        Ok(outcome) => outcome,
        Err(error) => {
            trace.event("music", format!("upload failed: {error}"));
            if opener.take_credential_rejected() {
                state.mark_credential_rejected(&address);
            }
            return Err(CommandError::Upload(error.description()));
        }
    };
    sessions.session().close().await;
    drop(sessions);
    // A completed transfer proves the saved credential still works; clear a marker a previous
    // sync or upload left for this watch.
    state.mark_credential_accepted(&address);
    // A reconnect opened its own session and collected its own connect lines.
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Music.name(), &line.event);
    }
    trace.event(
        "music",
        format!(
            "upload complete: {} bytes in {} connection(s){}{}",
            outcome.bytes_sent,
            outcome.connections,
            if outcome.restarted {
                ", restarted from zero"
            } else {
                ""
            },
            if outcome.metadata_sent {
                ""
            } else {
                ", the watch did not ask for the title and artist"
            }
        ),
    );
    Ok(MusicUploadResult {
        file_name: outcome.file_name,
        title: outcome.title,
        artist: outcome.artist,
        file_id: u32::from(outcome.file_id),
        song_index: outcome.song_index.map(u32::from),
        metadata_sent: outcome.metadata_sent,
        watch_file_name: outcome.watch_file_name,
        bytes_sent: u32::try_from(outcome.bytes_sent).unwrap_or(u32::MAX),
    })
}

/* ---------------------------------------------------------------- providers */

/// Parses the provider id at the command boundary.
fn provider_kind(provider: &str) -> CommandResult<ProviderKind> {
    ProviderKind::parse(provider).map_err(CommandError::from)
}

/// The provider's account state. This makes no request.
///
/// # Errors
///
/// An unknown provider id, or the token file failing to read.
#[tauri::command]
#[specta::specta]
fn provider_status(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<ProviderStatus> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::status());
    }
    Ok(providers.status()?)
}

/// Records the one-time network notice and returns the new account state.
///
/// # Errors
///
/// An unknown provider id, or the token file failing to write.
#[tauri::command]
#[specta::specta]
fn provider_accept_notice(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<ProviderStatus> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::status());
    }
    Ok(providers.accept_notice()?)
}

/// Signs in to Pocket Casts and stores only the returned token.
///
/// The e-mail and password are consumed by this call and are never stored, returned or traced.
/// Demo mode refuses: its synthetic episodes need no account.
///
/// # Errors
///
/// [`CommandError::ProviderConsentRequired`] before the notice,
/// [`CommandError::Provider`] for a refused credential (including a Google/Apple-only account), a
/// network failure, or the token file failing to write.
#[tauri::command]
#[specta::specta]
async fn pocketcasts_sign_in(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    email: String,
    password: String,
) -> CommandResult<ProviderStatus> {
    if state.is_demo() {
        return Err(providers::ProviderError::DemoSignIn.into());
    }
    Ok(providers.sign_in(&email, &password).await?)
}

/// Signs out of a provider, keeping its one-time network consent.
///
/// # Errors
///
/// An unknown provider id, or the token file failing to write.
#[tauri::command]
#[specta::specta]
fn provider_sign_out(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<ProviderStatus> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::status());
    }
    Ok(providers.sign_out()?)
}

/// The subscribed podcasts as provider rows.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (which is cleared), or a network
/// or parse failure.
#[tauri::command]
#[specta::specta]
async fn provider_subscriptions(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::subscriptions());
    }
    Ok(providers.subscriptions().await?)
}

/// One podcast's episodes.
///
/// # Errors
///
/// An unknown provider id, no consent, or a network/parse failure.
#[tauri::command]
#[specta::specta]
async fn provider_podcast_episodes(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
    podcast_id: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::podcast_episodes(&podcast_id));
    }
    Ok(providers.podcast_episodes(&podcast_id).await?)
}

/// New episodes from the subscriptions.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), or a network failure.
#[tauri::command]
#[specta::specta]
async fn provider_new_releases(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::new_releases());
    }
    Ok(providers.new_releases().await?)
}

/// The Up Next queue.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), or a network failure.
#[tauri::command]
#[specta::specta]
async fn provider_up_next(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::up_next());
    }
    Ok(providers.up_next().await?)
}

/// The account's manual and smart playlists.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), or a network failure.
#[tauri::command]
#[specta::specta]
async fn provider_playlists(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
) -> CommandResult<Vec<ProviderPlaylist>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::playlists());
    }
    Ok(providers.playlists().await?)
}

/// One playlist's episodes, with a smart playlist's rules applied.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), a network failure, or
/// a playlist id that is no longer in the account.
#[tauri::command]
#[specta::specta]
async fn provider_playlist_episodes(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
    playlist_id: String,
) -> CommandResult<Vec<ProviderItem>> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(provider_demo::playlist_episodes(&playlist_id));
    }
    Ok(providers.playlist_episodes(&playlist_id).await?)
}

/// Archives or restores episodes in the user's Pocket Casts account.
///
/// The watch is not touched. Demo mode answers without a request; the mock data source removes
/// the episodes from its own lists.
///
/// # Errors
///
/// An unknown provider id, no consent/sign-in, an expired token (cleared), a network failure, or a
/// selection missing its podcast id.
#[tauri::command]
#[specta::specta]
async fn provider_archive_episodes(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    provider: String,
    items: Vec<ProviderArchiveItem>,
    archive: bool,
) -> CommandResult<()> {
    provider_kind(&provider)?;
    if state.is_demo() {
        return Ok(());
    }
    providers.archive_episodes(&items, archive).await?;
    Ok(())
}

/// Downloads one episode, then uploads it through the ordinary watch music path.
///
/// The watch-operation lease is claimed **before** the download, so a sync cannot start while the
/// episode is still arriving and the later upload can never overlap one. The temporary file lives
/// under the app's data directory and is deleted on every return path by [`TempDownload`].
///
/// The download is capped at the smaller of the watch's reported free space and
/// [`providers::MAX_PROVIDER_DOWNLOAD_BYTES`]. The format is checked against the cached `25/04`
/// bitmap before any request, and again with the real size after the download.
///
/// Demo mode makes no request and uploads a generated one-second silence WAV to the simulator.
///
/// # Errors
///
/// [`CommandError::UploadConfirmationRequired`] for an unconfirmed live upload,
/// [`CommandError::ProviderConsentRequired`] before the notice, [`CommandError::ProviderAuth`] for
/// an expired token, a size/format/space refusal, a download failure, an occupied watch slot, or
/// the upload's own failure.
#[tauri::command]
#[specta::specta]
async fn upload_provider_episode(
    state: State<'_, Arc<AppState>>,
    providers: State<'_, Arc<Providers>>,
    app: AppHandle,
    request: ProviderUploadRequest,
) -> CommandResult<MusicUploadResult> {
    let kind = provider_kind(&request.provider)?;
    let demo = state.is_demo();
    if !watch_write_confirmed(demo, request.confirmed) {
        return Err(CommandError::UploadConfirmationRequired);
    }
    let title = request.title.trim();
    let title = if title.is_empty() { "Episode" } else { title }.to_owned();
    let artist = request.artist.trim();
    let artist = if artist.is_empty() {
        "Unknown podcast".to_owned()
    } else {
        artist.to_owned()
    };
    let state = shared(&state);
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    state.require_write_support(request.experimental_confirmed)?;
    let cache = state.cache(&address)?;
    let library = queries::music_library(&cache)?;
    let format = if let Some(declared) = request
        .expected_format
        .as_deref()
        .filter(|format| !format.trim().is_empty())
    {
        extension_from(Some(declared), &request.url).ok_or_else(|| {
            CommandError::Provider(
                "This episode does not name an audio format the watch can check.".to_owned(),
            )
        })?
    } else {
        extension_from(None, &request.url).ok_or_else(|| {
            CommandError::Provider(
                "This episode does not name an audio format the watch can check.".to_owned(),
            )
        })?
    };
    let file_name = episode_file_name(&artist, &title, &format);
    if let Some(problem) = music_upload_problem(&file_name, 0, &library) {
        return Err(CommandError::Upload(problem));
    }

    if demo {
        let payload = provider_demo::audio_payload();
        if let Some(problem) = music_upload_problem(
            &file_name,
            u64::try_from(payload.len()).unwrap_or(u64::MAX),
            &library,
        ) {
            return Err(CommandError::Upload(problem));
        }
        let _operation = state.begin_upload()?;
        return perform_music_upload(
            state,
            app,
            file_name,
            payload,
            title,
            artist,
            request.experimental_confirmed,
        )
        .await;
    }

    providers.ensure_consent()?;
    if !providers.signed_in()? {
        return Err(providers::ProviderError::SignInRequired.into());
    }
    let cap = download::download_cap(library.available_space_mb);
    if let Some(expected) = request.expected_size_bytes
        && u64::from(expected) > cap
    {
        return Err(
            providers::ProviderError::Download(download::DownloadError::TooLarge { limit: cap })
                .into(),
        );
    }
    let cache_root =
        state.with_database(|database| Ok(database.data_dir().join(DOWNLOAD_DIRECTORY)))?;
    let path = temporary_episode_path(&cache_root, &format)?;

    // The lease is claimed before the first publisher byte: a sync that starts mid-download would
    // otherwise race this upload for the watch's single operation slot.
    let _operation = state.begin_upload()?;
    let guard = TempDownload::new(path);
    let progress_provider = kind.id().to_owned();
    let progress_episode = request.episode_id.clone();
    let progress_app = app.clone();
    let mut emitted = 0_u64;
    let received = providers
        .download_episode(&request.url, guard.path(), cap, |received, total| {
            // One event per 64 KiB keeps the webview work proportional to the file, not to the
            // socket's chunking; the last chunk always goes out.
            if received.saturating_sub(emitted) < 64 * 1024 && total != Some(received) {
                return;
            }
            emitted = received;
            let _ = ProviderDownloadProgress {
                provider: progress_provider.clone(),
                episode_id: progress_episode.clone(),
                received: u32::try_from(received).unwrap_or(u32::MAX),
                total: total.and_then(|total| u32::try_from(total).ok()),
                fraction: total
                    .filter(|total| *total > 0)
                    .map_or(0.0, |total| received as f64 / total as f64),
            }
            .emit(&progress_app);
        })
        .await?;

    if let Some(problem) = music_upload_problem(&file_name, received, &library) {
        return Err(CommandError::Upload(problem));
    }
    let data = std::fs::read(guard.path()).map_err(|_| {
        CommandError::Provider(
            "The downloaded episode could not be read back on this Mac.".to_owned(),
        )
    })?;
    drop(guard);
    perform_music_upload(
        state,
        app,
        file_name,
        data,
        title,
        artist,
        request.experimental_confirmed,
    )
    .await
}

/* ------------------------------------------------------------------ youtube */

/// The YouTube service for the current app data directory and demo mode.
///
/// The demo workspace has its own data directory, so the service is built per command instead of
/// once at startup. Only the notice file and the process-wide download slot outlive a command.
fn youtube_for(state: &Arc<AppState>) -> CommandResult<Youtube> {
    let (library_root, cache_root) = state.with_database(|database| {
        let root = database.data_dir();
        Ok((
            root.join(providers::youtube::LIBRARY_DIRECTORY),
            root.join(providers::youtube::DOWNLOAD_CACHE_DIRECTORY),
        ))
    })?;
    Ok(Youtube::new(
        library_root,
        cache_root,
        providers::store::ProviderStore::default_youtube(),
        state.is_demo(),
    ))
}

/// Tool discovery and the one-time notice state. Makes no request and starts no process.
///
/// # Errors
///
/// [`CommandError::Youtube`] when the notice file cannot be read.
#[tauri::command]
#[specta::specta]
fn youtube_tool_status(state: State<'_, Arc<AppState>>) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(youtube_for(&state)?.status()?)
}

/// Records the one-time YouTube notice and returns the new tool status.
///
/// The notice names YouTube as a third party, says that downloading may be against YouTube's terms
/// of service and that the user is responsible for having the right to the content. The backend
/// refuses every YouTube read and download until it is stored, so a UI mistake is not enough.
///
/// # Errors
///
/// [`CommandError::Youtube`] when the notice file cannot be written.
#[tauri::command]
#[specta::specta]
fn youtube_accept_notice(state: State<'_, Arc<AppState>>) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(youtube_for(&state)?.accept_notice()?)
}

/// Reads one public YouTube playlist, mix or video with the user's own `yt-dlp`.
///
/// The URL is validated and never passed to the process; the runner receives a canonical URL built
/// from the validated playlist, mix or video id. Demo mode answers from the synthetic fixture and
/// starts no process.
///
/// # Errors
///
/// [`CommandError::YoutubeInvalidUrl`] for a link that is not an allow-listed public playlist, mix
/// or video,
/// [`CommandError::YoutubeNoticeRequired`] before the notice,
/// [`CommandError::YoutubeToolMissing`] when `yt-dlp` or `ffmpeg` is missing, and
/// [`CommandError::Youtube`] for a process or parse failure.
#[tauri::command]
#[specta::specta]
async fn youtube_resolve_playlist(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> CommandResult<YoutubePlaylist> {
    let state = shared(&state);
    Ok(youtube_for(&state)?.resolve_playlist(&url).await?)
}

/// Downloads the checked videos into the app-local library, emitting progress per video.
///
/// The command returns when the batch is over, with one result per requested id. It does not touch
/// the watch: a later `upload_library_track` sends the finished files. Only one batch may run; a
/// second is refused until the first finishes or `youtube_cancel_download` stops it.
///
/// # Errors
///
/// [`CommandError::YoutubeNoticeRequired`], [`CommandError::YoutubeToolMissing`], the download's
/// own [`CommandError::Youtube`] failures, or the busy refusal when a batch is already running.
#[tauri::command]
#[specta::specta]
async fn youtube_download(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    downloads: State<'_, Arc<YoutubeDownloads>>,
    request: YoutubeDownloadRequest,
) -> CommandResult<YoutubeDownloadResult> {
    let state = shared(&state);
    let youtube = youtube_for(&state)?;
    let control = Arc::clone(downloads.inner());
    let _guard = control.begin()?;
    let result = youtube
        .download(
            &request,
            &control,
            &mut |progress: YoutubeDownloadProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?;
    Ok(result)
}

/// Asks the running download batch to stop.
///
/// # Errors
///
/// Never; a batch that already finished is a no-op.
#[tauri::command]
#[specta::specta]
fn youtube_cancel_download(downloads: State<'_, Arc<YoutubeDownloads>>) -> CommandResult<()> {
    downloads.cancel();
    Ok(())
}

/* ------------------------------------------------------------------ spotify */

/// The Spotify service for the current app data directory and demo mode.
///
/// It shares the app-local music library with the YouTube source; only the cache directory and the
/// notice file are its own.
fn spotify_for(state: &Arc<AppState>) -> CommandResult<Spotify> {
    let (library_root, cache_root) = state.with_database(|database| {
        let root = database.data_dir();
        Ok((
            root.join(providers::youtube::LIBRARY_DIRECTORY),
            root.join(providers::spotify::SPOTIFY_CACHE_DIRECTORY),
        ))
    })?;
    Ok(Spotify::new(
        library_root,
        cache_root,
        providers::store::ProviderStore::default_spotify(),
        state.is_demo(),
    ))
}

/// Tool discovery and the one-time Spotify notice state. Makes no request and starts no process.
///
/// # Errors
///
/// [`CommandError::Spotify`] when the notice file cannot be read.
#[tauri::command]
#[specta::specta]
fn spotify_tool_status(state: State<'_, Arc<AppState>>) -> CommandResult<SpotifyToolStatus> {
    let state = shared(&state);
    Ok(spotify_for(&state)?.status()?)
}

/// Records the one-time Spotify notice and returns the new tool status.
///
/// The notice names spotDL, Spotify and YouTube, says that the audio comes from YouTube, that
/// matches can be wrong, and that the user is responsible for having the right to the content. The
/// backend refuses every resolve and download until the flag is stored.
///
/// # Errors
///
/// [`CommandError::Spotify`] when the notice file cannot be written.
#[tauri::command]
#[specta::specta]
fn spotify_accept_notice(state: State<'_, Arc<AppState>>) -> CommandResult<SpotifyToolStatus> {
    let state = shared(&state);
    Ok(spotify_for(&state)?.accept_notice()?)
}

/// Resolves one public Spotify playlist, album or track link with the user's own `spotdl`.
///
/// The link is validated and never passed to the process; spotDL receives a URL rebuilt from the
/// id. While spotDL reads the list, `spotify-resolve-progress` carries its phase and the matched /
/// total song counts; the parser drops every song name, artist and URL. Each match is then probed
/// with `yt-dlp -J` for its YouTube title and duration so the panel can show a duration mismatch.
/// Only one link resolves at a time; `spotify_cancel_resolve` kills the running spotDL process
/// group and the resolve returns [`CommandError::SpotifyCancelled`]. Demo mode answers from the
/// synthetic fixture and starts no process.
///
/// # Errors
///
/// [`CommandError::SpotifyInvalidUrl`] for a refused link, [`CommandError::SpotifyNoticeRequired`]
/// before the notice, [`CommandError::SpotifyToolMissing`] when `spotdl`, `yt-dlp` or `ffmpeg` is
/// missing, [`CommandError::Spotify`] for a process or parse failure, and
/// [`CommandError::SpotifyCancelled`] when the user stopped the read.
#[tauri::command]
#[specta::specta]
async fn spotify_resolve(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    resolves: State<'_, Arc<SpotifyResolves>>,
    url: String,
) -> CommandResult<SpotifyResolveResult> {
    let state = shared(&state);
    let control = Arc::clone(resolves.inner());
    let guard = control.begin()?;
    Ok(spotify_for(&state)?
        .resolve(
            &url,
            guard.control(),
            &mut |progress: SpotifyResolveProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?)
}

/// Asks the running Spotify read to stop.
///
/// It sets the resolve's cancellation flag and kills the spotDL child's process group, so spotDL's
/// own children stop with it. Its temporary save file and private environment are removed by the
/// resolver's guards. A read that already finished is a no-op.
///
/// # Errors
///
/// Never.
#[tauri::command]
#[specta::specta]
fn spotify_cancel_resolve(resolves: State<'_, Arc<SpotifyResolves>>) -> CommandResult<()> {
    resolves.cancel();
    Ok(())
}

/// Downloads the checked Spotify rows through the existing YouTube runner.
///
/// Progress arrives on the existing `youtube-download-progress` event, keyed by the matched YouTube
/// video id. The command returns one result per requested Spotify row. Only one batch may run across
/// both sources; `youtube_cancel_download` stops either.
///
/// # Errors
///
/// [`CommandError::SpotifyNoticeRequired`], [`CommandError::SpotifyToolMissing`], the download's own
/// [`CommandError::Spotify`] failures, or the busy refusal when a batch is already running.
#[tauri::command]
#[specta::specta]
async fn spotify_download(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    downloads: State<'_, Arc<YoutubeDownloads>>,
    request: SpotifyDownloadRequest,
) -> CommandResult<SpotifyDownloadResult> {
    let state = shared(&state);
    let spotify = spotify_for(&state)?;
    let control = Arc::clone(downloads.inner());
    let _guard = control.begin().map_err(|_| {
        CommandError::Spotify(
            "A download is already running. Wait for it to finish or cancel it.".to_owned(),
        )
    })?;
    let result = spotify
        .download(
            &request,
            &control,
            &mut |progress: YoutubeDownloadProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?;
    Ok(result)
}

/* ------------------------------------------------------------ apple music */

/// The Apple Music service for the current app data directory and demo mode.
///
/// It shares the app-local music library with the YouTube and Spotify sources; only the cache
/// directory and the notice file are its own.
fn apple_music_for(state: &Arc<AppState>) -> CommandResult<AppleMusic> {
    let (library_root, cache_root) = state.with_database(|database| {
        let root = database.data_dir();
        Ok((
            root.join(providers::youtube::LIBRARY_DIRECTORY),
            root.join(providers::apple_music::APPLE_MUSIC_CACHE_DIRECTORY),
        ))
    })?;
    Ok(AppleMusic::new(
        library_root,
        cache_root,
        providers::apple_music::notice_store(),
        state.is_demo(),
    ))
}

/// Tool discovery and the one-time Apple Music notice state. Makes no request and starts no
/// process. The shape is the YouTube source's: both sources need `yt-dlp` and `ffmpeg`.
///
/// # Errors
///
/// [`CommandError::Provider`] when the notice file cannot be read.
#[tauri::command]
#[specta::specta]
fn apple_music_tool_status(state: State<'_, Arc<AppState>>) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(apple_music_for(&state)?.status()?)
}

/// Records the one-time Apple Music notice and returns the new tool status.
///
/// The notice names Apple Music, YouTube and the user's own `yt-dlp`, says the audio comes from
/// YouTube, that matches can be wrong, that subscription downloads are DRM-protected and out of
/// scope, and that the user is responsible for having the right to the content. The backend
/// refuses every read and download until the flag is stored.
///
/// # Errors
///
/// [`CommandError::Provider`] when the notice file cannot be written.
#[tauri::command]
#[specta::specta]
fn apple_music_accept_notice(state: State<'_, Arc<AppState>>) -> CommandResult<YoutubeToolStatus> {
    let state = shared(&state);
    Ok(apple_music_for(&state)?.accept_notice()?)
}

/// Reads one public Apple Music playlist or album page and matches each track on YouTube.
///
/// The link is validated and never passed to a process; the page request uses the canonical URL
/// rebuilt from the validated storefront, kind, slug and id. The page's schema.org document is read
/// first, with the web player's serialized data as the fallback. Each track becomes one metadata
/// search (`ytsearch5:<artist> - <title>`) four at a time; `apple-music-resolve-progress` carries
/// phases and counts only. Demo mode answers from the synthetic fixture and starts no process.
///
/// # Errors
///
/// [`CommandError::Provider`] for a refused link, a missing notice or tool, a request or parse
/// failure, or a page with no tracks.
#[tauri::command]
#[specta::specta]
async fn apple_music_resolve(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    url: String,
) -> CommandResult<AppleMusicResolveResult> {
    let state = shared(&state);
    Ok(apple_music_for(&state)?
        .resolve(&url, &mut |progress: AppleMusicResolveProgress| {
            let _ = progress.emit(&app);
        })
        .await?)
}

/// Downloads the checked Apple Music rows through the existing YouTube runner.
///
/// Progress arrives on the existing `youtube-download-progress` event, keyed by the matched YouTube
/// video id. The command returns one result per requested row. Only one batch may run across the
/// three sources; `youtube_cancel_download` stops any of them.
///
/// # Errors
///
/// [`CommandError::Provider`] for a missing notice or tool, the download's own failures, or the busy
/// refusal when a batch is already running.
#[tauri::command]
#[specta::specta]
async fn apple_music_download(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    downloads: State<'_, Arc<YoutubeDownloads>>,
    request: AppleMusicDownloadRequest,
) -> CommandResult<AppleMusicDownloadResult> {
    let state = shared(&state);
    let apple = apple_music_for(&state)?;
    let control = Arc::clone(downloads.inner());
    let _guard = control.begin().map_err(|_| {
        CommandError::Provider(
            "A download is already running. Wait for it to finish or cancel it.".to_owned(),
        )
    })?;
    let result = apple
        .download(
            &request,
            &control,
            &mut |progress: YoutubeDownloadProgress| {
                let _ = progress.emit(&app);
            },
        )
        .await?;
    Ok(result)
}

/// The app-local YouTube library, with `onWatch` reconciled against the cached watch list.
///
/// # Errors
///
/// [`CommandError::Youtube`] when the manifest cannot be read.
#[tauri::command]
#[specta::specta]
fn library_tracks(state: State<'_, Arc<AppState>>) -> CommandResult<LibrarySummary> {
    let state = shared(&state);
    let youtube = youtube_for(&state)?;
    let (address, _) = state.current_device();
    let watch = if address.is_empty() {
        None
    } else {
        state
            .cache(&address)
            .ok()
            .and_then(|cache| queries::music_library(&cache).ok())
    };
    Ok(youtube.library(watch.as_ref())?)
}

/// Deletes library tracks and their files. This never touches the watch.
///
/// # Errors
///
/// [`CommandError::Youtube`] when the manifest or a file cannot be removed.
#[tauri::command]
#[specta::specta]
fn library_delete(
    state: State<'_, Arc<AppState>>,
    ids: Vec<String>,
) -> CommandResult<LibrarySummary> {
    let state = shared(&state);
    Ok(youtube_for(&state)?.delete(&ids)?)
}

/// Sends one library track (YouTube or Spotify-sourced) to the watch through the ordinary music
/// upload.
///
/// This is the same body as Files: the cached `25/04` check, the one watch-operation lease, one
/// Bluetooth connection and the same progress event. A real watch needs `confirmed` from the
/// confirmation dialog; demo mode needs no confirmation. The library row records the watch file
/// name after a successful upload, and a recording failure is logged rather than failing an upload
/// the watch already has.
///
/// # Errors
///
/// [`CommandError::UploadConfirmationRequired`] for an unconfirmed live upload,
/// [`CommandError::UnknownDevice`] when no watch is selected, the watch-operation errors, the
/// watch's own upload errors, or [`CommandError::Youtube`] when the library track or its file is
/// missing.
#[tauri::command]
#[specta::specta]
async fn upload_library_track(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    id: String,
    confirmed: bool,
    experimental_confirmed: bool,
) -> CommandResult<MusicUploadResult> {
    let demo = state.is_demo();
    if !watch_write_confirmed(demo, confirmed) {
        return Err(CommandError::UploadConfirmationRequired);
    }
    let id = id.trim().to_owned();
    if id.is_empty() {
        return Err(CommandError::Youtube(
            "No library track was named.".to_owned(),
        ));
    }
    let state = shared(&state);
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    state.require_write_support(experimental_confirmed)?;
    let youtube = youtube_for(&state)?;
    let prepared = youtube.prepare_upload(&id)?;
    let cache = state.cache(&address)?;
    let library = queries::music_library(&cache)?;
    if let Some(problem) = music_upload_problem(&prepared.file_name, prepared.size_bytes, &library)
    {
        return Err(CommandError::Upload(problem));
    }
    let data = std::fs::read(&prepared.path).map_err(|_| {
        CommandError::Youtube("The library track could not be read back on this Mac.".to_owned())
    })?;
    let _operation = state.begin_upload()?;
    let result = perform_music_upload(
        Arc::clone(&state),
        app,
        prepared.file_name,
        data,
        prepared.track.title,
        prepared.track.artist,
        experimental_confirmed,
    )
    .await?;
    if let Err(error) = youtube.mark_uploaded(&id, &result) {
        // The watch already stored the file; a manifest write failure must not turn a finished
        // upload into an error the queue would report as a failed transfer.
        tracing::warn!(%error, "the library could not record the upload");
    }
    Ok(result)
}

/// Turns the screen's selection into the ids a delete sends, refusing a snapshot it cannot trust.
///
/// The Music screen disables selection when the snapshot is not from a successful read or is
/// incomplete; this repeats the rule at the command boundary so a stale or partial list can never
/// be acted on. Every id must still be present in the cached snapshot, which catches a list that
/// changed after the screen rendered. Playlist `0` is the local "All songs" pseudo-playlist and is
/// never a deletable playlist.
fn music_delete_request(
    library: &MusicLibrary,
    track_ids: &[u32],
    playlist_ids: &[u32],
) -> CommandResult<huabridge_session::music_manage::DeleteMusicRequest> {
    if !library.synced {
        return Err(CommandError::MusicDelete(MUSIC_NOT_READ.to_owned()));
    }
    if library.incomplete {
        return Err(CommandError::MusicDelete(
            "The saved music list is only part of the watch's library, so a delete could miss tracks. Use Sync now to read it again.".to_owned(),
        ));
    }
    if track_ids.is_empty() && playlist_ids.is_empty() {
        return Err(CommandError::MusicDelete(
            "Nothing was selected to delete.".to_owned(),
        ));
    }
    let mut tracks = Vec::with_capacity(track_ids.len());
    for id in track_ids {
        let id = u16::try_from(*id).map_err(|_| {
            CommandError::MusicDelete(format!("Track id {id} does not fit the watch's id field."))
        })?;
        if !library
            .tracks
            .iter()
            .any(|track| track.index == Some(i64::from(id)))
        {
            return Err(CommandError::MusicDelete(
                "A selected track is no longer in the saved list. Use Sync now to read the watch again.".to_owned(),
            ));
        }
        if !tracks.contains(&id) {
            tracks.push(id);
        }
    }
    let mut playlists = Vec::with_capacity(playlist_ids.len());
    for id in playlist_ids {
        let id = u16::try_from(*id).map_err(|_| {
            CommandError::MusicDelete(format!(
                "Playlist id {id} does not fit the watch's id field."
            ))
        })?;
        if id == huabridge_proto::codec::music::ALL_SONGS_PLAYLIST {
            return Err(CommandError::MusicDelete(
                "'All songs' is not a playlist that can be deleted.".to_owned(),
            ));
        }
        if !library
            .playlists
            .iter()
            .any(|playlist| playlist.id == Some(i64::from(id)))
        {
            return Err(CommandError::MusicDelete(
                "A selected playlist is no longer in the saved list. Use Sync now to read the watch again.".to_owned(),
            ));
        }
        if !playlists.contains(&id) {
            playlists.push(id);
        }
    }
    Ok(huabridge_session::music_manage::DeleteMusicRequest {
        track_ids: tracks,
        playlist_ids: playlists,
    })
}

/// The error a failed music-delete open reports.
///
/// A link the watch never answered is the Huawei Health case the sync path already explains with
/// `UNREACHABLE_SYNC_NOTE`; the delete uses [`UNREACHABLE_DELETE_NOTE`] so it can also say that
/// nothing was deleted and that the app does not retry. Every other failure (a rejected
/// credential, a protocol error) keeps the session wording, because the repair is different.
fn music_delete_open_error(error: ConnectError) -> CommandError {
    if error.is_unreachable() {
        CommandError::MusicDelete(
            huabridge_session::music_manage::UNREACHABLE_DELETE_NOTE.to_owned(),
        )
    } else {
        error.into()
    }
}

/// Deletes the selected songs and playlists from the watch, or from the simulator in demo mode.
///
/// A real watch needs `confirmed` from the screen's "This deletes from your watch" dialog. Demo
/// mode targets the in-process simulator and needs no confirmation. The selection is checked
/// against the cached music snapshot before anything opens: a missing, failed or partial read can
/// never be deleted against. One session with `Intent::MusicManage` sends every operation, and the
/// link is closed afterwards; nothing re-reads the watch, so the screen removes the acknowledged
/// rows locally and the next `Sync now` is the authoritative read.
///
/// # Errors
///
/// [`CommandError::MusicDeleteConfirmationRequired`] for an unconfirmed live delete, the operation
/// errors of the watch's slot ([`CommandError::SyncAlreadyRunning`],
/// [`CommandError::UploadAlreadyRunning`], [`CommandError::MusicDeleteAlreadyRunning`]),
/// [`CommandError::UnknownDevice`] when no watch is selected, [`CommandError::MusicDelete`] for an
/// unusable selection, a session error, or the delete's own failure.
#[tauri::command]
#[specta::specta]
async fn delete_music(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    track_ids: Vec<u32>,
    playlist_ids: Vec<u32>,
    confirmed: bool,
    experimental_confirmed: bool,
) -> CommandResult<MusicDeleteResult> {
    let demo = state.is_demo();
    if !watch_write_confirmed(demo, confirmed) {
        return Err(CommandError::MusicDeleteConfirmationRequired);
    }
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    state.require_write_support(experimental_confirmed)?;
    let cache = state.cache(&address)?;
    let library = queries::music_library(&cache)?;
    let request = music_delete_request(&library, &track_ids, &playlist_ids)?;
    let item_count = request.item_count();
    let profile_name = state.profile_name_for(&address);
    let setup = state.session_setup(&address, &profile_name)?;
    // A sync, an upload or another delete that already owns the watch blocks this before a
    // Bluetooth connection opens. The lease frees the slot on every return path.
    let _operation = shared(&state).begin_manage()?;
    // The trace ring gets the session and the outcome, never a title, address or file name.
    let trace = TraceEmitter::new(shared(&state), Arc::new(AppObserver { app: app.clone() }));
    trace.event("music", "delete session requested");
    let mut opener = WatchOpener::new(setup);
    let mut session = match opener.open_manage().await {
        Ok(session) => session,
        Err(error) => {
            if opener.take_credential_rejected() {
                state.mark_credential_rejected(&address);
            }
            trace.event("music", "the delete session could not be opened");
            return Err(music_delete_open_error(error));
        }
    };
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Music.name(), &line.event);
    }
    let result = huabridge_session::music_manage::delete_music(&mut session, &request).await;
    session.close().await;
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => {
            trace.event(
                "music",
                format!("delete failed for {item_count} selected item(s)"),
            );
            if opener.take_credential_rejected() {
                state.mark_credential_rejected(&address);
            }
            return Err(CommandError::MusicDelete(error.description()));
        }
    };
    // A completed delete proves the saved credential still works.
    state.mark_credential_accepted(&address);
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Music.name(), &line.event);
    }
    trace.event(
        "music",
        format!(
            "delete complete: {} song(s), {} playlist(s) in {} ms",
            outcome.deleted_track_ids.len(),
            outcome.deleted_playlist_ids.len(),
            u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX)
        ),
    );
    Ok(MusicDeleteResult {
        track_ids: outcome
            .deleted_track_ids
            .iter()
            .map(|id| i64::from(*id))
            .collect(),
        playlist_ids: outcome
            .deleted_playlist_ids
            .iter()
            .map(|id| i64::from(*id))
            .collect(),
        elapsed_ms: u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX),
    })
}

/// Checks a watchface change against the cached list before a connection opens.
///
/// The screen disables the impossible actions, and the session repeats these rules against a fresh
/// `27/02`; this check closes the window between the rendered snapshot and the command. The cached
/// list is only trusted when it contains the face; a delete of a factory or the current face is
/// refused here with a message the screen can show.
fn watchface_target(
    faces: &[WatchfaceInfo],
    file_name: &str,
    operation: WatchfaceOperation,
) -> CommandResult<()> {
    let Some(face) = faces.iter().find(|face| face.file_name == file_name) else {
        return Err(CommandError::Watchface(
            "That face is no longer in the saved watchface list. Use Sync now to read the watch again."
                .to_owned(),
        ));
    };
    match operation {
        WatchfaceOperation::Activate if face.active => Err(CommandError::Watchface(
            "That watchface is already active.".to_owned(),
        )),
        WatchfaceOperation::Delete if face.active => Err(CommandError::Watchface(
            "That is the watchface the watch is showing. Switch to another face first.".to_owned(),
        )),
        WatchfaceOperation::Delete if face.factory => Err(CommandError::Watchface(
            "That is a factory watchface. This build never deletes a factory face.".to_owned(),
        )),
        WatchfaceOperation::Activate | WatchfaceOperation::Delete => Ok(()),
    }
}

/// Maps the screen's operation to the wire operation.
fn codec_watchface_operation(
    operation: WatchfaceOperation,
) -> huabridge_proto::codec::watchface::WatchfaceOperation {
    match operation {
        WatchfaceOperation::Activate => {
            huabridge_proto::codec::watchface::WatchfaceOperation::Activate
        }
        WatchfaceOperation::Delete => huabridge_proto::codec::watchface::WatchfaceOperation::Delete,
    }
}

/// Writes one post-operation watchface list to the cache.
fn write_watchface_cache(
    cache: &crate::cache::AreaCache,
    read: &huabridge_proto::codec::watchface::WatchfacesRead,
) -> CommandResult<()> {
    cache
        .write("watchfaces", read)
        .map_err(|error| CommandError::Cache {
            area: "watchfaces".to_owned(),
            detail: error.to_string(),
        })
}

/// Turns a session outcome into the command result and always caches the re-read list.
///
/// A success writes the list. A [`WatchfaceManageError::NotApplied`] still carries the list the
/// watch really has, so it is written before the error is returned; the screen invalidates its
/// device query and shows the refreshed state while the dialog explains what happened. A re-read
/// failure has no list and is returned unchanged.
fn finish_watchface_manage(
    cache: &crate::cache::AreaCache,
    result: Result<
        huabridge_session::watchface_manage::WatchfaceManageOutcome,
        huabridge_session::watchface_manage::WatchfaceManageError,
    >,
) -> CommandResult<huabridge_session::watchface_manage::WatchfaceManageOutcome> {
    match result {
        Ok(outcome) => {
            write_watchface_cache(cache, &outcome.read())?;
            Ok(outcome)
        }
        Err(error) => {
            let message = error.description();
            if let huabridge_session::watchface_manage::WatchfaceManageError::NotApplied {
                read,
                ..
            } = &error
            {
                write_watchface_cache(cache, read)?;
            }
            Err(CommandError::Watchface(message))
        }
    }
}

/// Activates or deletes one installed face on the watch, or on the simulator in demo mode.
///
/// A real watch needs `confirmed` from the screen's confirmation dialog; demo mode targets the
/// in-process simulator and needs none. The cached list is checked before anything opens, then one
/// `Intent::WatchfaceManage` session reads the list, sends one `27/03` and reads it again. The fresh
/// list is written to the watchfaces cache in both the applied and not-applied cases, so the
/// screen's next device query shows the watch's real state without a second connection. The
/// not-applied or re-read failure is returned as the command error and shown inline by the dialog;
/// nothing is retried.
///
/// # Errors
///
/// [`CommandError::WatchfaceConfirmationRequired`] for an unconfirmed live change, the operation
/// errors of the watch's slot ([`CommandError::SyncAlreadyRunning`],
/// [`CommandError::UploadAlreadyRunning`], [`CommandError::MusicDeleteAlreadyRunning`],
/// [`CommandError::WatchfaceAlreadyRunning`]), [`CommandError::UnknownDevice`] when no watch is
/// selected, and [`CommandError::Watchface`] for an unusable target, a session error, a change
/// the re-read shows was not applied, or a post-operation read that broke.
#[tauri::command]
#[specta::specta]
async fn manage_watchface(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    file_name: String,
    operation: WatchfaceOperation,
    confirmed: bool,
    experimental_confirmed: bool,
) -> CommandResult<WatchfaceManageResult> {
    let demo = state.is_demo();
    if !watch_write_confirmed(demo, confirmed) {
        return Err(CommandError::WatchfaceConfirmationRequired);
    }
    let file_name = file_name.trim().to_owned();
    if file_name.is_empty() {
        return Err(CommandError::Watchface(
            "No watchface was named.".to_owned(),
        ));
    }
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    state.require_write_support(experimental_confirmed)?;
    let cache = state.cache(&address)?;
    let faces = queries::watchfaces(&cache)?;
    watchface_target(&faces, &file_name, operation)?;
    let profile_name = state.profile_name_for(&address);
    let setup = state.session_setup(&address, &profile_name)?;
    // A sync, upload, music delete or another watchface change blocks this before Bluetooth.
    let _operation = shared(&state).begin_watchface_manage()?;
    // The trace ring gets the operation, never a face name.
    let trace = TraceEmitter::new(shared(&state), Arc::new(AppObserver { app: app.clone() }));
    trace.event("watchface", "manage session requested");
    let mut opener = WatchOpener::new(setup);
    let mut session = match opener.open_watchface_manage().await {
        Ok(session) => session,
        Err(error) => {
            if opener.take_credential_rejected() {
                state.mark_credential_rejected(&address);
            }
            trace.event("watchface", "the manage session could not be opened");
            return Err(if error.is_unreachable() {
                CommandError::Watchface(
                    huabridge_session::watchface_manage::UNREACHABLE_MANAGE_NOTE.to_owned(),
                )
            } else {
                error.into()
            });
        }
    };
    for line in opener.take_traces() {
        trace.connect_trace(
            huabridge_proto::policy::Area::Watchfaces.name(),
            &line.event,
        );
    }
    let request = huabridge_session::watchface_manage::WatchfaceManageRequest {
        operation: codec_watchface_operation(operation),
        target: file_name,
    };
    let result = huabridge_session::watchface_manage::manage(&mut session, &request).await;
    session.close().await;
    let answered = matches!(
        &result,
        Ok(_)
            | Err(huabridge_session::watchface_manage::WatchfaceManageError::NotApplied { .. })
            | Err(huabridge_session::watchface_manage::WatchfaceManageError::RereadFailed { .. })
    );
    if result.is_err() {
        trace.event("watchface", "manage failed");
        if opener.take_credential_rejected() {
            state.mark_credential_rejected(&address);
        }
    }
    // A completed operation (even one the list did not apply) proves the saved credential works.
    if answered {
        state.mark_credential_accepted(&address);
    }
    for line in opener.take_traces() {
        trace.connect_trace(
            huabridge_proto::policy::Area::Watchfaces.name(),
            &line.event,
        );
    }
    // The post-operation read is the new cache document in the applied and not-applied cases; no
    // second connection is opened.
    let outcome = finish_watchface_manage(&cache, result)?;
    trace.event(
        "watchface",
        format!(
            "{} complete: {} installed face(s) in {} ms",
            outcome.operation.name(),
            outcome.faces.len(),
            u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX)
        ),
    );
    let faces = queries::watchface_infos(&outcome.read());
    Ok(WatchfaceManageResult {
        operation,
        file_name: outcome.file_name,
        acknowledged: outcome.acknowledged,
        active_after: outcome.active_after,
        faces,
        elapsed_ms: u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX),
    })
}

/// Converts the screen's alarm fields to the session's wire values.
fn session_alarm_state(
    settings: &AlarmSettings,
) -> CommandResult<huabridge_session::areas::alarms::AlarmState> {
    let hour = u8::try_from(settings.hour)
        .map_err(|_| CommandError::Alarm(format!("Hour {} is outside 0–23.", settings.hour)))?;
    let minute = u8::try_from(settings.minute)
        .map_err(|_| CommandError::Alarm(format!("Minute {} is outside 0–59.", settings.minute)))?;
    let mut days = Vec::with_capacity(settings.repeat_days.len());
    for day in &settings.repeat_days {
        days.push(u8::try_from(*day).map_err(|_| {
            CommandError::Alarm(format!(
                "Weekday {day} is outside 1 (Monday) to 7 (Sunday)."
            ))
        })?);
    }
    let repeat = huabridge_proto::codec::alarms::repeat_mask(&days)
        .map_err(|error| CommandError::Alarm(error.to_string()))?;
    let repeat = u8::try_from(repeat)
        .map_err(|_| CommandError::Alarm("The repeat mask is too wide for one byte.".to_owned()))?;
    Ok(huabridge_session::areas::alarms::AlarmState {
        enabled: settings.enabled,
        hour,
        minute,
        repeat,
    })
}

/// The state of one cached alarm, for the pre-connection consistency check.
fn cached_alarm_state(
    alarm: &dto::AlarmInfo,
) -> CommandResult<huabridge_session::areas::alarms::AlarmState> {
    let mut days = Vec::with_capacity(alarm.repeat_days.len());
    for day in &alarm.repeat_days {
        days.push(u8::try_from(*day).map_err(|_| {
            CommandError::Alarm(format!(
                "The saved alarm has weekday {day}, outside 1 (Monday) to 7 (Sunday)."
            ))
        })?);
    }
    let repeat = huabridge_proto::codec::alarms::repeat_mask(&days)
        .map_err(|error| CommandError::Alarm(error.to_string()))?;
    Ok(huabridge_session::areas::alarms::AlarmState {
        enabled: alarm.enabled,
        hour: u8::try_from(alarm.hour)
            .map_err(|_| CommandError::Alarm("The saved alarm hour is outside 0–23.".to_owned()))?,
        minute: u8::try_from(alarm.minute).map_err(|_| {
            CommandError::Alarm("The saved alarm minute is outside 0–59.".to_owned())
        })?,
        repeat: u8::try_from(repeat).map_err(|_| {
            CommandError::Alarm("The saved alarm repeat mask is too wide.".to_owned())
        })?,
    })
}

/// Writes the fresh readback list to the alarms cache, keeping the untouched smart alarm.
fn write_alarm_cache(
    cache: &crate::cache::AreaCache,
    outcome: &huabridge_session::areas::alarms::AlarmUpdateOutcome,
) -> CommandResult<()> {
    let smart_alarm = match cache.read("alarms") {
        Ok(Some(value)) => {
            serde_json::from_value::<huabridge_proto::codec::alarms::AlarmsRead>(value)
                .map_err(|error| CommandError::Cache {
                    area: "alarms".to_owned(),
                    detail: error.to_string(),
                })?
                .smart_alarm
        }
        Ok(None) => None,
        Err(error) => {
            return Err(CommandError::Cache {
                area: "alarms".to_owned(),
                detail: error.to_string(),
            });
        }
    };
    let document = huabridge_proto::codec::alarms::AlarmsRead {
        event_alarms: Some(outcome.alarms.clone()),
        smart_alarm,
    };
    cache
        .write("alarms", &document)
        .map_err(|error| CommandError::Cache {
            area: "alarms".to_owned(),
            detail: error.to_string(),
        })
}

/// Changes one existing event alarm on the watch, or on the simulator in demo mode.
///
/// A real watch needs `confirmed` from the screen's confirmation dialog. The command checks the
/// saved list against `expected` before anything opens, then one `Intent::AlarmManage` session
/// reads the list fresh, refuses a stale target, sends one full-list `08/01` and reads the list
/// back. Only a matching readback reports success and writes the alarms cache. A timeout or a
/// differing readback is returned as an unconfirmed command error; nothing retries.
///
/// # Errors
///
/// [`CommandError::AlarmConfirmationRequired`] for an unconfirmed live change, the operation slot
/// errors ([`CommandError::AlarmAlreadyRunning`] among them), [`CommandError::UnknownDevice`] when
/// no watch is selected, and [`CommandError::Alarm`] for a stale or invalid target, an unsupported
/// model or capability, a watch refusal, or an unconfirmed change.
#[tauri::command]
#[specta::specta]
async fn update_alarm(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    index: u32,
    expected: AlarmSettings,
    updated: AlarmSettings,
    confirmed: bool,
) -> CommandResult<AlarmManageResult> {
    let demo = state.is_demo();
    if !live_alarm_edit_allowed(demo) {
        return Err(CommandError::Alarm(
            huabridge_session::areas::alarms::LIVE_ALARM_EDIT_PENDING_NOTE.to_owned(),
        ));
    }
    if !watch_write_confirmed(demo, confirmed) {
        return Err(CommandError::AlarmConfirmationRequired);
    }
    let (address, _) = state.current_device();
    if address.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    let cache = state.cache(&address)?;
    let saved = queries::alarms(&cache)?;
    let target = saved
        .iter()
        .find(|alarm| alarm.index == index)
        .ok_or_else(|| {
            CommandError::Alarm(
                "That alarm is not in the saved list. Read the watch again before editing."
                    .to_owned(),
            )
        })?;
    let expected_state = session_alarm_state(&expected)?;
    if cached_alarm_state(target)? != expected_state {
        return Err(CommandError::Alarm(
            "The alarm differs from the saved read; read the watch again before editing."
                .to_owned(),
        ));
    }
    let update_state = session_alarm_state(&updated)?;
    if update_state == expected_state {
        return Err(CommandError::Alarm(
            "The alarm already has those settings. Nothing was sent.".to_owned(),
        ));
    }
    let profile_name = state.profile_name_for(&address);
    let setup = state.session_setup(&address, &profile_name)?;
    if setup.profile.id != "watch-fit-4" || !setup.profile.support.verified() {
        return Err(CommandError::Alarm(format!(
            "Alarm editing is limited to the verified Watch Fit 4 in this version; {} is not changed.",
            setup.profile.display_name
        )));
    }
    let _operation = shared(&state).begin_alarm_manage()?;
    let trace = TraceEmitter::new(shared(&state), Arc::new(AppObserver { app: app.clone() }));
    trace.event("alarm", "update session requested");
    let mut opener = WatchOpener::new(setup);
    let mut session = match opener.open_alarm_manage().await {
        Ok(session) => session,
        Err(error) => {
            if opener.take_credential_rejected() {
                state.mark_credential_rejected(&address);
            }
            trace.event("alarm", "the update session could not be opened");
            return Err(if error.is_unreachable() {
                CommandError::Alarm(
                    huabridge_session::areas::alarms::UNREACHABLE_ALARM_NOTE.to_owned(),
                )
            } else {
                error.into()
            });
        }
    };
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Alarms.name(), &line.event);
    }
    let request = huabridge_session::areas::alarms::AlarmUpdateRequest {
        index: u64::from(index),
        expected: expected_state,
        expected_name: (!target.name.trim().is_empty()).then(|| target.name.clone()),
        update: update_state,
    };
    let result = huabridge_session::areas::alarms::update_event_alarm(&mut session, &request).await;
    session.close().await;
    if result.is_err() {
        trace.event("alarm", "update failed");
        if opener.take_credential_rejected() {
            state.mark_credential_rejected(&address);
        }
    }
    for line in opener.take_traces() {
        trace.connect_trace(huabridge_proto::policy::Area::Alarms.name(), &line.event);
    }
    let outcome = result.map_err(|error| CommandError::Alarm(error.to_string()))?;
    state.mark_credential_accepted(&address);
    write_alarm_cache(&cache, &outcome)?;
    let alarms = queries::alarms(&cache)?;
    let alarm = alarms
        .iter()
        .find(|alarm| alarm.index == index)
        .cloned()
        .ok_or_else(|| {
            CommandError::Alarm(
                "The readback did not include the changed alarm; read the watch again.".to_owned(),
            )
        })?;
    trace.event(
        "alarm",
        format!(
            "update complete: {} stored alarm(s) in {} ms",
            alarms.len(),
            u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX)
        ),
    );
    Ok(AlarmManageResult {
        alarm,
        alarms,
        elapsed_ms: u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX),
    })
}

/* --------------------------------------------------------------- diagnostics */
/// Trace lines newer than `after_seq`.
#[tauri::command]
#[specta::specta]
fn trace_events(state: State<'_, Arc<AppState>>, after_seq: u32) -> Vec<TraceEvent> {
    state.trace_since(u64::from(after_seq))
}

/* --------------------------------------------------------------------- pair */

/// Pairs the chosen watch.
///
/// The caller confirms the same-account pairing prompt; the Connect screen keeps its preflight
/// checkbox and the on-watch warning before this command can run. Demo mode refuses.
///
/// # Errors
///
/// [`CommandError::ConfirmationRequired`] without confirmation, and the account/helper errors.
#[tauri::command]
#[specta::specta]
async fn pair(
    state: State<'_, Arc<AppState>>,
    app: AppHandle,
    device_id: String,
    confirmed: bool,
) -> CommandResult<PairOutcome> {
    let state = shared(&state);
    let observer: Arc<dyn PairObserver> = Arc::new(PairEvents { app });
    let device_id = pairing_device_id(&device_id)?;
    run_pair(state, observer, device_id, confirmed).await
}

/// The only requirement for a pairing command's device id: a non-empty value.
///
/// The id reaches the Bluetooth helper, the credential slot and the area-cache directory. Cache
/// names are sanitised where they are built and credential enumeration still accepts only a
/// Bluetooth address, so a real helper answer or an unusual id shape is not refused here. The
/// trimmed value is what a pairing command carries.
fn pairing_device_id(device_id: &str) -> CommandResult<String> {
    let trimmed = device_id.trim();
    if trimmed.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    Ok(trimmed.to_owned())
}

/* ------------------------------------------------------------------- wiring */

fn shared(state: &State<'_, Arc<AppState>>) -> Arc<AppState> {
    Arc::clone(state.inner())
}

/// Forwards sync progress, link changes and trace lines to the webview.
struct AppObserver {
    app: AppHandle,
}

impl SyncObserver for AppObserver {
    fn sync_progress(&self, progress: &SyncProgress) {
        let _ = progress.emit(&self.app);
    }

    fn connection(&self, snapshot: &ConnectionSnapshot) {
        let _ = snapshot.emit(&self.app);
    }

    fn trace(&self, event: &TraceEvent) {
        let _ = event.emit(&self.app);
    }
}

/// Forwards pairing progress and trace lines to the webview.
struct PairEvents {
    app: AppHandle,
}

impl PairObserver for PairEvents {
    fn pair_progress(&self, progress: &PairProgress) {
        let _ = progress.emit(&self.app);
    }

    fn trace(&self, event: &TraceEvent) {
        let _ = event.emit(&self.app);
    }
}

/// The command and event registry, shared by `run` and the binding exporter.
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        // One shape per type: the screens only need the serialized direction.
        .disable_serde_phases()
        .commands(tauri_specta::collect_commands![
            ping,
            about,
            third_party_notices,
            open_external_url,
            list_devices,
            connection,
            startup_status,
            startup_check,
            set_startup_check,
            demo_status,
            account_status,
            set_account_id,
            clear_account_id,
            set_demo_mode,
            start_sync,
            cancel_sync,
            sync_log,
            sync_status,
            source_status,
            day_summary,
            day_detail,
            daily_metrics,
            sleep_nights,
            sleep_night,
            workouts,
            workout,
            export_workout,
            export_daily_metrics,
            reveal_exports,
            device_info,
            capabilities,
            music,
            upload_music,
            delete_music,
            manage_watchface,
            update_alarm,
            provider_status,
            provider_accept_notice,
            pocketcasts_sign_in,
            provider_sign_out,
            provider_subscriptions,
            provider_podcast_episodes,
            provider_new_releases,
            provider_up_next,
            provider_playlists,
            provider_playlist_episodes,
            provider_archive_episodes,
            upload_provider_episode,
            youtube_tool_status,
            youtube_accept_notice,
            youtube_resolve_playlist,
            youtube_download,
            youtube_cancel_download,
            library_tracks,
            library_delete,
            upload_library_track,
            spotify_tool_status,
            spotify_accept_notice,
            spotify_resolve,
            spotify_cancel_resolve,
            spotify_download,
            apple_music_tool_status,
            apple_music_accept_notice,
            apple_music_resolve,
            apple_music_download,
            trace_events,
            pair,
        ])
        .events(tauri_specta::collect_events![
            ConnectionSnapshot,
            SyncProgress,
            TraceEvent,
            PairProgress,
            MusicUploadProgress,
            ProviderDownloadProgress,
            YoutubeDownloadProgress,
            SpotifyResolveProgress,
            AppleMusicResolveProgress,
        ])
}

/// Writes the TypeScript bindings next to the UI sources.
///
/// Used by the `export-bindings` example instead of launching the app, so a binding refresh never
/// opens a window on the developer's machine.
///
/// # Errors
///
/// The export error when the file cannot be written.
pub fn write_bindings() -> Result<(), Box<dyn std::error::Error>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/src/bindings.ts");
    specta_builder().export(specta_typescript::Typescript::default(), path)?;
    trim_trailing_whitespace(path)?;
    Ok(())
}

/// The exporter pads its multi-line unions; a clean diff matters more than its exact spacing.
fn trim_trailing_whitespace(path: &str) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let cleaned: String = text
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(path, format!("{cleaned}\n"))
}

/// Builds and runs the desktop application.
///
/// With `HUABRIDGE_TRACE=1`, writes the same redacted wire trace as the CLI's `init_trace` to
/// stderr: tags, lengths and JSON key names only. With `HUABRIDGE_SYNC_TIMING=1`, installs the
/// dedicated sync timing target without enabling the wire or provider trace; the switches can be
/// combined. The `huabridge_config` directive is always installed, so the one-line notice for a
/// pre-rename environment variable or a first-run data migration reaches stderr.
fn init_trace() {
    let mut directives = vec!["huabridge_config=info".to_owned()];
    if let Some(filter) = trace_filter(huabridge_proto::trace::enabled(), sync_timing_enabled()) {
        directives.push(filter);
    }
    use tracing_subscriber::filter::EnvFilter;
    let filter = EnvFilter::new(directives.join(","));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .try_init();
}

/// The desktop diagnostic filter, or `None` when every switch is off.
///
/// Kept pure for the narrow tests: sync timing alone must not turn on the wire or provider trace,
/// and adding it to the wire trace must keep every existing directive.
fn trace_filter(trace: bool, sync_timing: bool) -> Option<String> {
    if !trace && !sync_timing {
        return None;
    }
    let mut directives = Vec::new();
    if sync_timing {
        directives.push(format!(
            "{}=debug",
            huabridge_session::fetch::SYNC_TIMING_TARGET
        ));
    }
    if trace {
        directives.push(
            "huabridge_proto::trace=debug,huabridge_session::channel=debug,\
             huabridge_session::connect=debug,huabridge_session::music_upload=debug,\
             huabridge_session::music_manage=debug,huabridge_transport::swift_helper=debug,\
             huabridge_desktop_lib::providers=debug"
                .to_owned(),
        );
    }
    Some(directives.join(","))
}

/// Reads `HUABRIDGE_SYNC_TIMING` at the desktop front end, the same rule the session uses.
fn sync_timing_enabled() -> bool {
    huabridge_session::fetch::sync_timing_enabled()
}

pub fn run() {
    init_trace();
    let state = match AppState::new() {
        Ok(state) => Arc::new(state),
        Err(error) => {
            tracing::error!(%error, "the desktop state could not be created");
            return;
        }
    };
    let builder = specta_builder();

    #[cfg(debug_assertions)]
    let builder = export_bindings(builder);

    let invoke_handler = builder.invoke_handler();
    let providers = Arc::new(Providers::live());
    let result = tauri::Builder::default()
        .plugin(links::navigation_guard())
        .manage(state)
        .manage(providers)
        .manage(Arc::new(YoutubeDownloads::new()))
        .manage(Arc::new(SpotifyResolves::new()))
        .invoke_handler(invoke_handler)
        .setup(move |app| {
            builder.mount_events(app);
            let state = Arc::clone(app.state::<Arc<AppState>>().inner());
            if state.is_demo() && demo_store_is_empty(&state) {
                let observer: Arc<dyn SyncObserver> = Arc::new(AppObserver {
                    app: app.handle().clone(),
                });
                match tauri::async_runtime::block_on(seed_demo(Arc::clone(&state), observer)) {
                    Ok(run) => tracing::info!(
                        areas = run.areas.len(),
                        records = run.records,
                        "demo store seeded"
                    ),
                    Err(error) => tracing::warn!(%error, "the demo store could not be seeded"),
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!());

    if let Err(error) = result {
        tracing::error!(%error, "the Tauri application exited with an error");
    }
}

/// Writes `apps/desktop/ui/src/bindings.ts` during development.
///
/// `tauri-specta` regenerates the file whenever a debug build starts, which keeps the frontend
/// types in step with the commands. A failed export is a warning, never a crash.
///
/// The builder is taken by value and handed back because release builds skip this step: `run` can
/// then keep its own `builder` binding immutable in both profiles.
#[cfg(debug_assertions)]
fn export_bindings(builder: Builder<tauri::Wry>) -> Builder<tauri::Wry> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/src/bindings.ts");
    if let Err(error) = builder.export(specta_typescript::Typescript::default(), path) {
        tracing::warn!(%error, "could not export the TypeScript bindings");
    } else if let Err(error) = trim_trailing_whitespace(path) {
        tracing::warn!(%error, "could not tidy the TypeScript bindings");
    }
    builder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{MusicTrackInfo, PlaylistInfo};

    #[test]
    fn notices_prefer_the_bundled_resource() {
        let directory = tempfile::tempdir().expect("create temp dir");
        let bundled = directory.path().join(NOTICES_FILE);
        std::fs::write(&bundled, "# Bundled notices\n").expect("write bundled notices");

        let text = read_notices(Some(&bundled)).expect("read bundled notices");

        assert_eq!(text, "# Bundled notices\n");
    }

    #[test]
    fn notices_fall_back_to_the_checkout_in_development() {
        let missing = std::path::Path::new("/nonexistent/huabridge/THIRD_PARTY_NOTICES.md");

        let text = read_notices(Some(missing)).expect("read checkout notices");

        assert!(text.starts_with("# Third-party notices"));
        assert!(text.contains("AGPL-3.0-or-later"));
    }

    #[test]
    fn export_names_are_built_from_stored_values_and_stay_one_file() {
        let workout = huabridge_proto::codec::workout::WorkoutSummary {
            start: Some(1_763_684_200),
            type_name: Some("../../Running & <Go>".to_owned()),
            ..huabridge_proto::codec::workout::WorkoutSummary::default()
        };
        let gpx = workout_export_name(&workout, 7, ExportFormat::Gpx);
        assert!(gpx.ends_with("-running-go-7.gpx"));
        assert!(!gpx.contains('/'));
        assert_eq!(
            daily_export_name("2025-11-01", "2025-11-30"),
            "huabridge-daily-2025-11-01-to-2025-11-30.csv"
        );
        assert_eq!(export_slug("---"), "");
    }

    #[test]
    fn daily_export_keeps_a_recorded_zero_and_leaves_a_gap_empty() {
        let rows = daily_export_rows(vec![
            DayMetric {
                date: "2025-11-20".to_owned(),
                steps: 0,
                kcal: 0,
                distance_meters: 0,
                steps_recorded: true,
                kcal_recorded: false,
                distance_recorded: false,
                heart_rate_avg: None,
                resting_heart_rate: None,
                stress_avg: None,
                spo2_avg: None,
                sleep_score: None,
            },
            DayMetric {
                date: "2025-11-21".to_owned(),
                steps: 0,
                kcal: 0,
                distance_meters: 0,
                steps_recorded: false,
                kcal_recorded: false,
                distance_recorded: false,
                heart_rate_avg: Some(70.5),
                resting_heart_rate: Some(55.0),
                stress_avg: None,
                spo2_avg: Some(97.0),
                sleep_score: Some(80),
            },
        ]);
        let csv = daily_metric_csv(&rows);
        assert!(csv.contains("2025-11-20,0,,,,,,,\n"));
        assert!(csv.contains("2025-11-21,,,,70.5,55,,97,80\n"));
    }

    #[test]
    fn export_errors_do_not_repeat_coordinates_or_timestamps() {
        let coordinate = export_error(ExportError::InvalidCoordinate(
            "latitude 91.1234567".to_owned(),
        ));
        assert!(!coordinate.to_string().contains("91.1234567"));
        let timestamp = export_error(ExportError::InvalidTimestamp(i64::MAX));
        assert!(!timestamp.to_string().contains("9223372036854775807"));
    }

    #[test]
    fn about_metadata_names_the_license_source_and_no_affiliation() {
        assert_eq!(ABOUT_LICENSE, "AGPL-3.0-or-later");
        assert_eq!(ABOUT_SOURCE_URL, "https://github.com/vkieling/huabridge");
        assert_eq!(ABOUT_NAME, "HuaBridge");
        assert!(ABOUT_TAGLINE.contains("unofficial"));
    }

    fn library() -> MusicLibrary {
        MusicLibrary {
            tracks: Vec::new(),
            playlists: Vec::new(),
            formats: vec!["mp3".to_owned(), "wav".to_owned(), "aac".to_owned()],
            max_tracks: Some(100),
            available_space_mb: Some(4_096),
            frame_count: 0,
            synced: true,
            read_at: "2026-11-22T16:38:00+01:00".to_owned(),
            incomplete: false,
        }
    }

    #[test]
    fn a_live_upload_needs_the_confirmation_dialog() {
        assert!(!watch_write_confirmed(false, false));
        assert!(watch_write_confirmed(false, true));
    }

    #[test]
    fn the_simulator_needs_no_confirmation() {
        assert!(watch_write_confirmed(true, false));
        assert!(watch_write_confirmed(true, true));
    }

    #[test]
    fn pairing_accepts_any_non_empty_device_id() {
        assert_eq!(
            pairing_device_id(" AA:BB:CC:DD:EE:FF ").expect("an address"),
            "AA:BB:CC:DD:EE:FF"
        );
        assert_eq!(
            pairing_device_id("aa:bb:cc:dd:ee:ff").expect("lowercase is kept as sent"),
            "aa:bb:cc:dd:ee:ff"
        );
        assert_eq!(
            pairing_device_id("  hw-watch-1  ").expect("an unusual helper id is accepted"),
            "hw-watch-1"
        );
        for empty in ["", "   ", "\t\n"] {
            assert!(
                matches!(pairing_device_id(empty), Err(CommandError::UnknownDevice)),
                "{empty:?} was accepted"
            );
        }
    }

    fn delete_library() -> MusicLibrary {
        MusicLibrary {
            tracks: vec![
                MusicTrackInfo {
                    index: Some(1),
                    title: "One".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "one.mp3".to_owned(),
                },
                MusicTrackInfo {
                    index: Some(7),
                    title: "Seven".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "seven.mp3".to_owned(),
                },
                MusicTrackInfo {
                    index: None,
                    title: "No id".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "no_id.mp3".to_owned(),
                },
            ],
            playlists: vec![
                PlaylistInfo {
                    id: Some(2),
                    name: "Morning".to_owned(),
                    tracks: 2,
                },
                PlaylistInfo {
                    id: None,
                    name: "No id".to_owned(),
                    tracks: 0,
                },
            ],
            ..library()
        }
    }

    #[test]
    fn a_delete_selection_uses_the_watch_ids_from_the_snapshot() {
        let request =
            music_delete_request(&delete_library(), &[7, 1, 7], &[2]).expect("valid selection");
        assert_eq!(request.track_ids, vec![7, 1]);
        assert_eq!(request.playlist_ids, vec![2]);
        assert_eq!(request.item_count(), 3);
    }

    #[test]
    fn a_delete_selection_must_match_the_saved_snapshot() {
        let error =
            music_delete_request(&delete_library(), &[99], &[]).expect_err("an unknown track");
        assert!(error.to_string().contains("no longer in the saved list"));
        let error =
            music_delete_request(&delete_library(), &[], &[99]).expect_err("an unknown playlist");
        assert!(error.to_string().contains("no longer in the saved list"));
        // The two rows without an id cannot be addressed and are not selectable in the screen.
        assert_eq!(delete_library().tracks[2].index, None);
        assert_eq!(delete_library().playlists[1].id, None);
    }

    #[test]
    fn all_songs_is_not_a_playlist_and_an_empty_selection_is_refused() {
        assert!(
            music_delete_request(&delete_library(), &[], &[0])
                .expect_err("all songs")
                .to_string()
                .contains("not a playlist")
        );
        assert!(
            music_delete_request(&delete_library(), &[], &[])
                .expect_err("empty")
                .to_string()
                .contains("Nothing was selected")
        );
    }

    #[test]
    fn an_unread_or_partial_snapshot_cannot_be_deleted_against() {
        let mut unread = delete_library();
        unread.synced = false;
        assert_eq!(
            music_delete_request(&unread, &[1], &[])
                .expect_err("unread")
                .to_string(),
            format!("The music delete failed: {MUSIC_NOT_READ}")
        );
        let mut partial = delete_library();
        partial.incomplete = true;
        assert!(
            music_delete_request(&partial, &[1], &[])
                .expect_err("partial")
                .to_string()
                .contains("only part of the watch's library")
        );
    }

    #[test]
    fn an_unsupported_extension_is_refused_with_the_supported_list() {
        assert_eq!(
            music_upload_problem("track.ogg", 1_000, &library()).as_deref(),
            Some("This watch does not accept ogg files (supported: mp3, wav, aac)")
        );
        assert_eq!(
            music_upload_problem("track", 1_000, &library()).as_deref(),
            Some(
                "This watch does not accept files without an extension (supported: mp3, wav, aac)"
            )
        );
    }

    #[test]
    fn a_supported_extension_is_case_insensitive() {
        assert_eq!(music_upload_problem("track.MP3", 1_000, &library()), None);
    }

    #[test]
    fn four_digit_megabytes_leave_room_for_a_short_track() {
        // The real watch reports its free space in MB; a 4-digit value is not 4 KB.
        let mut library = library();
        library.available_space_mb = Some(4_198);
        assert_eq!(
            music_upload_problem("track.mp3", 860 * 1024, &library),
            None
        );
        assert_eq!(
            music_upload_problem("track.mp3", 4_198 * 1024 * 1024, &library),
            None
        );
    }

    #[test]
    fn zero_megabytes_refuses_any_file() {
        // A full watch reports 0 MB and no file fits.
        let mut library = library();
        library.available_space_mb = Some(0);
        assert_eq!(
            music_upload_problem("track.mp3", 860 * 1024, &library).as_deref(),
            Some("This file is 860 KB, larger than the watch's 0 MB of free space.")
        );
    }

    #[test]
    fn a_file_larger_than_the_reported_megabytes_is_refused() {
        let mut library = library();
        library.available_space_mb = Some(1);
        assert_eq!(music_upload_problem("track.mp3", 1_025, &library), None);
        assert_eq!(
            music_upload_problem("track.mp3", 1024 * 1024 + 1, &library).as_deref(),
            Some("This file is 1025 KB, larger than the watch's 1 MB of free space.")
        );
    }

    #[test]
    fn a_full_track_list_is_refused() {
        let mut library = library();
        library.max_tracks = Some(1);
        library.tracks.push(crate::dto::MusicTrackInfo {
            index: Some(0),
            title: "Track".to_owned(),
            artist: "Artist".to_owned(),
            file: "track.mp3".to_owned(),
        });
        assert_eq!(
            music_upload_problem("track.mp3", 1_000, &library).as_deref(),
            Some("This watch already stores its maximum of 1 tracks.")
        );
    }

    #[test]
    fn an_unread_music_area_asks_for_a_sync_first() {
        let mut library = library();
        library.synced = false;
        assert_eq!(
            music_upload_problem("track.mp3", 1_000, &library).as_deref(),
            Some(MUSIC_NOT_READ)
        );
    }

    #[test]
    fn an_unreachable_delete_open_names_huawei_health_and_says_nothing_was_deleted() {
        let error = music_delete_open_error(ConnectError::Transport(
            huabridge_transport::TransportError::Timeout,
        ));
        let message = error.to_string();
        assert!(message.starts_with("The music delete failed:"));
        assert!(message.contains("Huawei Health"), "{message}");
        assert!(message.contains("Nothing was deleted"), "{message}");
        assert!(message.contains("no automatic retry"), "{message}");
        assert!(
            !message.contains("transport timed out"),
            "the raw helper timeout is replaced: {message}"
        );
    }

    #[test]
    fn a_rejected_credential_keeps_the_pairing_repair_wording() {
        let error = music_delete_open_error(ConnectError::StoredCredentialRejected {
            stage: huabridge_session::connect::ConnectStage::Authenticating,
        });
        let message = error.to_string();
        assert!(
            message.contains("no longer accepts this computer's stored pairing"),
            "{message}"
        );
        assert!(!message.contains("Nothing was deleted"), "{message}");
    }

    fn seed_pairing(directory: &std::path::Path, account_id: &str) {
        use huabridge_session::credentials::CredentialStore as _;
        use huabridge_store::credential_file::{AuthCredentialRecord, account_fingerprint};
        let record = AuthCredentialRecord {
            version: 1,
            account_fingerprint: account_fingerprint(account_id),
            credential: vec![0x5a; 32],
            authentication_mode: None,
        };
        huabridge_store::credential_file::FileCredentialStore::new(
            directory.join("credentials.json"),
        )
        .write(
            huabridge_session::credentials::CredentialSlot::PersistentAuthCredential,
            Some("AA:BB:CC:DD:EE:FF"),
            &record.encode().expect("encode credential"),
        )
        .expect("write credential");
    }

    #[test]
    fn changing_the_account_needs_confirmation_when_a_saved_pairing_is_affected() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_pairing(directory.path(), "1111111111111");
        let state = AppState::for_test(directory.path());
        let file = directory.path().join("account.json");
        let account = Account::new("2222222222222").expect("valid id");

        assert!(matches!(
            apply_account_change(&state, &account, &file, false),
            Err(CommandError::AccountConfirmationRequired)
        ));
        assert!(
            huabridge_session::account::read_account_file_at(&file)
                .expect("read")
                .is_none(),
            "a refused change writes nothing"
        );

        let status = apply_account_change(&state, &account, &file, true).expect("confirmed change");
        assert!(status.configured);
        assert_eq!(status.source, "app");
        assert_eq!(status.masked.as_deref(), Some("•••••••••2222"));
        assert_eq!(status.pairings_affected, 1);
        assert_eq!(
            huabridge_session::account::read_account_file_at(&file)
                .expect("read")
                .expect("value")
                .id(),
            "2222222222222"
        );
    }

    #[test]
    fn the_account_sources_map_to_the_ui_names() {
        assert_eq!(desktop_source_label(AccountSourceKind::ConfigFile), "app");
        assert_eq!(
            desktop_source_label(AccountSourceKind::Environment),
            "environment"
        );
        assert_eq!(desktop_source_label(AccountSourceKind::DotEnv), "dotenv");
    }

    #[test]
    fn clearing_the_app_value_falls_back_to_the_environment() {
        let directory = tempfile::tempdir().expect("temp dir");
        let state = AppState::for_test(directory.path());
        let file = directory.path().join("account.json");
        huabridge_session::account::save_account_to(
            &file,
            &Account::new("1111111111111").expect("valid"),
        )
        .expect("save");

        let app = account_status_from(
            &state,
            huabridge_session::account::resolve_desktop_from(&[], directory.path(), Some(&file)),
        )
        .expect("app status");
        assert_eq!(app.source, "app");

        huabridge_session::account::clear_account_file_at(&file).expect("clear");
        let none = account_status_from(
            &state,
            huabridge_session::account::resolve_desktop_from(&[], directory.path(), Some(&file)),
        )
        .expect("none status");
        assert!(!none.configured);
        assert_eq!(none.source, "none");
        assert!(none.masked.is_none());

        let environment = vec![(
            huabridge_session::account::ACCOUNT_ENV.to_owned(),
            "3333333333333".to_owned(),
        )];
        let env = account_status_from(
            &state,
            huabridge_session::account::resolve_desktop_from(
                &environment,
                directory.path(),
                Some(&file),
            ),
        )
        .expect("environment status");
        assert!(env.configured);
        assert_eq!(env.source, "environment");
        assert_eq!(env.masked.as_deref(), Some("•••••••••3333"));
    }

    #[test]
    fn sync_timing_alone_does_not_enable_wire_or_provider_trace() {
        assert_eq!(trace_filter(false, false), None);
        let sync = trace_filter(false, true).expect("sync timing filter");
        assert_eq!(sync, "huabridge_sync_timing=debug");
        assert!(!sync.contains("huabridge_proto::trace"));
        assert!(!sync.contains("huabridge_session::channel"));
        assert!(!sync.contains("huabridge_transport::swift_helper"));
        assert!(!sync.contains("huabridge_desktop_lib::providers"));
    }

    fn watchface_read(active: &str) -> huabridge_proto::codec::watchface::WatchfacesRead {
        use huabridge_proto::codec::watchface::WatchfaceFace;
        let face = |name: &str, kind: u64| WatchfaceFace {
            file_name: Some(name.to_owned()),
            version: Some("1.0".to_owned()),
            r#type: Some(kind),
            ..WatchfaceFace::default()
        };
        huabridge_proto::codec::watchface::WatchfacesRead {
            faces: vec![
                face("face_a", if active == "face_a" { 0x01 } else { 0x00 }),
                face("face_b", if active == "face_b" { 0x01 } else { 0x00 }),
            ],
            names: Some(std::collections::BTreeMap::from([
                ("face_a".to_owned(), "Face A".to_owned()),
                ("face_b".to_owned(), "Face B".to_owned()),
            ])),
            ..huabridge_proto::codec::watchface::WatchfacesRead::default()
        }
    }

    #[test]
    fn a_not_applied_watchface_still_writes_the_reread_list_to_the_cache() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = crate::cache::AreaCache::new(directory.path(), "AA:BB:CC:DD:EE:FF");
        write_watchface_cache(&cache, &watchface_read("face_a")).expect("seed cache");

        let refreshed = watchface_read("face_b");
        let error = finish_watchface_manage(
            &cache,
            Err(
                huabridge_session::watchface_manage::WatchfaceManageError::NotApplied {
                    operation: "activate",
                    code: Some(0),
                    result: "7f = 0x00000000".to_owned(),
                    read: Box::new(refreshed.clone()),
                },
            ),
        )
        .expect_err("a list that did not change is an error");
        assert!(error.to_string().contains("did not apply"), "{error}");

        let cached: huabridge_proto::codec::watchface::WatchfacesRead = serde_json::from_value(
            cache
                .read("watchfaces")
                .expect("cache read")
                .expect("cache document"),
        )
        .expect("watchfaces document");
        let active = cached
            .faces
            .iter()
            .find(|face| face.r#type.unwrap_or(0) & 0x01 != 0)
            .and_then(|face| face.file_name.clone());
        assert_eq!(
            active.as_deref(),
            Some("face_b"),
            "the dialog's error path still caches the watch's real active face"
        );
    }

    #[test]
    fn a_successful_watchface_operation_also_writes_the_cache() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = crate::cache::AreaCache::new(directory.path(), "AA:BB:CC:DD:EE:FF");
        let read = watchface_read("face_b");
        let outcome = huabridge_session::watchface_manage::WatchfaceManageOutcome {
            operation: huabridge_proto::codec::watchface::WatchfaceOperation::Activate,
            file_name: "face_b".to_owned(),
            version: "1.0".to_owned(),
            acknowledged: true,
            result_code: Some(0),
            active_after: Some("face_b".to_owned()),
            faces: read.faces.clone(),
            names: read.names.clone().unwrap_or_default(),
            elapsed: std::time::Duration::ZERO,
        };
        let finished = finish_watchface_manage(&cache, Ok(outcome)).expect("applied");
        assert_eq!(finished.result_code, Some(0));
        assert!(cache.read("watchfaces").expect("cache read").is_some());
    }

    #[test]
    fn live_alarm_editing_stays_disabled_until_the_hardware_verification_flag() {
        assert!(
            !live_alarm_edit_allowed(false),
            "live alarm editing must stay off until the Fit 4 run is complete"
        );
        assert!(
            live_alarm_edit_allowed(true),
            "the simulator stays editable"
        );
        assert!(
            huabridge_session::areas::alarms::LIVE_ALARM_EDIT_PENDING_NOTE
                .contains("verified on real hardware")
        );
    }

    #[test]
    fn the_wire_trace_keeps_every_directive_when_sync_timing_is_added() {
        let trace = trace_filter(true, false).expect("trace filter");
        for directive in [
            "huabridge_proto::trace=debug",
            "huabridge_session::channel=debug",
            "huabridge_session::connect=debug",
            "huabridge_session::music_upload=debug",
            "huabridge_session::music_manage=debug",
            "huabridge_transport::swift_helper=debug",
            "huabridge_desktop_lib::providers=debug",
        ] {
            assert!(trace.contains(directive), "missing {directive}: {trace}");
        }
        assert!(!trace.contains("huabridge_sync_timing"));

        let both = trace_filter(true, true).expect("trace and sync timing");
        assert!(both.starts_with("huabridge_sync_timing=debug,"));
        for directive in [
            "huabridge_proto::trace=debug",
            "huabridge_session::channel=debug",
            "huabridge_session::connect=debug",
            "huabridge_session::music_upload=debug",
            "huabridge_session::music_manage=debug",
            "huabridge_transport::swift_helper=debug",
            "huabridge_desktop_lib::providers=debug",
        ] {
            assert!(both.contains(directive), "missing {directive}: {both}");
        }
    }
}
