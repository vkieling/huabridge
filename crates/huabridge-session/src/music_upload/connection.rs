//! One upload connection: announce the file, answer the watch's steps and send chunks.

use std::time::Duration;

use tokio::time::{Instant, sleep_until};

use huabridge_proto::codec::music_upload::{self, CHUNK_HEADER_LEN, SUCCESS, UploadParams};

use crate::areas::ConnectionBudget;
use crate::channel::ChannelError;
use crate::connect::AuthenticatedSession;

use super::cutoff::plaintext_cutoff_code;
use super::metadata::{answer_metadata, await_metadata};
use super::outcome::{MusicUploadError, MusicUploadOutcome};
use super::progress::{UploadProgress, UploadStage, UploadStep};
use super::run::{ConnectionEnd, ConnectionTally, MAX_SKIPPED_PUSHES, UploadRun};
use super::timing::{UPLOAD_STEP_TIMEOUT, UploadTiming, metadata_wait_after_completion};
use super::{MusicUploadMetadata, UploadOptions};

/// Announces and runs one connection until the watch finishes or ends it.
#[expect(
    clippy::too_many_arguments,
    reason = "the upload carries the file, metadata and progress state"
)]
pub(super) async fn attempt_connection(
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
                if song_index.is_some()
                    && session.capabilities().quirks.keep_link_after_music_metadata
                {
                    linger_after_metadata(session, run, &mut tally, deadline).await;
                }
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

/// How long a watch with `Quirks::keep_link_after_music_metadata` keeps the link after `25/09`.
const LINGER_AFTER_METADATA: Duration = Duration::from_secs(10);

/// Keeps the link open after the metadata reply and logs what the watch sends (tags only).
///
/// Nothing is answered: this only observes whether the watch finishes indexing the track before
/// the host disconnects. A closed link or the bound ends it quietly.
async fn linger_after_metadata(
    session: &mut AuthenticatedSession,
    run: &UploadRun,
    tally: &mut ConnectionTally,
    deadline: Instant,
) {
    let until = (Instant::now() + LINGER_AFTER_METADATA).min(deadline);
    loop {
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return;
        }
        match session.channel_mut().read_message(remaining).await {
            Ok(message) => {
                tally.received();
                tracing::debug!(
                    connection = run.connection,
                    service = message.service,
                    command = message.command,
                    payload_len = message.payload.len(),
                    "message after the track metadata"
                );
            }
            Err(error) => {
                tracing::debug!(connection = run.connection, reason = %error, "linger after the track metadata ended");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
