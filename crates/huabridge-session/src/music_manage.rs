//! Music deletion over `25/08` (`MusicOperation`).
//!
//! Port of the delete paths in Gadgetbridge's music manager:
//! `MusicManagerActivity.deletePlaylistFromDevice` sends operation `1` with the playlist id, and
//! `MusicManagerActivity.deleteMusicFromDevice` sends operation `4` with a list of music ids and
//! the selected playlist id. Playlist id `0` is the local "All songs" pseudo-playlist
//! (`initPlaylists`), so operation `4` with id `0` deletes the songs **from the watch**; any other
//! id would only remove them from that playlist.
//!
//! This reader never fetches playlist membership (`25/07`), so this build offers only All-songs
//! deletion and playlist deletion. One request carries every selected song id, exactly as
//! Gadgetbridge builds tag `04`; several playlists are several sequential requests on the same
//! session, and the first refusal stops the rest. Nothing is retried automatically.
//!
//! The watch's success code is `0x000186A0`, which `HuaweiMusicManager.onMusicOperationResponse`
//! compares before it updates the local list (`GBDeviceMusicUpdate`). Availability follows the
//! `25/04` music capability exactly as Gadgetbridge's music-management screen does:
//! `HuaweiState.supportsMusicUploading()` is `supportsCommandForService(0x25, 0x04)`, and the
//! coordinator exposes management after the music info parameters were read
//! (`HuaweiCoordinator`). The desktop already has a music snapshot for the second half, so a watch
//! without `25/04` is refused as unsupported. Discovery never asks for `25/08`, so the `01/03`
//! request stays byte-identical to Gadgetbridge's. See `docs/data/other.md`, "Music operations".
//! The Fit 4 accepted the one-song delete live on 2026-11-24 (`docs/data/fit4-observed.md` quirk 18):
//! `7f` = 100000, the list lost the song, and the playlists stayed.

use std::time::Duration;

use thiserror::Error;
use tokio::time::Instant;

use huabridge_proto::codec::music::ALL_SONGS_PLAYLIST;
use huabridge_proto::codec::music::{self, MusicOperation};

use crate::channel::{ChannelError, EncryptedRequest};
use crate::connect::AuthenticatedSession;

/// Deadline for one music-operation reply.
///
/// The delete is a single request and reply on the authenticated session; the watch answers at
/// once when it accepts. The value matches the per-step upload deadline and is the only bound a
/// caller gets, because nothing is retried.
pub const OPERATION_TIMEOUT: Duration = Duration::from_secs(10);

/// What a music delete reports when the watch never accepted the Bluetooth link.
///
/// Shared by the CLI and the desktop so a delete that dies at the helper's `open` step names the
/// Huawei Health hypothesis instead of a bare `transport timed out`, and says that nothing was
/// deleted and that no retry is attempted. The sync path's equivalent is
/// `apps/desktop/src-tauri/src/dto.rs`'s `UNREACHABLE_SYNC_NOTE`.
pub const UNREACHABLE_DELETE_NOTE: &str = "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then try again. Nothing was deleted, and there is no automatic retry.";

/// The songs and playlists one command asks the watch to delete.
///
/// The ids are the watch's own: a track's `25/05` tag `04` index (`music::Track::index`, which is
/// `GBDeviceMusic.getId()`) and a playlist's `25/06` tag `03` id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeleteMusicRequest {
    /// Music ids to delete from the watch, sent together in one operation `4`.
    pub track_ids: Vec<u16>,
    /// Playlist ids to delete, one operation `1` each in this order.
    pub playlist_ids: Vec<u16>,
}

impl DeleteMusicRequest {
    /// True when there is nothing to delete.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.track_ids.is_empty() && self.playlist_ids.is_empty()
    }

    /// Number of selected rows, songs plus playlists.
    #[must_use]
    pub fn item_count(&self) -> usize {
        self.track_ids.len() + self.playlist_ids.len()
    }
}

/// What one successful delete run did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MusicDeleteOutcome {
    /// Song ids the watch acknowledged.
    pub deleted_track_ids: Vec<u16>,
    /// Playlist ids the watch acknowledged.
    pub deleted_playlist_ids: Vec<u16>,
    /// Time from the first request to the last reply.
    pub elapsed: Duration,
}

impl MusicDeleteOutcome {
    /// True when at least one operation was acknowledged.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.deleted_track_ids.is_empty() && self.deleted_playlist_ids.is_empty()
    }
}

