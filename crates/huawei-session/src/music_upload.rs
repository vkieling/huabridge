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

use std::fmt;
use std::time::Duration;

use thiserror::Error;
use tokio::time::Instant;

use huawei_proto::codec::music::MusicRead;
use huawei_proto::codec::music_upload::{self, CHUNK_HEADER_LEN, SUCCESS, UploadParams};
use huawei_proto::crypto::primitives::sha256;

use crate::areas::AreaError;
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

impl UploadStage {
    /// Short name used by progress lines, events and the trace.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Announced => "announced",
            Self::Identified => "identified",
            Self::Transferring => "transferring",
            Self::Metadata => "metadata",
            Self::Complete => "complete",
        }
    }
}

/// The watch-driven step the upload is waiting for.
///
/// The watch drives every step after the file announcement, so a timeout or a broken reply only
/// makes sense together with the step that was awaited. Each value names the command the host
/// expected next, which is what a diagnostic needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadStep {
    /// The `28/02` result.
    FileInfo,
    /// The watch's `28/03` file id request.
    FileId,
    /// The watch's `28/04` upload consult.
    Consult,
    /// The watch's `28/05` chunk request.
    Chunk,
    /// The watch's `25/09` metadata request.
    Metadata,
    /// The watch's `28/07` completion request.
    Completion,
}

impl UploadStep {
    /// What the host was waiting for, as the error text phrases it.
    #[must_use]
    pub const fn waiting(self) -> &'static str {
        match self {
            Self::FileInfo => "the file announcement reply (28/02)",
            Self::FileId => "the watch's file id request (28/03)",
            Self::Consult => "the upload consult (28/04)",
            Self::Chunk => "the watch's chunk request (28/05)",
            Self::Metadata => "the track metadata request (25/09)",
            Self::Completion => "the watch's completion request (28/07)",
        }
    }
}

impl fmt::Display for UploadStep {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.waiting())
    }
}

/// How far a failed upload got, formatted for the user.
///
/// The desktop shows [`MusicUploadError::description`] unchanged, so the numbers are grouped and
/// the deadline is in seconds, matching the Swift summary style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferProgress {
    /// Bytes the watch had accepted.
    pub sent: u64,
    /// Total file size.
    pub total: u64,
    /// Time since the upload started.
    pub elapsed: Duration,
}

impl fmt::Display for TransferProgress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{} of {} bytes, {:.1} s into the connection",
            grouped_bytes(self.sent),
            grouped_bytes(self.total),
            self.elapsed.as_secs_f64()
        )
    }
}

impl TransferProgress {
    /// Average rate in kibibytes per second, `0.0` until some time has passed.
    #[must_use]
    pub fn kibibytes_per_second(&self) -> f64 {
        let seconds = self.elapsed.as_secs_f64();
        if seconds <= 0.0 {
            return 0.0;
        }
        #[allow(clippy::cast_precision_loss)]
        let sent = self.sent as f64;
        sent / 1024.0 / seconds
    }
}

/// Groups a byte count in threes, so an error can read `212,992 of 880,640 bytes`.
fn grouped_bytes(value: u64) -> String {
    let digits = value.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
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
    /// Time since the upload started.
    pub elapsed: Duration,
}

