//! The plain framing channel: one request at a time, response routing and deadlines.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::{Instant, timeout_at};

use huabridge_proto::crypto::envelope::EnvelopeCipher;
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::policy::{self, Direction, Intent};
use huabridge_proto::trace;
use huabridge_transport::{DynTransport, Transport, boxed};

use super::ChannelError;
use super::datasync::DataSyncRequestCount;
use super::request::Request;

/// Slice size before `01/01` negotiates the watch's own value.
///
pub const DEFAULT_SLICE_SIZE: u16 = 244;

/// Decoded messages one read may deliver before the session stops.
///
pub const MAX_MESSAGES_PER_READ: usize = 64;

/// Unmatched messages one request may skip before the session stops.
///
pub const MAX_UNMATCHED_MESSAGES: usize = 64;

/// One-request-at-a-time framing, response routing and deadline handling.
///
/// The transport is owned; dropping the channel drops it.
pub struct Channel {
    transport: DynTransport,
    decoder: FrameDecoder,
    ready: VecDeque<Message>,
    slice_size: u16,
    timeout: Duration,
    policy_intent: Intent,
    pub(super) datasync_requests: Vec<DataSyncRequestCount>,
    pub(super) envelope: Option<SharedEnvelope>,
    attempted: Vec<Vec<u8>>,
    allows_repeated_requests: bool,
    ignores_unhandled_pushes: bool,
    ignored_pushes: Vec<(u8, u8)>,
    ignored_undecodable: usize,
    closed: bool,
    min_request_interval: Duration,
    last_send: Option<Instant>,
    /// Whether the model seals post-authentication payloads. Set by
    /// [`EncryptedChannel::set_transactions_encrypted`].
    transactions_encrypted: bool,
}

/// The session cipher, shared with the watch-request hook in [`Channel`].
///
/// The hook answers a watch-initiated `01/10` from inside a wait, so it must seal with the same
/// [`EnvelopeCipher`] the channel uses: for support types other than the Fit 4's, the seal counter
/// advances once per outgoing message and the wire order has to match. The lock is held only for
/// the synchronous seal/open, never across an await.
#[derive(Clone)]
pub(super) struct SharedEnvelope {
    pub(super) cipher: Arc<Mutex<EnvelopeCipher>>,
    pub(super) random: Arc<dyn SecureRandom>,
}

impl SharedEnvelope {
    pub(super) fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let mut cipher = self.cipher.lock().map_err(|_| ChannelError::EnvelopeLock)?;
        Ok(cipher.seal(plaintext, self.random.as_ref())?)
    }

    pub(super) fn open(&self, payload: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let cipher = self.cipher.lock().map_err(|_| ChannelError::EnvelopeLock)?;
        Ok(cipher.open(payload)?)
    }

    pub(super) fn counter(&self) -> Result<u32, ChannelError> {
        let cipher = self.cipher.lock().map_err(|_| ChannelError::EnvelopeLock)?;
        Ok(cipher.counter())
    }
}