/// A music delete that did not finish.
#[derive(Debug, Error)]
pub enum MusicManageError {
    /// The watch's capability map does not advertise `25/04` music storage.
    ///
    /// Gadgetbridge gates its whole music-management screen on
    /// `HuaweiState.supportsMusicUploading()` = `supportsCommandForService(0x25, 0x04)`, together
    /// with the music info parameters having been read (`HuaweiCoordinator`). The desktop's cached
    /// music snapshot is the second half; this check is the first. Discovery never queries
    /// `25/08`, so a watch cannot advertise it there.
    #[error("This watch does not advertise music storage (25/04), so nothing was deleted.")]
    Unsupported,
    /// No rows were selected.
    #[error("Nothing was selected to delete.")]
    NothingSelected,
    /// A selected id cannot be sent, or playlist `0` was selected as a playlist.
    #[error("The selection cannot be deleted: {0}")]
    InvalidSelection(String),
    /// The channel failed, timed out or refused the command.
    #[error(transparent)]
    Channel(#[from] ChannelError),
    /// The reply did not have the documented shape.
    #[error(transparent)]
    Codec(#[from] music::MusicError),
    /// The watch answered a different operation than the one sent.
    #[error("The watch answered {got:?} to a {expected} request.")]
    UnexpectedReply {
        /// Operation that was sent.
        expected: &'static str,
        /// Operation byte the reply carried, when any.
        got: Option<u8>,
    },
    /// The watch's success reply echoed items that were not requested.
    ///
    /// This is checked after the `7f` success code: a reply whose `02` playlist id or `04` music ids
    /// are present but name different items must not be reported as the requested delete. A reply
    /// that omits `02`/`04` is accepted on the result code alone, as Gadgetbridge does.
    #[error(
        "The watch acknowledged different items than the delete request ({detail}). The watch's list may have changed; sync the watch's music to see what changed."
    )]
    EchoMismatch {
        /// Operation that was sent.
        operation: &'static str,
        /// What the echo carried instead, without printing private values.
        detail: String,
    },
    /// The watch refused the operation with a non-success `7f` code.
    ///
    /// `deleted_tracks` and `deleted_playlists` say what earlier requests in the same run had
    /// already completed, so a partially applied batch is reported instead of looking like a
    /// no-op. Nothing is retried; the next music read reconciles the list.
    #[error(
        "The watch refused the {operation} operation for playlist {playlist_id} (0x{code:08x}){after}. Nothing else was sent; sync the watch's music to see what changed."
    )]
    Rejected {
        /// Operation that was refused.
        operation: &'static str,
        /// Playlist id the refused request carried.
        playlist_id: u16,
        /// The watch's `0x7f` code, `0` when it sent none.
        code: u32,
        /// What the run had already deleted, phrased for the sentence.
        after: String,
    },
}

