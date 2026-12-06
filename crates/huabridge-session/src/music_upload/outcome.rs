//! What a finished upload reports, and every way it can fail.

use std::fmt;
use std::time::Duration;

use thiserror::Error;

use huabridge_proto::codec::music_upload;

use crate::areas::AreaError;
use crate::channel::ChannelError;
use crate::connect::ConnectError;

use super::progress::{TransferProgress, UploadStep, grouped_bytes};

/// What one finished upload did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicUploadOutcome {
    /// File name announced in `28/02`.
    pub file_name: String,
    /// Title sent in `25/09`.
    pub title: String,
    /// Artist sent in `25/09`.
    pub artist: String,
    /// File id the watch assigned on the connection that finished the upload.
    pub file_id: u8,
    /// Song index the watch assigned, when it asked for metadata.
    pub song_index: Option<u16>,
    /// True when the host answered the watch's `25/09` with the title and artist.
    ///
    /// False means the watch never asked within [`crate::music_upload::UPLOAD_METADATA_WAIT`], so
    /// it stored the track with its own defaults: the 2026-11-23 live read listed the file under
    /// its own UUID name with that name as title and no artist.
    pub metadata_sent: bool,
    /// File name in the watch's `25/09` request, when it asked for metadata.
    ///
    /// The Fit 4 stores the file under its own UUID name, which can differ from the name the host
    /// announced in `28/02`; the upload answers either because it has exactly one file in flight
    /// (`docs/data/music-upload.md`, "Track metadata").
    pub watch_file_name: Option<String>,
    /// Bytes sent in `28/06` payloads on the last connection.
    pub bytes_sent: u64,
    /// Time the upload took, from the first `28/02` byte to the watch's `28/07`.
    pub elapsed: Duration,
    /// Connections the upload used; more than one means the watch ended at least one.
    pub connections: u32,
    /// True when a connection found the watch starting the upload again from zero.
    pub restarted: bool,
}

/// The `7f` code the watch sent with its cut-off `28/06`, formatted for an error message.
///
/// The live trace prints tags only, so the value is unknown; it is a protocol status, not private
/// data, and goes into the debug log and into a fatal error's text once it is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CutoffCode(
    /// The `0x7f` value, when the burst carried one.
    pub Option<u32>,
);

impl fmt::Display for CutoffCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(code) => write!(formatter, ", 28/06 error 0x{code:08x}"),
            None => Ok(()),
        }
    }
}

/// How one connection ended before the file finished, in the user's terms.
///
/// The rate comes from the measurement itself: bytes sent divided by the time the connection
/// lasted. Nothing is hard-coded, because the watch's speed depends on the track and the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UploadCutStatus {
    /// Bytes sent on the connection.
    pub sent: u64,
    /// Total file size.
    pub total: u64,
    /// Time from the connection opening to the cut.
    pub elapsed: Duration,
    /// The `7f` value from the watch's cut-off burst, when it carried one.
    pub code: CutoffCode,
}

impl UploadCutStatus {
    /// Measured average rate over the connection, in kibibytes per second.
    #[must_use]
    pub fn kibibytes_per_second(&self) -> f64 {
        let seconds = self.elapsed.as_secs_f64();
        if seconds <= 0.0 {
            return 0.0;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "the value is a size or duration shown as a rate"
        )]
        let sent = self.sent as f64;
        sent / 1024.0 / seconds
    }
}

