//! Per-area read orchestration (capability gates, readers and error isolation). Session-2.
//!
//! One module per data area. Each `read` is the port of the matching
//! `macos/Sources/HuaweiWatchData/*Reader.swift` loop: it checks the capability gate the Swift
//! reader checks, sends the documented requests over the authenticated channel, parses the
//! replies with the `huabridge_proto` codec and returns a typed, serialisable result.
//!
//! Readers never decide what a failure means for the run: they return [`AreaError`], and
//! [`crate::fetch`] turns an [`AreaError::Unsupported`] into a skipped area and any other error
//! into a per-area `error` entry, exactly as `HuaweiWatchDataFetcher.fetch` does for one area.

pub mod activity;
pub mod alarms;
pub mod apps;
pub mod capabilities;
pub mod contacts;
pub mod device;
pub mod files;
pub mod music;
pub mod p2p;
pub mod sleep;
pub mod watchface;
pub mod workouts;

use chrono::{DateTime, Utc};
use thiserror::Error;
use tokio::time::Instant;

use huabridge_proto::codec::activity::ActivityError;
use huabridge_proto::codec::alarms::AlarmsError;
use huabridge_proto::codec::apps::AppsError;
use huabridge_proto::codec::contacts::ContactsError;
use huabridge_proto::codec::device::DeviceError;
use huabridge_proto::codec::encoding::{EncodingError, WatchError};
use huabridge_proto::codec::file_transfer::FileTransferError;
use huabridge_proto::codec::music::MusicError;
use huabridge_proto::codec::p2p::P2pError;
use huabridge_proto::codec::sleep::SleepError;
use huabridge_proto::codec::watchface::WatchfaceError;
use huabridge_proto::codec::workout::WorkoutError;
use huabridge_proto::parsers::sequence::SequenceError;

use crate::channel::{ChannelError, EncryptedRequest};
use crate::connect::AuthenticatedSession;

/// Per-read switches from `HuaweiFetchOptions`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchDataFetcher.swift`).
///
/// The window and the record cap travel separately (they are the [`crate::FetchWindow`] contract
/// type); these are the two switches that only matter inside one area.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReaderOptions {
    /// `--no-workout-samples`: skip the `17/0A` sample series.
    pub include_workout_samples: bool,
    /// `--ecg-samples`: include the ECG waveform floats in the parsed result.
    pub include_ecg_samples: bool,
    /// Fetch `ecg_analysis_data.bin` when expanded bit 106 is set.
    ///
    /// The CLI keeps this on so its files output and raw export are byte-compatible. The desktop
    /// turns it off because no screen or query consumes the ECG document (see
    /// `docs/sync-timing.md`, "Proposed phase-2 split"); the sub-read then reports a truthful
    /// `skipped` reason instead of transferring the file.
    pub include_ecg_file: bool,
    /// Fetch `<n>_pdr.bin` after each trajectory's GPS file.
    ///
    /// The CLI keeps this on because its raw-file export writes whatever the watch returned. The
    /// desktop turns it off: no UI field or export path reads PDR (see
    /// `docs/sync-timing.md`). The GPS state machine, the `budget` checks and Fit 4 quirk 7 stay
    /// untouched; with PDR off the entry simply carries `pdr: None` and no error.
    pub include_pdr_files: bool,
    /// Add `detailComplete` to each workout the reader finished without dropping a page.
    ///
    /// Off by default so the CLI's JSON stays byte-compatible. The desktop turns it on to decide
    /// whether a workout detail may be skipped on the next sync; a missing field means "not
    /// proven" and the detail is read again.
    pub include_workout_completeness: bool,
}

impl Default for ReaderOptions {
    fn default() -> Self {
        Self {
            include_workout_samples: true,
            include_ecg_samples: false,
            include_ecg_file: true,
            include_pdr_files: true,
            include_workout_completeness: false,
        }
    }
}