impl UploadProgress {
    /// The same numbers in the error-text shape.
    #[must_use]
    pub const fn transfer(&self) -> TransferProgress {
        TransferProgress {
            sent: self.sent,
            total: self.total,
            elapsed: self.elapsed,
        }
    }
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
    /// Time the upload took, from the first `28/02` byte to the watch's `28/07`.
    pub elapsed: Duration,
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
    /// The music capabilities or track list could not be read before an upload.
    #[error(transparent)]
    Area(#[from] AreaError),
    /// The watch never sent the step the upload was waiting for.
    ///
    /// The text names the step and how far the transfer got, so a dropped connection during an
    /// upload says where it stopped (`docs/data/music-upload.md`, "If the transfer stalls").
    #[error("Timed out waiting for {step} after {progress}.")]
    Timeout {
        /// Step that was awaited.
        step: UploadStep,
        /// Bytes sent and time spent.
        progress: TransferProgress,
    },
    /// The upload stopped for a reason other than the step deadline.
    ///
    /// Covers a link that closed, a frame the channel refused and a reply the codec could not
    /// read; the step and the byte count say where the upload was.
    #[error("The music upload stopped while waiting for {step} after {progress}: {reason}")]
    Stopped {
        /// Step that was awaited.
        step: UploadStep,
        /// Bytes sent and time spent.
        progress: TransferProgress,
        /// The underlying failure.
        reason: String,
    },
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
    #[error(
        "The watch did not finish the music upload before the deadline: still waiting for {step} after {progress}."
    )]
    Incomplete {
        /// Step that was awaited.
        step: UploadStep,
        /// Bytes sent and time spent.
        progress: TransferProgress,
    },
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
/// batch with the bytes sent, the total and the elapsed time. Watch messages the upload does not
/// answer are skipped, recorded with [`crate::channel::Channel::ignored_pushes`] and never replied
/// to.
///
/// # Errors
///
/// [`MusicUploadError`] for a channel failure, a malformed reply, a watch rejection, out-of-range
/// chunk requests, more than [`MAX_SKIPPED_PUSHES`] unsolicited pushes, or a watch that never
/// finishes. Failures while waiting for a watch step carry the step, the bytes sent and the elapsed
/// time ([`MusicUploadError::Timeout`], [`MusicUploadError::Stopped`]).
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

    let mut state = UploadState::new(total);
    let deadline = Instant::now() + UPLOAD_OVERALL_TIMEOUT;
    let info =
        music_upload::file_info_request(&metadata.file_name, size, music_upload::FILETYPE_MUSIC);
    if let Err(error) = session
        .send(info.service, info.command, &info.payload)
        .await
    {
        return Err(state.failure(error));
    }

    let mut file_id: Option<u8> = None;
    let mut params: Option<UploadParams> = None;
    let mut song_index: Option<u16> = None;
    let mut skipped = 0_usize;
    progress(state.event(UploadStage::Announced));

    loop {
        if Instant::now() >= deadline {
            return Err(MusicUploadError::Incomplete {
                step: state.step,
                progress: state.transfer(),
            });
        }
        let wait = deadline.min(Instant::now() + UPLOAD_STEP_TIMEOUT) - Instant::now();
        let message = match session.channel_mut().read_message(wait).await {
            Ok(message) => message,
            Err(error) => return Err(state.failure(error)),
        };
        match (message.service, message.command) {
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_FILE_INFO) => {
                let code = music_upload::parse_result(&message.payload)
                    .map_err(|error| state.stopped(error.to_string()))?;
                if code != SUCCESS {
                    return Err(MusicUploadError::Rejected { code });
                }
                state.step = UploadStep::FileId;
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_FILE_HASH) => {
                let id = music_upload::parse_file_id(&message.payload)
                    .map_err(|error| state.stopped(error.to_string()))?;
                file_id = Some(id);
                let hash = music_upload::file_hash_request(id, &digest);
                session
                    .send(hash.service, hash.command, &hash.payload)
                    .await
                    .map_err(|error| state.failure(error))?;
                state.step = UploadStep::Consult;
                progress(state.event(UploadStage::Identified));
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_CONSULT) => {
                let parsed = music_upload::parse_upload_params(&message.payload)
                    .map_err(|error| state.stopped(error.to_string()))?;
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
                state.sent = u64::from(parsed.received_file_size);
                let ack = music_upload::consult_ack_request(id, parsed.no_encrypt);
                session
                    .send(ack.service, ack.command, &ack.payload)
                    .await
                    .map_err(|error| state.failure(error))?;
                state.step = UploadStep::Chunk;
                progress(state.event(UploadStage::Transferring));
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
                let request = music_upload::parse_next_chunk_request(&message.payload)
                    .map_err(|error| state.stopped(error.to_string()))?;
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
                )
                .map_err(|error| state.stopped(error.to_string()))?;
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
                        .await
                        .map_err(|error| state.failure(error))?;
                }
                state.sent = u64::from(request.bytes_uploaded) + data.len() as u64;
                state.step = if state.sent >= total {
                    UploadStep::Completion
                } else {
                    UploadStep::Chunk
                };
                progress(state.event(UploadStage::Transferring));
            }
            (music_upload::SERVICE_MUSIC, music_upload::COMMAND_MUSIC_FILE_INFO) => {
                let request = music_upload::parse_music_file_info_request(&message.payload)
                    .map_err(|error| state.stopped(error.to_string()))?;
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
                    .await
                    .map_err(|error| state.failure(error))?;
                progress(state.event(UploadStage::Metadata));
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_RESULT) => {
                let Some(id) = file_id else {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch asked to finish before assigning a file id".to_owned(),
                    ));
                };
                let ack = music_upload::result_ack_request(id);
                session
                    .send(ack.service, ack.command, &ack.payload)
                    .await
                    .map_err(|error| state.failure(error))?;
                progress(UploadProgress {
                    sent: total,
                    total,
                    stage: UploadStage::Complete,
                    elapsed: state.elapsed(),
                });
                return Ok(MusicUploadOutcome {
                    file_name: metadata.file_name.clone(),
                    title: metadata.title.clone(),
                    artist: metadata.artist.clone(),
                    file_id: id,
                    song_index,
                    bytes_sent: state.sent,
                    elapsed: state.elapsed(),
                });
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_DEVICE_ERROR) => {
                let error = music_upload::parse_device_error(&message.payload)
                    .map_err(|error| state.stopped(error.to_string()))?;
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

/// Where the upload is, for progress events and the error text.
struct UploadState {
    /// Bytes the watch has accepted.
    sent: u64,
    /// Total file size.
    total: u64,
    /// When the upload started.
    started: Instant,
    /// The watch step being awaited.
    step: UploadStep,
}

impl UploadState {
    fn new(total: u64) -> Self {
        Self {
            sent: 0,
            total,
            started: Instant::now(),
            step: UploadStep::FileInfo,
        }
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn transfer(&self) -> TransferProgress {
        TransferProgress {
            sent: self.sent,
            total: self.total,
            elapsed: self.elapsed(),
        }
    }

    fn event(&self, stage: UploadStage) -> UploadProgress {
        UploadProgress {
            sent: self.sent,
            total: self.total,
            stage,
            elapsed: self.elapsed(),
        }
    }

    /// A channel failure while waiting for [`Self::step`].
    fn failure(&self, error: ChannelError) -> MusicUploadError {
        if matches!(error, ChannelError::Timeout) {
            MusicUploadError::Timeout {
                step: self.step,
                progress: self.transfer(),
            }
        } else {
            self.stopped(error.to_string())
        }
    }

    /// Any other failure while waiting for [`Self::step`].
    fn stopped(&self, reason: impl Into<String>) -> MusicUploadError {
        MusicUploadError::Stopped {
            step: self.step,
            progress: self.transfer(),
            reason: reason.into(),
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

/* ------------------------------------------------------- pre-upload check */

/// Message when the music area has never been read, so the local check has no capabilities.
pub const MUSIC_NOT_READ: &str =
    "Sync the watch's music before uploading so its formats and free space are known.";

/// The `25/04` values and stored-track count the pre-upload check needs.
///
/// The desktop fills this from its cached music library and the CLI from a live music read; both
/// then call [`upload_problem`], so the two front ends refuse the same files with the same text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UploadCapabilities {
    /// Whether the music area has been read. False means "not synced", not "empty".
    pub synced: bool,
    /// Audio formats the watch accepts, from the `25/04` format bitmap.
    pub formats: Vec<String>,
    /// Free space in megabytes (`25/04` tag `02` is MB, not bytes).
    pub available_space_mb: Option<u64>,
    /// Maximum number of tracks the watch stores (`25/04` tag `04`).
    pub max_tracks: Option<u64>,
    /// Tracks already stored on the watch.
    pub track_count: u64,
}

impl UploadCapabilities {
    /// From one music area read (`25/04`–`25/06`).
    #[must_use]
    pub fn from_read(read: &MusicRead) -> Self {
        Self {
            synced: true,
            formats: read.capabilities.formats.clone().unwrap_or_default(),
            available_space_mb: read.capabilities.available_space,
            max_tracks: read.capabilities.max_music_count,
            track_count: u64::try_from(read.tracks.len()).unwrap_or(u64::MAX),
        }
    }
}

/// Reads the music capabilities and stored tracks the pre-upload check needs.
///
/// # Errors
///
/// [`MusicUploadError::Area`] when the watch does not advertise the music service, a channel
/// failure, or a reply the music reader cannot parse.
pub async fn read_upload_capabilities(
    session: &mut AuthenticatedSession,
) -> Result<UploadCapabilities, MusicUploadError> {
    let read = crate::areas::music::read(session).await?;
    Ok(UploadCapabilities::from_read(&read))
}

/// The local pre-upload check Gadgetbridge performs before it opens a transfer.
///
/// Port of `HuaweiInstallHandler.checkMediaCompatibility` and the `valid` test in
/// `validateInstallation`: the file extension must be in the `25/04` format list, the file must fit
/// the reported free space and the watch must have a free track slot. The free-space check is this
/// port's own addition: `25/04` tag `02` is megabytes (`music_huawei_device_info`,
/// "Watch storage: %2$d MB"), so the comparison scales it to bytes.
///
/// Returns the text to refuse the upload with, or `None` when the file passes. The desktop command,
/// its screen and the CLI all show this text unchanged.
#[must_use]
pub fn upload_problem(
    file_name: &str,
    file_size: u64,
    capabilities: &UploadCapabilities,
) -> Option<String> {
    if !capabilities.synced {
        return Some(MUSIC_NOT_READ.to_owned());
    }
    let supported = capabilities.formats.join(", ");
    let Some(extension) = file_extension(file_name) else {
        return Some(format!(
            "This watch does not accept files without an extension (supported: {supported})"
        ));
    };
    if !capabilities
        .formats
        .iter()
        .any(|format| format.eq_ignore_ascii_case(&extension))
    {
        return Some(format!(
            "This watch does not accept {extension} files (supported: {supported})"
        ));
    }
    if let Some(free_mb) = capabilities.available_space_mb
        && file_size > free_mb.saturating_mul(1024).saturating_mul(1024)
    {
        let file_kb = file_size.saturating_add(1023) / 1024;
        return Some(format!(
            "This file is {file_kb} KB, larger than the watch's {free_mb} MB of free space."
        ));
    }
    if let Some(max_tracks) = capabilities.max_tracks
        && capabilities.track_count >= max_tracks
    {
        return Some(format!(
            "This watch already stores its maximum of {max_tracks} tracks."
        ));
    }
    None
}

/// Lower-case file extension, or `None` when the name has no usable one.
fn file_extension(name: &str) -> Option<String> {
    let (_, extension) = name.rsplit_once('.')?;
    if extension.is_empty() || extension.contains('/') || extension.contains('\\') {
        return None;
    }
    Some(extension.to_ascii_lowercase())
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

    fn capabilities() -> UploadCapabilities {
        UploadCapabilities {
            synced: true,
            formats: vec!["mp3".to_owned(), "wav".to_owned(), "aac".to_owned()],
            available_space_mb: Some(4_096),
            max_tracks: Some(100),
            track_count: 0,
        }
    }

    #[test]
    fn the_shared_check_refuses_the_same_files_as_the_music_screen() {
        assert_eq!(upload_problem("track.mp3", 1_000, &capabilities()), None);
        assert_eq!(
            upload_problem("track.MP3", 1_000, &capabilities()).as_deref(),
            None,
            "the extension check is case-insensitive"
        );
        assert_eq!(
            upload_problem("track.ogg", 1_000, &capabilities()).as_deref(),
            Some("This watch does not accept ogg files (supported: mp3, wav, aac)")
        );
        assert_eq!(
            upload_problem("track", 1_000, &capabilities()).as_deref(),
            Some(
                "This watch does not accept files without an extension (supported: mp3, wav, aac)"
            )
        );
    }

    #[test]
    fn a_file_larger_than_the_reported_megabytes_is_refused() {
        let mut capabilities = capabilities();
        capabilities.available_space_mb = Some(1);
        assert_eq!(upload_problem("track.mp3", 1_025, &capabilities), None);
        assert_eq!(
            upload_problem("track.mp3", 1024 * 1024 + 1, &capabilities).as_deref(),
            Some("This file is 1025 KB, larger than the watch's 1 MB of free space.")
        );
        capabilities.available_space_mb = Some(0);
        assert_eq!(
            upload_problem("track.mp3", 1, &capabilities).as_deref(),
            Some("This file is 1 KB, larger than the watch's 0 MB of free space.")
        );
    }

    #[test]
    fn a_full_track_list_and_an_unread_area_are_refused() {
        let mut capabilities = capabilities();
        capabilities.max_tracks = Some(1);
        capabilities.track_count = 1;
        assert_eq!(
            upload_problem("track.mp3", 1_000, &capabilities).as_deref(),
            Some("This watch already stores its maximum of 1 tracks.")
        );
        capabilities.synced = false;
        assert_eq!(
            upload_problem("track.mp3", 1_000, &capabilities).as_deref(),
            Some(MUSIC_NOT_READ)
        );
    }

    #[test]
    fn a_timeout_names_the_step_and_how_far_the_transfer_got() {
        let error = MusicUploadError::Timeout {
            step: UploadStep::Chunk,
            progress: TransferProgress {
                sent: 212_992,
                total: 880_640,
                elapsed: Duration::from_millis(31_200),
            },
        };
        assert_eq!(
            error.to_string(),
            "Timed out waiting for the watch's chunk request (28/05) after 212,992 of 880,640 \
             bytes, 31.2 s into the connection."
        );
        assert_eq!(
            error.to_string(),
            error.description(),
            "the desktop shows description() unchanged"
        );
    }

    #[test]
    fn a_stopped_upload_names_the_step_and_the_reason() {
        let error = MusicUploadError::Stopped {
            step: UploadStep::Consult,
            progress: TransferProgress {
                sent: 0,
                total: 1_000,
                elapsed: Duration::from_millis(1_500),
            },
            reason: "the Huawei transport is closed".to_owned(),
        };
        assert_eq!(
            error.to_string(),
            "The music upload stopped while waiting for the upload consult (28/04) after 0 of \
             1,000 bytes, 1.5 s into the connection: the Huawei transport is closed"
        );
    }

    #[test]
    fn transfer_progress_groups_bytes_and_reports_a_rate() {
        let progress = TransferProgress {
            sent: 212_992,
            total: 880_640,
            elapsed: Duration::from_secs(10),
        };
        assert_eq!(
            progress.to_string(),
            "212,992 of 880,640 bytes, 10.0 s into the connection"
        );
        let rate = progress.kibibytes_per_second();
        assert!((rate - 20.8).abs() < 0.01, "{rate}");
        let instant = TransferProgress {
            sent: 10,
            total: 10,
            elapsed: Duration::ZERO,
        };
        assert_eq!(instant.kibibytes_per_second(), 0.0);
    }
}
