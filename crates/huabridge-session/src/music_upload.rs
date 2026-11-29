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

use std::fmt;
use std::future::Future;
use std::time::Duration;

use thiserror::Error;
use tokio::time::{Instant, sleep, sleep_until};

use huabridge_devices::profile::DeviceProfile;
use huabridge_devices::quirks::Quirks;
use huabridge_proto::codec::music::MusicRead;
use huabridge_proto::codec::music_upload::{self, CHUNK_HEADER_LEN, SUCCESS, UploadParams};
use huabridge_proto::crypto::primitives::sha256;
use huabridge_proto::tlv::Tlv;

use crate::areas::{AreaError, ConnectionBudget};
use crate::channel::ChannelError;
use crate::connect::{AuthenticatedSession, ConnectError};

/// Deadline for one watch-initiated upload step.
pub const UPLOAD_STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// Environment variable that turns the per-round `28/06` batch off.
///
/// Read once per upload. Batched is the default and the shipped behaviour: the `28/06` messages of
/// one `28/05` round are framed independently and written in one transport write. The literal
/// value `0` restores the one-write-per-message path, so a live A/B can compare the two without a
/// rebuild and without changing any message. Any other value (or unset) keeps batching on.
pub const UPLOAD_BATCH_ENV: &str = "HUABRIDGE_UPLOAD_BATCH";

/// How long the connection stays open after the `28/07` ack, waiting for the `25/09` metadata.
///
/// The first live upload (2026-11-23) completed its transfer without any `25/09` and the host closed
/// at once, so the watch stored the file under its own UUID name with no title or artist. The
/// request is expected after the completion, while the connection stays open; this loop waits this
/// long before it gives up and reports
/// `metadata_sent: false` (`docs/data/music-upload.md`, "Track metadata").
///
/// The wait is **adaptive**: a `25/09` answered during the transfer needs no wait at all, and the
/// short default keeps the connection open for far less than the observed late request needs. Tune
/// it here or per run with [`UPLOAD_METADATA_WAIT_ENV`] after the live measurement.
pub const UPLOAD_METADATA_WAIT: Duration = Duration::from_secs(3);

/// Environment variable that overrides [`UPLOAD_METADATA_WAIT`] for one run, in milliseconds.
///
/// Read once per upload; unset, empty, non-numeric or zero keeps the default, values above
/// [`MAX_UPLOAD_METADATA_WAIT`] are capped. Diagnostic and live-tuning only: a normal run never
/// sets it. `HUABRIDGE_UPLOAD_METADATA_WAIT_MS=10000` reproduces the old ten-second wait for an
/// A/B.
pub const UPLOAD_METADATA_WAIT_ENV: &str = "HUABRIDGE_UPLOAD_METADATA_WAIT_MS";

/// Hard cap on the metadata wait, so a caller cannot hold the link open indefinitely.
///
/// The overall upload deadline ([`overall_upload_timeout`]) bounds the wait as well; this cap only
/// keeps a mistyped option from idling for minutes.
pub const MAX_UPLOAD_METADATA_WAIT: Duration = Duration::from_secs(30);

/// Fixed part of the overall upload deadline: setup, the metadata wait and slack for a slow link.
pub const UPLOAD_TIMEOUT_BASE: Duration = Duration::from_secs(180);

/// Conservative transfer rate the overall deadline assumes, in bytes per second (20 KiB/s).
///
/// The 2026-11-23 live run averaged 17.8 KiB/s end to end, so this is a floor rather than a
/// prediction: a file that needs longer than this is not refused, it only gets a longer deadline.
pub const UPLOAD_TIMEOUT_RATE_BYTES_PER_SECOND: u64 = 20 * 1024;

/// The overall upload deadline for a file of `size` bytes, reconnects included.
///
/// `UPLOAD_TIMEOUT_BASE + size / UPLOAD_TIMEOUT_RATE_BYTES_PER_SECOND`, rounded up to the next
/// second. The desktop no longer caps an upload's size, so a fixed deadline would eventually be
/// shorter than a legitimate large transfer; scaling it keeps the bound meaningful without
/// touching a single wire message.
#[must_use]
pub fn overall_upload_timeout(size: u64) -> Duration {
    let transfer = size.div_ceil(UPLOAD_TIMEOUT_RATE_BYTES_PER_SECOND);
    UPLOAD_TIMEOUT_BASE + Duration::from_secs(transfer)
}

/// Per-connection time budget for a resume test or a diagnostic bisect.
///
/// Not a live setting: an upload that deliberately reconnects cannot finish a file on the Fit 4,
/// which starts an upload **over from zero** on every connection (`28/04` received `0`, first
/// `28/05` offset `0`; `docs/data/fit4-observed.md`). Resume tests, and any future watch that keeps
/// partial uploads, pass it explicitly; it is the same budget `fetch` keeps for diagnostics.
pub const LIVE_UPLOAD_BUDGET: Duration = crate::fetch::LIVE_SESSION_BUDGET;

/// Pause between two upload connections.
///
/// The real watch needs a moment to accept a new link; the same 1.5 s the fetcher waits between
/// area connections. Tests pass [`Duration::ZERO`].
pub const UPLOAD_RECONNECT_PAUSE: Duration = crate::fetch::DEFAULT_PAUSE_BETWEEN_AREAS;

/// Hard cap on connections for an upload that deliberately resumes.
///
/// Generous enough for a multi-megabyte file on a watch that keeps partial uploads, and still
/// bounded. The live Fit 4 uses a single connection ([`UploadOptions::new`]).
pub const MAX_UPLOAD_CONNECTIONS: u32 = 40;

/// Unsolicited messages one upload may skip before it stops.
///
/// The same limit as the channel's [`crate::channel::MAX_UNMATCHED_MESSAGES`], which guards a
/// `request` wait. A watch that sends more than this instead of the documented upload steps is not
/// following the sequence, so the run fails safely rather than reading pushes for ever.
pub const MAX_SKIPPED_PUSHES: usize = crate::channel::MAX_UNMATCHED_MESSAGES;

/// Environment variable that sets the diagnostic stall before the first chunk.
///
/// Read once per upload; unset, empty, non-numeric or zero means off, and values above
/// [`MAX_UPLOAD_STALL`] are capped. Diagnostic only: a normal upload never sets it.
pub const UPLOAD_STALL_ENV: &str = "HUABRIDGE_UPLOAD_STALL_MS";

/// Pre-rename diagnostic stall switch, still accepted with one deprecation line.
pub const UPLOAD_STALL_ENV_LEGACY: &str = "HUAWEI_FIT_UPLOAD_STALL_MS";

/// Longest diagnostic stall [`UPLOAD_STALL_ENV`] may request.
///
/// The Fit 4's `28/04` tag `03` (`app_wait_time`) is 30, in a unit the protocol does not document;
/// a 10 s stall is well inside the seconds reading and short enough to leave the overall upload
/// deadline intact. 20 s is the hard cap so a typo cannot idle for minutes.
pub const MAX_UPLOAD_STALL: Duration = Duration::from_secs(20);

/// Environment variable that turns on the bounded upload timing summary.
///
/// Diagnostic only: read once per upload, only the literal value `1` turns it on. The summary uses
/// [`UPLOAD_TIMING_TARGET`], a dedicated target the CLI installs for a timing-only run, so it does
/// not require the per-frame `HUABRIDGE_TRACE=1` output. It changes no command, deadline, frame or
/// byte; it only records durations and counts.
pub use huabridge_transport::swift_helper::protocol::{UPLOAD_TIMING_ENV, UPLOAD_TIMING_TARGET};

/// Reads [`UPLOAD_TIMING_ENV`] once for one upload.
#[must_use]
pub fn upload_timing_enabled() -> bool {
    huabridge_transport::swift_helper::protocol::upload_timing_enabled()
}