/// A reader stopped; [`crate::fetch`] decides whether the area is skipped or failed.
///
/// The Swift readers throw `HuaweiDataError` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`)
/// or a codec error; the wording of every variant below matches the Swift
/// `error.localizedDescription` the CLI prints.
#[derive(Debug, Error)]
pub enum AreaError {
    /// The watch does not advertise the service, command or expanded bit this area needs.
    ///
    /// Port of `HuaweiDataError.unsupported`; the fetcher reports the area as `skipped`.
    #[error("This watch does not advertise {0}.")]
    Unsupported(String),
    /// The watch refused further commands on this connection (`0x000186A4`).
    ///
    /// The Swift fetcher avoids this by re-opening a connection per area; a reader that still sees
    /// it lets [`crate::fetch`] reconnect and resume.
    #[error("the watch refused more commands on this session (0x{0:08x})")]
    SessionTooLong(u32),
    /// The live connection reached its voluntary time budget before the watch's own limit.
    ///
    /// Readers only raise this between indexed items, so the item already read stays in the resume
    /// state and [`crate::fetch`] reconnects to continue from there.
    #[error("the connection budget is spent; reconnecting")]
    BudgetSpent,
    /// The watch answered a `0x7f` code other than `0x000186A0`.
    #[error("The watch rejected {request} (0x{code:08x}).")]
    Watch {
        /// The raw `0x7f` value.
        code: u32,
        /// Request label used by the reference (`07/03`, `17/08`, …).
        request: String,
    },
    /// A reply was not the documented shape, or a value did not fit.
    #[error("{0}")]
    Malformed(String),
    /// The channel or transport failed.
    #[error(transparent)]
    Channel(#[from] ChannelError),
    /// A `2C`/`0A` file transfer failed.
    #[error(transparent)]
    Transfer(FileTransferError),
    /// The P2P exchange failed.
    #[error(transparent)]
    P2p(#[from] P2pError),
}

impl AreaError {
    /// True when a reconnect could make the read succeed.
    #[must_use]
    pub const fn is_session_too_long(&self) -> bool {
        matches!(self, Self::SessionTooLong(_))
    }

    /// True when the failure means the connection is gone and a fresh one may continue the read.
    ///
    /// Long readers keep their completed items in a resume state, so [`crate::fetch`] can reconnect
    /// and continue after a spent budget, a refused session or a broken link. A watch rejection or
    /// a malformed reply is not resumable: reconnecting cannot change the answer.
    #[must_use]
    pub const fn is_resumable(&self) -> bool {
        matches!(
            self,
            Self::SessionTooLong(_)
                | Self::BudgetSpent
                | Self::Channel(
                    ChannelError::Timeout
                        | ChannelError::Closed
                        | ChannelError::EmptyRead
                        | ChannelError::Transport(_)
                )
        )
    }

    /// True when the failure is at the transport level: a broken link, a deadline or a refused
    /// session.
    ///
    /// The files area nests codec and file-transfer failures inside the matching sub-read, but a
    /// transport failure costs the whole area (the link is gone); `fetch` may reconnect for a
    /// refused session.
    #[must_use]
    pub const fn is_transport(&self) -> bool {
        matches!(
            self,
            Self::Channel(_) | Self::SessionTooLong(_) | Self::BudgetSpent
        )
    }
}

impl From<ActivityError> for AreaError {
    fn from(error: ActivityError) -> Self {
        match error {
            ActivityError::WatchError { code, request } => classify(code, request),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<SleepError> for AreaError {
    fn from(error: SleepError) -> Self {
        match error {
            SleepError::WatchError { code, request } => classify(code, request),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<WorkoutError> for AreaError {
    fn from(error: WorkoutError) -> Self {
        match error {
            WorkoutError::Watch { request, code } => classify(code, request.to_owned()),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<AlarmsError> for AreaError {
    fn from(error: AlarmsError) -> Self {
        match error {
            AlarmsError::WatchError { code, request } => classify(code, request),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<WatchfaceError> for AreaError {
    fn from(error: WatchfaceError) -> Self {
        match error {
            WatchfaceError::WatchError { code, request } => classify(code, request),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<AppsError> for AreaError {
    fn from(error: AppsError) -> Self {
        match error {
            AppsError::WatchError { code, request } => classify(code, request),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<MusicError> for AreaError {
    fn from(error: MusicError) -> Self {
        match error {
            MusicError::WatchError { code, request } => classify(code, request),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<ContactsError> for AreaError {
    fn from(error: ContactsError) -> Self {
        match error {
            ContactsError::WatchError { code, request } => classify(code, request),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<SequenceError> for AreaError {
    fn from(error: SequenceError) -> Self {
        Self::Malformed(error.to_string())
    }
}

impl From<FileTransferError> for AreaError {
    /// Maps a `7f` refusal to the session signal and keeps every other file failure typed.
    ///
    /// The Fit 4 answers the first request after its connection limit with
    /// `7f = 0x000186A4`, which arrives here as [`FileTransferError::WatchError`]. Classifying it
    /// makes the files area resumable on a fresh connection instead of reporting a sub-read error.
    fn from(error: FileTransferError) -> Self {
        match error {
            FileTransferError::WatchError { code, request } => classify(code, request),
            other => Self::Transfer(other),
        }
    }
}

impl From<DeviceError> for AreaError {
    fn from(error: DeviceError) -> Self {
        match error {
            DeviceError::Watch(inner) => inner.into(),
            other => Self::Malformed(other.to_string()),
        }
    }
}

impl From<EncodingError> for AreaError {
    fn from(error: EncodingError) -> Self {
        match error {
            EncodingError::Watch { code, request } => classify(code.code(), request),
        }
    }
}

/// Maps a `0x7f` rejection to the session-too-long signal or a normal watch error.
fn classify(code: u32, request: String) -> AreaError {
    if code == WatchError::SESSION_TOO_LONG.code() {
        AreaError::SessionTooLong(code)
    } else {
        AreaError::Watch { code, request }
    }
}

/// Sends one request inside the transaction envelope and returns the decrypted reply payload.
///
/// Every area read uses this: the Swift readers call `HuaweiDataChannel.request`, which seals the
/// payload and decrypts the reply. The Fit 4's `01/07`/`01/08` quirk (`docs/data/fit4-observed.md`
/// quirk 1) is why the device reads use this path too.
pub(crate) async fn exchange(
    session: &mut AuthenticatedSession,
    service: u8,
    command: u8,
    payload: &[u8],
) -> Result<Vec<u8>, AreaError> {
    let reply = session
        .request(EncryptedRequest::new(service, command, payload))
        .await?;
    Ok(reply.payload)
}

/// Clamps a timestamp to the unsigned 32-bit seconds the protocol uses.
///
/// Port of `HuaweiDataEncoding.epoch` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`):
/// dates outside `1970..2106` are clamped instead of trapping.
#[must_use]
pub(crate) fn epoch_seconds(time: DateTime<Utc>) -> u32 {
    let seconds = time.timestamp();
    if seconds <= 0 {
        0
    } else {
        u32::try_from(seconds).unwrap_or(u32::MAX)
    }
}

/// Formats a protocol timestamp as the readers do.
///
/// Port of `HuaweiDataEncoding.iso` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
#[must_use]
pub(crate) fn iso(seconds: i64) -> String {
    huabridge_proto::codec::encoding::iso(seconds).unwrap_or_default()
}

/// Removes the ISO keys a failed sub-read cannot fill.
///
/// Swift's `try?` swallows a failing pace/SpO2/section page and keeps the empty list; the same
/// applies to a workout summary (`summaryError`) and a device/app parameter read. A failure that a
/// fresh connection could avoid (`is_resumable`) still aborts the area so the orchestrator can
/// reconnect; only the other failures become `Ok(None)`.
pub(crate) fn ignoring_item_failure<T>(
    result: Result<T, AreaError>,
) -> Result<Option<T>, AreaError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is_resumable() => Err(error),
        Err(_) => Ok(None),
    }
}

/// Per-connection time budget for long readers.
///
/// The live Fit 4 ends a connection on its own after 26–30 s, so a reader can stop between two
/// indexed requests while there is still time to reconnect and resume. `None` deadline means
/// unlimited, which is what the offline tests and the simulator use.
#[derive(Debug)]
pub struct ConnectionBudget {
    deadline: Option<Instant>,
    completed: u32,
}

impl ConnectionBudget {
    /// No deadline; the connection is limited only by the watch.
    #[must_use]
    pub const fn unlimited() -> Self {
        Self {
            deadline: None,
            completed: 0,
        }
    }

    /// A deadline measured on the same clock as [`tokio::time::Instant::now`].
    #[must_use]
    pub const fn until(deadline: Instant) -> Self {
        Self {
            deadline: Some(deadline),
            completed: 0,
        }
    }

    /// Call before each indexed request.
    ///
    /// # Errors
    ///
    /// [`AreaError::BudgetSpent`] when the deadline has passed and at least one request already
    /// completed on this connection. The "at least one" rule guarantees that every connection
    /// makes progress, even when the budget is zero.
    pub fn check(&self) -> Result<(), AreaError> {
        if let Some(deadline) = self.deadline
            && self.completed > 0
            && Instant::now() >= deadline
        {
            return Err(AreaError::BudgetSpent);
        }
        Ok(())
    }

    /// Call after each indexed request that got a reply (a success or a tolerated failure).
    pub fn completed_one(&mut self) {
        self.completed = self.completed.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_transport::TransportError;

    fn watch_error() -> AreaError {
        AreaError::Watch {
            code: 0x0001_E079,
            request: "17/16".to_owned(),
        }
    }

    #[test]
    fn resumable_errors_are_the_ones_a_fresh_connection_can_fix() {
        assert!(AreaError::SessionTooLong(0x0001_86A4).is_resumable());
        assert!(AreaError::BudgetSpent.is_resumable());
        assert!(AreaError::Channel(ChannelError::Timeout).is_resumable());
        assert!(AreaError::Channel(ChannelError::Closed).is_resumable());
        assert!(AreaError::Channel(ChannelError::EmptyRead).is_resumable());
        assert!(AreaError::Channel(ChannelError::Transport(TransportError::Closed)).is_resumable());
        assert!(!watch_error().is_resumable());
        assert!(!AreaError::Malformed("bad reply".to_owned()).is_resumable());
        assert!(!AreaError::Unsupported("service 0x07".to_owned()).is_resumable());
        assert!(AreaError::BudgetSpent.is_transport());
    }

    #[test]
    fn ignoring_item_failure_keeps_link_loss_and_swallows_a_rejection() {
        let timeout = ignoring_item_failure::<u8>(Err(AreaError::Channel(ChannelError::Timeout)));
        assert!(matches!(
            timeout,
            Err(AreaError::Channel(ChannelError::Timeout))
        ));
        let closed = ignoring_item_failure::<u8>(Err(AreaError::Channel(ChannelError::Closed)));
        assert!(matches!(
            closed,
            Err(AreaError::Channel(ChannelError::Closed))
        ));
        let budget = ignoring_item_failure::<u8>(Err(AreaError::BudgetSpent));
        assert!(matches!(budget, Err(AreaError::BudgetSpent)));
        let rejected = ignoring_item_failure::<u8>(Err(watch_error()));
        assert!(matches!(rejected, Ok(None)));
        let value = ignoring_item_failure(Ok(7_u8));
        assert!(matches!(value, Ok(Some(7))));
    }

    #[test]
    fn a_file_transfer_rejection_is_classified_like_the_other_codecs() {
        // The Fit 4 answers the first request after its connection limit with `0x000186A4`.
        let refused: AreaError = FileTransferError::WatchError {
            code: 0x0001_86A4,
            request: "2C/01".to_owned(),
        }
        .into();
        assert!(matches!(refused, AreaError::SessionTooLong(0x0001_86A4)));
        assert!(refused.is_resumable());

        // Every other `7f` code stays a plain watch rejection.
        let rejected: AreaError = FileTransferError::WatchError {
            code: 0x0001_E079,
            request: "2C/01".to_owned(),
        }
        .into();
        assert!(matches!(rejected, AreaError::Watch { .. }));
        assert!(!rejected.is_resumable());

        // Codec and transfer failures stay typed, and only a link failure is resumable.
        let incomplete: AreaError = FileTransferError::Incomplete {
            expected: 10,
            received: 2,
        }
        .into();
        assert!(matches!(incomplete, AreaError::Transfer(_)));
        assert!(!incomplete.is_resumable());
    }
}
