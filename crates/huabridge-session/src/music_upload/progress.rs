//! Upload stages, awaited steps and the progress events the front ends render.

use std::fmt;
use std::time::Duration;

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
/// The desktop shows [`crate::music_upload::MusicUploadError::description`] unchanged, so the
/// numbers are grouped and the deadline is in seconds, matching the Swift summary style.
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
            "{} of {} bytes, {:.1} s into the upload",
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
        #[expect(
            clippy::cast_precision_loss,
            reason = "the value is a size or duration shown as a rate"
        )]
        let sent = self.sent as f64;
        sent / 1024.0 / seconds
    }
}

/// Groups a byte count in threes, so an error can read `212,992 of 880,640 bytes`.
pub(super) fn grouped_bytes(value: u64) -> String {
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
    /// Bytes the watch has accepted on the current connection.
    pub sent: u64,
    /// Total file size.
    pub total: u64,
    /// Current stage.
    pub stage: UploadStage,
    /// Time since the upload started, across every connection.
    pub elapsed: Duration,
    /// Connection this event belongs to, 1-based.
    pub connection: u32,
    /// True when this connection found the watch starting the upload again from zero.
    pub restarted: bool,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_progress_groups_bytes_and_reports_a_rate() {
        let progress = TransferProgress {
            sent: 212_992,
            total: 880_640,
            elapsed: Duration::from_secs(10),
        };
        assert_eq!(
            progress.to_string(),
            "212,992 of 880,640 bytes, 10.0 s into the upload"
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