impl fmt::Display for UploadCutStatus {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "the connection {:.1} s in, after {} of {} bytes (about {:.0} KB/s{})",
            self.elapsed.as_secs_f64(),
            grouped_bytes(self.sent),
            grouped_bytes(self.total),
            self.kibibytes_per_second(),
            self.code
        )
    }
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
    /// A reconnect could not open a session.
    #[error("the upload could not open connection: {0}")]
    Connect(#[from] ConnectError),
    /// The watch never sent the step the upload was waiting for.
    ///
    /// The text names the step, the connection and how far the transfer got, so a dropped
    /// connection during an upload says where it stopped (`docs/data/music-upload.md`).
    #[error("Timed out waiting for {step} on connection {connection} of {max} after {progress}.")]
    Timeout {
        /// Step that was awaited.
        step: UploadStep,
        /// Connection the upload was on.
        connection: u32,
        /// Connection cap.
        max: u32,
        /// Bytes sent and time spent.
        progress: TransferProgress,
    },
    /// The upload stopped for a reason other than the step deadline.
    ///
    /// Covers a link that closed, a frame the channel refused and a reply the codec could not
    /// read; the step, the connection and the byte count say where the upload was.
    #[error(
        "The music upload stopped on connection {connection} of {max} while waiting for {step} after {progress}: {reason}"
    )]
    Stopped {
        /// Step that was awaited.
        step: UploadStep,
        /// Connection the upload was on.
        connection: u32,
        /// Connection cap.
        max: u32,
        /// Bytes sent and time spent.
        progress: TransferProgress,
        /// The underlying failure.
        reason: String,
    },
    /// The watch refused the `28/02` announcement.
    ///
    /// `140008` and `140009` are the codes for "file already exists" and "insufficient space"; a
    /// resumed upload that meets one of them stops here.
    #[error(
        "The watch refused the music upload on connection {connection} of {max}: {reason} ({code}, 0x{code:08x})."
    )]
    Rejected {
        /// The watch's `0x7f` code.
        code: u32,
        /// Connection the announcement was sent on.
        connection: u32,
        /// Connection cap.
        max: u32,
        /// What this code means.
        reason: String,
    },
    /// The watch reported an error through `28/08`.
    #[error("The watch reported upload error {code} for file id {file_id}.")]
    DeviceError {
        /// File id from the error.
        file_id: u8,
        /// The watch's error code.
        code: u32,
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
    /// The watch ended the only connection the upload may use.
    ///
    /// A genuine cut or a link drop. The text names the measured rate and the bytes the connection
    /// carried; it makes no claim about a size limit, because the account submission removed the
    /// old ~26 s cut (`docs/data/fit4-observed.md` quirk 8). The watch restarts an upload on a
    /// reconnect, which is why the live default is one connection.
    #[error(
        "The watch ended {0}. If it keeps happening, check the link and the watch's free space."
    )]
    Cut(UploadCutStatus),
    /// The watch ended the connection and the upload may not open another one.
    #[error(
        "The watch ended the upload on connection {connection} of {max} after {progress}{code}; the connection limit was reached."
    )]
    ConnectionLimit {
        /// Last connection.
        connection: u32,
        /// Connection cap.
        max: u32,
        /// Bytes sent and time spent.
        progress: TransferProgress,
        /// The cut-off `7f` code, when the burst carried one.
        code: CutoffCode,
    },
    /// A connection stored no bytes, so another one would not help.
    #[error(
        "The watch ended the upload on connection {connection} of {max} after {progress}{code}; no bytes were stored on that connection, so the upload stopped."
    )]
    NoProgress {
        /// Connection that stored nothing.
        connection: u32,
        /// Connection cap.
        max: u32,
        /// Bytes sent and time spent.
        progress: TransferProgress,
        /// The cut-off `7f` code, when the burst carried one.
        code: CutoffCode,
    },
    /// The watch never asked to finish before the overall deadline.
    #[error(
        "The watch did not finish the music upload before the deadline: still waiting for {step} on connection {connection} of {max} after {progress}."
    )]
    Incomplete {
        /// Step that was awaited.
        step: UploadStep,
        /// Connection the upload was on.
        connection: u32,
        /// Connection cap.
        max: u32,
        /// Bytes sent and time spent.
        progress: TransferProgress,
    },
}

impl MusicUploadError {
    /// The description the desktop shows.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_status_reports_the_measured_rate_without_a_size_claim() {
        let status = UploadCutStatus {
            sent: 471_240,
            total: 880_266,
            elapsed: Duration::from_millis(26_100),
            code: CutoffCode(Some(0x0001_86a4)),
        };
        assert!((status.kibibytes_per_second() - 17.6).abs() < 0.1);
        assert_eq!(
            status.to_string(),
            "the connection 26.1 s in, after 471,240 of 880,266 bytes (about 18 KB/s, 28/06 \
             error 0x000186a4)"
        );
        let error = MusicUploadError::Cut(status);
        assert_eq!(
            error.to_string(),
            "The watch ended the connection 26.1 s in, after 471,240 of 880,266 bytes (about 18 \
             KB/s, 28/06 error 0x000186a4). If it keeps happening, check the link and the watch's \
             free space."
        );
        assert!(
            !error.to_string().contains("450"),
            "the text no longer claims a one-connection size limit"
        );
    }

    #[test]
    fn a_timeout_names_the_step_connection_and_how_far_the_transfer_got() {
        let error = MusicUploadError::Timeout {
            step: UploadStep::Chunk,
            connection: 2,
            max: 40,
            progress: TransferProgress {
                sent: 212_992,
                total: 880_640,
                elapsed: Duration::from_millis(31_200),
            },
        };
        assert_eq!(
            error.to_string(),
            "Timed out waiting for the watch's chunk request (28/05) on connection 2 of 40 after \
             212,992 of 880,640 bytes, 31.2 s into the upload."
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
            connection: 1,
            max: 40,
            progress: TransferProgress {
                sent: 0,
                total: 1_000,
                elapsed: Duration::from_millis(1_500),
            },
            reason: "the Huawei transport is closed".to_owned(),
        };
        assert_eq!(
            error.to_string(),
            "The music upload stopped on connection 1 of 40 while waiting for the upload consult \
             (28/04) after 0 of 1,000 bytes, 1.5 s into the upload: the Huawei transport is closed"
        );
    }
}
