use std::path::PathBuf;

use serde_json::{Map, Value};

use huabridge_proto::codec::music::{ALL_SONGS_PLAYLIST, OPERATION_SUCCESS};
use huabridge_session::connect::{AuthenticatedSession, ConnectError};
use huabridge_session::credentials::CredentialLifecycle;
use huabridge_session::music_manage::{DeleteMusicRequest, UNREACHABLE_DELETE_NOTE};
use huabridge_session::music_upload::{UploadOptions, UploadSessions};

use crate::backend::Backend;
use crate::output::{CliError, emit};

use super::util::{credential_required, require_write_support, resolve_account};

/// Options of one `music upload` command.
#[derive(Debug, Clone)]
pub struct MusicUploadArgs {
    /// Audio file to upload.
    pub file: PathBuf,
    /// `--title`.
    pub title: Option<String>,
    /// `--artist`.
    pub artist: Option<String>,
    /// `--confirm-upload`.
    pub confirm_upload: bool,
    /// `--experimental-ok`: acknowledge an experimental model's inherited behaviour.
    pub experimental_ok: bool,
}

/// `music upload`: send one audio file to the watch, traced step by step.
///
/// The upload is the watch-driven `28/02`–`28/08` sequence of `docs/data/music-upload.md`. This
/// command is the traced live run the diagnostics flow needs: it reads the `25/04` capabilities and
/// the stored tracks first, applies the same pre-upload check as the desktop
/// ([`huabridge_session::music_upload::upload_problem`]), then opens a second, upload-only session and
/// prints every progress event the watch causes.
///
/// # Errors
///
/// [`CliError::Usage`] without `--confirm-upload` or a file name; [`CliError::Failure`] when the
/// file cannot be read, the credential is missing, the capabilities cannot be read, the check
/// refuses the file or the upload fails.
pub async fn music_upload(
    backend: &mut Backend,
    args: &MusicUploadArgs,
    json: bool,
) -> Result<(), CliError> {
    if !args.confirm_upload {
        return Err(CliError::usage(
            "music upload writes to the watch's music storage; re-run with --confirm-upload",
        ));
    }
    let data = std::fs::read(&args.file).map_err(|error| {
        CliError::failure(format!(
            "the file {} could not be read: {error}",
            args.file.display()
        ))
    })?;
    let file_name = args
        .file
        .file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| {
            CliError::usage(format!(
                "{} has no file name the watch can store",
                args.file.display()
            ))
        })?;
    let title = args
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| file_stem(&file_name));
    let artist = args
        .artist
        .as_deref()
        .map(str::trim)
        .filter(|artist| !artist.is_empty())
        .unwrap_or("Unknown artist")
        .to_owned();

    // Uploading needs an authenticated session; like `fetch`, this never binds or finishes a bind.
    let resolved = resolve_account()?;
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }

    let profile = backend.prepare_session().await?;
    require_write_support(&profile, args.experimental_ok)?;
    let size = u64::try_from(data.len()).unwrap_or(u64::MAX);
    let started = std::time::Instant::now();
    // With the account submitted on every connection a full song fits one connection for the Fit
    // 4 (`docs/data/fit4-observed.md` quirk 8). A model whose profile documents a connection limit
    // gets it as the per-connection budget; the watch still decides when the upload ends.
    let options = UploadOptions::for_profile(&profile);
    let first = backend
        .open_upload(&resolved.account, &profile)
        .await
        .map_err(|error| CliError::failure(error.to_string()))?;
    let mut sessions = BackendSessions {
        backend,
        account: resolved.account.clone(),
        profile: profile.clone(),
        max_connections: options.max_connections,
        current: first,
        previous: Vec::new(),
    };
    // The pre-upload check reads `25/04`/`25/05` on the connection the upload then uses, so a
    // successful upload opens one connection instead of a read-only one plus the upload.
    let capabilities =
        match huabridge_session::music_upload::read_upload_capabilities(sessions.session()).await {
            Ok(capabilities) => capabilities,
            Err(error) => {
                sessions.session().close().await;
                return Err(CliError::failure(format!(
                    "the watch's music capabilities could not be read: {error}"
                )));
            }
        };
    if let Some(problem) =
        huabridge_session::music_upload::upload_problem(&file_name, size, &capabilities)
    {
        sessions.session().close().await;
        return Err(CliError::failure(problem));
    }

    eprintln!(
        "This writes to your watch: uploads {file_name} ({} KB).",
        size.saturating_add(1023) / 1024
    );
    let metadata = huabridge_session::music_upload::MusicUploadMetadata {
        file_name: file_name.clone(),
        title: title.clone(),
        artist: artist.clone(),
    };
    let mut progress = |event: huabridge_session::music_upload::UploadProgress| {
        let transfer = event.transfer();
        let prefix = if event.connection > 1 {
            format!("connection {} · ", event.connection)
        } else {
            String::new()
        };
        eprintln!(
            "… {prefix}{} {} ({:.1} KB/s)",
            event.stage.as_str(),
            transfer,
            transfer.kibibytes_per_second()
        );
    };
    let outcome = huabridge_session::music_upload::upload_music(
        &mut sessions,
        &options,
        &data,
        &metadata,
        &mut progress,
    )
    .await
    .map_err(|error| CliError::failure(error.description()))?;
    sessions.session().close().await;

    let mut result = Map::new();
    result.insert("fileName".to_owned(), Value::String(outcome.file_name));
    result.insert("title".to_owned(), Value::String(outcome.title));
    result.insert("artist".to_owned(), Value::String(outcome.artist));
    result.insert("fileId".to_owned(), Value::from(outcome.file_id));
    result.insert(
        "songIndex".to_owned(),
        outcome.song_index.map_or(Value::Null, Value::from),
    );
    result.insert("bytesSent".to_owned(), Value::from(outcome.bytes_sent));
    result.insert(
        "elapsedMs".to_owned(),
        Value::from(u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX)),
    );
    result.insert("connections".to_owned(), Value::from(outcome.connections));
    result.insert("restarted".to_owned(), Value::Bool(outcome.restarted));
    result.insert(
        "metadataSent".to_owned(),
        Value::Bool(outcome.metadata_sent),
    );
    result.insert(
        "watchFileName".to_owned(),
        outcome
            .watch_file_name
            .clone()
            .map_or(Value::Null, Value::String),
    );
    let transfer = huabridge_session::music_upload::TransferProgress {
        sent: outcome.bytes_sent,
        total: size,
        elapsed: outcome.elapsed,
    };
    emit(&result, json, || {
        println!("Uploaded {file_name}.");
        if outcome.metadata_sent {
            println!(
                "The watch stored \"{}\" by {}{}.",
                title,
                artist,
                outcome
                    .song_index
                    .map(|index| format!(" as track {index}"))
                    .unwrap_or_default()
            );
            if let Some(watch_name) = outcome
                .watch_file_name
                .as_deref()
                .filter(|name| *name != file_name)
            {
                println!("The watch lists the file under its own name {watch_name}.");
            }
        } else {
            println!(
                "The watch did not ask for the title and artist before the host closed the \
                 connection, so it keeps its own name for the track."
            );
        }
        println!(
            "{} bytes in {:.1} s ({:.1} KB/s, {:.1} s wall clock).",
            outcome.bytes_sent,
            outcome.elapsed.as_secs_f64(),
            transfer.kibibytes_per_second(),
            started.elapsed().as_secs_f64()
        );
        if outcome.connections > 1 {
            println!(
                "Took {} connections; the watch ended the first and the upload resumed at the \"
                offset it reported.",
                outcome.connections
            );
        }
        if outcome.restarted {
            println!("The watch restarted the upload from zero at least once.");
        }
    });
    Ok(())
}

