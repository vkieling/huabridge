//! Byte-framed request/response channel and the transaction-envelope layer above it.
//!
//! The channel depends only on the
//! [`Transport`] trait, so the simulator, the Swift helper and a real RFCOMM link all behave the
//! same way.
//!
//! Safety rules carried over from Swift:
//!
//! - One request at a time; a repeated service/command (plus correlation id, when given) is
//!   refused unless [`Channel::set_allows_repeated_requests`] was turned on, because the wire has
//!   no request correlation of its own.
//! - [`huabridge_proto::policy::is_allowed`] is checked before the first byte of every outgoing
//!   command. A refused command never reaches the transport.
//! - [`huabridge_proto::policy::IGNORABLE_UNSOLICITED`] is always skipped, per-request
//!   `ignore_unsolicited` skips other pushes, and any other unexpected message stops the session.
//! - [`Channel::try_request`] and [`EncryptedChannel::try_request`] are the variant that keeps
//!   the link up on failure: the account submission uses it so a step timeout costs the step, not
//!   the connection.
//! - Every watch-initiated `37/01` DataSync config request is decoded and traced (package names,
//!   config ids, actions and data lengths only) without a reply
//!   (`docs/data/fit4-observed.md` quirk 13).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use thiserror::Error;
use tokio::time::{Instant, timeout_at};

use huabridge_proto::ProtoError;
use huabridge_proto::codec::device as device_codec;
use huabridge_proto::crypto::envelope::{EnvelopeCipher, EnvelopeError, is_encrypted_envelope};
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::policy::{self, Direction, Intent};
use huabridge_proto::trace::{self, TraceEvent};
use huabridge_transport::{DynTransport, Transport, TransportError, boxed};

/// Slice size before `01/01` negotiates the watch's own value.
///
pub const DEFAULT_SLICE_SIZE: u16 = 244;

/// Decoded messages one read may deliver before the session stops.
///
pub const MAX_MESSAGES_PER_READ: usize = 64;

/// Unmatched messages one request may skip before the session stops.
///
pub const MAX_UNMATCHED_MESSAGES: usize = 64;

/// The channel failed; the session is closed and unusable afterwards.
///
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum ChannelError {
    /// No reply arrived before the deadline, or the link ended while a reply was outstanding.
    ///
    /// Swift's `HuaweiByteTransport.read(until:)` returns `nil` in both cases and the session
    /// throws `.timeout`; the Rust [`Transport::read`] reports a closed link as `None`, so it lands
    /// on the same variant.
    #[error("Timed out waiting for a Huawei response.")]
    Timeout,
    /// The channel was already closed.
    #[error("The Huawei transport is closed.")]
    Closed,
    /// A read returned an empty chunk before its deadline.
    #[error("The Huawei transport returned an empty read before its deadline.")]
    EmptyRead,
    /// The same request key was used twice on one connection.
    #[error(
        "Huawei request 0x{service:02x}/0x{command:02x} was already used on this connection; a late response could not be correlated safely."
    )]
    AmbiguousResponseCorrelation {
        /// Service of the repeated request.
        service: u8,
        /// Command of the repeated request.
        command: u8,
    },
    /// Too many unmatched or stale messages arrived.
    #[error("Too many unmatched Huawei messages; the session was stopped safely.")]
    TooManyUnmatchedMessages,
    /// A message arrived that the intent neither expects nor may skip.
    #[error(
        "Received unexpected Huawei message 0x{service:02x}/0x{command:02x}; the session was stopped safely."
    )]
    UnexpectedMessage {
        /// Service of the unexpected message.
        service: u8,
        /// Command of the unexpected message.
        command: u8,
    },
    /// A second reply to the same request arrived.
    #[error("Received duplicate Huawei responses; the session was stopped safely.")]
    DuplicateResponse,
    /// A response matcher rejected the message it was given.
    #[error("the response matcher failed: {0}")]
    Matcher(String),
    /// The negotiated slice size was zero.
    #[error("negotiated slice size must be positive")]
    InvalidSliceSize,
    /// The command is not on the session intent's allow-list.
    #[error("Huawei command 0x{service:02x}/0x{command:02x} is not allowed here: {reason}")]
    Refused {
        /// Service of the refused command.
        service: u8,
        /// Command that was refused.
        command: u8,
        /// Why the policy refused it, from the deny-list or the intent table.
        reason: String,
    },
    /// An encrypted response was required but the reply was plaintext.
    #[error("the Huawei response was not encrypted")]
    MissingEncryption,
    /// The shared envelope cipher could not be locked.
    #[error("the Huawei envelope cipher is unusable (poisoned lock)")]
    EnvelopeLock,
    /// The underlying transport failed.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// The incoming bytes were not a valid frame sequence.
    #[error(transparent)]
    Frame(#[from] ProtoError),
    /// The transaction envelope could not be sealed or opened.
    #[error(transparent)]
    Envelope(#[from] EnvelopeError),
}

/// Decides whether a reply is the one the request waits for.
///
/// HiChain uses it to
/// match the protocol step, not just the service/command.
pub trait ResponseMatcher: Sync {
    /// `true` when `message` answers the request.
    ///
    /// # Errors
    ///
    /// Whatever parsing the matcher needs; the session then stops.
    fn matches(&self, message: &Message) -> Result<bool, ChannelError>;
}

impl<F> ResponseMatcher for F
where
    F: Fn(&Message) -> Result<bool, ChannelError> + Sync,
{
    fn matches(&self, message: &Message) -> Result<bool, ChannelError> {
        self(message)
    }
}

/// Decides whether a **decrypted** reply is the one the request waits for.
///
/// [`ResponseMatcher`] runs at the wire layer, before the transaction envelope is opened, so it
/// can only inspect sealed bytes. A reply whose plaintext fields carry the correlation — the
/// `25/05` page ordinal — uses this matcher instead. The wire layer opens a candidate once to ask
/// it, and [`EncryptedChannel`] opens the accepted reply again to return it;
/// [`EnvelopeCipher::open`] is stateless (it never advances the seal counter and keeps no replay
/// cache), so the two opens agree and neither consumes key-stream state.
pub(crate) trait DecryptedResponseMatcher: Sync {
    /// `true` when `message` answers the request.
    ///
    /// # Errors
    ///
    /// Whatever parsing the matcher needs; the session then stops.
    fn matches(&self, message: &Message) -> Result<bool, ChannelError>;
}

impl<F> DecryptedResponseMatcher for F
where
    F: Fn(&Message) -> Result<bool, ChannelError> + Sync,
{
    fn matches(&self, message: &Message) -> Result<bool, ChannelError> {
        self(message)
    }
}

/// One outgoing request.
///
#[derive(Clone)]
pub struct Request<'a> {
    service: u8,
    command: u8,
    payload: &'a [u8],
    correlation_id: Option<&'a [u8]>,
    matcher: Option<&'a dyn ResponseMatcher>,
    overall_deadline: Option<Instant>,
    ignore_unsolicited: bool,
}

