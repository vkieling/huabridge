//! Per-area read orchestration (capability gates, readers and error isolation). Session-2.
//!
//! One module per data area. Each `read` is the port of the matching
//! `macos/Sources/HuaweiWatchData/*Reader.swift` loop: it checks the capability gate the Swift
//! reader checks, sends the documented requests over the authenticated channel, parses the
//! replies with the `huawei_proto` codec and returns a typed, serialisable result.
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

use huawei_proto::codec::activity::ActivityError;
use huawei_proto::codec::alarms::AlarmsError;
use huawei_proto::codec::apps::AppsError;
use huawei_proto::codec::contacts::ContactsError;
use huawei_proto::codec::device::DeviceError;
use huawei_proto::codec::encoding::{EncodingError, WatchError};
use huawei_proto::codec::file_transfer::FileTransferError;
use huawei_proto::codec::music::MusicError;
use huawei_proto::codec::p2p::P2pError;
use huawei_proto::codec::sleep::SleepError;
use huawei_proto::codec::watchface::WatchfaceError;
use huawei_proto::codec::workout::WorkoutError;
use huawei_proto::parsers::sequence::SequenceError;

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
}

impl Default for ReaderOptions {
    fn default() -> Self {
        Self {
            include_workout_samples: true,
            include_ecg_samples: false,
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
    /// it lets [`crate::fetch`] reconnect once and retry.
    #[error("the watch refused more commands on this session (0x{0:08x})")]
    SessionTooLong(u32),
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
    Transfer(#[from] FileTransferError),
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

    /// True when the failure is at the transport level: a broken link, a deadline or a refused
    /// session.
    ///
    /// The files area nests codec and file-transfer failures inside the matching sub-read, but a
    /// transport failure costs the whole area (the link is gone); `fetch` may reconnect once for a
    /// refused session.
    #[must_use]
    pub const fn is_transport(&self) -> bool {
        matches!(self, Self::Channel(_) | Self::SessionTooLong(_))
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
    huawei_proto::codec::encoding::iso(seconds).unwrap_or_default()
}

/// Removes the ISO keys a failed sub-read cannot fill.
///
/// Swift's `try?` swallows a failing pace/SpO2/section page and keeps the empty list; the same
/// applies to a workout summary (`summaryError`). This helper keeps one error path readable.
pub(crate) fn ignoring_session_too_long<T>(
    result: Result<T, AreaError>,
) -> Result<Option<T>, AreaError> {
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.is_session_too_long() => Err(error),
        Err(_) => Ok(None),
    }
}