/// Options of one `music delete` command.
#[derive(Debug, Clone)]
pub struct MusicDeleteArgs {
    /// `--track-id`, the `25/05` tag `04` index.
    pub track_ids: Vec<u16>,
    /// `--playlist-id`, the `25/06` tag `03` id.
    pub playlist_ids: Vec<u16>,
    /// `--yes`: actually send the `25/08` operations.
    pub yes: bool,
    /// `--experimental-ok`: acknowledge an experimental model's inherited behaviour.
    pub experimental_ok: bool,
}

/// `music delete`: remove selected songs and playlists with `25/08`.
///
/// Without `--yes` this never connects: it echoes the ids it would send and exits. With `--yes` it
/// checks the stored credential, opens one [`huabridge_session::connect::SessionIntent::MusicManage`]
/// session through [`Backend::open_manage`] and runs
/// [`huabridge_session::music_manage::delete_music`] once. Songs travel together in operation `4` with
/// playlist `0` ("All songs"); each playlist is one operation `1`. Nothing is retried, and there is
/// no follow-up read: `fetch music` is the authoritative list after a delete.
///
/// # Errors
///
/// [`CliError::Usage`] for an empty selection or playlist `0`; [`CliError::Failure`] when the
/// account or credential is missing, the session cannot open, or the watch refuses an operation.
pub async fn music_delete(
    backend: &mut Backend,
    args: &MusicDeleteArgs,
    json: bool,
) -> Result<(), CliError> {
    let request = DeleteMusicRequest {
        track_ids: unique_ids(&args.track_ids),
        playlist_ids: unique_ids(&args.playlist_ids),
    };
    if request.is_empty() {
        return Err(CliError::usage(
            "music delete needs at least one --track-id or --playlist-id",
        ));
    }
    if request.playlist_ids.contains(&ALL_SONGS_PLAYLIST) {
        return Err(CliError::usage(
            "'All songs' is not a playlist that can be deleted",
        ));
    }

    if !args.yes {
        let mut result = Map::new();
        result.insert("ok".to_owned(), Value::Bool(false));
        result.insert("dryRun".to_owned(), Value::Bool(true));
        result.insert("trackIds".to_owned(), id_values(&request.track_ids));
        result.insert("playlistIds".to_owned(), id_values(&request.playlist_ids));
        result.insert(
            "operations".to_owned(),
            Value::Array(delete_operations(&request, None)),
        );
        emit(&result, json, || {
            println!("Dry run: the watch is not contacted.");
            println!(
                "Would delete {} track{} from All songs and {} playlist{}.",
                request.track_ids.len(),
                plural(request.track_ids.len()),
                request.playlist_ids.len(),
                plural(request.playlist_ids.len())
            );
            if !request.track_ids.is_empty() {
                println!("  track ids: {}", join_ids(&request.track_ids));
            }
            if !request.playlist_ids.is_empty() {
                println!("  playlist ids: {}", join_ids(&request.playlist_ids));
            }
            println!("Re-run with --yes to send the 25/08 operation(s).");
        });
        return Ok(());
    }

    // Deleting needs an authenticated session; like `fetch`, this never binds or finishes a bind.
    let resolved = resolve_account()?;
    let lifecycle = CredentialLifecycle::new(backend.store());
    match lifecycle.verified_credential(resolved.account.id(), Some(backend.address())) {
        Ok(Some(_)) => {}
        Ok(None) => return Err(credential_required()),
        Err(error) => return Err(CliError::failure(error.to_string())),
    }

    let profile = backend.prepare_session().await?;
    require_write_support(&profile, args.experimental_ok)?;
    eprintln!(
        "This writes to your watch: deletes {} track{} and {} playlist{}.",
        request.track_ids.len(),
        plural(request.track_ids.len()),
        request.playlist_ids.len(),
        plural(request.playlist_ids.len())
    );
    let mut connected = backend
        .open_manage(&resolved.account, &profile)
        .await
        .map_err(|error| {
            if error.is_unreachable() {
                CliError::failure(UNREACHABLE_DELETE_NOTE)
            } else {
                CliError::failure(error.to_string())
            }
        })?;
    let outcome =
        huabridge_session::music_manage::delete_music(&mut connected.session, &request).await;
    connected.session.close().await;
    let outcome = outcome.map_err(|error| CliError::failure(error.description()))?;

    let mut result = Map::new();
    result.insert("ok".to_owned(), Value::Bool(true));
    result.insert("dryRun".to_owned(), Value::Bool(false));
    result.insert(
        "deletedTrackIds".to_owned(),
        id_values(&outcome.deleted_track_ids),
    );
    result.insert(
        "deletedPlaylistIds".to_owned(),
        id_values(&outcome.deleted_playlist_ids),
    );
    result.insert(
        "operations".to_owned(),
        Value::Array(delete_operations(&request, Some(OPERATION_SUCCESS))),
    );
    result.insert(
        "elapsedMs".to_owned(),
        Value::from(u64::try_from(outcome.elapsed.as_millis()).unwrap_or(u64::MAX)),
    );
    emit(&result, json, || {
        println!(
            "Deleted {} track{} and {} playlist{} from the watch.",
            outcome.deleted_track_ids.len(),
            plural(outcome.deleted_track_ids.len()),
            outcome.deleted_playlist_ids.len(),
            plural(outcome.deleted_playlist_ids.len())
        );
        if !outcome.deleted_track_ids.is_empty() {
            println!("  track ids: {}", join_ids(&outcome.deleted_track_ids));
        }
        if !outcome.deleted_playlist_ids.is_empty() {
            println!(
                "  playlist ids: {}",
                join_ids(&outcome.deleted_playlist_ids)
            );
        }
        println!("Run `fetch music` to read the watch's list again.");
    });
    Ok(())
}