impl<'a> Request<'a> {
    /// A request that expects `service`/`command` as its reply.
    #[must_use]
    pub fn new(service: u8, command: u8, payload: &'a [u8]) -> Self {
        Self {
            service,
            command,
            payload,
            correlation_id: None,
            matcher: None,
            overall_deadline: None,
            ignore_unsolicited: false,
        }
    }

    /// Adds the correlation bytes that make a repeated command key unique.
    #[must_use]
    pub fn with_correlation(mut self, correlation_id: &'a [u8]) -> Self {
        self.correlation_id = Some(correlation_id);
        self
    }

    /// Adds a response matcher.
    #[must_use]
    pub fn with_matcher(mut self, matcher: &'a dyn ResponseMatcher) -> Self {
        self.matcher = Some(matcher);
        self
    }

    /// Caps the request at an overall deadline.
    #[must_use]
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.overall_deadline = Some(deadline);
        self
    }

    /// Skips every unsolicited message while waiting, not only the always-ignorable two.
    ///
    #[must_use]
    pub fn ignore_unsolicited(mut self) -> Self {
        self.ignore_unsolicited = true;
        self
    }
}

impl std::fmt::Debug for Request<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Request")
            .field("service", &self.service)
            .field("command", &self.command)
            .field("payload_len", &self.payload.len())
            .field("correlation", &self.correlation_id.is_some())
            .field("matcher", &self.matcher.is_some())
            .field("ignore_unsolicited", &self.ignore_unsolicited)
            .finish()
    }
}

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
    datasync_requests: Vec<DataSyncRequestCount>,
    envelope: Option<SharedEnvelope>,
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
struct SharedEnvelope {
    cipher: Arc<Mutex<EnvelopeCipher>>,
    random: Arc<dyn SecureRandom>,
}

impl SharedEnvelope {
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let mut cipher = self.cipher.lock().map_err(|_| ChannelError::EnvelopeLock)?;
        Ok(cipher.seal(plaintext, self.random.as_ref())?)
    }

    fn open(&self, payload: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let cipher = self.cipher.lock().map_err(|_| ChannelError::EnvelopeLock)?;
        Ok(cipher.open(payload)?)
    }

    fn counter(&self) -> Result<u32, ChannelError> {
        let cipher = self.cipher.lock().map_err(|_| ChannelError::EnvelopeLock)?;
        Ok(cipher.counter())
    }
}

/// The key that makes two watch `37/01` requests "identical".
///
/// The Fit 4 repeats one request three times; the trace line's `copy` counts those retries. The
/// key keeps the package names, each item's config id and action and the data length: enough to
/// separate two different requests, and no data bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct DataSyncRequestKey {
    source: String,
    destination: String,
    items: Vec<(Option<i32>, Option<u8>, usize)>,
}

/// One distinct request and how often it arrived on this connection.
#[derive(Debug, Clone)]
struct DataSyncRequestCount {
    key: DataSyncRequestKey,
    count: u32,
}

impl DataSyncRequestCount {
    /// The key of a decoded request.
    fn of(config: &device_codec::DataSyncConfig) -> DataSyncRequestKey {
        DataSyncRequestKey {
            source: config.source.clone(),
            destination: config.destination.clone(),
            items: config
                .items
                .iter()
                .map(|item| (item.config_id, item.action, item.data_len))
                .collect(),
        }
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
    fn set_envelope(&mut self, envelope: SharedEnvelope) {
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
        let deadline = self.deadline(None);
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

    /// Decodes and traces a watch-initiated `37/01` DataSync config request.
    ///
    /// The trace is read-only: one debug line per item with the masked packages, config id,
    /// action, data length and copy count. The host never answers this push.
    fn trace_datasync_config(&mut self, message: &Message) {
        if message.service != device_codec::DATASYNC_SERVICE
            || message.command != device_codec::DATASYNC_CONFIG_COMMAND
        {
            return;
        }
        let Some(envelope) = self.envelope.clone() else {
            return;
        };
        let payload = if is_encrypted_envelope(&message.payload) {
            match envelope.open(&message.payload) {
                Ok(payload) => payload,
                Err(error) => {
                    // An undecryptable push is dropped and logged, never fatal. This is the
                    // `37/01` the watch sends before the host has a key the watch agrees with
                    // (2026-11-23).
                    tracing::debug!(
                        service = message.service,
                        command = message.command,
                        %error,
                        "skipped an undecryptable push"
                    );
                    return;
                }
            }
        } else {
            message.payload.clone()
        };
        let Ok(config) = device_codec::parse_datasync_config(&payload) else {
            return;
        };
        let copy = self.count_datasync_request(&config);
        if trace::enabled() {
            for line in config.trace_lines(copy) {
                tracing::debug!("{line}");
            }
        }
    }

    /// Counts this copy of an identical request on the connection.
    fn count_datasync_request(&mut self, config: &device_codec::DataSyncConfig) -> u32 {
        let key = DataSyncRequestCount::of(config);
        if let Some(entry) = self
            .datasync_requests
            .iter_mut()
            .find(|entry| entry.key == key)
        {
            entry.count = entry.count.saturating_add(1);
            return entry.count;
        }
        self.datasync_requests
            .push(DataSyncRequestCount { key, count: 1 });
        1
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
        let deadline = self.deadline(request.overall_deadline);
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
        let deadline = self.deadline(None);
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

    fn deadline(&self, overall: Option<Instant>) -> Instant {
        let own = Instant::now() + self.timeout;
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

/// One request over the transaction-envelope channel.
///
#[derive(Clone)]
pub struct EncryptedRequest<'a> {
    service: u8,
    command: u8,
    payload: &'a [u8],
    require_encryption: bool,
    correlation_id: Option<&'a [u8]>,
    matcher: Option<&'a dyn ResponseMatcher>,
    decrypted_matcher: Option<&'a dyn DecryptedResponseMatcher>,
    overall_deadline: Option<Instant>,
    timeout: Option<Duration>,
    ignore_unsolicited: bool,
}

impl<'a> EncryptedRequest<'a> {
    /// A request whose payload is sealed in the transaction envelope.
    ///
    /// Whether the envelope is actually written follows the profile's `transactions_encrypted`
    /// (the profile's `transactions_encrypted`): the handshake and the pre-auth requests are sent
    /// on the framing [`Channel`] directly, never through this type.
    #[must_use]
    pub fn new(service: u8, command: u8, payload: &'a [u8]) -> Self {
        Self {
            service,
            command,
            payload,
            require_encryption: false,
            correlation_id: None,
            matcher: None,
            decrypted_matcher: None,
            overall_deadline: None,
            timeout: None,
            ignore_unsolicited: false,
        }
    }

    /// Rejects a plaintext reply even though the request was encrypted.
    #[must_use]
    pub fn require_encryption(mut self) -> Self {
        self.require_encryption = true;
        self
    }

    /// Caps the request at an overall deadline.
    #[must_use]
    pub fn with_deadline(mut self, deadline: Instant) -> Self {
        self.overall_deadline = Some(deadline);
        self
    }

    /// Overrides the channel's default request timeout.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Adds the correlation bytes that make a repeated command key unique.
    #[must_use]
    pub fn with_correlation(mut self, correlation_id: &'a [u8]) -> Self {
        self.correlation_id = Some(correlation_id);
        self
    }

    /// Adds a response matcher.
    #[must_use]
    pub fn with_matcher(mut self, matcher: &'a dyn ResponseMatcher) -> Self {
        self.matcher = Some(matcher);
        self
    }

    /// Adds a matcher that runs on the decrypted reply.
    ///
    /// Used by `25/05`, whose page ordinal is inside the envelope. The wire layer opens a
    /// candidate once to ask it and the accepted reply is opened again to return it; see
    /// [`DecryptedResponseMatcher`] for why that is safe.
    #[must_use]
    pub(crate) fn with_decrypted_matcher(
        mut self,
        matcher: &'a dyn DecryptedResponseMatcher,
    ) -> Self {
        self.decrypted_matcher = Some(matcher);
        self
    }

    /// Skips every unsolicited message while waiting.
    #[must_use]
    pub fn ignore_unsolicited(mut self) -> Self {
        self.ignore_unsolicited = true;
        self
    }
}

impl std::fmt::Debug for EncryptedRequest<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EncryptedRequest")
            .field("service", &self.service)
            .field("command", &self.command)
            .field("payload_len", &self.payload.len())
            .field("decrypted_matcher", &self.decrypted_matcher.is_some())
            .finish()
    }
}

/// Runs the optional wire matcher and then a matcher over the opened reply.
///
/// The wire layer calls [`ResponseMatcher`] on sealed bytes, so this adapter is where a plaintext
/// matcher is given a chance to reject a stale candidate without letting it become the reply.
struct EncryptedMatcher<'a> {
    envelope: &'a SharedEnvelope,
    wire: Option<&'a dyn ResponseMatcher>,
    decrypted: &'a dyn DecryptedResponseMatcher,
}

impl ResponseMatcher for EncryptedMatcher<'_> {
    fn matches(&self, message: &Message) -> Result<bool, ChannelError> {
        if let Some(wire) = self.wire
            && !wire.matches(message)?
        {
            return Ok(false);
        }
        if !is_encrypted_envelope(&message.payload) {
            return self.decrypted.matches(message);
        }
        let payload = self.envelope.open(&message.payload)?;
        self.decrypted
            .matches(&Message::new(message.service, message.command, payload))
    }
}

