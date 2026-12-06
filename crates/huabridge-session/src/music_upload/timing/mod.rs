//! Upload deadlines, their environment overrides and the opt-in timing summary.

use std::time::Duration;

use tokio::time::Instant;

/// Deadline for one watch-initiated upload step.
pub const UPLOAD_STEP_TIMEOUT: Duration = Duration::from_secs(10);

/// Environment variable that turns the per-round `28/06` batch off.
///
/// Read once per upload. Batched is the default and the shipped behaviour: the `28/06` messages of
/// one `28/05` round are framed independently and written in one transport write. The literal
/// value `0` restores the one-write-per-message path, so a live A/B can compare the two without a
/// rebuild and without changing any message. Any other value (or unset) keeps batching on.
pub const UPLOAD_BATCH_ENV: &str = huabridge_config::env::HUABRIDGE_UPLOAD_BATCH;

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
pub const UPLOAD_METADATA_WAIT_ENV: &str = huabridge_config::env::HUABRIDGE_UPLOAD_METADATA_WAIT_MS;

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
/// bounded. The live Fit 4 uses a single connection
/// ([`crate::music_upload::UploadOptions::new`]).
pub const MAX_UPLOAD_CONNECTIONS: u32 = 40;

/// Environment variable that sets the diagnostic stall before the first chunk.
///
/// Read once per upload; unset, empty, non-numeric or zero means off, and values above
/// [`MAX_UPLOAD_STALL`] are capped. Diagnostic only: a normal upload never sets it.
pub const UPLOAD_STALL_ENV: &str = huabridge_config::env::HUABRIDGE_UPLOAD_STALL_MS;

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
pub(super) struct UploadTiming {
    /// False makes every method a no-op; a normal upload pays only this branch.
    pub(super) enabled: bool,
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
    pub(super) fn new(connection: u32, enabled: bool) -> Self {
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
    pub(super) fn observe_request(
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
    pub(super) fn record_send(&mut self, duration: Duration, done: Instant, file_bytes: usize) {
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
    pub(super) fn record_batch(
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
    pub(super) fn metadata_before_completion(&mut self) {
        if self.enabled {
            self.metadata_before_completion = true;
        }
    }

    /// Records the effective post-completion wait budget, including zero when it is skipped.
    pub(super) fn metadata_wait_budget(&mut self, wait: Duration) {
        if self.enabled {
            self.metadata_wait_budget = Some(wait);
        }
    }

    /// Records how long the post-completion wait actually took: zero when it was skipped.
    pub(super) fn metadata_waited(&mut self, waited: Duration) {
        if self.enabled {
            self.metadata_waited = Some(waited);
        }
    }

    /// Records when the `25/09` request arrived after the completion.
    pub(super) fn metadata_request(&mut self, at: Instant) {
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
    pub(super) fn complete(&mut self, at: Instant) {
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
    pub(super) fn mark(&mut self, outcome: &'static str) {
        if self.enabled {
            self.outcome = Some(outcome);
        }
    }

    /// Writes the summary once, if enabled and not already written.
    pub(super) fn log(&mut self) {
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
pub(super) fn effective_stall(option: Option<Duration>) -> Duration {
    option
        .or_else(|| parse_stall_ms(huabridge_config::env::string(UPLOAD_STALL_ENV).as_deref()))
        .unwrap_or(Duration::ZERO)
        .min(MAX_UPLOAD_STALL)
}

/// Parses the diagnostic stall value: milliseconds, zero or absent means off.
fn parse_stall_ms(raw: Option<&str>) -> Option<Duration> {
    let millis: u64 = raw?.trim().parse().ok()?;
    (millis > 0).then(|| Duration::from_millis(millis).min(MAX_UPLOAD_STALL))
}

/// The metadata wait one upload uses: the option, else the environment, else the default, capped.
pub(super) fn effective_metadata_wait(option: Option<Duration>) -> Duration {
    option
        .or_else(|| {
            parse_wait_ms(huabridge_config::env::string(UPLOAD_METADATA_WAIT_ENV).as_deref())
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
pub(super) fn metadata_wait_after_completion(
    answered_during_transfer: bool,
    configured: Duration,
) -> Duration {
    if answered_during_transfer {
        Duration::ZERO
    } else {
        configured
    }
}

/// The batching choice one upload uses: the option, else the environment, else on.
pub(super) fn effective_batch(option: Option<bool>) -> bool {
    option.unwrap_or_else(|| {
        !huabridge_config::env::string(UPLOAD_BATCH_ENV).is_some_and(|value| value.trim() == "0")
    })
}

#[cfg(test)]
mod tests;