/// One JSON object per operation the request sends.
///
/// `result_code` is `None` for the dry run, because nothing was sent. A completed run reports the
/// watch's success code for every operation: `delete_music` only returns `Ok` after each reply
/// carried it.
fn delete_operations(request: &DeleteMusicRequest, result_code: Option<u32>) -> Vec<Value> {
    let mut operations = Vec::new();
    if !request.track_ids.is_empty() {
        let mut operation = Map::new();
        operation.insert(
            "operation".to_owned(),
            Value::String("deleteSongs".to_owned()),
        );
        operation.insert("playlistId".to_owned(), Value::from(ALL_SONGS_PLAYLIST));
        operation.insert("trackIds".to_owned(), id_values(&request.track_ids));
        if let Some(code) = result_code {
            operation.insert("resultCode".to_owned(), Value::from(code));
        }
        operations.push(Value::Object(operation));
    }
    for playlist_id in &request.playlist_ids {
        let mut operation = Map::new();
        operation.insert(
            "operation".to_owned(),
            Value::String("deletePlaylist".to_owned()),
        );
        operation.insert("playlistId".to_owned(), Value::from(*playlist_id));
        if let Some(code) = result_code {
            operation.insert("resultCode".to_owned(), Value::from(code));
        }
        operations.push(Value::Object(operation));
    }
    operations
}

