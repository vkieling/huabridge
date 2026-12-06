//! Music upload orchestration (`28/02`–`28/08` and `25/09`).
//!
//! The host starts the transfer with `28/02` and answers the watch's `28/03`, `28/04`, `28/05`,
//! `28/07` and `28/08`, plus the `25/09` metadata request. The full sequence is in
//! `docs/data/music-upload.md`.
//!
//! The watch drives every step: it assigns the file id, sends the upload parameters, asks for each
//! chunk and asks for the metadata. This loop therefore reads messages and answers them, rather
//! than issuing a fixed request list. `28/06` is special: its payload is the raw chunk header plus
//! bytes, and that raw payload is sealed separately when the consult's `no_encrypt` is zero.
//!
//! The Fit 4 pushes unrelated messages during a long session (`37/01` and others) even though the
//! upload did not ask for them (`docs/data/fit4-observed.md`). They are only ever pushed, never
//! answered; this loop skips them, records each one on the channel and stops after
//! [`MAX_SKIPPED_PUSHES`] so a flood still fails safely. Skipping is
//! receive-only: nothing is sent in response.
//!
//! Every connection submits the account (`1a/05`) after capability discovery; without it the Fit 4
//! ended an upload connection about 26 s after it opened with a burst of
//! plaintext `28/06` frames carrying only a `7f` code (`HUABRIDGE_UPLOAD_STALL_MS` proved the
//! limit was a timer). With the submission in place the 880,266-byte file of the 2026-11-23 live
//! run uploaded completely in one 48.2 s connection (`docs/data/fit4-observed.md` quirk 8). There
//! is therefore no single-connection size limit to warn about: the only limits are the watch's free
//! space and the format check.
//!
//! The first live upload (880,266 B, 2026-11-23) completed its transfer and the host closed the
//! connection as soon as it acknowledged `28/07`; **no `25/09` was received at any point**, and the
//! watch then stored the track under its own UUID name with that name as title and no artist. The
//! request is expected after the completion: it is answerable there as long as the connection
//! stays open and the announced track outlives the file-upload state. This loop therefore keeps the
//! connection open for [`UPLOAD_METADATA_WAIT`] after the `28/07` ack, answers a `25/09` for the
//! file it announced whatever name the watch reports, and finishes successfully with
//! `metadata_sent: false` when none arrives. `docs/data/music-upload.md`, "Track metadata".
//!
//! A genuine cut, or a link drop, still ends the upload. A live upload runs on one connection
//! ([`UploadOptions::new`]) because the watch starts an upload over from zero on a reconnect; the
//! [`UploadSessions`] resume path stays for a watch that keeps partial uploads, and the watch's
//! `28/05` offset is the only authority for the next chunk. `docs/data/music-upload.md`,
//! "Cut-off and resume", holds the trace and the design.

use std::future::Future;
use std::time::Duration;

use huabridge_devices::profile::DeviceProfile;
use huabridge_proto::codec::music_upload::CHUNK_HEADER_LEN;

use crate::connect::{AuthenticatedSession, ConnectError};

mod check;
mod connection;
mod cutoff;
mod metadata;
mod outcome;
mod progress;
mod run;
mod timing;

pub use self::check::{
    MUSIC_NOT_READ, UploadCapabilities, read_upload_capabilities, upload_problem,
};
pub use self::outcome::{CutoffCode, MusicUploadError, MusicUploadOutcome, UploadCutStatus};
pub use self::progress::{TransferProgress, UploadProgress, UploadStage, UploadStep};
pub use self::run::{MAX_SKIPPED_PUSHES, upload_music};
pub use self::timing::{
    LIVE_UPLOAD_BUDGET, MAX_UPLOAD_CONNECTIONS, MAX_UPLOAD_METADATA_WAIT, MAX_UPLOAD_STALL,
    UPLOAD_BATCH_ENV, UPLOAD_METADATA_WAIT, UPLOAD_METADATA_WAIT_ENV, UPLOAD_RECONNECT_PAUSE,
    UPLOAD_STALL_ENV, UPLOAD_STEP_TIMEOUT, UPLOAD_TIMEOUT_BASE,
    UPLOAD_TIMEOUT_RATE_BYTES_PER_SECOND, UPLOAD_TIMING_ENV, UPLOAD_TIMING_TARGET,
    overall_upload_timeout, upload_timing_enabled,
};