/// Bounded, per-connection accounting for the opt-in `HUABRIDGE_UPLOAD_TIMING=1` summary.
///
/// The data phase runs from the first `28/05` the loop accepts to the `28/07` the watch sends; it
/// excludes the `28/02`–`28/04` setup, the diagnostic stall, the `28/07` acknowledgement and the
/// metadata wait. The buckets are wall-clock durations on this process's monotonic clock:
/// `chunk_send_total` is the time spent inside the `channel.send` await for `28/06` frames (seal,
/// framing, helper write result and IPC), `gap_total` is the tail from the last frame of one round
/// to the next `28/05`, and `final_wait` is the same tail to the final `28/07`. Everything else in
/// the phase is the explicitly labelled residual: parsing, slicing, scheduling and the parts of
/// dispatch outside the send await. The helper reports its own durations separately.
struct UploadTiming {
    /// False makes every method a no-op; a normal upload pays only this branch.
    enabled: bool,
    /// 1-based connection this connection summary belongs to.
    connection: u32,
    /// `complete`, `cut`, `budget` or `stopped` (the drop fallback).
    outcome: Option<&'static str>,
    /// First `28/05` receipt, the data-phase start.
    started: Option<Instant>,
    /// `28/07` receipt or the failure time.
    ended: Option<Instant>,
    /// `28/05` requests counted in the data phase.
    rounds: u32,
    /// `28/06` messages sent in the data phase.
    frames: u32,
    /// File bytes those frames carried, before the 6-byte chunk header and any envelope.
    bytes: u64,
    /// The consult's `unit_size`, observed per run rather than assumed.
    unit_size: Option<u32>,
    /// Smallest and largest `28/05` `next_chunk_size` in the phase.
    request_bytes_min: Option<u32>,
    request_bytes_max: Option<u32>,
    /// Sum and maximum of the `channel.send`/`send_batch` awaits for `28/06` writes.
    send_total: Duration,
    send_max: Duration,
    /// `28/06` write awaits: one per message when batching is off, one per round when it is on.
    writes: u32,
    /// Sum and maximum of the intermediate last-frame-to-next-`28/05` tails.
    gap_total: Duration,
    gap_max: Duration,
    gap_count: u32,
    /// Completion time of the most recently sent `28/06` frame.
    last_chunk_done: Option<Instant>,
    /// Last-frame-to-`28/07` tail, only when the completion arrived.
    final_wait: Option<Duration>,
    /// Effective post-completion metadata wait budget this connection armed.
    metadata_wait_budget: Option<Duration>,
    /// Time actually spent waiting for the post-completion `25/09`.
    metadata_waited: Option<Duration>,
    /// True when the watch asked for its metadata before the `28/07`.
    metadata_before_completion: bool,
    /// `28/07` receipt to the `25/09` request, when it came after the completion.
    metadata_after_completion: Option<Duration>,
    /// Set once the summary has been logged, so the drop fallback never duplicates it.
    logged: bool,
}

impl UploadTiming {
    fn new(connection: u32, enabled: bool) -> Self {
        Self {
            enabled,
            connection,
            outcome: None,
            started: None,
            ended: None,
            rounds: 0,
            frames: 0,
            bytes: 0,
            unit_size: None,
            request_bytes_min: None,
            request_bytes_max: None,
            send_total: Duration::ZERO,
            send_max: Duration::ZERO,
            writes: 0,
            gap_total: Duration::ZERO,
            gap_max: Duration::ZERO,
            gap_count: 0,
            last_chunk_done: None,
            final_wait: None,
            metadata_wait_budget: None,
            metadata_waited: None,
            metadata_before_completion: false,
            metadata_after_completion: None,
            logged: false,
        }
    }

    /// Counts one `28/05` received at `received_at` and the tail since the previous round.
    fn observe_request(
        &mut self,
        received_at: Option<Instant>,
        request_bytes: u32,
        unit_size: Option<u32>,
    ) {
        if !self.enabled {
            return;
        }
        let Some(received_at) = received_at else {
            return;
        };
        if self.started.is_none() {
            self.started = Some(received_at);
        } else if let Some(last) = self.last_chunk_done {
            let gap = received_at.saturating_duration_since(last);
            self.gap_total += gap;
            self.gap_max = self.gap_max.max(gap);
            self.gap_count = self.gap_count.saturating_add(1);
        }
        if self.unit_size.is_none() {
            self.unit_size = unit_size;
        }
        self.rounds = self.rounds.saturating_add(1);
        self.request_bytes_min = Some(
            self.request_bytes_min
                .map_or(request_bytes, |value| value.min(request_bytes)),
        );
        self.request_bytes_max = Some(
            self.request_bytes_max
                .map_or(request_bytes, |value| value.max(request_bytes)),
        );
    }

    /// Counts one completed `28/06` send and the file bytes it carried.
    fn record_send(&mut self, duration: Duration, done: Instant, file_bytes: usize) {
        if !self.enabled {
            return;
        }
        self.frames = self.frames.saturating_add(1);
        self.writes = self.writes.saturating_add(1);
        self.send_total += duration;
        self.send_max = self.send_max.max(duration);
        self.last_chunk_done = Some(done);
        self.bytes = self
            .bytes
            .saturating_add(u64::try_from(file_bytes).unwrap_or(u64::MAX));
    }

    /// Counts one batched write that carried `frames` `28/06` messages.
    ///
    /// The await covers the whole round, so it adds one write and the same file bytes the
    /// per-message path would add; `chunk_send_total` therefore stays comparable between a batched
    /// and a sequential run.
    fn record_batch(
        &mut self,
        duration: Duration,
        done: Instant,
        frames: usize,
        file_bytes: usize,
    ) {
        if !self.enabled {
            return;
        }
        self.frames = self
            .frames
            .saturating_add(u32::try_from(frames).unwrap_or(u32::MAX));
        self.writes = self.writes.saturating_add(1);
        self.send_total += duration;
        self.send_max = self.send_max.max(duration);
        self.last_chunk_done = Some(done);
        self.bytes = self
            .bytes
            .saturating_add(u64::try_from(file_bytes).unwrap_or(u64::MAX));
    }

    /// Records that the metadata was answered during the transfer, before any wait decision.
    fn metadata_before_completion(&mut self) {
        if self.enabled {
            self.metadata_before_completion = true;
        }
    }

    /// Records the effective post-completion wait budget, including zero when it is skipped.
    fn metadata_wait_budget(&mut self, wait: Duration) {
        if self.enabled {
            self.metadata_wait_budget = Some(wait);
        }
    }

    /// Records how long the post-completion wait actually took: zero when it was skipped.
    fn metadata_waited(&mut self, waited: Duration) {
        if self.enabled {
            self.metadata_waited = Some(waited);
        }
    }

    /// Records when the `25/09` request arrived after the completion.
    fn metadata_request(&mut self, at: Instant) {
        if !self.enabled {
            return;
        }
        if let Some(ended) = self.ended {
            self.metadata_after_completion = Some(at.saturating_duration_since(ended));
        }
    }

    /// Closes the data phase at the `28/07` receipt.
    ///
    /// The summary itself is logged by the caller after the metadata exchange, so the new
    /// post-completion field is populated; the drop fallback still logs a failure path once.
    fn complete(&mut self, at: Instant) {
        if !self.enabled {
            return;
        }
        self.ended = Some(at);
        if let Some(last) = self.last_chunk_done {
            self.final_wait = Some(at.saturating_duration_since(last));
        }
        self.outcome = Some("complete");
    }

    /// Names a non-success ending; the drop fallback keeps `stopped` when this was never called.
    fn mark(&mut self, outcome: &'static str) {
        if self.enabled {
            self.outcome = Some(outcome);
        }
    }

    /// Writes the summary once, if enabled and not already written.
    fn log(&mut self) {
        if !self.enabled || self.logged {
            return;
        }
        self.logged = true;
        if self.ended.is_none() {
            self.ended = Some(Instant::now());
        }
        tracing::debug!(target: UPLOAD_TIMING_TARGET, "{}", self.summary());
    }

