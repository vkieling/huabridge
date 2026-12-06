//! The upload loop across connections, its message tallies and cross-connection state.

use std::time::Duration;

use tokio::time::{Instant, sleep};

use huabridge_proto::crypto::primitives::sha256;

use super::check::validate_metadata;
use super::connection::attempt_connection;
use super::outcome::{CutoffCode, MusicUploadError, MusicUploadOutcome, UploadCutStatus};
use super::progress::{TransferProgress, UploadProgress};
use super::timing::{
    effective_batch, effective_metadata_wait, effective_stall, overall_upload_timeout,
    upload_timing_enabled,
};
use super::{MusicUploadMetadata, UploadOptions, UploadSessions};

/// Unsolicited messages one upload may skip before it stops.
///
/// The same limit as the channel's [`crate::channel::MAX_UNMATCHED_MESSAGES`], which guards a
/// `request` wait. A watch that sends more than this instead of the documented upload steps is not
/// following the sequence, so the run fails safely rather than reading pushes for ever.
pub const MAX_SKIPPED_PUSHES: usize = crate::channel::MAX_UNMATCHED_MESSAGES;

/// Why one connection ended.
pub(super) enum ConnectionEnd {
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
pub(super) struct ConnectionTally {
    /// Messages this host sent, encrypted or not.
    pub(super) host_messages: u32,
    /// Messages the watch sent, pushes included.
    pub(super) watch_messages: u32,
    /// `28/06` chunk messages among [`Self::host_messages`].
    pub(super) chunk_messages: u32,
    /// File bytes those chunk messages carried, before framing and envelopes.
    pub(super) chunk_bytes: u64,
}

impl ConnectionTally {
    /// Counts one host message.
    pub(super) fn sent(&mut self) {
        self.host_messages = self.host_messages.saturating_add(1);
    }

    /// Counts one watch message.
    pub(super) fn received(&mut self) {
        self.watch_messages = self.watch_messages.saturating_add(1);
    }

    /// Counts one `28/06` chunk message and the file bytes it carries.
    pub(super) fn chunk(&mut self, bytes: usize) {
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
pub(super) struct UploadRun {
    /// Total file size.
    pub(super) total: u64,
    /// Highest offset the watch has reported or accepted, across connections.
    pub(super) best_sent: u64,
    /// Connections used so far.
    pub(super) connection: u32,
    /// Connection cap from [`UploadOptions`].
    pub(super) max_connections: u32,
    /// True when a connection found the watch starting the upload again from zero.
    pub(super) restarted: bool,
    /// When the first `28/02` was sent.
    pub(super) started: Instant,
    /// When the current connection opened, handshake included.
    pub(super) connection_started: Instant,
    /// Connections that ended without storing a byte; one retry is allowed, as `fetch` does.
    pub(super) empty_connections: u32,
}

impl UploadRun {
    pub(super) fn new(total: u64, max_connections: u32) -> Self {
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

    pub(super) fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    pub(super) fn connection_elapsed(&self) -> Duration {
        self.connection_started.elapsed()
    }

    pub(super) fn transfer(&self) -> TransferProgress {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