/// The transaction envelope above [`Channel`].
///
/// A reply is decrypted whenever it carries the `7c 01 01` marker, even when the request was
/// plaintext.
pub struct EncryptedChannel {
    wire: Channel,
    envelope: SharedEnvelope,
    request_timeout: Duration,
    /// Whether post-authentication payloads are sealed.
    transactions_encrypted: bool,
}

impl EncryptedChannel {
    /// Builds the envelope layer for a finished authentication.
    ///
    /// # Errors
    ///
    /// [`ChannelError::Envelope`] for an invalid key length or encryption method.
    pub fn new(
        wire: Channel,
        key: impl Into<Vec<u8>>,
        encryption_method: u8,
        support_type: u8,
        initial_counter: u32,
        random: std::sync::Arc<dyn SecureRandom>,
        request_timeout: Duration,
    ) -> Result<Self, ChannelError> {
        let mut wire = wire;
        let envelope = SharedEnvelope {
            cipher: Arc::new(Mutex::new(EnvelopeCipher::new(
                key,
                encryption_method,
                support_type,
                initial_counter,
            )?)),
            random,
        };
        // The same cipher instance answers watch-initiated requests from inside a wait, so the
        // seal counter and the wire order stay consistent.
        wire.set_envelope(envelope.clone());
        Ok(Self {
            envelope,
            wire,
            request_timeout,
            transactions_encrypted: true,
        })
    }

    /// Selects the model's transaction-encryption behaviour.
    ///
    /// The profile's `transactions_encrypted` decides whether post-authentication payloads are
    /// sealed. A plaintext model still keeps the session key and the envelope layer for decrypting
    /// a sealed push, while skipping the envelope on the way out.
    pub fn set_transactions_encrypted(&mut self, encrypted: bool) {
        self.transactions_encrypted = encrypted;
        self.wire.set_transactions_encrypted(encrypted);
    }

    /// Whether post-authentication payloads are sealed.
    #[must_use]
    pub const fn transactions_encrypted(&self) -> bool {
        self.transactions_encrypted
    }

    /// The framing channel underneath.
    #[must_use]
    pub fn wire(&self) -> &Channel {
        &self.wire
    }

    /// Mutable framing channel, for data sessions that tune the slice size or push handling.
    #[must_use]
    pub fn wire_mut(&mut self) -> &mut Channel {
        &mut self.wire
    }

    /// The current transaction counter.
    #[must_use]
    pub fn counter(&self) -> u32 {
        self.envelope.counter().unwrap_or(0)
    }

    /// Pushes skipped as unsolicited, in arrival order.
    #[must_use]
    pub fn ignored_pushes(&self) -> &[(u8, u8)] {
        self.wire.ignored_pushes()
    }

    /// Records a push the caller skipped on the framing channel.
    pub fn record_ignored_push(&mut self, service: u8, command: u8) {
        self.wire.record_ignored_push(service, command);
    }

    /// Sends one request and returns the decrypted reply.
    ///
    ///
    /// # Errors
    ///
    /// Every [`ChannelError`]; the channel is closed on failure.
    pub async fn request(
        &mut self,
        request: EncryptedRequest<'_>,
    ) -> Result<Message, ChannelError> {
        let result = self.send_encrypted_request(request).await;
        if result.is_err() {
            self.wire.close().await;
        }
        result
    }