    /// The privacy-safe summary: durations, counts and sizes, never a name, id or payload.
    #[expect(
        clippy::cast_precision_loss,
        reason = "the value is a size or duration shown as a rate"
    )]
    fn summary(&self) -> String {
        let phase = self
            .started
            .zip(self.ended)
            .map(|(started, ended)| ended.saturating_duration_since(started))
            .unwrap_or_default();
        let final_wait = self.final_wait.unwrap_or_default();
        let residual = phase.saturating_sub(self.send_total + self.gap_total + final_wait);
        let seconds = phase.as_secs_f64();
        let rate = if seconds > 0.0 {
            self.bytes as f64 / 1024.0 / seconds
        } else {
            0.0
        };
        let final_wait_field = self.final_wait.map_or_else(
            || "none".to_owned(),
            |wait| format!("{:.1}", wait.as_secs_f64() * 1_000.0),
        );
        let unit_size = self
            .unit_size
            .map_or_else(|| "-".to_owned(), |size| size.to_string());
        let request_min = self
            .request_bytes_min
            .map_or_else(|| "-".to_owned(), |size| size.to_string());
        let request_max = self
            .request_bytes_max
            .map_or_else(|| "-".to_owned(), |size| size.to_string());
        let metadata_field = if let Some(after) = self.metadata_after_completion {
            format!("{:.1}", after.as_secs_f64() * 1_000.0)
        } else if self.metadata_before_completion {
            "before".to_owned()
        } else {
            "absent".to_owned()
        };
        let metadata_wait_budget = self.metadata_wait_budget.map_or_else(
            || "absent".to_owned(),
            |wait| format!("{:.1}", wait.as_secs_f64() * 1_000.0),
        );
        let metadata_waited = self.metadata_waited.map_or_else(
            || "absent".to_owned(),
            |waited| format!("{:.1}", waited.as_secs_f64() * 1_000.0),
        );
        format!(
            "upload timing conn={} outcome={} data_ms={:.1} rounds={} frames={} bytes={} \
             rate_kib_s={:.1} chunk_send_total_ms={:.1} chunk_send_max_ms={:.1} \
             gap_total_ms={:.1} gap_max_ms={:.1} gaps={} final_wait_ms={} \
             local_residual_ms={:.1} unit_size={} req_bytes_min={} req_bytes_max={} \
             writes={} metadata_ms={} metadata_wait_budget_ms={} metadata_waited_ms={}",
            self.connection,
            self.outcome.unwrap_or("stopped"),
            seconds * 1_000.0,
            self.rounds,
            self.frames,
            self.bytes,
            rate,
            self.send_total.as_secs_f64() * 1_000.0,
            self.send_max.as_secs_f64() * 1_000.0,
            self.gap_total.as_secs_f64() * 1_000.0,
            self.gap_max.as_secs_f64() * 1_000.0,
            self.gap_count,
            final_wait_field,
            residual.as_secs_f64() * 1_000.0,
            unit_size,
            request_min,
            request_max,
            self.writes,
            metadata_field,
            metadata_wait_budget,
            metadata_waited,
        )
    }
}

impl Drop for UploadTiming {
    fn drop(&mut self) {
        self.log();
    }
}

/// The stall one upload uses: the option, else the environment, capped; zero means off.
fn effective_stall(option: Option<Duration>) -> Duration {
    option
        .or_else(|| {
            parse_stall_ms(
                huabridge_config::env::string(UPLOAD_STALL_ENV, UPLOAD_STALL_ENV_LEGACY).as_deref(),
            )
        })
        .unwrap_or(Duration::ZERO)
        .min(MAX_UPLOAD_STALL)
}

/// Parses the diagnostic stall value: milliseconds, zero or absent means off.
fn parse_stall_ms(raw: Option<&str>) -> Option<Duration> {
    let millis: u64 = raw?.trim().parse().ok()?;
    (millis > 0).then(|| Duration::from_millis(millis).min(MAX_UPLOAD_STALL))
}

/// The metadata wait one upload uses: the option, else the environment, else the default, capped.
fn effective_metadata_wait(option: Option<Duration>) -> Duration {
    option
        .or_else(|| {
            // A brand-new switch has no pre-rename name, so the current name is passed twice; the
            // helper only warns when a genuine legacy fallback is used.
            parse_wait_ms(
                huabridge_config::env::string(UPLOAD_METADATA_WAIT_ENV, UPLOAD_METADATA_WAIT_ENV)
                    .as_deref(),
            )
        })
        .unwrap_or(UPLOAD_METADATA_WAIT)
        .min(MAX_UPLOAD_METADATA_WAIT)
}

/// Parses the metadata-wait value: milliseconds, zero or absent keeps the default.
fn parse_wait_ms(raw: Option<&str>) -> Option<Duration> {
    let millis: u64 = raw?.trim().parse().ok()?;
    (millis > 0).then(|| Duration::from_millis(millis))
}

/// The post-completion wait actually taken: zero once the watch already answered during transfer.
///
/// The `25/09` is normally requested after the `28/07`, but a watch may ask at any point; when it
/// already did, the connection has nothing left to wait for and closing at once is safe.
fn metadata_wait_after_completion(
    answered_during_transfer: bool,
    configured: Duration,
) -> Duration {
    if answered_during_transfer {
        Duration::ZERO
    } else {
        configured
    }
}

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

/// The batching choice one upload uses: the option, else the environment, else on.
fn effective_batch(option: Option<bool>) -> bool {
    option.unwrap_or_else(|| {
        // A brand-new switch has no pre-rename name, so the current name is passed twice.
        !huabridge_config::env::string(UPLOAD_BATCH_ENV, UPLOAD_BATCH_ENV)
            .is_some_and(|value| value.trim() == "0")
    })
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
    /// False means the watch never asked within [`UPLOAD_METADATA_WAIT`], so it stored the track
    /// with its own defaults: the 2026-11-23 live read listed the file under its own UUID name with
    /// that name as title and no artist.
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

/// Why one connection ended.
enum ConnectionEnd {
    /// The watch ended the upload connection; another one may continue it.
    Cut {
        /// The `28/06` `7f` code, when the burst carried one.
        code: Option<u32>,
        /// What the host and the watch exchanged on that connection.
        tally: ConnectionTally,
    },
    /// The connection failed for a reason another connection cannot fix.
    Failed(MusicUploadError),
}

/// Message and byte counts for one upload connection.
///
/// The Fit 4 ends an upload connection after a fixed amount of transfer (live traces
/// 2026-11-22/23: 504 `28/06` sub-packets, 63 watch requests, 471,240 file bytes, in two runs that
/// ended 0.7 s apart). Whether that limit counts file bytes, `28/06` messages, host messages or
/// seconds is the open question in `docs/data/music-upload.md`, and the cut-off trace needs the
/// counts to answer it. Everything here is a count of protocol messages: no key material, no
/// addresses, no health values.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct ConnectionTally {
    /// Messages this host sent, encrypted or not.
    host_messages: u32,
    /// Messages the watch sent, pushes included.
    watch_messages: u32,
    /// `28/06` chunk messages among [`Self::host_messages`].
    chunk_messages: u32,
    /// File bytes those chunk messages carried, before framing and envelopes.
    chunk_bytes: u64,
}

impl ConnectionTally {
    /// Counts one host message.
    fn sent(&mut self) {
        self.host_messages = self.host_messages.saturating_add(1);
    }

    /// Counts one watch message.
    fn received(&mut self) {
        self.watch_messages = self.watch_messages.saturating_add(1);
    }

    /// Counts one `28/06` chunk message and the file bytes it carries.
    fn chunk(&mut self, bytes: usize) {
        self.sent();
        self.chunk_messages = self.chunk_messages.saturating_add(1);
        self.chunk_bytes = self
            .chunk_bytes
            .saturating_add(u64::try_from(bytes).unwrap_or(u64::MAX));
    }
}

impl From<MusicUploadError> for ConnectionEnd {
    fn from(error: MusicUploadError) -> Self {
        Self::Failed(error)
    }
}

/// Cross-connection state of one upload.
struct UploadRun {
    /// Total file size.
    total: u64,
    /// Highest offset the watch has reported or accepted, across connections.
    best_sent: u64,
    /// Connections used so far.
    connection: u32,
    /// Connection cap from [`UploadOptions`].
    max_connections: u32,
    /// True when a connection found the watch starting the upload again from zero.
    restarted: bool,
    /// When the first `28/02` was sent.
    started: Instant,
    /// When the current connection opened, handshake included.
    connection_started: Instant,
    /// Connections that ended without storing a byte; one retry is allowed, as `fetch` does.
    empty_connections: u32,
}

impl UploadRun {
    fn new(total: u64, max_connections: u32) -> Self {
        Self {
            total,
            best_sent: 0,
            connection: 0,
            max_connections,
            restarted: false,
            started: Instant::now(),
            connection_started: Instant::now(),
            empty_connections: 0,
        }
    }

    fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    fn connection_elapsed(&self) -> Duration {
        self.connection_started.elapsed()
    }

    fn transfer(&self) -> TransferProgress {
        TransferProgress {
            sent: self.best_sent,
            total: self.total,
            elapsed: self.elapsed(),
        }
    }
}

