//! Trace reads and pairing.

use super::*;

/// Trace lines newer than `after_seq`.
#[tauri::command]
#[specta::specta]
pub(crate) fn trace_events(state: State<'_, Arc<AppState>>, after_seq: u32) -> Vec<TraceEvent> {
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
pub(crate) async fn pair(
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
pub(crate) fn pairing_device_id(device_id: &str) -> CommandResult<String> {
    let trimmed = device_id.trim();
    if trimmed.is_empty() {
        return Err(CommandError::UnknownDevice);
    }
    Ok(trimmed.to_owned())
}

/* ------------------------------------------------------------------- wiring */
