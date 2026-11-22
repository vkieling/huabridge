//! Music upload orchestration (`28/02`–`28/08` and `25/09`).
//!
//! Port of Gadgetbridge's music install path:
//! `HuaweiSupportProvider.onInstallApp` starts the transfer with `28/02`;
//! `AsynchronousResponse.handleFileUpload` answers the watch's `28/03`, `28/04`, `28/05`, `28/07`
//! and `28/08`, and the `MusicControl.UploadMusicFileInfo` branch answers `25/09` through
//! `HuaweiMusicManager.uploadMusicInfo`. The full sequence is in `docs/data/music-upload.md`.
//!
//! The watch drives every step: it assigns the file id, sends the upload parameters, asks for each
//! chunk and asks for the metadata. This loop therefore reads messages and answers them, rather
//! than issuing a fixed request list. `28/06` is special: its payload is the raw chunk header plus
//! bytes, and Gadgetbridge seals that raw payload separately when the consult's `no_encrypt` is
//! zero (`HuaweiPacket.serializeFileChunk`).
//!
//! The Fit 4 pushes unrelated messages during a long session (`37/01` and others) even though the
//! upload did not ask for them (`docs/data/fit4-observed.md`). Gadgetbridge routes them to
//! `AsynchronousResponse` and never replies; this loop skips them the same way, records each one on
//! the channel and stops after [`MAX_SKIPPED_PUSHES`] so a flood still fails safely. Skipping is
//! receive-only: nothing is sent in response.

use std::time::Duration;

use thiserror::Error;
use tokio::time::Instant;

use huawei_proto::codec::music_upload::{self, CHUNK_HEADER_LEN, SUCCESS, UploadParams};
use huawei_proto::crypto::primitives::sha256;

use crate::channel::ChannelError;
use crate::connect::AuthenticatedSession;

/// Deadline for one watch-initiated upload step.
pub const UPLOAD_STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// Deadline for the whole upload.
pub const UPLOAD_OVERALL_TIMEOUT: Duration = Duration::from_secs(600);

/// Unsolicited messages one upload may skip before it stops.
///
/// The same limit as the channel's [`crate::channel::MAX_UNMATCHED_MESSAGES`], which guards a
/// `request` wait. A watch that sends more than this instead of the documented upload steps is not
/// following the sequence, so the run fails safely rather than reading pushes for ever.
pub const MAX_SKIPPED_PUSHES: usize = crate::channel::MAX_UNMATCHED_MESSAGES;

/// Metadata the watch stores for the track.
///
/// Gadgetbridge reads these from the audio file with Android's `MediaMetadataRetriever`
/// (`MusicUtils.audioInfoFromUri`) and falls back to the file stem and a localized "unknown"
/// artist. This type carries the values already resolved by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicUploadMetadata {
    /// File name exactly as it will be stored; must match the watch's `25/09` request.
    pub file_name: String,
    /// Track title (`25/09` tag `03`).
    pub title: String,
    /// Track artist (`25/09` tag `04`).
    pub artist: String,
}

/// Which part of the upload a progress event describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadStage {
    /// `28/02` was acknowledged.
    Announced,
    /// The watch assigned a file id and got the hash.
    Identified,
    /// `28/04` was acknowledged and chunks can flow.
    Transferring,
    /// The watch asked for the track metadata.
    Metadata,
    /// The watch asked to finish and the host acknowledged it.
    Complete,
}

/// One progress event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadProgress {
    /// Bytes the watch has accepted.
    pub sent: u64,
    /// Total file size.
    pub total: u64,
    /// Current stage.
    pub stage: UploadStage,
}

/// What one finished upload did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicUploadOutcome {
    /// File name announced in `28/02`.
    pub file_name: String,
    /// Title sent in `25/09`.
    pub title: String,
    /// Artist sent in `25/09`.
    pub artist: String,
    /// File id the watch assigned.
    pub file_id: u8,
    /// Song index the watch assigned, when it asked for metadata.
    pub song_index: Option<u16>,
    /// Bytes sent in `28/06` payloads.
    pub bytes_sent: u64,
}

