//! Watchface activation and deletion with cache readback.

use super::*;

/// Checks a watchface change against the cached list before a connection opens.
///
/// The screen disables the impossible actions, and the session repeats these rules against a fresh
/// `27/02`; this check closes the window between the rendered snapshot and the command. The cached
/// list is only trusted when it contains the face; a delete of a factory or the current face is
/// refused here with a message the screen can show.
pub(crate) fn watchface_target(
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
pub(crate) fn codec_watchface_operation(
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
pub(crate) fn write_watchface_cache(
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
pub(crate) fn finish_watchface_manage(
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
pub(crate) async fn manage_watchface(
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
    let faces = crate::queries::watchfaces(&cache)?;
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
    let faces = crate::queries::watchface_infos(&outcome.read());
    Ok(WatchfaceManageResult {
        operation,
        file_name: outcome.file_name,
        acknowledged: outcome.acknowledged,
        active_after: outcome.active_after,
        faces,
        elapsed_ms: u32::try_from(outcome.elapsed.as_millis()).unwrap_or(u32::MAX),
    })
}