impl MusicManageError {
    /// The text the desktop shows.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

/// Deletes the selected songs and playlists on an authenticated session.
///
/// One operation `4` carries every song id and playlist id [`ALL_SONGS_PLAYLIST`]; each playlist is
/// one operation `1`. The first refusal stops the run. The caller opens exactly one session, runs
/// this once and closes the link: this function never reconnects.
///
/// # Errors
///
/// [`MusicManageError::Unsupported`] when the capability map lacks `25/04`,
/// [`MusicManageError::NothingSelected`] for an empty selection,
/// [`MusicManageError::InvalidSelection`] for a reserved playlist id, and the channel, codec and
/// watch-refusal variants.
pub async fn delete_music(
    session: &mut AuthenticatedSession,
    request: &DeleteMusicRequest,
) -> Result<MusicDeleteOutcome, MusicManageError> {
    if request.is_empty() {
        return Err(MusicManageError::NothingSelected);
    }
    if !session
        .capabilities()
        .capabilities
        .supports_command(music::SERVICE, music::INFO)
    {
        return Err(MusicManageError::Unsupported);
    }
    let track_ids = deduplicated(&request.track_ids);
    let playlist_ids = deduplicated(&request.playlist_ids);
    if playlist_ids.contains(&ALL_SONGS_PLAYLIST) {
        return Err(MusicManageError::InvalidSelection(
            "'All songs' is not a playlist that can be deleted".to_owned(),
        ));
    }

    let started = Instant::now();
    let mut outcome = MusicDeleteOutcome::default();
    if !track_ids.is_empty() {
        let operation = MusicOperation::DeleteSongs {
            playlist_id: ALL_SONGS_PLAYLIST,
            music_ids: track_ids.clone(),
        };
        let reply = run_operation(session, &operation, &outcome).await?;
        // The reply's `04` is the confirmation. When it is absent the requested ids stand, as
        // Gadgetbridge does; a present-but-different list is an `EchoMismatch` and never reaches
        // here.
        outcome.deleted_track_ids = if reply.music_ids.is_empty() {
            track_ids
        } else {
            reply.music_ids
        };
    }
    for playlist_id in playlist_ids {
        let operation = MusicOperation::DeletePlaylist { playlist_id };
        run_operation(session, &operation, &outcome).await?;
        outcome.deleted_playlist_ids.push(playlist_id);
    }
    outcome.elapsed = started.elapsed();
    Ok(outcome)
}

/// Sends one operation, checks the watch's reply and returns it for the acknowledged ids.
async fn run_operation(
    session: &mut AuthenticatedSession,
    operation: &MusicOperation,
    completed: &MusicDeleteOutcome,
) -> Result<music::MusicOperationReply, MusicManageError> {
    let request = operation.request();
    tracing::debug!(
        operation = operation.code(),
        playlist_id = operation.playlist_id(),
        music_ids = match operation {
            MusicOperation::DeleteSongs { music_ids, .. } => music_ids.len(),
            MusicOperation::DeletePlaylist { .. } => 0,
        },
        "sending a music operation"
    );
    let reply = session
        .request(
            EncryptedRequest::new(request.service, request.command, &request.payload)
                .with_timeout(OPERATION_TIMEOUT)
                // The Fit 4 pushes DataSync config requests during long sessions; a push is not
                // the operation reply.
                .ignore_unsolicited(),
        )
        .await?;
    let reply = music::parse_operation_reply(&reply.payload)?;
    tracing::debug!(
        operation = operation.code(),
        playlist_id = reply.playlist_id,
        music_ids = reply.music_ids.len(),
        code = ?reply.result_code,
        "the watch answered a music operation"
    );
    if let Some(got) = reply.operation
        && got != operation.code()
    {
        return Err(MusicManageError::UnexpectedReply {
            expected: operation.name(),
            got: Some(got),
        });
    }
    if !reply.succeeded() {
        return Err(MusicManageError::Rejected {
            operation: operation.name(),
            playlist_id: operation.playlist_id(),
            code: reply.result_code.unwrap_or(0),
            after: completed_note(completed),
        });
    }
    verify_echo(operation, &reply)?;
    Ok(reply)
}

/// Checks the reply's `02`/`04` echo against the request after a `7f` success.
///
/// Gadgetbridge trusts the result code alone, so a missing `02`/`04` is accepted (and logged at
/// debug). A field that is present must name the requested item: the request's ids are unique and
/// order-insensitive, so the comparison is by set.
fn verify_echo(
    operation: &MusicOperation,
    reply: &music::MusicOperationReply,
) -> Result<(), MusicManageError> {
    let expected_playlist = operation.playlist_id();
    match reply.playlist_id {
        Some(got) if got != expected_playlist => {
            return Err(MusicManageError::EchoMismatch {
                operation: operation.name(),
                detail: format!("the reply named playlist {got}, not {expected_playlist}"),
            });
        }
        Some(_) => {}
        None => tracing::debug!(
            operation = operation.code(),
            "the watch's operation reply omitted the playlist id (02); accepting the result code"
        ),
    }

    let requested: &[u16] = match operation {
        MusicOperation::DeleteSongs { music_ids, .. } => music_ids,
        MusicOperation::DeletePlaylist { .. } => &[],
    };
    if reply.music_ids.is_empty() {
        if requested.is_empty() {
            tracing::debug!(
                operation = operation.code(),
                "the watch's operation reply carries no music ids (04); none were requested"
            );
        } else {
            tracing::debug!(
                operation = operation.code(),
                requested = requested.len(),
                "the watch's operation reply omitted the music ids (04); accepting the result code"
            );
        }
        return Ok(());
    }
    if !same_id_set(requested, &reply.music_ids) {
        return Err(MusicManageError::EchoMismatch {
            operation: operation.name(),
            detail: format!(
                "the reply named {} music id(s), not the {} that were sent",
                reply.music_ids.len(),
                requested.len()
            ),
        });
    }
    Ok(())
}

/// True when both lists contain the same ids, ignoring order and repeats.
fn same_id_set(left: &[u16], right: &[u16]) -> bool {
    let normalise = |ids: &[u16]| {
        let mut ids = ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        ids
    };
    normalise(left) == normalise(right)
}

/// " after deleting …" for a refusal later in the run, or nothing on the first request.
fn completed_note(completed: &MusicDeleteOutcome) -> String {
    let tracks = completed.deleted_track_ids.len();
    let playlists = completed.deleted_playlist_ids.len();
    if tracks == 0 && playlists == 0 {
        return String::new();
    }
    let mut parts = Vec::new();
    if tracks > 0 {
        parts.push(format!(
            "{tracks} song{}",
            if tracks == 1 { "" } else { "s" }
        ));
    }
    if playlists > 0 {
        parts.push(format!(
            "{playlists} playlist{}",
            if playlists == 1 { "" } else { "s" }
        ));
    }
    format!(" after deleting {}", parts.join(" and "))
}

/// Preserves the caller's order while dropping a repeated id.
fn deduplicated(ids: &[u16]) -> Vec<u16> {
    let mut unique = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique.contains(id) {
            unique.push(*id);
        }
    }
    unique
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_selection_names_the_problem() {
        let request = DeleteMusicRequest::default();
        assert!(request.is_empty());
        assert_eq!(request.item_count(), 0);
    }