    /// Sends one request and returns the decrypted reply, without closing the channel on failure.
    ///
    /// The variant the account submission uses, so a step that times out leaves the connection
    /// usable.
    ///
    /// # Errors
    ///
    /// Every [`ChannelError`]; the channel stays open.
    pub async fn try_request(
        &mut self,
        request: EncryptedRequest<'_>,
    ) -> Result<Message, ChannelError> {
        self.send_encrypted_request(request).await
    }

    async fn send_encrypted_request(
        &mut self,
        request: EncryptedRequest<'_>,
    ) -> Result<Message, ChannelError> {
        let timeout = request.timeout.unwrap_or(self.request_timeout);
        let mut deadline = Instant::now() + timeout;
        if let Some(overall) = request.overall_deadline {
            deadline = deadline.min(overall);
        }
        let seal = self.transactions_encrypted;
        let sealed = if seal {
            // The outer trace line shows the sealed envelope (`7c`/`7d`/`7e`). Emit the plaintext
            // command too, so a session command such as `25/08` is visible with its own inner tags
            // and length. Values still never leave `trace::summarize`.
            trace::emit(
                Direction::HostToWatch,
                &Message::new(request.service, request.command, request.payload),
            );
            self.envelope.seal(request.payload)?
        } else {
            request.payload.to_vec()
        };

        let mut wire_request =
            Request::new(request.service, request.command, &sealed).with_deadline(deadline);
        if let Some(correlation) = request.correlation_id {
            wire_request = wire_request.with_correlation(correlation);
        }
        // The adapter runs the optional wire matcher first, then the plaintext one. It lives until
        // the request future completes because `wire_request` borrows it.
        let encrypted_matcher = request.decrypted_matcher.map(|decrypted| EncryptedMatcher {
            envelope: &self.envelope,
            wire: request.matcher,
            decrypted,
        });
        if let Some(matcher) = encrypted_matcher.as_ref() {
            wire_request = wire_request.with_matcher(matcher);
        } else if let Some(matcher) = request.matcher {
            wire_request = wire_request.with_matcher(matcher);
        }
        if request.ignore_unsolicited {
            wire_request = wire_request.ignore_unsolicited();
        }

        let response = self.wire.try_request(wire_request).await?;
        if is_encrypted_envelope(&response.payload) {
            let plaintext = self.envelope.open(&response.payload)?;
            let message = Message::new(response.service, response.command, plaintext);
            // Pair the outer sealed line with the decrypted command, so a `25/08` reply shows its
            // `7f`/`01`/`02`/`04` tags and length.
            trace::emit(Direction::WatchToHost, &message);
            return Ok(message);
        }
        if request.require_encryption {
            return Err(ChannelError::MissingEncryption);
        }
        Ok(response)
    }

    /// Writes one command without waiting.
    ///
    ///
    /// # Errors
    ///
    /// Every [`ChannelError`]; the channel is closed on failure.
    pub async fn send(
        &mut self,
        service: u8,
        command: u8,
        payload: &[u8],
        encrypted: bool,
    ) -> Result<(), ChannelError> {
        let sealed = if encrypted && self.transactions_encrypted {
            self.envelope.seal(payload)?
        } else {
            payload.to_vec()
        };
        self.wire.send(service, command, &sealed).await
    }

    /// Seals and frames each command on its own, then writes the concatenated frames once.
    ///
    /// Each message is sealed independently, so the envelope counter advances once per message
    /// exactly as a series of [`Self::send`] calls would, and the frames are identical. Use it
    /// when a batch of messages belongs to one watch request (a music upload's `28/06`
    /// sub-packets): the link sees the same bytes in the same order, in one transport write.
    ///
    /// # Errors
    ///
    /// A seal failure before any byte is written, or every [`ChannelError`] the framing write can
    /// produce; the channel is closed on a write failure.
    pub async fn send_batch(
        &mut self,
        messages: &[(u8, u8, &[u8])],
        encrypted: bool,
    ) -> Result<(), ChannelError> {
        // Policy first: sealing advances the envelope counter, so a refused tail must not seal.
        if let Err(error) = self.wire.check_batch(messages) {
            self.wire.close().await;
            return Err(error);
        }
        let seal = encrypted && self.transactions_encrypted;
        let mut sealed: Vec<(u8, u8, Vec<u8>)> = Vec::with_capacity(messages.len());
        for &(service, command, payload) in messages {
            let wire = if seal {
                self.envelope.seal(payload)?
            } else {
                payload.to_vec()
            };
            sealed.push((service, command, wire));
        }
        let view: Vec<(u8, u8, &[u8])> = sealed
            .iter()
            .map(|(service, command, payload)| (*service, *command, payload.as_slice()))
            .collect();
        self.wire.send_batch(&view).await
    }

    /// The next watch message, decrypted when it is an envelope.
    ///
    ///
    /// # Errors
    ///
    /// [`ChannelError::Timeout`] at the end of a burst, plus the framing failures.
    pub async fn read_message(&mut self, timeout: Duration) -> Result<Message, ChannelError> {
        let message = self.wire.read_message(timeout).await?;
        if !is_encrypted_envelope(&message.payload) {
            return Ok(message);
        }
        Ok(match self.envelope.open(&message.payload) {
            Ok(plaintext) => Message::new(message.service, message.command, plaintext),
            Err(_) => message,
        })
    }

    /// Closes the channel.
    pub async fn close(&mut self) {
        self.wire.close().await;
    }
}

impl std::fmt::Debug for EncryptedChannel {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EncryptedChannel")
            .field("cipher", &self.envelope.cipher)
            .field("transactions_encrypted", &self.transactions_encrypted)
            .field("slice_size", &self.wire.slice_size())
            .field("ignored_pushes", &self.wire.ignored_pushes())
            .finish()
    }
}

