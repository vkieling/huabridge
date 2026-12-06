//! The track-metadata exchange (`25/09`): name matching, the reply and the bounded wait.

use std::time::Duration;

use tokio::time::Instant;

use huabridge_devices::quirks::Quirks;
use huabridge_proto::codec::music_upload;

use crate::channel::ChannelError;
use crate::connect::AuthenticatedSession;

use super::MusicUploadMetadata;
use super::progress::{UploadProgress, UploadStage};
use super::run::{ConnectionTally, MAX_SKIPPED_PUSHES, UploadRun};

/// Sends the watch the title and artist for the track it asked about (`25/09`), when allowed.
///
/// The reply is normally sent only when the request's file name equals the name announced in
/// `28/02`. The Fit 4 stored the uploaded file under its own UUID name (`fetch music`, 2026-11-23),
/// and a strict match would then leave the upload without metadata; this host always has exactly
/// one upload in flight (one file per session, announced once per connection), so a `25/09` can
/// only be about that file. That deviation is `Quirks::music_metadata_name_can_differ`; without it
/// the reply is skipped. See `docs/data/music-upload.md`, "Track metadata".
///
/// Returns `true` when the metadata was sent, `false` when the name did not match on a profile that
/// keeps the strict rule.
pub(super) async fn answer_metadata(
    session: &mut AuthenticatedSession,
    run: &UploadRun,
    tally: &mut ConnectionTally,
    metadata: &MusicUploadMetadata,
    request: &music_upload::MusicFileInfoRequest,
) -> Result<bool, ChannelError> {
    if !metadata_name_matches(
        &metadata.file_name,
        &request.file_name,
        session.capabilities().quirks,
    ) {
        tracing::debug!(
            connection = run.connection,
            announced_len = metadata.file_name.len(),
            watch_len = request.file_name.len(),
            "the watch reports another name for the uploaded file; the strict match skips the answer"
        );
        return Ok(false);
    }
    if request.file_name != metadata.file_name {
        tracing::debug!(
            connection = run.connection,
            announced_len = metadata.file_name.len(),
            watch_len = request.file_name.len(),
            "the watch reports another name for the uploaded file; answering the only upload in flight"
        );
    }
    let response = music_upload::music_metadata_response(
        request.song_index,
        &metadata.title,
        &metadata.artist,
    );
    session
        .send(response.service, response.command, &response.payload)
        .await?;
    tally.sent();
    Ok(true)
}

/// True when a `25/09` request may be answered for the name announced in `28/02`.
///
/// The strict rule requires an exact match. The Fit 4's stored-name deviation is the only reason
/// to answer a different name; an unverified profile uses `Quirks::NONE` and keeps it.
fn metadata_name_matches(announced: &str, watch_name: &str, quirks: Quirks) -> bool {
    announced == watch_name || quirks.music_metadata_name_can_differ
}

/// Waits up to `wait` for the watch's `25/09` after the `28/07` ack, and answers it.
///
/// Answers the metadata for the one file this connection announced, skips unsolicited pushes the
/// same way the main loop does (the Fit 4 keeps pushing `37/01`), and returns the receipt time
/// once the request was answered. Nothing here fails the upload: the watch has already
/// acknowledged the completed file, so a link that ends, a malformed request or a flood only means
/// the title and artist were not sent, which the outcome reports as `metadata_sent: false`.
#[expect(
    clippy::too_many_arguments,
    reason = "the upload carries the file, metadata and progress state"
)]
pub(super) async fn await_metadata(
    session: &mut AuthenticatedSession,
    run: &UploadRun,
    tally: &mut ConnectionTally,
    skipped: &mut usize,
    metadata: &MusicUploadMetadata,
    wait: Duration,
    song_index: &mut Option<u16>,
    watch_file_name: &mut Option<String>,
    progress: &mut (dyn FnMut(UploadProgress) + Send),
) -> Option<Instant> {
    let until = Instant::now() + wait;
    loop {
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        let message = match session.channel_mut().read_message(remaining).await {
            Ok(message) => message,
            Err(error) => {
                tracing::debug!(
                    connection = run.connection,
                    reason = %error,
                    "the link ended before the watch asked for the track metadata"
                );
                return None;
            }
        };
        tally.received();
        match (message.service, message.command) {
            (music_upload::SERVICE_MUSIC, music_upload::COMMAND_MUSIC_FILE_INFO) => {
                let Ok(request) = music_upload::parse_music_file_info_request(&message.payload)
                else {
                    tracing::debug!(
                        connection = run.connection,
                        "the track metadata request could not be read"
                    );
                    return None;
                };
                match answer_metadata(session, run, tally, metadata, &request).await {
                    Ok(true) => {}
                    Ok(false) => return None,
                    Err(error) => {
                        tracing::debug!(
                            connection = run.connection,
                            reason = %error,
                            "the track metadata answer could not be sent"
                        );
                        return None;
                    }
                }
                *song_index = Some(request.song_index);
                *watch_file_name = Some(request.file_name.clone());
                progress(UploadProgress {
                    sent: run.total,
                    total: run.total,
                    stage: UploadStage::Metadata,
                    elapsed: run.elapsed(),
                    connection: run.connection,
                    restarted: run.restarted,
                });
                return Some(Instant::now());
            }
            (service, command) => {
                *skipped += 1;
                if *skipped > MAX_SKIPPED_PUSHES {
                    tracing::debug!(
                        connection = run.connection,
                        limit = MAX_SKIPPED_PUSHES,
                        "stopped waiting for the track metadata after too many unsolicited messages"
                    );
                    return None;
                }
                session.channel_mut().record_ignored_push(service, command);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fit4_answers_a_metadata_request_under_its_stored_name() {
        assert!(metadata_name_matches(
            "sample-55s.mp3",
            "sample-55s.mp3",
            Quirks::NONE
        ));
        assert!(!metadata_name_matches(
            "sample-55s.mp3",
            "1F0B0C4E-0000-4000-8000-000000000000",
            Quirks::NONE
        ));
        assert!(metadata_name_matches(
            "sample-55s.mp3",
            "1F0B0C4E-0000-4000-8000-000000000000",
            Quirks::WATCH_FIT_4
        ));
    }
}