/// The upload did not finish.
#[derive(Debug, Error)]
pub enum MusicUploadError {
    /// The channel failed, timed out or refused a command.
    #[error(transparent)]
    Channel(#[from] ChannelError),
    /// A message did not have the documented shape.
    #[error(transparent)]
    Codec(#[from] music_upload::MusicUploadError),
    /// The watch rejected `28/02` or `28/04`.
    #[error("The watch rejected the music upload (0x{code:08x}).")]
    Rejected {
        /// The watch's `0x7f` code.
        code: u32,
    },
    /// The watch reported an error through `28/08`.
    #[error("The watch reported upload error {code} for file id {file_id}.")]
    DeviceError {
        /// File id from the error.
        file_id: u8,
        /// The watch's error code.
        code: u32,
    },
    /// The watch asked for a file name other than the one announced.
    #[error("The watch asked for metadata for {watch}, not {expected}.")]
    FileNameMismatch {
        /// Name in the watch's `25/09` request.
        watch: String,
        /// Name the host announced in `28/02`.
        expected: String,
    },
    /// The watch asked for bytes outside the file, or sent impossible parameters.
    #[error("The watch's upload request is out of range: {0}")]
    OutOfRange(String),
    /// The metadata is unusable for the wire format.
    #[error("The track metadata is unusable: {0}")]
    InvalidMetadata(String),
    /// The watch sent an unexpected command that the upload must answer but cannot.
    #[error("The watch sent unexpected message 0x{service:02x}/0x{command:02x} during the upload.")]
    UnexpectedMessage {
        /// Service of the unexpected message.
        service: u8,
        /// Command of the unexpected message.
        command: u8,
    },
    /// The watch sent more unsolicited pushes than one upload may skip.
    #[error(
        "The watch sent more than {limit} unsolicited messages during the music upload; the upload was stopped safely."
    )]
    TooManySkippedPushes {
        /// Skip limit that was exceeded.
        limit: usize,
    },
    /// The watch never asked to finish.
    #[error("The watch did not finish the music upload before the deadline.")]
    Incomplete,
}

impl MusicUploadError {
    /// The Swift/Gadgetbridge-style description the desktop shows.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

/// Uploads one music file to the watch.
///
/// `file` is the complete file; `metadata` supplies the name the watch will ask for and the title
/// and artist it stores. `progress` is called after every acknowledged stage and after each chunk
/// batch. Watch messages the upload does not answer are skipped, recorded with
/// [`crate::channel::Channel::ignored_pushes`] and never replied to.
///
/// # Errors
///
/// [`MusicUploadError`] for a channel failure, a malformed reply, a watch rejection, out-of-range
/// chunk requests, more than [`MAX_SKIPPED_PUSHES`] unsolicited pushes, or a watch that never
/// finishes.
pub async fn upload_music(
    session: &mut AuthenticatedSession,
    file: &[u8],
    metadata: &MusicUploadMetadata,
    progress: &mut (dyn FnMut(UploadProgress) + Send),
) -> Result<MusicUploadOutcome, MusicUploadError> {
    validate_metadata(metadata)?;
    let size = u32::try_from(file.len())
        .map_err(|_| MusicUploadError::OutOfRange("the file is larger than 4 GiB".to_owned()))?;
    let digest = sha256(file);
    let total = u64::from(size);

    let deadline = Instant::now() + UPLOAD_OVERALL_TIMEOUT;
    let info =
        music_upload::file_info_request(&metadata.file_name, size, music_upload::FILETYPE_MUSIC);
    session
        .send(info.service, info.command, &info.payload)
        .await?;

    let mut file_id: Option<u8> = None;
    let mut params: Option<UploadParams> = None;
    let mut song_index: Option<u16> = None;
    let mut sent = 0_u64;
    let mut skipped = 0_usize;
    progress(UploadProgress {
        sent,
        total,
        stage: UploadStage::Announced,
    });

    loop {
        if Instant::now() >= deadline {
            return Err(MusicUploadError::Incomplete);
        }
        let step = deadline.min(Instant::now() + UPLOAD_STEP_TIMEOUT) - Instant::now();
        let message = session.channel_mut().read_message(step).await?;
        match (message.service, message.command) {
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_FILE_INFO) => {
                let code = music_upload::parse_result(&message.payload)?;
                if code != SUCCESS {
                    return Err(MusicUploadError::Rejected { code });
                }
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_FILE_HASH) => {
                let id = music_upload::parse_file_id(&message.payload)?;
                file_id = Some(id);
                let hash = music_upload::file_hash_request(id, &digest);
                session
                    .send(hash.service, hash.command, &hash.payload)
                    .await?;
                progress(UploadProgress {
                    sent,
                    total,
                    stage: UploadStage::Identified,
                });
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_CONSULT) => {
                let parsed = music_upload::parse_upload_params(&message.payload)?;
                let id = file_id.or({ (parsed.file_id != 0).then_some(parsed.file_id) });
                let Some(id) = id else {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch never assigned a file id".to_owned(),
                    ));
                };
                if parsed.unit_size == 0 {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch's upload unit size is zero".to_owned(),
                    ));
                }
                params = Some(parsed.clone());
                sent = u64::from(parsed.received_file_size);
                let ack = music_upload::consult_ack_request(id, parsed.no_encrypt);
                session.send(ack.service, ack.command, &ack.payload).await?;
                progress(UploadProgress {
                    sent,
                    total,
                    stage: UploadStage::Transferring,
                });
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_NEXT_CHUNK) => {
                let Some(params) = params.as_ref() else {
                    return Err(MusicUploadError::UnexpectedMessage {
                        service: message.service,
                        command: message.command,
                    });
                };
                let Some(id) = file_id else {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch asked for a chunk before assigning a file id".to_owned(),
                    ));
                };
                let request = music_upload::parse_next_chunk_request(&message.payload)?;
                let offset = usize::try_from(request.bytes_uploaded).map_err(|_| {
                    MusicUploadError::OutOfRange("the upload offset does not fit".to_owned())
                })?;
                if offset > file.len() {
                    return Err(MusicUploadError::OutOfRange(format!(
                        "the watch asked for {offset} bytes of a {}-byte file",
                        file.len()
                    )));
                }
                let wanted = usize::try_from(request.next_chunk_size).map_err(|_| {
                    MusicUploadError::OutOfRange("the chunk size does not fit".to_owned())
                })?;
                let end = offset.saturating_add(wanted).min(file.len());
                let data = &file[offset..end];
                let payloads = music_upload::chunk_payloads(
                    id,
                    u32::try_from(offset).unwrap_or(u32::MAX),
                    params.unit_size,
                    data,
                )?;
                for payload in payloads {
                    // `28/06` bypasses the normal TLV envelope. Gadgetbridge seals the raw chunk
                    // when `no_encrypt` is zero and writes it clear otherwise.
                    session
                        .channel_mut()
                        .send(
                            music_upload::SERVICE_UPLOAD,
                            music_upload::COMMAND_CHUNK,
                            &payload,
                            !params.no_encrypt,
                        )
                        .await?;
                }
                sent = u64::from(request.bytes_uploaded) + data.len() as u64;
                progress(UploadProgress {
                    sent,
                    total,
                    stage: UploadStage::Transferring,
                });
            }
            (music_upload::SERVICE_MUSIC, music_upload::COMMAND_MUSIC_FILE_INFO) => {
                let request = music_upload::parse_music_file_info_request(&message.payload)?;
                if request.file_name != metadata.file_name {
                    return Err(MusicUploadError::FileNameMismatch {
                        watch: request.file_name,
                        expected: metadata.file_name.clone(),
                    });
                }
                song_index = Some(request.song_index);
                let response = music_upload::music_metadata_response(
                    request.song_index,
                    &metadata.title,
                    &metadata.artist,
                );
                session
                    .send(response.service, response.command, &response.payload)
                    .await?;
                progress(UploadProgress {
                    sent,
                    total,
                    stage: UploadStage::Metadata,
                });
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_RESULT) => {
                let Some(id) = file_id else {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch asked to finish before assigning a file id".to_owned(),
                    ));
                };
                let ack = music_upload::result_ack_request(id);
                session.send(ack.service, ack.command, &ack.payload).await?;
                progress(UploadProgress {
                    sent: total,
                    total,
                    stage: UploadStage::Complete,
                });
                return Ok(MusicUploadOutcome {
                    file_name: metadata.file_name.clone(),
                    title: metadata.title.clone(),
                    artist: metadata.artist.clone(),
                    file_id: id,
                    song_index,
                    bytes_sent: sent,
                });
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_DEVICE_ERROR) => {
                let error = music_upload::parse_device_error(&message.payload)?;
                return Err(MusicUploadError::DeviceError {
                    file_id: error.file_id,
                    code: error.code,
                });
            }
            // Every other message is unsolicited. The Fit 4 pushes `37/01` and similar during a
            // long session; Gadgetbridge hands them to `AsynchronousResponse`, which only handles
            // the ones it knows and never replies. Skip without answering, count the skip and keep
            // the documented steps correlated: a push read while the host waits for the `28/02`
            // reply is simply not that reply.
            (service, command) => {
                skipped += 1;
                if skipped > MAX_SKIPPED_PUSHES {
                    return Err(MusicUploadError::TooManySkippedPushes {
                        limit: MAX_SKIPPED_PUSHES,
                    });
                }
                session.channel_mut().record_ignored_push(service, command);
            }
        }
    }
}