/// A trace event for one request, without the values.
///
/// Exposed for callers that print the trace themselves; the channel already emits through
/// [`huabridge_proto::trace`].
#[must_use]
pub fn summarize(direction: Direction, message: &Message) -> TraceEvent {
    trace::summarize(direction, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::crypto::random::SeededRandom;
    use huabridge_proto::tlv::{Tlv, TlvField};
    use huabridge_transport::memory::MemoryLink;

    fn link_request() -> Vec<u8> {
        Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04])
    }

    #[tokio::test]
    async fn a_refused_command_never_reaches_the_transport() {
        let (transport, watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Probe);
        let error = channel
            .request(Request::new(0x01, 0x05, &[]))
            .await
            .expect_err("set-time is denied");
        assert!(matches!(
            error,
            ChannelError::Refused {
                service: 0x01,
                command: 0x05,
                ..
            }
        ));
        assert!(channel.is_closed());
        drop(watch);
    }

    #[tokio::test]
    async fn set_time_is_denied_for_every_connecting_intent() {
        for intent in [
            Intent::Probe,
            Intent::Pair,
            Intent::UploadMusic,
            Intent::MusicManage,
        ] {
            let (transport, watch) = MemoryLink::pair();
            let mut channel = Channel::new(transport, Duration::from_secs(1), intent);
            let error = channel
                .request(Request::new(0x01, 0x05, &[]))
                .await
                .expect_err("set-time stays denied");
            assert!(
                matches!(
                    error,
                    ChannelError::Refused {
                        service: 0x01,
                        command: 0x05,
                        ..
                    }
                ),
                "intent {intent:?} allowed set-time"
            );
            drop(watch);
        }
    }

    #[tokio::test]
    async fn a_repeated_request_key_is_refused_after_the_first_success() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
        let payload = link_request();
        let responder = async move {
            let bytes = watch.read().await.expect("request");
            let mut decoder = FrameDecoder::new();
            let messages = decoder.push(&bytes).expect("frame");
            assert_eq!(messages[0].command, 0x01);
            let reply = Message::new(0x01, 0x01, payload.clone());
            for frame in encode_frames(&reply, 244).expect("encode") {
                watch.write(&frame).await.expect("reply");
            }
        };
        let payload = link_request();
        let (response, ()) = tokio::join!(
            channel.request(Request::new(0x01, 0x01, &payload)),
            responder
        );
        let response = response.expect("first request answers");
        assert_eq!(response.command, 0x01);
        assert_eq!(
            channel
                .request(Request::new(0x01, 0x01, &link_request()))
                .await
                .map(|_| ()),
            Err(ChannelError::AmbiguousResponseCorrelation {
                service: 0x01,
                command: 0x01
            })
        );
    }

    #[tokio::test]
    async fn an_ignorable_push_in_the_reply_batch_is_skipped() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
        let responder = async move {
            let _ = watch.read().await.expect("request");
            let mut bytes = Vec::new();
            let wear = Message::new(0x01, 0x3d, vec![0x01, 0x01, 0x00]);
            let reply = Message::new(0x01, 0x01, vec![0x01, 0x01, 0x02]);
            for frame in encode_frames(&wear, 244)
                .expect("wear")
                .into_iter()
                .chain(encode_frames(&reply, 244).expect("reply"))
            {
                bytes.extend_from_slice(&frame);
            }
            watch.write(&bytes).await.expect("batch");
        };
        let payload = link_request();
        let (response, ()) = tokio::join!(
            channel.request(Request::new(0x01, 0x01, &payload)),
            responder
        );
        assert_eq!(response.expect("reply").payload, vec![0x01, 0x01, 0x02]);
    }

    /// Before the session key exists, every asynchronous message is skipped, whatever its
    /// service/command: nothing is parsed, decrypted or answered while the secret key is absent. The Fit 4 sends `37/01`/`37/02` between HiChain steps once
    /// it treats this host as its phone (2026-11-23).
    #[tokio::test]
    async fn asynchronous_messages_before_the_session_key_are_skipped_and_counted() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
        let responder = async move {
            let _ = watch.read().await.expect("request");
            let mut bytes = Vec::new();
            // A DataSync event, a DataSync config push (both sent by the Fit 4 at connect time)
            // and a message no intent lists: all are ignored while no key exists.
            for (service, command) in [(0x37, 0x02), (0x37, 0x01), (0x01, 0x77)] {
                let push = Message::new(service, command, vec![0x7c, 0x01, 0x01]);
                for frame in encode_frames(&push, 244).expect("encode push") {
                    bytes.extend_from_slice(&frame);
                }
            }
            let reply = Message::new(0x01, 0x01, vec![0x01, 0x01, 0x02]);
            for frame in encode_frames(&reply, 244).expect("encode reply") {
                bytes.extend_from_slice(&frame);
            }
            watch.write(&bytes).await.expect("batch");
        };
        let payload = link_request();
        let (response, ()) = tokio::join!(
            channel.request(Request::new(0x01, 0x01, &payload)),
            responder
        );
        assert_eq!(
            response.expect("the awaited reply").payload,
            vec![0x01, 0x01, 0x02]
        );
        assert_eq!(
            channel.ignored_pushes(),
            &[(0x37, 0x02), (0x37, 0x01), (0x01, 0x77)]
        );
        assert!(
            !channel.is_closed(),
            "auth-time pushes never fail the stage"
        );
    }

    /// The skip limit still stops a watch that floods pushes before the key exists.
    #[tokio::test]
    async fn the_skip_limit_applies_before_the_session_key() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
        let responder = async move {
            let _ = watch.read().await.expect("request");
            // Two batches keep each read under `MAX_MESSAGES_PER_READ`, so the per-request skip
            // limit is what stops the channel.
            for _ in 0..2 {
                let mut bytes = Vec::new();
                for _ in 0..40 {
                    for frame in encode_frames(&Message::new(0x37, 0x02, vec![0x00]), 244)
                        .expect("encode push")
                    {
                        bytes.extend_from_slice(&frame);
                    }
                }
                watch.write(&bytes).await.expect("flood batch");
            }
        };
        let payload = link_request();
        let (response, ()) = tokio::join!(
            channel.request(Request::new(0x01, 0x01, &payload)),
            responder
        );
        assert_eq!(
            response.map(|_| ()),
            Err(ChannelError::TooManyUnmatchedMessages)
        );
        assert_eq!(channel.ignored_pushes().len(), MAX_UNMATCHED_MESSAGES);
    }

    /// A frame that does not decode before the key exists is dropped, and the awaited reply still
    /// arrives.
    #[tokio::test]
    async fn an_undecodable_frame_before_the_session_key_does_not_fail_the_stage() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
        let responder = async move {
            let _ = watch.read().await.expect("request");
            // A frame with a bad CRC, then the awaited reply in the next write.
            let mut broken = link_request();
            let last = broken.len() - 1;
            broken[last] ^= 0xff;
            watch.write(&broken).await.expect("broken frame");
            let reply = Message::new(0x01, 0x01, vec![0x01, 0x01, 0x02]);
            let mut bytes = Vec::new();
            for frame in encode_frames(&reply, 244).expect("encode reply") {
                bytes.extend_from_slice(&frame);
            }
            watch.write(&bytes).await.expect("reply");
        };
        let payload = link_request();
        let (response, ()) = tokio::join!(
            channel.request(Request::new(0x01, 0x01, &payload)),
            responder
        );
        assert_eq!(
            response.expect("the awaited reply").payload,
            vec![0x01, 0x01, 0x02]
        );
        assert_eq!(channel.ignored_undecodable(), 1);
        assert!(channel.ignored_pushes().is_empty());
    }

    /// A session with the cipher set, for the rules that only apply after the key exists.
    fn encrypted_pair_channel(transport: MemoryLink) -> EncryptedChannel {
        let wire = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
        EncryptedChannel::new(
            wire,
            vec![0x42_u8; 32],
            0x01,
            0x04,
            0,
            Arc::new(SeededRandom::from_u64(7)),
            Duration::from_secs(1),
        )
        .expect("encrypted channel")
    }

    /// A model whose coordinator returns `isTransactionCrypted() == false` sends post-auth TLVs
    /// clear, even though the session key exists.
    #[tokio::test]
    async fn a_plaintext_transaction_model_sends_and_accepts_clear_payloads() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = encrypted_pair_channel(transport);
        channel.set_transactions_encrypted(false);
        assert!(!channel.transactions_encrypted());

        let responder = async move {
            let bytes = watch.read().await.expect("request");
            let mut decoder = FrameDecoder::new();
            let messages = decoder.push(&bytes).expect("frame");
            assert_eq!((messages[0].service, messages[0].command), (0x01, 0x01));
            assert!(
                !is_encrypted_envelope(&messages[0].payload),
                "the request must be a plaintext TLV"
            );
            assert_eq!(messages[0].payload, Tlv::encode_empty_tags(&[0x01, 0x02]));
            let reply = Message::new(0x01, 0x01, Tlv::encode_empty_tags(&[0x01, 0x02]));
            for frame in encode_frames(&reply, 244).expect("encode") {
                watch.write(&frame).await.expect("reply");
            }
        };
        let payload = Tlv::encode_empty_tags(&[0x01, 0x02]);
        let (response, ()) = tokio::join!(
            channel.request(EncryptedRequest::new(0x01, 0x01, &payload)),
            responder
        );
        let response = response.expect("plaintext reply");
        assert_eq!(response.payload, payload);
    }

    #[tokio::test]
    async fn other_unexpected_messages_stop_the_session_after_the_key_exists() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = encrypted_pair_channel(transport);
        let responder = async move {
            let _ = watch.read().await.expect("request");
            let stray = Message::new(0x01, 0x77, Vec::new());
            for frame in encode_frames(&stray, 244).expect("encode") {
                watch.write(&frame).await.expect("stray");
            }
        };
        let (response, ()) = tokio::join!(
            channel.request(EncryptedRequest::new(0x01, 0x01, &[])),
            responder
        );
        assert_eq!(
            response,
            Err(ChannelError::UnexpectedMessage {
                service: 0x01,
                command: 0x77
            })
        );
        assert!(channel.wire().is_closed());
    }

    /// A link whose peer accepts the write and then ends without answering.
    struct EndingLink;

    impl Transport for EndingLink {
        async fn write(&mut self, _bytes: &[u8]) -> Result<(), TransportError> {
            Ok(())
        }

        async fn read(&mut self) -> Option<Vec<u8>> {
            None
        }

        async fn close(&mut self) {}
    }

    #[tokio::test]
    async fn a_link_that_ends_without_answering_is_a_timeout() {
        let mut channel = Channel::new(EndingLink, Duration::from_millis(50), Intent::Probe);
        let payload = link_request();
        assert_eq!(
            channel
                .request(Request::new(0x01, 0x01, &payload))
                .await
                .map(|_| ()),
            Err(ChannelError::Timeout)
        );
        assert!(channel.is_closed());
    }

    #[tokio::test]
    async fn a_step_that_times_out_keeps_the_channel_open_for_the_next_command() {
        // A short diagnostic step moves on after a timeout; it must not close the link the way
        // an ordinary request does.
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_millis(50), Intent::Pair);
        let payload = link_request();
        assert_eq!(
            channel
                .try_request(Request::new(0x01, 0x02, &payload))
                .await
                .map(|_| ()),
            Err(ChannelError::Timeout)
        );
        assert!(!channel.is_closed(), "a timed-out step leaves the link up");

        // The next command still works (and a late reply to the first is skipped as a push).
        let responder = async move {
            let _ = watch.read().await.expect("second request");
            let reply = Message::new(0x01, 0x37, vec![0x01, 0x01, 0x01]);
            for frame in encode_frames(&reply, 244).expect("encode") {
                watch.write(&frame).await.expect("reply");
            }
        };
        let (response, ()) = tokio::join!(
            channel.try_request(Request::new(0x01, 0x37, &payload)),
            responder
        );
        assert_eq!(response.expect("second reply").command, 0x37);
        assert!(!channel.is_closed());
    }

    #[tokio::test]
    async fn a_write_to_a_closed_link_reports_the_transport_error() {
        let (transport, watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_millis(50), Intent::Probe);
        drop(watch);
        let payload = link_request();
        assert_eq!(
            channel
                .request(Request::new(0x01, 0x01, &payload))
                .await
                .map(|_| ()),
            Err(ChannelError::Transport(TransportError::Closed))
        );
    }

    #[tokio::test]
    async fn a_response_matcher_drops_a_stale_step() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
        let matcher = |message: &Message| Ok(message.payload == [0x01, 0x01, 0x02]);
        let responder = async move {
            let _ = watch.read().await.expect("request");
            let stale = Message::new(0x01, 0x28, vec![0x01, 0x01, 0x01]);
            let reply = Message::new(0x01, 0x28, vec![0x01, 0x01, 0x02]);
            for frame in encode_frames(&stale, 244)
                .expect("stale")
                .into_iter()
                .chain(encode_frames(&reply, 244).expect("reply"))
            {
                watch.write(&frame).await.expect("batch");
            }
        };
        let payload = link_request();
        let (response, ()) = tokio::join!(
            channel.request(Request::new(0x01, 0x28, &payload).with_matcher(&matcher)),
            responder
        );
        assert_eq!(
            response.expect("matched reply").payload,
            vec![0x01, 0x01, 0x02]
        );
    }

    #[tokio::test]
    async fn read_message_drains_a_burst_one_message_at_a_time() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(
            transport,
            Duration::from_secs(1),
            Intent::Fetch(huabridge_proto::policy::Area::Files),
        );
        let responder = tokio::spawn(async move {
            let mut bytes = Vec::new();
            for command in [0x05_u8, 0x05, 0x05] {
                for frame in
                    encode_frames(&Message::new(0x2c, command, vec![command]), 244).expect("encode")
                {
                    bytes.extend_from_slice(&frame);
                }
            }
            watch.write(&bytes).await.expect("burst");
        });
        for _ in 0..3 {
            let message = channel
                .read_message(Duration::from_secs(1))
                .await
                .expect("burst message");
            assert_eq!(message.service, 0x2c);
            assert_eq!(message.payload, vec![0x05]);
        }
        responder.await.expect("responder");
        assert_eq!(
            channel
                .read_message(Duration::from_millis(20))
                .await
                .map(|_| ()),
            Err(ChannelError::Timeout)
        );
    }

    /// The bytes a watch-side DataSync config request carries.
    fn config_request(
        source: &str,
        destination: &str,
        id: i32,
        action: u8,
        data: &[u8],
    ) -> Vec<u8> {
        let item = Tlv::encode(&[
            TlvField::new(0x05, id.to_be_bytes().to_vec()),
            TlvField::new(0x06, vec![action]),
            TlvField::new(0x07, data.to_vec()),
        ]);
        Tlv::encode(&[
            TlvField::new(0x01, source.as_bytes().to_vec()),
            TlvField::new(0x02, destination.as_bytes().to_vec()),
            TlvField::new(0x83, Tlv::encode(&[TlvField::new(0x84, item)])),
        ])
    }

    /// A sealed DataSync batch and the cipher that seals it.
    fn sealed_batch(key: &[u8], messages: &[Message]) -> Vec<u8> {
        let mut cipher = EnvelopeCipher::new(key.to_vec(), 0x01, 0x04, 0).expect("cipher");
        let mut bytes = Vec::new();
        for message in messages {
            let sealed = cipher
                .seal(&message.payload, &SeededRandom::from_u64(11))
                .expect("seal");
            for frame in encode_frames(&Message::new(message.service, message.command, sealed), 244)
                .expect("encode")
            {
                bytes.extend_from_slice(&frame);
            }
        }
        bytes
    }

    fn encrypted_device_channel(transport: MemoryLink) -> (EncryptedChannel, Vec<u8>) {
        let key = vec![0x42_u8; 32];
        let mut wire = Channel::new(
            transport,
            Duration::from_secs(1),
            Intent::Fetch(huabridge_proto::policy::Area::Device),
        );
        wire.set_ignores_unhandled_pushes(true);
        let channel = EncryptedChannel::new(
            wire,
            key.clone(),
            0x01,
            0x04,
            0,
            Arc::new(SeededRandom::from_u64(7)),
            Duration::from_secs(1),
        )
        .expect("encrypted channel");
        (channel, key)
    }

    #[tokio::test]
    async fn an_undecryptable_datasync_push_is_skipped_after_the_key_exists() {
        let (transport, mut watch) = MemoryLink::pair();
        let (mut channel, key) = encrypted_device_channel(transport);
        let responder = async move {
            let _ = watch.read().await.expect("host request");
            // Sealed with another key, so the session cipher fails to open it.
            let foreign = {
                let mut cipher =
                    EnvelopeCipher::new(vec![0x24_u8; 32], 0x01, 0x04, 0).expect("foreign cipher");
                cipher
                    .seal(
                        &config_request("example.source", "example.sink", 900_000_001, 2, &[]),
                        &SeededRandom::from_u64(3),
                    )
                    .expect("seal foreign push")
            };
            let mut bytes = Vec::new();
            for frame in encode_frames(&Message::new(0x37, 0x01, foreign), 244).expect("encode") {
                bytes.extend_from_slice(&frame);
            }
            // The awaited reply, sealed with the session key.
            let mut cipher = EnvelopeCipher::new(key, 0x01, 0x04, 0).expect("session cipher");
            let sealed = cipher
                .seal(&[0x03, 0x01, 0xaa], &SeededRandom::from_u64(11))
                .expect("seal reply");
            for frame in encode_frames(&Message::new(0x01, 0x07, sealed), 244).expect("encode") {
                bytes.extend_from_slice(&frame);
            }
            watch.write(&bytes).await.expect("batch");
        };
        let (response, ()) = tokio::join!(
            channel.request(EncryptedRequest::new(0x01, 0x07, &[])),
            responder
        );
        assert_eq!(
            response.expect("the awaited reply").payload,
            vec![0x03, 0x01, 0xaa]
        );
        assert!(!channel.wire().is_closed(), "the push is never fatal");
        // The push was skipped, not answered: no `37/01` reply reached the watch.
        assert_eq!(channel.wire().datasync_request_copies(), Vec::<u32>::new());
    }

    /// A config push is decoded and counted for the trace, but the host never answers it.
    #[tokio::test]
    async fn a_datasync_config_request_is_traced_but_not_answered() {
        let (transport, mut watch) = MemoryLink::pair();
        let (mut channel, key) = encrypted_device_channel(transport);

        let responder = async move {
            let _request = watch.read().await.expect("host request");
            let request = Message::new(
                0x37,
                0x01,
                config_request("example.source", "example.sink", 900_000_001, 2, &[]),
            );
            let reply = Message::new(0x01, 0x07, vec![0x03, 0x01, 0xaa]);
            watch
                .write(&sealed_batch(&key, &[request, reply]))
                .await
                .expect("batch");
            assert!(
                tokio::time::timeout(Duration::from_millis(50), watch.read())
                    .await
                    .is_err(),
                "the host must not answer 37/01"
            );
        };
        let (response, ()) = tokio::join!(
            channel.request(EncryptedRequest::new(0x01, 0x07, &[])),
            responder
        );
        assert_eq!(
            response.expect("the awaited reply").payload,
            vec![0x03, 0x01, 0xaa]
        );
        // Decoding and counting still happen: the trace is read-only.
        assert_eq!(channel.wire().datasync_request_copies(), vec![1]);
    }

    /// Collects the exact buffers one channel writes, without a peer.
    struct CaptureTransport {
        writes: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        fail_after: Option<usize>,
    }

    impl CaptureTransport {
        fn new(writes: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>) -> Self {
            Self {
                writes,
                fail_after: None,
            }
        }

        fn failing(writes: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>, after: usize) -> Self {
            Self {
                writes,
                fail_after: Some(after),
            }
        }
    }

    impl Transport for CaptureTransport {
        async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
            self.writes
                .lock()
                .expect("capture lock")
                .push(bytes.to_vec());
            if let Some(after) = self.fail_after
                && self.writes.lock().expect("capture lock").len() > after
            {
                return Err(TransportError::Closed);
            }
            Ok(())
        }

        async fn read(&mut self) -> Option<Vec<u8>> {
            None
        }

        async fn close(&mut self) {}
    }

    fn flattened(writes: &[Vec<u8>]) -> Vec<u8> {
        writes.iter().flatten().copied().collect()
    }

    /// The batch writes exactly the bytes one `send` per message would, in one transport write.
    #[tokio::test]
    async fn a_batch_writes_the_same_bytes_as_sequential_sends_in_one_write() {
        let messages: Vec<(u8, u8, Vec<u8>)> = vec![
            (0x28, 0x06, vec![0x01, 0x00, 0xaa]),
            (0x28, 0x06, vec![0x01, 0x01, 0xbb, 0xcc]),
            (0x28, 0x06, vec![0x01, 0x02]),
        ];

        let sequential = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut channel = Channel::new(
            CaptureTransport::new(sequential.clone()),
            Duration::from_secs(1),
            Intent::UploadMusic,
        );
        for (service, command, payload) in &messages {
            channel
                .send(*service, *command, payload)
                .await
                .expect("send");
        }
        let sequential_writes = sequential.lock().expect("capture lock").clone();

        let batched = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut channel = Channel::new(
            CaptureTransport::new(batched.clone()),
            Duration::from_secs(1),
            Intent::UploadMusic,
        );
        let view: Vec<(u8, u8, &[u8])> = messages
            .iter()
            .map(|(service, command, payload)| (*service, *command, payload.as_slice()))
            .collect();
        channel.send_batch(&view).await.expect("batch");
        let batched_writes = batched.lock().expect("capture lock").clone();

        assert_eq!(sequential_writes.len(), 3, "one write per command");
        assert_eq!(batched_writes.len(), 1, "one write for the whole batch");
        assert_eq!(
            flattened(&sequential_writes),
            flattened(&batched_writes),
            "the link sees the same frames in the same order"
        );
    }

    /// Every message is policy-checked before the first byte: a refused tail writes nothing.
    #[tokio::test]
    async fn a_refused_message_in_a_batch_writes_nothing() {
        let writes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut channel = Channel::new(
            CaptureTransport::new(writes.clone()),
            Duration::from_secs(1),
            Intent::UploadMusic,
        );
        let payload = [0x01_u8, 0x00];
        let error = channel
            .send_batch(&[(0x28, 0x06, &payload), (0x01, 0x05, &[])])
            .await
            .expect_err("set-time is denied");
        assert!(matches!(
            error,
            ChannelError::Refused {
                service: 0x01,
                command: 0x05,
                ..
            }
        ));
        assert!(
            writes.lock().expect("capture lock").is_empty(),
            "no prefix of a refused batch reaches the link"
        );
        assert!(channel.is_closed());
    }

    /// A failed batch write closes the channel, so the next send cannot continue it.
    #[tokio::test]
    async fn a_failed_batch_closes_the_channel() {
        let writes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut channel = Channel::new(
            CaptureTransport::failing(writes.clone(), 0),
            Duration::from_secs(1),
            Intent::UploadMusic,
        );
        let error = channel
            .send_batch(&[(0x28, 0x06, &[0x01, 0x00])])
            .await
            .expect_err("the write failed");
        assert!(matches!(error, ChannelError::Transport(_)));
        assert!(channel.is_closed());
        let later = channel.send(0x28, 0x06, &[0x01, 0x01]).await;
        assert!(matches!(later, Err(ChannelError::Closed)));
        assert_eq!(writes.lock().expect("capture lock").len(), 1);
    }

    /// The encrypted batch seals each payload independently, with the same wire bytes and order.
    #[tokio::test]
    async fn an_encrypted_batch_matches_sequential_encrypted_sends() {
        let messages: Vec<(u8, u8, Vec<u8>)> = vec![
            (0x28, 0x06, vec![0x01, 0x00, 0x11, 0x12]),
            (0x28, 0x06, vec![0x01, 0x01, 0x21]),
            (0x28, 0x06, vec![0x01, 0x02, 0x31, 0x32, 0x33]),
        ];

        let sequential = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let wire = Channel::new(
            CaptureTransport::new(sequential.clone()),
            Duration::from_secs(1),
            Intent::UploadMusic,
        );
        let mut channel = EncryptedChannel::new(
            wire,
            vec![0x42_u8; 32],
            0x01,
            0x04,
            0,
            Arc::new(SeededRandom::from_u64(7)),
            Duration::from_secs(1),
        )
        .expect("encrypted channel");
        for (service, command, payload) in &messages {
            channel
                .send(*service, *command, payload, true)
                .await
                .expect("send");
        }
        let sequential_writes = sequential.lock().expect("capture lock").clone();

        let batched = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let wire = Channel::new(
            CaptureTransport::new(batched.clone()),
            Duration::from_secs(1),
            Intent::UploadMusic,
        );
        let mut channel = EncryptedChannel::new(
            wire,
            vec![0x42_u8; 32],
            0x01,
            0x04,
            0,
            Arc::new(SeededRandom::from_u64(7)),
            Duration::from_secs(1),
        )
        .expect("encrypted channel");
        let view: Vec<(u8, u8, &[u8])> = messages
            .iter()
            .map(|(service, command, payload)| (*service, *command, payload.as_slice()))
            .collect();
        channel.send_batch(&view, true).await.expect("batch");
        let batched_writes = batched.lock().expect("capture lock").clone();

        assert_eq!(sequential_writes.len(), 3);
        assert_eq!(batched_writes.len(), 1);
        assert_eq!(
            flattened(&sequential_writes),
            flattened(&batched_writes),
            "seal counter, frames and order are unchanged"
        );
    }

    /// A refused tail is caught before sealing, so the envelope counter does not move.
    #[tokio::test]
    async fn a_refused_encrypted_batch_seals_nothing_and_keeps_the_counter() {
        let writes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let wire = Channel::new(
            CaptureTransport::new(writes.clone()),
            Duration::from_secs(1),
            Intent::UploadMusic,
        );
        let mut channel = EncryptedChannel::new(
            wire,
            vec![0x42_u8; 32],
            0x01,
            0x04,
            0,
            Arc::new(SeededRandom::from_u64(7)),
            Duration::from_secs(1),
        )
        .expect("encrypted channel");
        let before = channel.counter();
        let payload = [0x01_u8, 0x00, 0xaa];
        let error = channel
            .send_batch(&[(0x28, 0x06, &payload), (0x01, 0x05, &[])], true)
            .await
            .expect_err("set-time is denied");
        assert!(matches!(error, ChannelError::Refused { .. }));
        assert_eq!(channel.counter(), before, "nothing was sealed");
        assert!(writes.lock().expect("capture lock").is_empty());
        assert!(channel.wire().is_closed());
    }

    #[test]
    fn tlv_link_request_shape_is_unchanged() {
        assert_eq!(
            link_request(),
            vec![0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00]
        );
        let message = Message::new(0x01, 0x01, link_request());
        assert_eq!(
            Tlv::parse(&message.payload).expect("tlv").fields()[0],
            TlvField::new(0x01, Vec::new())
        );
    }
}