/// Uploads one music file to the watch, reconnecting when the watch ends a connection.
///
/// `file` is the complete file; `metadata` supplies the name the watch will ask for and the title
/// and artist it stores. The watch drives every step, so the host answers `28/03`, `28/04`, `28/05`,
/// `25/09`, `28/07` and `28/08` as they arrive.
///
/// The Fit 4 ends an upload connection after about 26 s (live trace 2026-11-22): it sends a plaintext
/// `28/06` error burst and then nothing. A live upload therefore stops answering `28/05` when the
/// connection budget is spent, closes the link, reconnects through `sessions`, and re-announces the
/// identical file with `28/02`. The watch's own offset is the only authority for where the next
/// chunk starts ([`MusicUploadError`] documents the failures).
///
/// `progress` is called at every stage and after each chunk batch with the bytes sent, the total,
/// the elapsed time and the connection number. Watch messages the upload does not answer are skipped,
/// recorded with [`crate::channel::Channel::ignored_pushes`] and never replied to.
///
/// # Errors
///
/// [`MusicUploadError`] for a failed reconnect, a channel failure, a malformed reply, a watch
/// rejection, out-of-range chunk requests, more than [`MAX_SKIPPED_PUSHES`] unsolicited pushes, a
/// connection cap reached, a connection that stored nothing, or a watch that never finishes.
pub async fn upload_music<S: UploadSessions>(
    sessions: &mut S,
    options: &UploadOptions,
    file: &[u8],
    metadata: &MusicUploadMetadata,
    progress: &mut (dyn FnMut(UploadProgress) + Send),
) -> Result<MusicUploadOutcome, MusicUploadError> {
    validate_metadata(metadata)?;
    let size = u32::try_from(file.len())
        .map_err(|_| MusicUploadError::OutOfRange("the file is larger than 4 GiB".to_owned()))?;
    let digest = sha256(file);
    let max_connections = options.max_connections.max(1);
    let mut run = UploadRun::new(u64::from(size), max_connections);
    // The deadline scales with the file, because a fixed one eventually undercuts a legitimate
    // large transfer now that the desktop no longer caps the size.
    let deadline = Instant::now() + overall_upload_timeout(u64::from(size));
    // Read the diagnostic stall once for the whole upload, never per connection.
    let stall = effective_stall(options.stall_before_first_chunk);
    let metadata_wait = effective_metadata_wait(options.metadata_wait);
    let batched = effective_batch(options.batched_chunks);
    // Also read once per upload: no hot-path environment lookup.
    let timing_enabled = upload_timing_enabled();

    loop {
        run.connection = run.connection.saturating_add(1);
        if run.connection > max_connections {
            // The loop only reaches this after a cut on the last allowed connection, which is
            // turned into `ConnectionLimit` below; keep a safe answer if that ever changes.
            return Err(MusicUploadError::ConnectionLimit {
                connection: max_connections,
                max: max_connections,
                progress: run.transfer(),
                code: CutoffCode(None),
            });
        }
        // The budget and the connection clock start before the handshake, because the watch's own
        // limit runs from the connection it sees.
        run.connection_started = Instant::now();
        let conn_deadline = options.session_budget.map(|budget| Instant::now() + budget);
        if run.connection > 1 {
            sessions.session().close().await;
            if !options.pause_between_connections.is_zero() {
                sleep(options.pause_between_connections).await;
            }
            sessions.connect().await?;
        }
        let best_before = run.best_sent;
        let outcome = attempt_connection(
            sessions.session(),
            options,
            conn_deadline,
            &mut run,
            file,
            size,
            &digest,
            metadata,
            deadline,
            stall,
            metadata_wait,
            batched,
            timing_enabled,
            progress,
        )
        .await;
        match outcome {
            Ok(outcome) => return Ok(outcome),
            Err(ConnectionEnd::Failed(error)) => return Err(error),
            Err(ConnectionEnd::Cut { code, tally }) => {
                let stored = run.best_sent;
                let connection_elapsed = run.connection_elapsed();
                tracing::debug!(
                    connection = run.connection,
                    stored,
                    elapsed_s = connection_elapsed.as_secs_f64(),
                    host_messages = tally.host_messages,
                    watch_messages = tally.watch_messages,
                    chunk_messages = tally.chunk_messages,
                    chunk_bytes = tally.chunk_bytes,
                    ?code,
                    "the watch ended the upload connection"
                );
                if run.best_sent <= best_before {
                    run.empty_connections = run.empty_connections.saturating_add(1);
                } else {
                    run.empty_connections = 0;
                }
                if run.connection >= max_connections {
                    if max_connections == 1 {
                        return Err(MusicUploadError::Cut(UploadCutStatus {
                            sent: stored,
                            total: run.total,
                            elapsed: connection_elapsed,
                            code: CutoffCode(code),
                        }));
                    }
                    return Err(MusicUploadError::ConnectionLimit {
                        connection: run.connection,
                        max: max_connections,
                        progress: run.transfer(),
                        code: CutoffCode(code),
                    });
                }
                // One connection that stores nothing is retried once, as `fetch` does; a second
                // one cannot be a coincidence.
                if run.empty_connections >= 2 {
                    return Err(MusicUploadError::NoProgress {
                        connection: run.connection,
                        max: max_connections,
                        progress: run.transfer(),
                        code: CutoffCode(code),
                    });
                }
                tracing::debug!(
                    connection = run.connection,
                    bytes = stored,
                    "reconnecting to resume the upload"
                );
            }
        }
    }
}

