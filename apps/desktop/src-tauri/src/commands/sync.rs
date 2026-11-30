//! Starting, cancelling and reading one sync run.

use super::*;

/// Starts one sync of the requested areas.
///
/// # Errors
///
/// [`CommandError`] for a second concurrent run, an unknown area and the session's own errors.
#[tauri::command]
#[specta::specta]
pub(crate) async fn start_sync(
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
pub(crate) fn cancel_sync(state: State<'_, Arc<AppState>>) -> CommandResult<()> {
    state.cancel_sync()
}

/// The recent sync log, newest first.
///
/// # Errors
///
/// [`CommandError::Store`] when the store cannot be opened.
#[tauri::command]
#[specta::specta]
pub(crate) fn sync_log(state: State<'_, Arc<AppState>>, limit: u32) -> CommandResult<Vec<SyncRun>> {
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
pub(crate) fn sync_status(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<AreaSyncStatus>> {
    let (address, _) = state.current_device();
    state.with_database(|database| crate::queries::area_sync_status(database, &address))
}

/// The durable read status of the basic-sleep, detailed-sleep and stress sources.
///
/// # Errors
///
/// [`CommandError::Store`] when the store cannot be opened.
#[tauri::command]
#[specta::specta]
pub(crate) fn source_status(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<SourceStatus>> {
    let (address, _) = state.current_device();
    state.with_database(|database| crate::queries::source_statuses(database, &address))
}

/* ------------------------------------------------------------------- health */