/// Preserves the caller's order while dropping a repeated id, as the session does before sending.
fn unique_ids(ids: &[u16]) -> Vec<u16> {
    let mut unique = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique.contains(id) {
            unique.push(*id);
        }
    }
    unique
}

/// A JSON array of numeric ids.
fn id_values(ids: &[u16]) -> Value {
    Value::Array(ids.iter().map(|id| Value::from(*id)).collect())
}

/// `"s"` for any count other than one.
fn plural(count: usize) -> &'static str {
    if count == 1 { "" } else { "s" }
}

/// The ids as a comma-separated list.
fn join_ids(ids: &[u16]) -> String {
    ids.iter()
        .map(u16::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The sessions `music upload` runs on: one fresh connection per attempt, through the same
/// [`Backend::open_upload`] path the first connection uses. A bind never happens here.
struct BackendSessions<'a> {
    backend: &'a Backend,
    account: huabridge_session::account::Account,
    profile: huabridge_devices::profile::DeviceProfile,
    /// Connection cap, for the reconnect line.
    max_connections: u32,
    /// The connection the upload is using.
    current: crate::backend::Connected,
    /// Connections the upload has closed; each one's helper process is already terminated.
    previous: Vec<crate::backend::Connected>,
}

impl UploadSessions for BackendSessions<'_> {
    fn session(&mut self) -> &mut AuthenticatedSession {
        &mut self.current.session
    }

    async fn connect(&mut self) -> Result<(), ConnectError> {
        let connection = u32::try_from(self.previous.len()).unwrap_or(u32::MAX) + 2;
        eprintln!(
            "… reconnecting for the upload: connection {connection} of {}",
            self.max_connections
        );
        let next = self
            .backend
            .open_upload(&self.account, &self.profile)
            .await?;
        let previous = std::mem::replace(&mut self.current, next);
        self.previous.push(previous);
        Ok(())
    }
}

/// The file name without its extension, or the whole name when it has none.
fn file_stem(name: &str) -> String {
    name.rsplit_once('.')
        .map_or_else(|| name.to_owned(), |(stem, _)| stem.to_owned())
}