/// How one upload spends its connections.
///
/// The default is the live behaviour: **one** connection with no host-imposed budget, because the
/// Fit 4 starts an upload over from zero on every reconnect (`docs/data/fit4-observed.md`). The
/// watch decides when the connection ends; the upload answers `28/05` until `28/07` arrives or the
/// watch cuts the connection. Resume-aware callers pass [`UploadOptions::with_max_connections`] and
/// usually [`UploadOptions::with_session_budget`] and [`UploadOptions::with_pause`] explicitly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadOptions {
    /// Per-connection time budget; `None` runs until the watch or the deadline ends the connection.
    pub session_budget: Option<Duration>,
    /// Pause between two connections.
    pub pause_between_connections: Duration,
    /// Most connections one upload may open.
    pub max_connections: u32,
    /// Diagnostic idle before the first chunk of every connection.
    ///
    /// Not a live setting: it exists only for the experiment that tells a per-connection *count*
    /// limit from a *time* limit (`docs/data/music-upload.md`, "Cut-off and resume"). The upload
    /// still sends nothing new, it just waits after the `28/04` ack before answering the first
    /// `28/05`. `None` reads `HUABRIDGE_UPLOAD_STALL_MS` once; zero or unset means off, values
    /// above [`MAX_UPLOAD_STALL`] are capped. Never set it for a normal upload.
    pub stall_before_first_chunk: Option<Duration>,
    /// How long to keep the connection open after the `28/07` ack for the `25/09` metadata.
    ///
    /// `None` uses [`UPLOAD_METADATA_WAIT`] (or [`UPLOAD_METADATA_WAIT_ENV`]); zero disables the
    /// wait. Values above [`MAX_UPLOAD_METADATA_WAIT`] are capped, and the overall upload deadline
    /// bounds it too. A `25/09` already answered during the transfer skips the wait entirely.
    pub metadata_wait: Option<Duration>,
    /// Write the `28/06` messages of one `28/05` round in a single transport write.
    ///
    /// `None` follows [`UPLOAD_BATCH_ENV`] (batched unless it is `0`); `Some(false)` is the
    /// one-write-per-message baseline the live A/B compares against. Every message, its frame and
    /// its policy check are unchanged either way.
    pub batched_chunks: Option<bool>,
}