impl Channel {
    /// Wraps an open transport for one intent.
    #[must_use]
    pub fn new<T: Transport + 'static>(transport: T, timeout: Duration, intent: Intent) -> Self {
        Self {
            transport: boxed(transport),
            decoder: FrameDecoder::new(),
            ready: VecDeque::new(),
            slice_size: DEFAULT_SLICE_SIZE,
            timeout,
            policy_intent: intent,
            datasync_requests: Vec::new(),
            envelope: None,
            attempted: Vec::new(),
            allows_repeated_requests: false,
            ignores_unhandled_pushes: false,
            ignored_pushes: Vec::new(),
            ignored_undecodable: 0,
            closed: false,
            min_request_interval: Duration::ZERO,
            last_send: None,
            transactions_encrypted: true,
        }
    }

    /// Enables or disables sealing post-authentication payloads.
    ///
    /// The
    /// channel's own watch-request answers (`01/10`, `37/01`) follow the same switch.
    pub fn set_transactions_encrypted(&mut self, encrypted: bool) {
        self.transactions_encrypted = encrypted;
    }

    /// Whether post-authentication payloads are sealed.
    #[must_use]
    pub const fn transactions_encrypted(&self) -> bool {
        self.transactions_encrypted
    }

    /// Distinct `37/01` config requests seen on this connection and their copy counts.
    ///
    /// Used by tests to prove the trace counts retries of the identical request; the values are
    /// package names, config ids and lengths, never data bytes.
    #[must_use]
    pub fn datasync_request_copies(&self) -> Vec<u32> {
        self.datasync_requests
            .iter()
            .map(|entry| entry.count)
            .collect()
    }

    /// Gives the channel the session cipher, so it can decode watch-initiated pushes.
    ///
    /// Called by [`EncryptedChannel::new`]; without it [`Self::trace_datasync_config`] stays inert.
    pub(super) fn set_envelope(&mut self, envelope: SharedEnvelope) {
        self.envelope = Some(envelope);
    }

    /// Spaces consecutive commands at least `interval` apart (start to start).
    ///
    /// Zero (the default) sends as soon as the previous reply arrived. The Fit 4's session limit
    /// is time-based (about 28–30 s per connection, observed 2026-11-22), so spacing does not
    /// avoid it; see `LIVE_REQUEST_SPACING`.
    pub fn set_min_request_interval(&mut self, interval: Duration) {
        self.min_request_interval = interval;
    }

    /// Waits until the next command may be written, then records its start.
    async fn pace(&mut self) {
        if let Some(last) = self.last_send {
            let next = last + self.min_request_interval;
            if next > Instant::now() {
                tokio::time::sleep_until(next).await;
            }
        }
        self.last_send = Some(Instant::now());
    }

    /// The slice size frames are written at.
    #[must_use]
    pub const fn slice_size(&self) -> u16 {
        self.slice_size
    }

    /// The per-request deadline.
    #[must_use]
    pub const fn timeout(&self) -> Duration {
        self.timeout
    }

    /// The intent every outgoing command is checked against.
    #[must_use]
    pub const fn intent(&self) -> Intent {
        self.policy_intent
    }

    /// True once the channel closed.
    #[must_use]
    pub const fn is_closed(&self) -> bool {
        self.closed
    }

    /// Pushes skipped as unsolicited, in arrival order.
    #[must_use]
    pub fn ignored_pushes(&self) -> &[(u8, u8)] {
        &self.ignored_pushes
    }

    /// Records one push the caller skipped.
    ///
    /// The music upload reads watch-initiated messages with [`Self::read_message`] and decides
    /// itself which ones it answers, so it records its skips here instead of going through
    /// [`Self::set_ignores_unhandled_pushes`], which only covers [`Self::request`].
    pub fn record_ignored_push(&mut self, service: u8, command: u8) {
        self.ignored_pushes.push((service, command));
    }

    /// Messages whose frames could not be decoded and were dropped before the session key existed.
    ///
    /// Such a message has no service/command, so it cannot go into [`Self::ignored_pushes`]. It is
    /// counted towards the same skip limit.
    #[must_use]
    pub const fn ignored_undecodable(&self) -> usize {
        self.ignored_undecodable
    }

    /// Sets the negotiated slice size.
    ///
    ///
    /// # Errors
    ///
    /// [`ChannelError::Closed`] after a failure, [`ChannelError::InvalidSliceSize`] for zero.
    pub fn set_slice_size(&mut self, size: u16) -> Result<(), ChannelError> {
        if self.closed {
            return Err(ChannelError::Closed);
        }
        if size == 0 {
            return Err(ChannelError::InvalidSliceSize);
        }
        self.slice_size = size;
        Ok(())
    }

    /// Lets data sessions repeat a service/command (`07/0B` per record index).
    ///
    pub fn set_allows_repeated_requests(&mut self, allows: bool) {
        self.allows_repeated_requests = allows;
    }

    /// Skips unmatched pushes instead of stopping, as read-only sessions need.
    ///
    pub fn set_ignores_unhandled_pushes(&mut self, ignores: bool) {
        self.ignores_unhandled_pushes = ignores;
    }

    /// Sends one request and waits for its reply.
    ///
    ///
    /// # Errors
    ///
    /// [`ChannelError::Refused`] before any byte is written, then every transport, frame,
    /// correlation and deadline failure; the channel is closed on every error.
    pub async fn request(&mut self, request: Request<'_>) -> Result<Message, ChannelError> {
        let (service, command) = (request.service, request.command);
        let result = self.request_inner(request).await;
        if let Err(error) = &result {
            // Error text only: no payload bytes, keys or addresses.
            tracing::debug!(service, command, %error, "request failed; closing the channel");
            self.close().await;
        }
        result
    }
    /// Sends one request and waits for its reply, without closing the channel on failure.
    ///
    /// The account submission uses a short step budget and continues after a timeout instead of
    /// dropping the link. A transport or frame error is returned as-is;
    /// the next command then fails on its own if the link is really gone.
    ///
    /// # Errors
    ///
    /// Every [`ChannelError`] the request can produce; the channel stays open.
    pub async fn try_request(&mut self, request: Request<'_>) -> Result<Message, ChannelError> {
        self.request_inner(request).await
    }

    /// Writes one command without waiting for a reply.
    ///
    ///
    /// # Errors
    ///
    /// [`ChannelError::Refused`], a frame or transport failure.
    pub async fn send(
        &mut self,
        service: u8,
        command: u8,
        payload: &[u8],
    ) -> Result<(), ChannelError> {
        let result = self.send_inner(service, command, payload).await;
        if result.is_err() {
            self.close().await;
        }
        result
    }

    /// Writes several commands in one transport write.
    ///
    /// Every command is policy-checked, framed and traced on its own, exactly as [`Self::send`]
    /// would do it; the frames are then concatenated in message order and written once. The byte
    /// stream is therefore identical to one [`Self::send`] per message, and only the grouping of
    /// the transport's writes changes (the helper and RFCOMM still slice at their own MTU).
    ///
    /// Nothing is written when any message is refused or cannot be framed: the whole batch is
    /// prepared first. A transport failure closes the channel like [`Self::send`] does, so a
    /// failed batch is fatal for the session.
    ///
    /// # Errors
    ///
    /// [`ChannelError::Closed`], [`ChannelError::Refused`], a frame or transport failure, or the
    /// one deadline for the whole batch.
    pub async fn send_batch(&mut self, messages: &[(u8, u8, &[u8])]) -> Result<(), ChannelError> {
        let result = self.send_batch_inner(messages).await;
        if result.is_err() {
            self.close().await;
        }
        result
    }

    /// Checks a batch's policy without writing anything.
    ///
    /// [`Self::send_batch`] runs this itself; [`EncryptedChannel::send_batch`] calls it before it
    /// seals, so a refused tail cannot advance the envelope counter for a message that is never
    /// written.
    ///
    /// # Errors
    ///
    /// [`ChannelError::Closed`] or [`ChannelError::Refused`] for the first message the intent may
    /// not send.
    pub fn check_batch(&self, messages: &[(u8, u8, &[u8])]) -> Result<(), ChannelError> {
        self.check_open()?;
        for &(service, command, _) in messages {
            self.check_allowed(service, command)?;
        }
        Ok(())
    }

    async fn send_batch_inner(&mut self, messages: &[(u8, u8, &[u8])]) -> Result<(), ChannelError> {
        self.check_batch(messages)?;
        if messages.is_empty() {
            return Ok(());
        }
        let mut bytes = Vec::new();
        for &(service, command, payload) in messages {
            let message = Message::new(service, command, payload);
            let frames = encode_frames(&message, self.slice_size)?;
            trace::emit(Direction::HostToWatch, &message);
            for frame in frames {
                bytes.extend_from_slice(&frame);
            }
        }
        self.pace().await;
        let deadline = self.deadline(None, None);
        self.write_bytes(&bytes, deadline).await
    }

    /// Reads the next decoded message, including watch-initiated pushes.
    ///
    /// A deadline is a timeout, not a close, so the caller can treat silence as the end of a
    /// burst. A DataSync config push is traced by [`Self::trace_datasync_config`] and still
    /// surfaces here for the caller's own push handling.
    ///
    /// # Errors
    ///
    /// [`ChannelError::Timeout`], [`ChannelError::Closed`], a frame or transport failure.
    pub async fn read_message(&mut self, timeout: Duration) -> Result<Message, ChannelError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(message) = self.ready.pop_front() {
                self.trace_datasync_config(&message);
                return Ok(message);
            }
            let messages = self.next_messages(deadline).await?;
            trace_received(&messages);
            self.ready.extend(messages);
        }
    }

    /// Closes the channel; idempotent.
    pub async fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        self.transport.close().await;
    }

    async fn request_inner(&mut self, request: Request<'_>) -> Result<Message, ChannelError> {
        self.check_open()?;
        self.check_allowed(request.service, request.command)?;

        let mut key = Vec::with_capacity(2 + request.correlation_id.map_or(0, <[u8]>::len));
        key.extend_from_slice(&[request.service, request.command]);
        if let Some(correlation) = request.correlation_id {
            key.extend_from_slice(correlation);
        }
        if !self.allows_repeated_requests && self.attempted.contains(&key) {
            return Err(ChannelError::AmbiguousResponseCorrelation {
                service: request.service,
                command: request.command,
            });
        }
        self.attempted.push(key);

        self.pace().await;
        let deadline = self.deadline(request.overall_deadline, request.timeout);
        let message = Message::new(request.service, request.command, request.payload);
        let frames = encode_frames(&message, self.slice_size)?;
        trace::emit(Direction::HostToWatch, &message);
        for frame in frames {
            self.write_frame(&frame, deadline).await?;
        }

        let mut response: Option<Message> = None;
        let mut unmatched = 0_usize;
        while Instant::now() < deadline {
            let messages = match self.next_messages(deadline).await {
                Ok(messages) => messages,
                // Before the session key exists, a frame that does not decode is an asynchronous
                // push the host has no key for yet. The parse failure is logged, the packet is
                // dropped and the connection kept, so the stage must not fail here. The reassembly
                // state cannot be trusted after a bad frame, so it is dropped.
                Err(ChannelError::Frame(error)) if self.envelope.is_none() => {
                    self.decoder = FrameDecoder::new();
                    count_unmatched(&mut unmatched)?;
                    self.ignored_undecodable = self.ignored_undecodable.saturating_add(1);
                    tracing::debug!(%error, "skipped an undecodable message before the session key");
                    continue;
                }
                Err(error) => return Err(error),
            };
            trace_received(&messages);
            for message in messages {
                let expected =
                    message.service == request.service && message.command == request.command;
                if !expected && self.envelope.is_none() {
                    // **Every** asynchronous message is ignored until the secret key is set;
                    // nothing is parsed, decrypted or answered during the handshake.
                    // The Fit 4 interleaves DataSync `37/01`/`37/02` pushes between HiChain steps
                    // once it treats this host as its phone (2026-11-23).
                    count_unmatched(&mut unmatched)?;
                    self.record_ignored_push(message.service, message.command);
                    continue;
                }
                if !expected {
                    // A DataSync config push is traced before the ordinary push handling and
                    // never counts as the awaited reply.
                    self.trace_datasync_config(&message);
                    if self.deliver_push(&message)? {
                        continue;
                    }
                    if request.ignore_unsolicited || self.is_ignorable(&message) {
                        count_unmatched(&mut unmatched)?;
                        continue;
                    }
                    return Err(ChannelError::UnexpectedMessage {
                        service: message.service,
                        command: message.command,
                    });
                }
                if let Some(matcher) = request.matcher
                    && !matcher.matches(&message)?
                {
                    count_unmatched(&mut unmatched)?;
                    continue;
                }
                if response.is_some() {
                    return Err(ChannelError::DuplicateResponse);
                }
                response = Some(message);
            }
            if response.is_some() {
                break;
            }
        }
        response.ok_or(ChannelError::Timeout)
    }

    async fn send_inner(
        &mut self,
        service: u8,
        command: u8,
        payload: &[u8],
    ) -> Result<(), ChannelError> {
        self.check_open()?;
        self.check_allowed(service, command)?;
        self.pace().await;
        let deadline = self.deadline(None, None);
        let message = Message::new(service, command, payload);
        let frames = encode_frames(&message, self.slice_size)?;
        trace::emit(Direction::HostToWatch, &message);
        for frame in frames {
            self.write_frame(&frame, deadline).await?;
        }
        Ok(())
    }

    /// Skips a push that a read-only session tolerates; `false` leaves the decision to the caller.
    fn deliver_push(&mut self, message: &Message) -> Result<bool, ChannelError> {
        if self.ignores_unhandled_pushes {
            self.record_ignored_push(message.service, message.command);
            return Ok(true);
        }
        Ok(false)
    }

    /// True for the pushes this session skips without a reply.
    ///
    /// The list is [`policy::IGNORABLE_UNSOLICITED`].
    fn is_ignorable(&self, message: &Message) -> bool {
        policy::IGNORABLE_UNSOLICITED.contains(&[message.service, message.command])
    }

    fn check_open(&self) -> Result<(), ChannelError> {
        if self.closed {
            Err(ChannelError::Closed)
        } else {
            Ok(())
        }
    }

    /// Refuses a command the intent may not send, before any byte is written.
    fn check_allowed(&self, service: u8, command: u8) -> Result<(), ChannelError> {
        if policy::is_allowed(self.policy_intent, service, command, Direction::HostToWatch) {
            return Ok(());
        }
        let reason = policy::deny_reason(service, command).map_or_else(
            || format!("not on the allow-list for {:?}", self.policy_intent),
            str::to_owned,
        );
        Err(ChannelError::Refused {
            service,
            command,
            reason,
        })
    }

    fn deadline(&self, overall: Option<Instant>, timeout: Option<Duration>) -> Instant {
        let own = Instant::now() + timeout.unwrap_or(self.timeout);
        overall.map_or(own, |deadline| deadline.min(own))
    }

    /// The next batch of decoded messages, or a deadline/close failure.
    async fn next_messages(&mut self, deadline: Instant) -> Result<Vec<Message>, ChannelError> {
        if !self.ready.is_empty() {
            return Ok(self.ready.drain(..).collect());
        }
        let chunk = match timeout_at(deadline, self.transport.read()).await {
            Err(_) => return Err(ChannelError::Timeout),
            Ok(None) => {
                tracing::debug!("transport read returned end of stream");
                return Err(ChannelError::Timeout);
            }
            Ok(Some(chunk)) if chunk.is_empty() => return Err(ChannelError::EmptyRead),
            Ok(Some(chunk)) => chunk,
        };
        let messages = self.decoder.push(&chunk)?;
        if messages.len() > MAX_MESSAGES_PER_READ {
            return Err(ChannelError::TooManyUnmatchedMessages);
        }
        Ok(messages)
    }

    async fn write_frame(&mut self, frame: &[u8], deadline: Instant) -> Result<(), ChannelError> {
        self.write_bytes(frame, deadline).await
    }

    /// Writes one transport buffer under the command's single deadline.
    ///
    /// The transport contract is "writes all bytes", so one call is one write on the link; the
    /// helper slices a large buffer at the RFCOMM MTU itself.
    async fn write_bytes(&mut self, bytes: &[u8], deadline: Instant) -> Result<(), ChannelError> {
        match timeout_at(deadline, self.transport.write(bytes)).await {
            Err(_) => Err(ChannelError::Timeout),
            Ok(Err(error)) => Err(ChannelError::Transport(error)),
            Ok(Ok(())) => Ok(()),
        }
    }
}

fn trace_received(messages: &[Message]) {
    for message in messages {
        trace::emit(Direction::WatchToHost, message);
    }
}

/// Counts one skipped message and enforces [`MAX_UNMATCHED_MESSAGES`].
///
fn count_unmatched(unmatched: &mut usize) -> Result<(), ChannelError> {
    *unmatched += 1;
    if *unmatched > MAX_UNMATCHED_MESSAGES {
        return Err(ChannelError::TooManyUnmatchedMessages);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