/// Checks the metadata Gadgetbridge requires before it starts an install.
fn validate_metadata(metadata: &MusicUploadMetadata) -> Result<(), MusicUploadError> {
    if metadata.file_name.is_empty() {
        return Err(MusicUploadError::InvalidMetadata(
            "the file name is empty".to_owned(),
        ));
    }
    if metadata.title.is_empty() || metadata.artist.is_empty() {
        return Err(MusicUploadError::InvalidMetadata(
            "Gadgetbridge requires a non-empty title and artist".to_owned(),
        ));
    }
    Ok(())
}

/// The byte length of a raw chunk header; re-exported for tests and callers that log sizes.
pub const fn chunk_header_len() -> usize {
    CHUNK_HEADER_LEN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zero_length_metadata_name_is_rejected_before_any_byte_is_sent() {
        let metadata = MusicUploadMetadata {
            file_name: String::new(),
            title: "Title".to_owned(),
            artist: "Artist".to_owned(),
        };
        // The validation returns before touching the session; a stub is enough here.
        assert!(matches!(
            validate_metadata(&metadata),
            Err(MusicUploadError::InvalidMetadata(_))
        ));
    }

    #[test]
    fn chunk_header_length_matches_the_gadgetbridge_sub_header() {
        assert_eq!(chunk_header_len(), 6);
    }
}