impl UploadOptions {
    /// Live defaults: one connection, no host budget, no pause, no diagnostic stall.
    ///
    /// The Fit 4 does not keep a partial upload, so a second connection can only restart it. A
    /// file the watch genuinely cuts fails with the honest [`MusicUploadError::Cut`] error. The
    /// old ~26 s cut was the missing account submission, which every connection now sends
    /// (`docs/data/fit4-observed.md` quirk 8), so a full song fits one connection.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            session_budget: None,
            pause_between_connections: Duration::ZERO,
            max_connections: 1,
            stall_before_first_chunk: None,
            metadata_wait: None,
            batched_chunks: None,
        }
    }

    /// The live defaults adjusted for the model's documented connection limit.
    ///
    /// The Fit 4 profile carries no limit (its historical ~26 s cut was the missing `1a/05`
    /// account submission), so this is exactly [`UploadOptions::new`] for it. A model whose
    /// profile says the watch ends a connection after a known time gets that as the per-connection
    /// budget, so the host stops asking for chunks before the watch cuts the link.
    #[must_use]
    pub fn for_profile(profile: &DeviceProfile) -> Self {
        Self {
            session_budget: profile.connection_time_limit,
            ..Self::new()
        }
    }

    /// Gives every connection this budget before the host stops asking for chunks.
    #[must_use]
    pub const fn with_session_budget(mut self, budget: Option<Duration>) -> Self {
        self.session_budget = budget;
        self
    }

    /// Sets the pause between connections.
    #[must_use]
    pub const fn with_pause(mut self, pause: Duration) -> Self {
        self.pause_between_connections = pause;
        self
    }

    /// Caps the number of connections.
    #[must_use]
    pub const fn with_max_connections(mut self, max_connections: u32) -> Self {
        self.max_connections = max_connections;
        self
    }

    /// Sets the diagnostic idle before the first chunk of every connection.
    ///
    /// Diagnostic only; see [`Self::stall_before_first_chunk`]. `None` falls back to
    /// `HUABRIDGE_UPLOAD_STALL_MS`, and the value is capped at [`MAX_UPLOAD_STALL`].
    #[must_use]
    pub const fn with_stall(mut self, stall: Option<Duration>) -> Self {
        self.stall_before_first_chunk = stall;
        self
    }

    /// Sets how long the connection stays open after the `28/07` ack for the `25/09` metadata.
    ///
    /// `None` uses [`UPLOAD_METADATA_WAIT`]; zero disables the wait, which is only useful in a test
    /// that must not idle. Values above [`MAX_UPLOAD_METADATA_WAIT`] are capped.
    #[must_use]
    pub const fn with_metadata_wait(mut self, wait: Option<Duration>) -> Self {
        self.metadata_wait = wait;
        self
    }

    /// Sets whether one `28/05` round's `28/06` messages go out in one transport write.
    ///
    /// `None` follows [`UPLOAD_BATCH_ENV`] and is the live default (batched); `Some(false)` is the
    /// sequential baseline. It changes no message, policy check, frame, byte or deadline.
    #[must_use]
    pub const fn with_batched_chunks(mut self, batched: Option<bool>) -> Self {
        self.batched_chunks = batched;
        self
    }
}

impl Default for UploadOptions {
    fn default() -> Self {
        Self::new()
    }
}

/// The authenticated upload session of the current connection, and the next one.
///
/// An upload may need several connections (a watch that keeps partial uploads). The front ends
/// implement this over their own link code, so a reconnect uses exactly the same connect path as
/// the first connection: no extra bind, and every connection submits the account once.
pub trait UploadSessions: Send {
    /// The session the upload is using now.
    fn session(&mut self) -> &mut AuthenticatedSession;

    /// Opens the next connection, replacing the current session.
    ///
    /// The caller has already closed the previous session.
    fn connect(&mut self) -> impl Future<Output = Result<(), ConnectError>> + Send;
}

/// Metadata the watch stores for the track.
///
/// A reader falls back to the file stem and a localized "unknown" artist. This type carries the
/// values already resolved by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicUploadMetadata {
    /// File name exactly as it will be stored; must match the watch's `25/09` request.
    pub file_name: String,
    /// Track title (`25/09` tag `03`).
    pub title: String,
    /// Track artist (`25/09` tag `04`).
    pub artist: String,
}

/// The byte length of a raw chunk header; re-exported for tests and callers that log sizes.
pub const fn chunk_header_len() -> usize {
    CHUNK_HEADER_LEN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_pacing_comes_from_the_profile_and_the_fit4_has_no_limit() {
        let fit4 = UploadOptions::for_profile(&DeviceProfile::watch_fit_4());
        assert_eq!(fit4.session_budget, None);
        assert_eq!(fit4.max_connections, UploadOptions::new().max_connections);

        let mut limited = DeviceProfile::unverified("a model with a limit");
        limited.connection_time_limit = Some(Duration::from_secs(20));
        assert_eq!(
            UploadOptions::for_profile(&limited).session_budget,
            Some(Duration::from_secs(20))
        );
    }
}