/// Announces and runs one connection until the watch finishes or ends it.
#[expect(
    clippy::too_many_arguments,
    reason = "the upload carries the file, metadata and progress state"
)]
async fn attempt_connection(
    session: &mut AuthenticatedSession,
    options: &UploadOptions,
    conn_deadline: Option<Instant>,
    run: &mut UploadRun,
    file: &[u8],
    size: u32,
    digest: &[u8; 32],
    metadata: &MusicUploadMetadata,
    deadline: Instant,
    stall: Duration,
    metadata_wait: Duration,
    batched: bool,
    timing_enabled: bool,
    progress: &mut (dyn FnMut(UploadProgress) + Send),
) -> Result<MusicUploadOutcome, ConnectionEnd> {
    let mut budget = match conn_deadline {
        Some(deadline) => ConnectionBudget::until(deadline),
        None => ConnectionBudget::unlimited(),
    };
    let mut tally = ConnectionTally::default();
    let mut state = ConnectionState::new(run);
    let mut timing = UploadTiming::new(run.connection, timing_enabled);
    let info =
        music_upload::file_info_request(&metadata.file_name, size, music_upload::FILETYPE_MUSIC);
    if let Err(error) = session
        .send(info.service, info.command, &info.payload)
        .await
    {
        return Err(state.failure(error, run).into());
    }
    tally.sent();
    progress(state.event(run, UploadStage::Announced));

    let mut file_id: Option<u8> = None;
    let mut params: Option<UploadParams> = None;
    let mut song_index: Option<u16> = None;
    let mut watch_file_name: Option<String> = None;
    let mut skipped = 0_usize;
    let mut saw_first_chunk = false;

    loop {
        if Instant::now() >= deadline {
            return Err(MusicUploadError::Incomplete {
                step: state.step,
                connection: run.connection,
                max: run.max_connections,
                progress: run.transfer(),
            }
            .into());
        }
        let wait = deadline
            .min(Instant::now() + UPLOAD_STEP_TIMEOUT)
            .saturating_duration_since(Instant::now());
        let message = match session.channel_mut().read_message(wait).await {
            Ok(message) => message,
            Err(error) => return Err(state.failure(error, run).into()),
        };
        // Monotonic receipt time only when the opt-in summary is on. It is the data-phase start
        // for the first `28/05` and the tail boundary for every later round or the `28/07`.
        let received_at = timing.enabled.then(Instant::now);
        tally.received();
        match (message.service, message.command) {
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_FILE_INFO) => {
                let code = music_upload::parse_result(&message.payload)
                    .map_err(|error| state.stopped(error.to_string(), run))?;
                if code != SUCCESS {
                    return Err(MusicUploadError::Rejected {
                        code,
                        connection: run.connection,
                        max: run.max_connections,
                        reason: rejection_reason(code),
                    }
                    .into());
                }
                state.step = UploadStep::FileId;
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_FILE_HASH) => {
                let id = music_upload::parse_file_id(&message.payload)
                    .map_err(|error| state.stopped(error.to_string(), run))?;
                file_id = Some(id);
                let hash = music_upload::file_hash_request(id, digest);
                session
                    .send(hash.service, hash.command, &hash.payload)
                    .await
                    .map_err(|error| state.failure(error, run))?;
                tally.sent();
                state.step = UploadStep::Consult;
                progress(state.event(run, UploadStage::Identified));
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_CONSULT) => {
                let parsed = music_upload::parse_upload_params(&message.payload)
                    .map_err(|error| state.stopped(error.to_string(), run))?;
                let id = file_id.or({ (parsed.file_id != 0).then_some(parsed.file_id) });
                let Some(id) = id else {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch never assigned a file id".to_owned(),
                    )
                    .into());
                };
                if parsed.unit_size == 0 {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch's upload unit size is zero".to_owned(),
                    )
                    .into());
                }
                tracing::debug!(
                    connection = run.connection,
                    received = parsed.received_file_size,
                    no_encrypt = parsed.no_encrypt,
                    unit_size = parsed.unit_size,
                    max_apply_data_size = parsed.max_apply_data_size,
                    app_wait_time = parsed.app_wait_time,
                    bitmap_enable = parsed.bitmap_enable,
                    interval = parsed.interval,
                    protocol_version = %parsed.protocol_version,
                    stall_ms = stall.as_millis(),
                    "the watch reports the bytes it already stored"
                );
                params = Some(parsed.clone());
                state.sent = u64::from(parsed.received_file_size);
                let ack = music_upload::consult_ack_request(id, parsed.no_encrypt);
                session
                    .send(ack.service, ack.command, &ack.payload)
                    .await
                    .map_err(|error| state.failure(error, run))?;
                tally.sent();
                state.step = UploadStep::Chunk;
                progress(state.event(run, UploadStage::Transferring));
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_NEXT_CHUNK) => {
                // Stop before the watch ends the connection, so the link closes cleanly and the
                // next one can resume. The first request always goes through.
                if budget.check().is_err() {
                    tracing::debug!(
                        connection = run.connection,
                        sent = state.sent,
                        budget = options.session_budget.map(|budget| budget.as_secs_f64()),
                        host_messages = tally.host_messages,
                        watch_messages = tally.watch_messages,
                        chunk_messages = tally.chunk_messages,
                        chunk_bytes = tally.chunk_bytes,
                        "stopping the upload at its connection budget"
                    );
                    timing.mark("budget");
                    return Err(ConnectionEnd::Cut { code: None, tally });
                }
                let Some(params) = params.as_ref() else {
                    return Err(MusicUploadError::UnexpectedMessage {
                        service: message.service,
                        command: message.command,
                    }
                    .into());
                };
                let Some(id) = file_id else {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch asked for a chunk before assigning a file id".to_owned(),
                    )
                    .into());
                };
                let request = music_upload::parse_next_chunk_request(&message.payload)
                    .map_err(|error| state.stopped(error.to_string(), run))?;
                // Count the round at reception, before any diagnostic idle: the idle is not part of
                // the measured data phase.
                timing.observe_request(
                    received_at,
                    request.next_chunk_size,
                    Some(params.unit_size),
                );
                if !saw_first_chunk && !stall.is_zero() {
                    // Diagnostic only (`docs/data/music-upload.md`, "Cut-off and resume"): idle
                    // after the `28/04` ack and before the first chunk, so a per-connection time
                    // limit cuts after fewer bytes while a count limit cuts at the same point.
                    // Nothing is sent while waiting, and the overall deadline still bounds it.
                    tracing::debug!(
                        connection = run.connection,
                        offset = request.bytes_uploaded,
                        stall_ms = stall.as_millis(),
                        "idling before the first chunk"
                    );
                    let until = (Instant::now() + stall).min(deadline);
                    sleep_until(until).await;
                }
                if !saw_first_chunk {
                    saw_first_chunk = true;
                    tracing::debug!(
                        connection = run.connection,
                        offset = request.bytes_uploaded,
                        "the watch asked for its first chunk"
                    );
                    // The watch's own offset is the authority: a value below what an earlier
                    // connection reached means the watch started this upload again.
                    if run.connection > 1 && u64::from(request.bytes_uploaded) < run.best_sent {
                        run.restarted = true;
                        tracing::debug!(
                            connection = run.connection,
                            offset = request.bytes_uploaded,
                            previous = run.best_sent,
                            "the watch restarted the upload from zero"
                        );
                    }
                }
                state.sent = u64::from(request.bytes_uploaded);
                let offset = usize::try_from(request.bytes_uploaded).map_err(|_| {
                    MusicUploadError::OutOfRange("the upload offset does not fit".to_owned())
                })?;
                if offset > file.len() {
                    return Err(MusicUploadError::OutOfRange(format!(
                        "the watch asked for {offset} bytes of a {}-byte file",
                        file.len()
                    ))
                    .into());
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
                .map_err(|error| state.stopped(error.to_string(), run))?;
                // One round's sub-packets keep their own frames and policy checks; batching only
                // changes how many transport writes carry them. The watch-requested range is
                // never exceeded either way.
                if batched && !payloads.is_empty() {
                    let batch: Vec<(u8, u8, &[u8])> = payloads
                        .iter()
                        .map(|payload| {
                            (
                                music_upload::SERVICE_UPLOAD,
                                music_upload::COMMAND_CHUNK,
                                payload.as_slice(),
                            )
                        })
                        .collect();
                    let file_bytes: usize = payloads
                        .iter()
                        .map(|payload| payload.len().saturating_sub(CHUNK_HEADER_LEN))
                        .sum();
                    let send_started = timing.enabled.then(Instant::now);
                    session
                        .channel_mut()
                        .send_batch(&batch, !params.no_encrypt)
                        .await
                        .map_err(|error| state.failure(error, run))?;
                    if let Some(started) = send_started {
                        let done = Instant::now();
                        timing.record_batch(
                            done.saturating_duration_since(started),
                            done,
                            payloads.len(),
                            file_bytes,
                        );
                    }
                    for payload in &payloads {
                        tally.chunk(payload.len().saturating_sub(CHUNK_HEADER_LEN));
                    }
                } else {
                    for payload in payloads {
                        // `28/06` bypasses the normal TLV envelope. The raw chunk is sealed when
                        // `no_encrypt` is zero and written clear otherwise.
                        let send_started = timing.enabled.then(Instant::now);
                        session
                            .channel_mut()
                            .send(
                                music_upload::SERVICE_UPLOAD,
                                music_upload::COMMAND_CHUNK,
                                &payload,
                                !params.no_encrypt,
                            )
                            .await
                            .map_err(|error| state.failure(error, run))?;
                        if let Some(started) = send_started {
                            let done = Instant::now();
                            timing.record_send(
                                done.saturating_duration_since(started),
                                done,
                                payload.len().saturating_sub(CHUNK_HEADER_LEN),
                            );
                        }
                        tally.chunk(payload.len().saturating_sub(CHUNK_HEADER_LEN));
                    }
                }
                budget.completed_one();
                state.sent = u64::from(request.bytes_uploaded) + data.len() as u64;
                run.best_sent = run.best_sent.max(state.sent);
                state.step = if state.sent >= run.total {
                    UploadStep::Completion
                } else {
                    UploadStep::Chunk
                };
                progress(state.event(run, UploadStage::Transferring));
            }
            (music_upload::SERVICE_MUSIC, music_upload::COMMAND_MUSIC_FILE_INFO) => {
                let request = music_upload::parse_music_file_info_request(&message.payload)
                    .map_err(|error| state.stopped(error.to_string(), run))?;
                if answer_metadata(session, run, &mut tally, metadata, &request)
                    .await
                    .map_err(|error| state.failure(error, run))?
                {
                    song_index = Some(request.song_index);
                    watch_file_name = Some(request.file_name.clone());
                    timing.metadata_before_completion();
                    progress(state.event(run, UploadStage::Metadata));
                }
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_RESULT) => {
                let Some(id) = file_id else {
                    return Err(MusicUploadError::OutOfRange(
                        "the watch asked to finish before assigning a file id".to_owned(),
                    )
                    .into());
                };
                let ack = music_upload::result_ack_request(id);
                session
                    .send(ack.service, ack.command, &ack.payload)
                    .await
                    .map_err(|error| state.failure(error, run))?;
                tally.sent();
                // The Fit 4 asks for the track's title and artist after it acknowledged the
                // completed file, not before it: the 2026-11-23 live run closed the connection
                // right after this ack and never received a `25/09`, so the watch stored the file
                // under its own UUID name with no artist. The request can arrive while the
                // connection stays open, so wait a bounded time for it.
                if let Some(at) = received_at {
                    // Data phase ends at the watch's `28/07`, before this host acknowledges it and
                    // before the bounded metadata wait.
                    timing.complete(at);
                }
                // A `25/09` already answered during the transfer leaves nothing to wait for; the
                // connection can close as soon as the completion is acknowledged.
                let wait_budget =
                    metadata_wait_after_completion(song_index.is_some(), metadata_wait);
                timing.metadata_wait_budget(wait_budget);
                let mut waited = Duration::ZERO;
                if song_index.is_some() {
                    tracing::debug!(
                        connection = run.connection,
                        "the watch already asked for the track metadata during the transfer; not waiting after completion"
                    );
                } else {
                    state.step = UploadStep::Metadata;
                    let wait = wait_budget.min(deadline.saturating_duration_since(Instant::now()));
                    if !wait.is_zero() {
                        let wait_started = Instant::now();
                        let seen_at = await_metadata(
                            session,
                            run,
                            &mut tally,
                            &mut skipped,
                            metadata,
                            wait,
                            &mut song_index,
                            &mut watch_file_name,
                            progress,
                        )
                        .await;
                        waited = wait_started.elapsed();
                        if let Some(at) = seen_at {
                            timing.metadata_request(at);
                        }
                        tracing::debug!(
                            connection = run.connection,
                            wait_ms = wait.as_millis(),
                            answered = seen_at.is_some(),
                            "waiting for the track metadata request after completion"
                        );
                    }
                }
                timing.metadata_waited(waited);
                // Log after the metadata exchange so the new field is populated; the Drop
                // fallback still covers every failure path once.
                timing.log();
                progress(UploadProgress {
                    sent: run.total,
                    total: run.total,
                    stage: UploadStage::Complete,
                    elapsed: run.elapsed(),
                    connection: run.connection,
                    restarted: run.restarted,
                });
                return Ok(MusicUploadOutcome {
                    file_name: metadata.file_name.clone(),
                    title: metadata.title.clone(),
                    artist: metadata.artist.clone(),
                    file_id: id,
                    song_index,
                    metadata_sent: song_index.is_some(),
                    watch_file_name,
                    bytes_sent: state.sent,
                    elapsed: run.elapsed(),
                    connections: run.connection,
                    restarted: run.restarted,
                });
            }
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_DEVICE_ERROR) => {
                let error = music_upload::parse_device_error(&message.payload)
                    .map_err(|error| state.stopped(error.to_string(), run))?;
                return Err(MusicUploadError::DeviceError {
                    file_id: error.file_id,
                    code: error.code,
                }
                .into());
            }
            // A watch-to-host `28/06` is not part of the documented upload. The Fit 4 sends a burst
            // of plaintext `28/06` frames carrying only a `7f` code when it ends the connection
            // (live trace 2026-11-22); the code is a protocol status, never key material.
            (music_upload::SERVICE_UPLOAD, music_upload::COMMAND_CHUNK) => {
                let code = plaintext_cutoff_code(&message.payload);
                tracing::debug!(
                    connection = run.connection,
                    sent = state.sent,
                    elapsed_s = run.connection_elapsed().as_secs_f64(),
                    host_messages = tally.host_messages,
                    watch_messages = tally.watch_messages,
                    chunk_messages = tally.chunk_messages,
                    chunk_bytes = tally.chunk_bytes,
                    code = ?code,
                    "the watch sent its 28/06 cut-off marker"
                );
                timing.mark("cut");
                return Err(ConnectionEnd::Cut { code, tally });
            }
            // Every other message is unsolicited. The Fit 4 pushes `37/01` and similar during a
            // long session; only the known ones are handled, and none of them is answered. Skip
            // without answering, count the skip and keep
            // the documented steps correlated: a push read while the host waits for the `28/02`
            // reply is simply not that reply.
            (service, command) => {
                skipped += 1;
                if skipped > MAX_SKIPPED_PUSHES {
                    return Err(MusicUploadError::TooManySkippedPushes {
                        limit: MAX_SKIPPED_PUSHES,
                    }
                    .into());
                }
                session.channel_mut().record_ignored_push(service, command);
            }
        }
    }
}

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
async fn answer_metadata(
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
async fn await_metadata(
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

/// The `0x7f` code in a watch cut-off frame, when the payload is a plaintext TLV with one.
///
/// The `0x7f` code is optional: a frame without the tag is still a cut-off.
fn plaintext_cutoff_code(payload: &[u8]) -> Option<u32> {
    let tlv = Tlv::parse(payload).ok()?;
    let value = tlv.first(0x7f)?;
    if value.is_empty() || value.len() > 4 {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0_u32, |number, byte| (number << 8) | u32::from(*byte)),
    )
}

/// The reason attached to a `28/02` rejection code.
fn rejection_reason(code: u32) -> String {
    match code {
        140_004 => "the watch is full (too many watchfaces or tracks)".to_owned(),
        140_008 => "a file with this name already exists on the watch".to_owned(),
        140_009 => "the watch reports insufficient space".to_owned(),
        other => format!("the watch's code {other} is not documented"),
    }
}

/// Where the upload is on the current connection, for progress events and the error text.
struct ConnectionState {
    /// Bytes the watch has accepted on this connection.
    sent: u64,
    /// The watch step being awaited.
    step: UploadStep,
}

impl ConnectionState {
    fn new(run: &UploadRun) -> Self {
        Self {
            sent: run.best_sent,
            step: UploadStep::FileInfo,
        }
    }

    fn event(&self, run: &UploadRun, stage: UploadStage) -> UploadProgress {
        UploadProgress {
            sent: self.sent,
            total: run.total,
            stage,
            elapsed: run.elapsed(),
            connection: run.connection,
            restarted: run.restarted,
        }
    }

    /// A channel failure while waiting for [`Self::step`].
    fn failure(&self, error: ChannelError, run: &UploadRun) -> MusicUploadError {
        if matches!(error, ChannelError::Timeout) {
            MusicUploadError::Timeout {
                step: self.step,
                connection: run.connection,
                max: run.max_connections,
                progress: run.transfer(),
            }
        } else {
            self.stopped(error.to_string(), run)
        }
    }

    /// Any other failure while waiting for [`Self::step`].
    fn stopped(&self, reason: impl Into<String>, run: &UploadRun) -> MusicUploadError {
        MusicUploadError::Stopped {
            step: self.step,
            connection: run.connection,
            max: run.max_connections,
            progress: run.transfer(),
            reason: reason.into(),
        }
    }
}

/// Checks the metadata an install requires before it starts.
fn validate_metadata(metadata: &MusicUploadMetadata) -> Result<(), MusicUploadError> {
    if metadata.file_name.is_empty() {
        return Err(MusicUploadError::InvalidMetadata(
            "the file name is empty".to_owned(),
        ));
    }
    if metadata.title.is_empty() || metadata.artist.is_empty() {
        return Err(MusicUploadError::InvalidMetadata(
            "an install needs a non-empty title and artist".to_owned(),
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
/// Only `25/04` and `25/05` are sent: the playlist list (`25/06`) is not part of an upload. The
/// CLI runs this on the **upload connection** itself, before `28/02`, so one connection replaces
/// the separate capability read; `Intent::UploadMusic` therefore allows these two reads and
/// nothing else new (`docs/data/music-upload.md`, "One connection for the check and the upload").
///
/// # Errors
///
/// [`MusicUploadError::Area`] when the watch does not advertise the music service, a channel
/// failure, or a reply the music reader cannot parse.
pub async fn read_upload_capabilities(
    session: &mut AuthenticatedSession,
) -> Result<UploadCapabilities, MusicUploadError> {
    let read = crate::areas::music::read_upload_view(session).await?;
    Ok(UploadCapabilities::from_read(&read))
}

/// The local pre-upload check performed before a transfer opens.
///
/// The free-space check is this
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
    fn chunk_header_length_matches_the_documented_sub_header() {
        assert_eq!(chunk_header_len(), 6);
    }

    #[test]
    fn a_connection_tally_counts_messages_apart_from_chunk_bytes() {
        let mut tally = ConnectionTally::default();
        // `28/02`, the `28/03` reply, the `28/04` ack and one batch of three chunks.
        tally.sent();
        tally.received();
        tally.sent();
        tally.received();
        tally.sent();
        tally.received();
        for bytes in [935_usize, 935, 12] {
            tally.chunk(bytes);
        }
        assert_eq!(
            tally,
            ConnectionTally {
                host_messages: 6,
                watch_messages: 3,
                chunk_messages: 3,
                chunk_bytes: 1_882,
            }
        );
    }

    #[test]
    fn every_connection_starts_with_a_fresh_tally() {
        let mut first = ConnectionTally::default();
        first.chunk(8 * 935);
        let second = ConnectionTally::default();
        assert_eq!(second, ConnectionTally::default());
        assert_ne!(first, second);
    }

    /// The wire shape of one `28/06` chunk, checked against the live trace of 2026-11-22.
    ///
    /// A 935-byte sub-packet (`28/04` tag `05` on the Fit 4) is 981 bytes once the 6-byte chunk
    /// header and the inner GCM envelope are added, and one unfragmented 989-byte frame at the
    /// negotiated slice size of 1022. The same bytes are produced
    /// (`HuaweiPacket.serializeFileChunk` → `serializeSliced` → `serializeUnsliced`), so a
    /// slicing or fragment-sequence difference cannot explain the cut-off: no chunk of this size
    /// is ever fragmented (`huabridge_proto::frame::encode`).
    #[test]
    fn a_935_byte_chunk_is_a_981_byte_payload_in_one_989_byte_frame() {
        let payload = music_upload::chunk_payload(7, 0, 471_240, &[0x5a; 935]);
        let sealed = huabridge_proto::crypto::envelope::encrypt_envelope(
            &payload,
            &[0x31; 16],
            huabridge_proto::crypto::primitives::METHOD_AES_GCM,
            &[0x42; 16],
        )
        .expect("seal");
        assert_eq!(sealed.len(), 981);

        let message = huabridge_proto::message::Message::new(
            music_upload::SERVICE_UPLOAD,
            music_upload::COMMAND_CHUNK,
            sealed,
        );
        let frames = huabridge_proto::frame::encode(&message, 1022).expect("encode");
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].len(), 989);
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
    fn the_live_default_is_one_connection_with_no_host_budget() {
        let options = UploadOptions::new();
        assert_eq!(options.max_connections, 1);
        assert_eq!(options.session_budget, None);
        assert_eq!(options.pause_between_connections, Duration::ZERO);
        assert_eq!(options.stall_before_first_chunk, None);
        assert_eq!(
            options.metadata_wait, None,
            "None means the live metadata wait"
        );
        assert_eq!(
            options.batched_chunks, None,
            "None follows the batch environment (on by default)"
        );
        // The live wait is bounded, so a watch that never asks cannot hold the link open.
        assert_eq!(
            effective_metadata_wait(options.metadata_wait),
            UPLOAD_METADATA_WAIT
        );
        assert_eq!(UPLOAD_METADATA_WAIT, Duration::from_secs(3));
        // Resume stays possible, but only when a caller asks for it.
        let resume = options
            .with_max_connections(MAX_UPLOAD_CONNECTIONS)
            .with_session_budget(Some(LIVE_UPLOAD_BUDGET));
        assert_eq!(resume.max_connections, MAX_UPLOAD_CONNECTIONS);
        assert_eq!(resume.session_budget, Some(LIVE_UPLOAD_BUDGET));
    }

    #[test]
    fn the_metadata_wait_is_bounded_and_tests_can_shorten_it() {
        let short = Duration::from_millis(150);
        let options = UploadOptions::new().with_metadata_wait(Some(short));
        assert_eq!(effective_metadata_wait(options.metadata_wait), short);
        // Zero disables the wait, which is how a test proves only the recorded events.
        assert_eq!(
            effective_metadata_wait(Some(Duration::ZERO)),
            Duration::ZERO
        );
        // A mistyped value cannot hold the link open for minutes.
        assert_eq!(
            effective_metadata_wait(Some(Duration::from_secs(600))),
            MAX_UPLOAD_METADATA_WAIT
        );
        assert_eq!(MAX_UPLOAD_METADATA_WAIT, Duration::from_secs(30));
    }

    #[test]
    fn the_metadata_wait_is_skipped_when_the_watch_already_asked_during_transfer() {
        let configured = Duration::from_secs(3);
        assert_eq!(
            metadata_wait_after_completion(true, configured),
            Duration::ZERO,
            "nothing is left to wait for"
        );
        assert_eq!(
            metadata_wait_after_completion(false, configured),
            configured
        );
        assert_eq!(
            metadata_wait_after_completion(false, Duration::ZERO),
            Duration::ZERO
        );
    }

    #[test]
    fn the_metadata_wait_switch_reads_milliseconds_and_keeps_the_default_on_bad_values() {
        assert_eq!(parse_wait_ms(None), None);
        assert_eq!(parse_wait_ms(Some("")), None);
        assert_eq!(parse_wait_ms(Some("0")), None);
        assert_eq!(parse_wait_ms(Some("abc")), None);
        assert_eq!(parse_wait_ms(Some("-5")), None);
        assert_eq!(
            parse_wait_ms(Some("10000")),
            Some(Duration::from_secs(10)),
            "the old ten-second wait is still reachable for an A/B"
        );
        assert_eq!(
            effective_metadata_wait(Some(Duration::from_millis(600_000))),
            MAX_UPLOAD_METADATA_WAIT
        );
        assert_eq!(
            UPLOAD_METADATA_WAIT_ENV,
            "HUABRIDGE_UPLOAD_METADATA_WAIT_MS"
        );
    }

    #[test]
    fn batching_is_on_by_default_and_only_a_literal_zero_turns_it_off() {
        assert!(effective_batch(None));
        assert!(effective_batch(Some(true)));
        assert!(!effective_batch(Some(false)));
        assert_eq!(UPLOAD_BATCH_ENV, "HUABRIDGE_UPLOAD_BATCH");
    }

    #[test]
    fn the_overall_deadline_scales_with_the_file_and_covers_the_live_measurement() {
        let base = overall_upload_timeout(0);
        assert_eq!(base, UPLOAD_TIMEOUT_BASE);

        // Monotonic: a larger file never gets a shorter deadline.
        let mut previous = Duration::ZERO;
        for size in [0_u64, 1, 1_000, 880_266, 3 * 1024 * 1024, 128 * 1024 * 1024] {
            let timeout = overall_upload_timeout(size);
            assert!(
                timeout >= previous,
                "{size} bytes must not shrink the deadline"
            );
            previous = timeout;
        }

        // The 2026-11-23 live run uploaded 880,266 bytes in 48.2 s, well inside the scaled budget.
        let live = overall_upload_timeout(880_266);
        assert!(live > Duration::from_secs(48));
        // 20 KiB/s is the assumed floor: one second per 20 KiB above the base.
        assert_eq!(
            overall_upload_timeout(20 * 1024),
            UPLOAD_TIMEOUT_BASE + Duration::from_secs(1)
        );
        // A size that needs a fractional second rounds up rather than truncating.
        assert_eq!(
            overall_upload_timeout(20 * 1024 + 1),
            UPLOAD_TIMEOUT_BASE + Duration::from_secs(2)
        );
        // A file the desktop could hand over without its old cap keeps a generous bound.
        assert!(overall_upload_timeout(128 * 1024 * 1024) > Duration::from_secs(6_000));
    }

    #[test]
    fn the_diagnostic_stall_is_off_by_default_and_capped() {
        assert_eq!(parse_stall_ms(None), None);
        assert_eq!(parse_stall_ms(Some("")), None);
        assert_eq!(parse_stall_ms(Some("0")), None);
        assert_eq!(parse_stall_ms(Some("abc")), None);
        assert_eq!(parse_stall_ms(Some("-5")), None);
        assert_eq!(parse_stall_ms(Some("10000")), Some(Duration::from_secs(10)));
        // A typo, or a deliberate huge value, never idles for minutes.
        assert_eq!(parse_stall_ms(Some("600000")), Some(MAX_UPLOAD_STALL));
        assert_eq!(
            effective_stall(Some(Duration::from_secs(600))),
            MAX_UPLOAD_STALL
        );
        assert_eq!(effective_stall(Some(Duration::ZERO)), Duration::ZERO);
        assert_eq!(UPLOAD_STALL_ENV, "HUABRIDGE_UPLOAD_STALL_MS");
    }

    #[test]
    fn the_upload_timing_switch_is_the_literal_one_only() {
        use huabridge_transport::swift_helper::protocol::timing_requested;
        assert!(timing_requested(Some("1")));
        assert!(timing_requested(Some(" 1 ")));
        assert!(!timing_requested(None));
        assert!(!timing_requested(Some("")));
        assert!(!timing_requested(Some("0")));
        assert!(!timing_requested(Some("true")));
        assert!(!timing_requested(Some("2")));
        assert_eq!(UPLOAD_TIMING_ENV, "HUABRIDGE_UPLOAD_TIMING");
        assert_eq!(UPLOAD_TIMING_TARGET, "huabridge_upload_timing");
    }

    /// The summary's buckets add up to the measured phase, and the residual is explicit.
    #[test]
    fn the_upload_timing_summary_accounts_for_sends_gaps_and_the_final_wait() {
        let base = Instant::now();
        let ms = |value: u64| Duration::from_millis(value);
        let mut timing = UploadTiming::new(1, true);
        // Round 1: request at 0 ms, eight 10 ms sends, last completion at 80 ms.
        timing.observe_request(Some(base), 7_480, Some(935));
        let mut cursor = base;
        for _ in 0..8 {
            cursor += ms(10);
            timing.record_send(ms(10), cursor, 935);
        }
        // Round 2: request 100 ms after the last frame, ten ms of local prep, eight 20 ms sends.
        timing.observe_request(Some(base + ms(180)), 7_480, Some(935));
        cursor = base + ms(190);
        for _ in 0..8 {
            cursor += ms(20);
            timing.record_send(ms(20), cursor, 935);
        }
        // Round 3: one final partial chunk, then the watch's 28/07 150 ms later.
        timing.observe_request(Some(base + ms(450)), 5_000, Some(935));
        cursor = base + ms(460);
        timing.record_send(ms(5), cursor, 4_070);
        timing.complete(base + ms(610));

        let summary = timing.summary();
        assert!(
            summary.starts_with("upload timing conn=1 outcome=complete"),
            "{summary}"
        );
        assert!(summary.contains("rounds=3 frames=17"), "{summary}");
        assert!(summary.contains("bytes=19030"), "{summary}");
        assert!(summary.contains("chunk_send_total_ms=245.0"), "{summary}");
        assert!(summary.contains("chunk_send_max_ms=20.0"), "{summary}");
        assert!(summary.contains("gap_total_ms=200.0"), "{summary}");
        assert!(summary.contains("gap_max_ms=100.0"), "{summary}");
        assert!(summary.contains("gaps=2"), "{summary}");
        assert!(summary.contains("final_wait_ms=150.0"), "{summary}");
        assert!(summary.contains("local_residual_ms=15.0"), "{summary}");
        assert!(summary.contains("unit_size=935"), "{summary}");
        assert!(summary.contains("req_bytes_min=5000"), "{summary}");
        assert!(summary.contains("req_bytes_max=7480"), "{summary}");
        assert!(summary.contains("writes=17"), "{summary}");
        assert!(
            summary.contains(
                "metadata_ms=absent metadata_wait_budget_ms=absent metadata_waited_ms=absent"
            ),
            "{summary}"
        );
        // Privacy: the summary has only durations, counts and sizes.
        assert!(!summary.contains("glass_harbour"));
        assert!(!summary.contains("AA:BB"));
    }

    /// The new fields distinguish a `25/09` after the completion from one answered during the
    /// transfer, and record the wait budget that was armed and the wait actually taken.
    #[test]
    fn the_upload_timing_summary_reports_the_metadata_latency_and_the_wait() {
        let base = Instant::now();
        let ms = |value: u64| Duration::from_millis(value);

        let mut after = UploadTiming::new(1, true);
        after.observe_request(Some(base), 7_480, Some(935));
        after.record_batch(ms(10), base + ms(10), 8, 7_480);
        after.complete(base + ms(20));
        after.metadata_wait_budget(ms(3_000));
        after.metadata_waited(ms(120));
        after.metadata_request(base + ms(140));
        let summary = after.summary();
        assert!(summary.contains("frames=8"), "{summary}");
        assert!(summary.contains("writes=1"), "{summary}");
        assert!(summary.contains("metadata_ms=120.0"), "{summary}");
        assert!(
            summary.contains("metadata_wait_budget_ms=3000.0"),
            "{summary}"
        );
        assert!(summary.contains("metadata_waited_ms=120.0"), "{summary}");

        let mut before = UploadTiming::new(1, true);
        before.observe_request(Some(base), 7_480, Some(935));
        before.complete(base + ms(20));
        before.metadata_before_completion();
        before.metadata_wait_budget(Duration::ZERO);
        before.metadata_waited(Duration::ZERO);
        let summary = before.summary();
        assert!(summary.contains("metadata_ms=before"), "{summary}");
        assert!(
            summary.contains("metadata_wait_budget_ms=0.0 metadata_waited_ms=0.0"),
            "{summary}"
        );

        let mut absent = UploadTiming::new(1, true);
        absent.complete(base);
        absent.metadata_wait_budget(ms(3_000));
        absent.metadata_waited(ms(3_000));
        let summary = absent.summary();
        assert!(summary.contains("metadata_ms=absent"), "{summary}");
        assert!(
            summary.contains("metadata_wait_budget_ms=3000.0 metadata_waited_ms=3000.0"),
            "{summary}"
        );
    }

    #[test]
    fn a_stopped_upload_still_gets_a_short_timing_summary() {
        let base = Instant::now();
        let ms = |value: u64| Duration::from_millis(value);
        let mut timing = UploadTiming::new(2, true);
        timing.observe_request(Some(base), 7_480, Some(935));
        timing.record_send(ms(10), base + ms(10), 935);
        // The drop fallback supplies the failure time, and the final wait stays `none`.
        timing.ended = Some(base + ms(120));
        let summary = timing.summary();
        assert!(summary.contains("outcome=stopped"), "{summary}");
        assert!(summary.contains("data_ms=120.0"), "{summary}");
        assert!(summary.contains("rounds=1 frames=1 bytes=935"), "{summary}");
        assert!(summary.contains("final_wait_ms=none"), "{summary}");
        assert!(summary.contains("local_residual_ms=110.0"), "{summary}");
    }

    #[test]
    fn a_deliberately_delayed_bucket_dominates_its_summary() {
        let base = Instant::now();
        let ms = |value: u64| Duration::from_millis(value);
        let mut slow_sends = UploadTiming::new(1, true);
        slow_sends.observe_request(Some(base), 7_480, Some(935));
        let mut cursor = base;
        for _ in 0..8 {
            cursor += ms(30);
            slow_sends.record_send(ms(30), cursor, 935);
        }
        slow_sends.observe_request(Some(base + ms(245)), 7_480, Some(935));
        cursor = base + ms(245);
        for _ in 0..8 {
            cursor += ms(30);
            slow_sends.record_send(ms(30), cursor, 935);
        }
        slow_sends.complete(base + ms(490));
        let send_summary = slow_sends.summary();
        assert!(
            send_summary.contains("chunk_send_total_ms=480.0"),
            "{send_summary}"
        );
        assert!(send_summary.contains("gap_total_ms=5.0"), "{send_summary}");
        assert!(send_summary.contains("final_wait_ms=5.0"), "{send_summary}");

        let mut slow_requests = UploadTiming::new(1, true);
        slow_requests.observe_request(Some(base), 7_480, Some(935));
        cursor = base;
        for _ in 0..8 {
            cursor += ms(2);
            slow_requests.record_send(ms(2), cursor, 935);
        }
        slow_requests.observe_request(Some(base + ms(814)), 7_480, Some(935));
        cursor = base + ms(814);
        for _ in 0..8 {
            cursor += ms(2);
            slow_requests.record_send(ms(2), cursor, 935);
        }
        slow_requests.complete(base + ms(1_728));
        let request_summary = slow_requests.summary();
        assert!(
            request_summary.contains("chunk_send_total_ms=32.0"),
            "{request_summary}"
        );
        assert!(
            request_summary.contains("gap_total_ms=798.0"),
            "{request_summary}"
        );
        assert!(
            request_summary.contains("final_wait_ms=898.0"),
            "{request_summary}"
        );
    }

    #[test]
    fn a_full_song_is_not_refused_by_size_alone() {
        // The 880,266-byte live file uploaded completely in one 48.2 s connection once every
        // connection submitted the account (`docs/data/fit4-observed.md` quirk 8).
        assert_eq!(
            upload_problem("track.mp3", 880_266, &capabilities()),
            None,
            "there is no single-connection size limit"
        );
        assert_eq!(
            upload_problem("track.mp3", 3 * 1024 * 1024, &capabilities()),
            None,
            "a 3 MB file only has to fit the watch's free space"
        );
    }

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

    #[test]
    fn a_refusal_names_the_documented_code() {
        assert_eq!(
            rejection_reason(140_008),
            "a file with this name already exists on the watch"
        );
        assert_eq!(
            rejection_reason(140_009),
            "the watch reports insufficient space"
        );
        assert_eq!(
            rejection_reason(140_004),
            "the watch is full (too many watchfaces or tracks)"
        );
        assert!(rejection_reason(7).contains("not documented"));
        let error = MusicUploadError::Rejected {
            code: 140_008,
            connection: 2,
            max: 40,
            reason: rejection_reason(140_008),
        };
        assert_eq!(
            error.to_string(),
            "The watch refused the music upload on connection 2 of 40: a file with this name \
             already exists on the watch (140008, 0x000222e8)."
        );
    }

    #[test]
    fn a_cutoff_code_is_read_from_a_plaintext_seven_f_error_tlv() {
        // `7f` with a four-byte value, exactly the 6-byte payload of the live burst.
        assert_eq!(
            plaintext_cutoff_code(&[0x7f, 0x04, 0x00, 0x01, 0x86, 0xa4]),
            Some(0x0001_86a4)
        );
        assert_eq!(
            plaintext_cutoff_code(&[0x7f, 0x01, 0x05]),
            Some(5),
            "a one-byte value is read the same way"
        );
        assert_eq!(plaintext_cutoff_code(&[0x01, 0x00]), None);
        assert_eq!(plaintext_cutoff_code(&[]), None);
        assert_eq!(plaintext_cutoff_code(&[0xff, 0xff, 0xff]), None);
        assert_eq!(
            CutoffCode(Some(0x0001_86a4)).to_string(),
            ", 28/06 error 0x000186a4"
        );
        assert_eq!(CutoffCode(None).to_string(), "");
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