    #[test]
    fn duplicate_ids_are_sent_once_in_the_caller_order() {
        assert_eq!(deduplicated(&[7, 1, 7, 2, 1]), vec![7, 1, 2]);
        assert_eq!(deduplicated(&[]), Vec::<u16>::new());
    }

    #[test]
    fn a_later_refusal_reports_what_was_already_deleted() {
        let outcome = MusicDeleteOutcome {
            deleted_track_ids: vec![1, 2],
            deleted_playlist_ids: vec![3],
            elapsed: Duration::ZERO,
        };
        assert_eq!(
            completed_note(&outcome),
            " after deleting 2 songs and 1 playlist"
        );
        assert_eq!(completed_note(&MusicDeleteOutcome::default()), "");
    }

    #[test]
    fn a_refusal_keeps_the_operation_code_and_says_what_happened() {
        let error = MusicManageError::Rejected {
            operation: "delete playlist",
            playlist_id: 3,
            code: 0x0001_e079,
            after: " after deleting 2 songs".to_owned(),
        };
        assert_eq!(
            error.description(),
            "The watch refused the delete playlist operation for playlist 3 (0x0001e079) after deleting 2 songs. Nothing else was sent; sync the watch's music to see what changed."
        );
    }

    fn reply(operation: u8, playlist_id: u16, music_ids: &[u16]) -> music::MusicOperationReply {
        music::MusicOperationReply {
            result_code: Some(huabridge_proto::codec::music::OPERATION_SUCCESS),
            operation: Some(operation),
            playlist_id: Some(playlist_id),
            playlist_name: None,
            music_ids: music_ids.to_vec(),
        }
    }

    #[test]
    fn a_matching_echo_is_accepted_in_any_order() {
        let operation = MusicOperation::DeleteSongs {
            playlist_id: ALL_SONGS_PLAYLIST,
            music_ids: vec![7, 1],
        };
        assert!(verify_echo(&operation, &reply(4, 0, &[1, 7])).is_ok());
        let playlist = MusicOperation::DeletePlaylist { playlist_id: 3 };
        assert!(verify_echo(&playlist, &reply(1, 3, &[])).is_ok());
    }

    #[test]
    fn an_echo_that_omits_the_ids_is_accepted_on_the_code() {
        let operation = MusicOperation::DeleteSongs {
            playlist_id: ALL_SONGS_PLAYLIST,
            music_ids: vec![7],
        };
        assert!(verify_echo(&operation, &reply(4, 0, &[])).is_ok());
        let mut missing = reply(4, 0, &[7]);
        missing.playlist_id = None;
        assert!(verify_echo(&operation, &missing).is_ok());
    }

    #[test]
    fn an_echoed_different_playlist_is_a_typed_failure() {
        let operation = MusicOperation::DeletePlaylist { playlist_id: 3 };
        let error = verify_echo(&operation, &reply(1, 4, &[]))
            .expect_err("a different playlist id must fail");
        assert!(
            error
                .to_string()
                .contains("The watch acknowledged different items than the delete request"),
            "{error}"
        );
        match error {
            MusicManageError::EchoMismatch { operation, detail } => {
                assert_eq!(operation, "delete playlist");
                assert!(detail.contains("named playlist 4"), "{detail}");
                assert!(detail.contains("not 3"), "{detail}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn an_echoed_different_music_id_is_a_typed_failure() {
        let operation = MusicOperation::DeleteSongs {
            playlist_id: ALL_SONGS_PLAYLIST,
            music_ids: vec![7, 9],
        };
        let error =
            verify_echo(&operation, &reply(4, 0, &[7, 8])).expect_err("a different id must fail");
        match error {
            MusicManageError::EchoMismatch { operation, detail } => {
                assert_eq!(operation, "delete songs");
                assert!(detail.contains("2 music id"), "{detail}");
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    #[test]
    fn a_playlist_reply_carrying_music_ids_is_a_failure() {
        let operation = MusicOperation::DeletePlaylist { playlist_id: 3 };
        let error =
            verify_echo(&operation, &reply(1, 3, &[7])).expect_err("music ids were not requested");
        assert!(matches!(error, MusicManageError::EchoMismatch { .. }));
    }
}
