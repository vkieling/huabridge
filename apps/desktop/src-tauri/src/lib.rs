//! Tauri commands, events and the application builder.
//!
//! The backend is deliberately thin: `huawei-session` opens and reads, `huawei-store` persists
//! and queries, and this crate only maps those results onto the DTOs in [`dto`] and emits the
//! events the screens listen to. No command writes a health value to the trace, the log or an
//! error string.
//!
//! Command and event names are the contract with `apps/desktop/ui/src/data/tauri.ts`; the
//! TypeScript bindings are regenerated from `collect_commands!`/`collect_events!` by a debug
//! build.

#![allow(unused_crate_dependencies)]
#![forbid(unsafe_code)]

pub mod cache;
pub mod demo;
pub mod dto;
pub mod error;
pub mod opener;
pub mod pair;
pub mod persist;
pub mod queries;
pub mod state;
pub mod sync;
pub mod time;

use std::sync::Arc;

use serde::Serialize;
use specta::Type;
use tauri::{AppHandle, Manager as _, State};
use tauri_specta::{Builder, Event as _};

use huawei_transport::Discovery as _;

use dto::{
    AreaSyncStatus, CapabilityReport, ConnectionSnapshot, DayMetric, DaySummary, DemoStatus,
    DeviceInfo, DeviceSummary, PairOutcome, PairProgress, SleepNight, SyncProgress, SyncRequest,
    SyncRun, SyncTrigger, TraceEvent, WorkoutDetailPayload, WorkoutSummary,
};
use error::CommandResult;
use pair::{PairObserver, pair as run_pair};
use state::AppState;
use sync::{SyncObserver, demo_store_is_empty, seed_demo, start_sync as run_sync};

/// Liveness reply kept from Phase 0a, so an old bundle can prove the IPC path still works.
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

/* --------------------------------------------------------------------- link */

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
            firmware: demo::DEMO_FIRMWARE.to_owned(),
            address_masked: time::mask_address(&address),
            paired: true,
            last_seen,
        }]);
    }
    let helper = huawei_transport::swift_helper::process::SwiftHelper::spawn_resolved().await?;
    let discovery = helper.discovery();
    let devices = discovery.paired_devices().await?;
    let mut summaries = Vec::with_capacity(devices.len());
    for device in devices {
        let record = state
            .with_database(|database| Ok(database.device(&device.address)?))
            .ok()
            .flatten();
        let paired_name = device.name;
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
        summaries.push(DeviceSummary {
            address_masked: time::mask_address(&device.address),
            id: device.address,
            name,
            model,
            firmware: record
                .as_ref()
                .and_then(|record| record.firmware.clone())
                .unwrap_or_default(),
            paired: true,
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

/// Demo-mode status.
#[tauri::command]
#[specta::specta]
fn demo_status(state: State<'_, Arc<AppState>>) -> DemoStatus {
    state.demo_status()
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
) -> CommandResult<DemoStatus> {
    let state = shared(&state);
    state.set_demo(enabled)?;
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

/// The workouts in the cache, newest first.
///
/// # Errors
///
/// [`CommandError`] for a cache failure.
#[tauri::command]
#[specta::specta]
fn workouts(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<WorkoutSummary>> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    queries::workouts(&cache)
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
    run_pair(state, observer, device_id, confirmed).await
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
            list_devices,
            connection,
            demo_status,
            set_demo_mode,
            start_sync,
            cancel_sync,
            sync_log,
            sync_status,
            day_summary,
            daily_metrics,
            sleep_nights,
            sleep_night,
            workouts,
            workout,
            device_info,
            capabilities,
            trace_events,
            pair,
        ])
        .events(tauri_specta::collect_events![
            ConnectionSnapshot,
            SyncProgress,
            TraceEvent,
            PairProgress,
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
pub fn run() {
    let state = match AppState::new() {
        Ok(state) => Arc::new(state),
        Err(error) => {
            tracing::error!(%error, "the desktop state could not be created");
            return;
        }
    };
    let mut builder = specta_builder();

    #[cfg(debug_assertions)]
    export_bindings(&mut builder);

    let invoke_handler = builder.invoke_handler();
    let result = tauri::Builder::default()
        .manage(state)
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
#[cfg(debug_assertions)]
fn export_bindings(builder: &mut Builder<tauri::Wry>) {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/src/bindings.ts");
    if let Err(error) = builder.export(specta_typescript::Typescript::default(), path) {
        tracing::warn!(%error, "could not export the TypeScript bindings");
    } else if let Err(error) = trim_trailing_whitespace(path) {
        tracing::warn!(%error, "could not tidy the TypeScript bindings");
    }
}
