//! Music upload, the pre-upload check and library deletion.

use super::*;

/// Message when the music area has never been read, so the local check has no capabilities.
pub use huabridge_session::music_upload::MUSIC_NOT_READ;

/// The capability values the shared pre-upload check needs, from the cached music library.
///
/// The check itself lives in `huabridge_session::music_upload::upload_problem` so the CLI, this
/// command and the screen's TypeScript copy give the same answer.
#[must_use]
pub(crate) fn upload_capabilities(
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
pub(crate) fn music_upload_problem(
    file_name: &str,
    file_size: u64,
    library: &MusicLibrary,
) -> Option<String> {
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
pub(crate) async fn upload_music(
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
    let library = crate::queries::music_library(&cache)?;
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
pub(crate) async fn perform_music_upload(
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

/// The app-local YouTube library, with `onWatch` reconciled against the cached watch list.
///
/// # Errors
///
/// [`CommandError::Youtube`] when the manifest cannot be read.
#[tauri::command]
#[specta::specta]
pub(crate) fn library_tracks(state: State<'_, Arc<AppState>>) -> CommandResult<LibrarySummary> {
    let state = shared(&state);
    let youtube = youtube_for(&state)?;
    let (address, _) = state.current_device();
    let watch = if address.is_empty() {
        None
    } else {
        state
            .cache(&address)
            .ok()
            .and_then(|cache| crate::queries::music_library(&cache).ok())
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
pub(crate) fn library_delete(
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
pub(crate) async fn upload_library_track(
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
    let library = crate::queries::music_library(&cache)?;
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
pub(crate) fn music_delete_request(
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
pub(crate) fn music_delete_open_error(error: ConnectError) -> CommandError {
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
pub(crate) async fn delete_music(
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
    let library = crate::queries::music_library(&cache)?;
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
