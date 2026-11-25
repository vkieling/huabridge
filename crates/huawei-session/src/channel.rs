//! Byte-framed request/response channel and the transaction-envelope layer above it.
//!
//! Port of `HuaweiCommandSession` and `HuaweiEncryptedCommandSession`
//! (`macos/Sources/HuaweiWatchCore/HuaweiCommandSession.swift`,
//! `HuaweiEncryptedCommandSession.swift`) plus the data-channel decryption rule of
//! `HuaweiDataChannel` (`HuaweiDataChannel.swift`). The channel depends only on the
//! [`Transport`] trait, so the simulator, the Swift helper and a real RFCOMM link all behave the
//! same way.
//!
//! Safety rules carried over from Swift:
//!
//! - One request at a time; a repeated service/command (plus correlation id, when given) is
//!   refused unless [`Channel::set_allows_repeated_requests`] was turned on, because the wire has
//!   no request correlation of its own.
//! - [`huawei_proto::policy::is_allowed`] is checked before the first byte of every outgoing
//!   command. A refused command never reaches the transport. [`Channel::set_experiment`] adds the
//!   rows of the user-approved experiments on top of the allow-list (the post-auth configure step and
//!   the main-device declaration, `docs/fit4-connection-flow.md`).
//! - [`huawei_proto::policy::IGNORABLE_UNSOLICITED`] is always skipped, per-request
//!   `ignore_unsolicited` skips other pushes, and any other unexpected message stops the session.
//! - A main-device experiment session answers a watch-initiated `01/10` phone-info request from
//!   inside a wait ([`Channel::answer_watch_request`]); the answer is never the reply the caller
//!   awaits, and it works for [`Channel::request`] and [`Channel::read_message`] alike. The
//!   Gadgetbridge-init experiment carries the same declaration, so it answers and skips the same
//!   messages.
//! - [`Channel::try_request`] and [`EncryptedChannel::try_request`] are the experiments' variant
//!   of a request: a failure (a step timeout in particular) does not close the channel, because
//!   Gadgetbridge's init chain moves on after `initTimeout` and keeps the link up.
//! - Every watch-initiated `37/01` DataSync config request is decoded and traced (package names,
//!   config ids, actions and data lengths only). With the user-approved
//!   [`policy::Experiment::DATASYNC_REPLY`] experiment the same hook answers it, as Gadgetbridge
//!   does for its feature-manager package or with the generic success acknowledgement
//!   (`docs/fit4-connection-flow.md`, "DataSync config reply experiment").

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use thiserror::Error;
use tokio::time::{Instant, timeout_at};

use huawei_proto::ProtoError;
use huawei_proto::codec::device as device_codec;
use huawei_proto::crypto::envelope::{EnvelopeCipher, EnvelopeError, is_encrypted_envelope};
use huawei_proto::crypto::random::SecureRandom;
use huawei_proto::frame::{FrameDecoder, encode as encode_frames};
use huawei_proto::message::Message;
use huawei_proto::policy::{self, DataSyncReply, Direction, Intent};
use huawei_proto::trace::{self, TraceEvent};
use huawei_transport::{DynTransport, Transport, TransportError, boxed};

/// Slice size before `01/01` negotiates the watch's own value.
///
/// Port of the `sliceSize` default of `HuaweiCommandSession.init` (244, the Swift CLI's default).
pub const DEFAULT_SLICE_SIZE: u16 = 244;

/// Decoded messages one read may deliver before the session stops.
///
/// Port of the `messages.count <= 64` guard in `HuaweiCommandSession.request`.
pub const MAX_MESSAGES_PER_READ: usize = 64;

/// Unmatched messages one request may skip before the session stops.
///
/// Port of the `discardedStaleResponses <= 64` guard in `HuaweiCommandSession.request`.
pub const MAX_UNMATCHED_MESSAGES: usize = 64;

/// The channel failed; the session is closed and unusable afterwards.
///
/// Port of `HuaweiCommandSessionError` (`HuaweiCommandSession.swift`) with the transport and frame
/// errors the Rust boundary adds.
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
/// Port of the `responseMatcher` closure of `HuaweiCommandSession.request`. HiChain uses it to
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
/// Port of the argument list of `HuaweiCommandSession.request`; the builder keeps the call sites
/// readable and the channel free of a seven-argument function.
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
    /// Port of the `ignoreUnsolicited` argument of `HuaweiCommandSession.request`.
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
/// Port of `HuaweiCommandSession`. The transport is owned; dropping the channel drops it.
pub struct Channel {
    transport: DynTransport,
    decoder: FrameDecoder,
    ready: VecDeque<Message>,
    slice_size: u16,
    timeout: Duration,
    policy_intent: Intent,
    experiment: policy::Experiment,
    datasync_reply: DataSyncReply,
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
    /// Whether the model seals post-authentication payloads (Gadgetbridge
    /// `areTransactionsCrypted`). Set by [`EncryptedChannel::set_transactions_encrypted`].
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
            experiment: policy::Experiment::OFF,
            datasync_reply: DataSyncReply::Off,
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
    /// Port of `HuaweiSupportProvider.setParamsProvider`'s `transactionsCrypted` decision:
    /// `HuaweiCoordinator.isTransactionCrypted()` unless the user forces the other value. The
    /// channel's own watch-request answers (`01/10`, `37/01`) follow the same switch.
    pub fn set_transactions_encrypted(&mut self, encrypted: bool) {
        self.transactions_encrypted = encrypted;
    }

    /// Whether post-authentication payloads are sealed.
    #[must_use]
    pub const fn transactions_encrypted(&self) -> bool {
        self.transactions_encrypted
    }

    /// Grants (or revokes) the rows of a user-approved experiment.
    ///
    /// [`policy::Experiment::OFF`] is the default and leaves the intent's allow-list and the
    /// deny-list in charge. See `docs/fit4-connection-flow.md`, "Post-auth configure experiment"
    /// and "Main-device declaration (experiment, user-approved 2026-11-23)".
    pub fn set_experiment(&mut self, experiment: policy::Experiment) {
        self.experiment = experiment;
    }

    /// The experiment this channel was opened with.
    #[must_use]
    pub fn experiment(&self) -> policy::Experiment {
        self.experiment
    }

    /// Selects the reply the DataSync experiment sends to a watch `37/01`.
    ///
    /// [`DataSyncReply::Off`] is the default and keeps every copy an ignorable push. The mode is
    /// set once per connection by [`crate::connect::connect_with`] from
    /// `HUAWEI_FIT_EXPERIMENT_DATASYNC_REPLY`; it only has an effect together with
    /// [`policy::Experiment::DATASYNC_REPLY`].
    pub fn set_datasync_reply(&mut self, reply: DataSyncReply) {
        self.datasync_reply = reply;
    }

    /// The DataSync reply mode this channel was opened with.
    #[must_use]
    pub const fn datasync_reply(&self) -> DataSyncReply {
        self.datasync_reply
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

    /// Gives the channel the session cipher, so it can answer watch-initiated requests.
    ///
    /// Called by [`EncryptedChannel::new`]; without it the hook in
    /// [`Self::answer_watch_request`] stays inert.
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
    /// Port of `HuaweiCommandSession.setSliceSize`.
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
    /// Port of `HuaweiCommandSession.allowsRepeatedRequests`; pairing keeps the strict default.
    pub fn set_allows_repeated_requests(&mut self, allows: bool) {
        self.allows_repeated_requests = allows;
    }

    /// Skips unmatched pushes instead of stopping, as read-only sessions need.
    ///
    /// Port of `HuaweiCommandSession.ignoresUnhandledPushes`.
    pub fn set_ignores_unhandled_pushes(&mut self, ignores: bool) {
        self.ignores_unhandled_pushes = ignores;
    }

    /// Sends one request and waits for its reply.
    ///
    /// Port of `HuaweiCommandSession.request`.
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
    /// The user-approved experiments that mirror Gadgetbridge's init queue need a step that can
    /// time out and let the connection continue: Gadgetbridge's chain moves on after its 2 s
    /// `initTimeout` (`HuaweiSupportProvider.java:256`) instead of dropping the link. A transport
    /// or frame error is returned as-is; the next command then fails on its own if the link is
    /// really gone.
    ///
    /// # Errors
    ///
    /// Every [`ChannelError`] the request can produce; the channel stays open.
    pub async fn try_request(&mut self, request: Request<'_>) -> Result<Message, ChannelError> {
        self.request_inner(request).await
    }

    /// Writes one command without waiting for a reply.
    ///
    /// Port of `HuaweiCommandSession.send`; the file downloader's "reply" is a burst of
    /// watch-initiated pushes read with [`Self::read_message`].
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

    /// Reads the next decoded message, including watch-initiated pushes.
    ///
    /// Port of `HuaweiCommandSession.readMessage(until:)`. A deadline is a timeout, not a close,
    /// so the caller can treat silence as the end of a burst. Watch-initiated requests the
    /// session answers itself ([`Self::answer_watch_request`]) never surface here.
    ///
    /// # Errors
    ///
    /// [`ChannelError::Timeout`], [`ChannelError::Closed`], a frame or transport failure.
    pub async fn read_message(&mut self, timeout: Duration) -> Result<Message, ChannelError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(message) = self.ready.pop_front() {
                if self.answer_watch_request(&message, deadline).await? {
                    continue;
                }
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

    /// Answers a watch-initiated request the session must handle while it waits.
    ///
    /// Two watch-initiated requests have a reply:
    ///
    /// - `37/01` DataSync `ConfigCommand`. It is always decoded and, under `HUAWEI_FIT_TRACE=1`,
    ///   traced (packages, ids, actions and data length only). With
    ///   [`policy::Experiment::DATASYNC_REPLY`] the hook answers it — Gadgetbridge's feature answer
    ///   for a `featureManager` action-2 request, or the generic acknowledgement in `ack` mode
    ///   (`docs/fit4-connection-flow.md`, "DataSync config reply experiment").
    /// - `01/10` `DeviceConfig.PhoneInfo`, port of `AsynchronousResponse.handlePhoneInfo`
    ///   (`AsynchronousResponse.java:429-447`) and `GetPhoneInfoRequest`
    ///   (`requests/GetPhoneInfoRequest.java`), which is what Gadgetbridge does when the watch
    ///   starts treating it as the phone after the main-device declaration. Only the approved
    ///   [`policy::Experiment::MAIN_DEVICE`] session answers: with the switch off the message
    ///   follows the old path (skipped in a read session, skipped by the upload loop, unexpected
    ///   otherwise), exactly as before.
    ///
    /// An ack (`7f = 0x000186A0` alone) needs no reply. Any other `01/10` is answered with one TLV
    /// per requested tag, sealed with the session cipher and written before the caller resumes
    /// waiting: a reply to the watch is never the reply the caller awaits. The tag count is the
    /// only thing logged.
    async fn answer_watch_request(
        &mut self,
        message: &Message,
        deadline: Instant,
    ) -> Result<bool, ChannelError> {
        if message.service == device_codec::DATASYNC_SERVICE
            && message.command == device_codec::DATASYNC_CONFIG_COMMAND
        {
            return self.handle_datasync_config(message, deadline).await;
        }
        if !(self.experiment.contains(policy::Experiment::MAIN_DEVICE)
            || self.experiment.contains(policy::Experiment::GB_INIT))
            || message.service != device_codec::SERVICE
            || message.command != device_codec::PHONE_INFO_COMMAND
        {
            return Ok(false);
        }
        let Some(envelope) = self.envelope.as_ref() else {
            return Ok(false);
        };
        let payload = if is_encrypted_envelope(&message.payload) {
            match envelope.open(&message.payload) {
                Ok(payload) => payload,
                Err(error) => {
                    // A push the session cipher cannot open is not a reply. Gadgetbridge logs the
                    // parse failure and drops the packet without ending the connection
                    // (`AsynchronousResponse.handleResponse`), so the message falls through to the
                    // ordinary push path instead of failing the stage.
                    tracing::debug!(
                        service = message.service,
                        command = message.command,
                        %error,
                        "skipped an undecryptable push"
                    );
                    return Ok(false);
                }
            }
        } else {
            message.payload.clone()
        };
        let tags = match device_codec::parse_phone_info_request(&payload) {
            Ok(device_codec::PhoneInfoRequest::Ack) => {
                tracing::debug!("phone-info ack (no reply)");
                return Ok(true);
            }
            Ok(device_codec::PhoneInfoRequest::Tags(tags)) => tags,
            // Not the documented shape: leave it to the normal push handling.
            Err(_) => return Ok(false),
        };

        self.check_allowed(device_codec::SERVICE, device_codec::PHONE_INFO_COMMAND)?;
        let plaintext = device_codec::phone_info_reply_payload(&tags);
        let sealed = if self.transactions_encrypted {
            envelope.seal(&plaintext)?
        } else {
            plaintext
        };
        let reply = Message::new(
            device_codec::SERVICE,
            device_codec::PHONE_INFO_COMMAND,
            sealed,
        );
        let frames = encode_frames(&reply, self.slice_size)?;
        trace::emit(Direction::HostToWatch, &reply);
        for frame in frames {
            self.write_frame(&frame, deadline).await?;
        }
        tracing::debug!(tags = tags.len(), "phone-info answered");
        Ok(true)
    }

    /// Decodes, traces and, in the approved experiment, answers a watch `37/01` config request.
    ///
    /// Port of `AsynchronousResponse.handleDataSyncCommands`
    /// (`AsynchronousResponse.java:808-821`) and
    /// `HuaweiDataSyncManager.handleConfigCommandResponse`
    /// (`HuaweiDataSyncManager.java:55-61`), which route a config command by source package.
    /// Gadgetbridge's only answering callback is `HuaweiDataSyncFeatureManager.onConfigCommand`
    /// (`datasync/HuaweiDataSyncFeatureManager.java:238-250`), and only for action `2`; every other
    /// callback records state and sends nothing, and an unregistered package gets no answer at all.
    ///
    /// The trace is read-only and runs with the experiment off: one debug line per item with the
    /// masked packages, the config id, the action, the data length and the copy count. The data
    /// bytes are never decoded into a printable value. The reply, when enabled, is sealed with the
    /// session cipher and written before the caller resumes waiting; it never counts as the reply
    /// the caller awaits.
    async fn handle_datasync_config(
        &mut self,
        message: &Message,
        deadline: Instant,
    ) -> Result<bool, ChannelError> {
        let Some(envelope) = self.envelope.clone() else {
            return Ok(false);
        };
        let payload = if is_encrypted_envelope(&message.payload) {
            match envelope.open(&message.payload) {
                Ok(payload) => payload,
                Err(error) => {
                    // Same rule as the phone-info hook: an undecryptable push is dropped and
                    // logged, never fatal. This is the `37/01` the watch sends before the host has
                    // a key the watch agrees with (2026-11-23).
                    tracing::debug!(
                        service = message.service,
                        command = message.command,
                        %error,
                        "skipped an undecryptable push"
                    );
                    return Ok(false);
                }
            }
        } else {
            message.payload.clone()
        };
        let Ok(config) = device_codec::parse_datasync_config(&payload) else {
            return Ok(false);
        };

        let copy = self.count_datasync_request(&config);
        if trace::enabled() {
            for line in config.trace_lines(copy) {
                tracing::debug!("{line}");
            }
        }
        if self.datasync_reply.is_off()
            || !self.experiment.contains(policy::Experiment::DATASYNC_REPLY)
        {
            // The mode alone grants nothing; the approved experiment row must be on too.
            return Ok(false);
        }
        let feature = config.is_feature_request();
        let reply_payload = if feature {
            // Gadgetbridge's only answering case, byte for byte.
            device_codec::datasync_feature_reply_payload()
        } else if self.datasync_reply == DataSyncReply::Ack {
            device_codec::datasync_config_ack_payload(&config)
        } else {
            // Gadgetbridge answers no package it has no callback for.
            return Ok(false);
        };

        self.check_allowed(
            device_codec::DATASYNC_SERVICE,
            device_codec::DATASYNC_CONFIG_COMMAND,
        )?;
        let sealed = if self.transactions_encrypted {
            envelope.seal(&reply_payload)?
        } else {
            reply_payload
        };
        let reply = Message::new(
            device_codec::DATASYNC_SERVICE,
            device_codec::DATASYNC_CONFIG_COMMAND,
            sealed,
        );
        let frames = encode_frames(&reply, self.slice_size)?;
        trace::emit(Direction::HostToWatch, &reply);
        for frame in frames {
            self.write_frame(&frame, deadline).await?;
        }
        tracing::debug!(
            src = %config.masked_source(),
            action = config.first_action().map_or_else(|| "-".to_owned(), |action| action.to_string()),
            mode = self.datasync_reply.name(),
            "datasync config answered"
        );
        Ok(true)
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
                // push the host has no key for yet. Gadgetbridge logs the parse failure, drops the
                // packet and keeps the connection (`ResponseManager.handleData`), so the stage must
                // not fail here. The reassembly state cannot be trusted after a bad frame, so it is
                // dropped like Gadgetbridge's per-channel buffer.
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
                    // Gadgetbridge ignores **every** asynchronous message until the secret key is
                    // set (`AsynchronousResponse.handleResponse`: "Ignore messages if the key isn't
                    // set yet"); it does not parse, decrypt or answer them during the handshake.
                    // The Fit 4 interleaves DataSync `37/01`/`37/02` pushes between HiChain steps
                    // once it treats this host as its phone (2026-11-23).
                    count_unmatched(&mut unmatched)?;
                    self.record_ignored_push(message.service, message.command);
                    continue;
                }
                if !expected {
                    // A watch-initiated request this session answers itself never counts as the
                    // awaited reply.
                    if self.answer_watch_request(&message, deadline).await? {
                        continue;
                    }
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
    /// The always-ignorable list is [`policy::IGNORABLE_UNSOLICITED`]. A main-device session also
    /// skips the two messages the 2026-11-23 live run saw follow `01/3e`: a late `01/3e` reply
    /// (the declaration is fire-and-forget) and the DataSync event push `37/02`, which Gadgetbridge
    /// only routes to its callbacks (`AsynchronousResponse.java:816-821`). The Gadgetbridge-init
    /// experiment sends the same declaration, so it skips them too.
    fn is_ignorable(&self, message: &Message) -> bool {
        let declared = self.experiment.contains(policy::Experiment::MAIN_DEVICE)
            || self.experiment.contains(policy::Experiment::GB_INIT);
        policy::IGNORABLE_UNSOLICITED.contains(&[message.service, message.command])
            || (declared
                && matches!(
                    (message.service, message.command),
                    (
                        device_codec::SERVICE,
                        device_codec::SET_UP_DEVICE_STATUS_COMMAND
                    ) | (0x37, 0x02)
                ))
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
        if policy::is_allowed_with(
            self.policy_intent,
            service,
            command,
            Direction::HostToWatch,
            self.experiment,
        ) {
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
        match timeout_at(deadline, self.transport.write(frame)).await {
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
/// Port of the `discardedStaleResponses` guard in `HuaweiCommandSession.request`.
fn count_unmatched(unmatched: &mut usize) -> Result<(), ChannelError> {
    *unmatched += 1;
    if *unmatched > MAX_UNMATCHED_MESSAGES {
        return Err(ChannelError::TooManyUnmatchedMessages);
    }
    Ok(())
}

/// One request over the transaction-envelope channel.
///
/// Port of the argument list of `HuaweiDataChannel.request`.
#[derive(Clone)]
pub struct EncryptedRequest<'a> {
    service: u8,
    command: u8,
    payload: &'a [u8],
    encrypted: bool,
    force_encryption: bool,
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
    #[must_use]
    pub fn new(service: u8, command: u8, payload: &'a [u8]) -> Self {
        Self {
            service,
            command,
            payload,
            encrypted: true,
            force_encryption: false,
            require_encryption: false,
            correlation_id: None,
            matcher: None,
            decrypted_matcher: None,
            overall_deadline: None,
            timeout: None,
            ignore_unsolicited: false,
        }
    }

    /// Sends the payload as-is (the handshake stays clear).
    #[must_use]
    pub fn plaintext(mut self) -> Self {
        self.encrypted = false;
        self.force_encryption = false;
        self
    }

    /// Seals this request even when the model normally uses plaintext transactions.
    ///
    /// Used by the `device_reads_must_be_encrypted` quirk: the Fit 4 refuses a plaintext `01/07`
    /// or `01/08` regardless of its transaction setting.
    #[must_use]
    pub fn force_encryption(mut self) -> Self {
        self.encrypted = true;
        self.force_encryption = true;
        self
    }

    /// True when the payload will be sealed in the transaction envelope.
    #[cfg(test)]
    #[must_use]
    pub(crate) const fn is_encrypted(&self) -> bool {
        self.encrypted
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
            .field("encrypted", &self.encrypted)
            .field("force_encryption", &self.force_encryption)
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
/// Port of `HuaweiEncryptedCommandSession` and the request/read halves of `HuaweiDataChannel`.
/// A reply is decrypted whenever it carries the `7c 01 01` marker, even when the request was
/// plaintext, as Gadgetbridge does.
pub struct EncryptedChannel {
    wire: Channel,
    envelope: SharedEnvelope,
    request_timeout: Duration,
    /// Whether post-authentication payloads are sealed (Gadgetbridge `areTransactionsCrypted`).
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
    /// Port of `HuaweiSupportProvider`'s `paramsProvider.setTransactionsCrypted(...)`: the
    /// coordinator's `isTransactionCrypted()` decides whether post-authentication payloads are
    /// sealed. A plaintext model still keeps the session key and the envelope layer for the
    /// forced-device-read quirk and for decrypting a sealed push, exactly like Gadgetbridge keeps
    /// its secret key while skipping `HuaweiTLV.encrypt`.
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
    /// Port of `HuaweiDataChannel.request` and `HuaweiEncryptedCommandSession.request`.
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
    /// Port of the same `HuaweiDataChannel.request` as [`Self::request`]; the experiments that
    /// mirror Gadgetbridge's init queue use it so a step that times out leaves the connection
    /// usable, exactly as Gadgetbridge's chain does after `initTimeout`
    /// (`docs/fit4-connection-flow.md`, "Gadgetbridge init queue experiment").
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
        let seal = request.encrypted && (self.transactions_encrypted || request.force_encryption);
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
    /// Port of `HuaweiDataChannel.send`.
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

    /// The next watch message, decrypted when it is an envelope.
    ///
    /// Port of `HuaweiDataChannel.readMessage`: an envelope that fails to open is returned as
    /// received rather than ending the burst.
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
/// [`huawei_proto::trace`].
#[must_use]
pub fn summarize(direction: Direction, message: &Message) -> TraceEvent {
    trace::summarize(direction, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use huawei_proto::crypto::random::SeededRandom;
    use huawei_proto::tlv::{Tlv, TlvField};
    use huawei_transport::memory::MemoryLink;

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
    async fn the_configure_experiment_lets_set_time_reach_the_transport() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Probe);
        assert_eq!(channel.experiment(), policy::Experiment::OFF);
        channel.set_experiment(policy::Experiment::CONFIGURE);
        assert_eq!(channel.experiment(), policy::Experiment::CONFIGURE);

        let responder = async move {
            let bytes = watch.read().await.expect("set-time reaches the wire");
            let mut decoder = FrameDecoder::new();
            let messages = decoder.push(&bytes).expect("frame");
            assert_eq!((messages[0].service, messages[0].command), (0x01, 0x05));
            let reply = Message::new(
                0x01,
                0x05,
                Tlv::encode(&[TlvField::new(0x01, 1_700_000_000_i32.to_be_bytes())]),
            );
            for frame in encode_frames(&reply, 244).expect("encode") {
                watch.write(&frame).await.expect("reply");
            }
        };
        let (response, ()) =
            tokio::join!(channel.request(Request::new(0x01, 0x05, &[])), responder);
        assert_eq!(response.expect("reply").command, 0x05);
    }

    #[tokio::test]
    async fn without_the_experiment_the_same_command_is_still_denied() {
        for intent in [
            Intent::Probe,
            Intent::Pair,
            Intent::UploadMusic,
            Intent::MusicManage,
        ] {
            let (transport, watch) = MemoryLink::pair();
            let mut channel = Channel::new(transport, Duration::from_secs(1), intent);
            channel.set_experiment(policy::Experiment::OFF);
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
                "intent {intent:?} allowed set-time with the experiment off"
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
    /// service/command: Gadgetbridge's `AsynchronousResponse.handleResponse` returns immediately
    /// while `getSecretKey()` is null. The Fit 4 sends `37/01`/`37/02` between HiChain steps once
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

    /// A frame that does not decode before the key exists is dropped like Gadgetbridge drops a
    /// packet it cannot parse, and the awaited reply still arrives.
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

    /// The device-read quirk forces the envelope even on a plaintext transaction model.
    #[tokio::test]
    async fn a_forced_request_is_sealed_on_a_plaintext_transaction_model() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut channel = encrypted_pair_channel(transport);
        channel.set_transactions_encrypted(false);

        let responder = async move {
            let bytes = watch.read().await.expect("request");
            let mut decoder = FrameDecoder::new();
            let messages = decoder.push(&bytes).expect("frame");
            assert!(
                is_encrypted_envelope(&messages[0].payload),
                "a forced device read must be sealed"
            );
            let cipher = EnvelopeCipher::new(vec![0x42_u8; 32], 0x01, 0x04, 0).expect("cipher");
            let plaintext = cipher.open(&messages[0].payload).expect("open request");
            assert_eq!(plaintext, Tlv::encode_empty_tags(&[0x02]));
            let reply = Message::new(0x01, 0x02, Tlv::encode_empty_tags(&[0x01]));
            for frame in encode_frames(&reply, 244).expect("encode") {
                watch.write(&frame).await.expect("plaintext reply");
            }
        };
        let payload = Tlv::encode_empty_tags(&[0x02]);
        let (response, ()) = tokio::join!(
            channel.request(EncryptedRequest::new(0x01, 0x02, &payload).force_encryption()),
            responder
        );
        let response = response.expect("reply");
        assert_eq!(response.payload, Tlv::encode_empty_tags(&[0x01]));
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
        // Gadgetbridge's init chain moves on after `initTimeout`; the experiments' step request
        // must not close the link the way an ordinary request does.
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
            Intent::Fetch(huawei_proto::policy::Area::Files),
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

    #[tokio::test]
    async fn the_main_device_hook_answers_phone_info_without_becoming_the_reply() {
        use huawei_proto::crypto::random::SeededRandom;

        let (transport, mut watch) = MemoryLink::pair();
        let mut wire = Channel::new(
            transport,
            Duration::from_secs(1),
            Intent::Fetch(huawei_proto::policy::Area::Device),
        );
        wire.set_experiment(policy::Experiment::MAIN_DEVICE);
        wire.set_ignores_unhandled_pushes(true);
        let key = vec![0x42_u8; 32];
        let random = Arc::new(SeededRandom::from_u64(7));
        let mut channel = EncryptedChannel::new(
            wire,
            key.clone(),
            0x01,
            0x04,
            0,
            Arc::clone(&random) as Arc<dyn SecureRandom>,
            Duration::from_secs(1),
        )
        .expect("encrypted channel");

        // The watch asks for phone info, then answers the host's own request in the same batch.
        let responder = async move {
            let _request = watch.read().await.expect("host request");
            let mut cipher = EnvelopeCipher::new(key, 0x01, 0x04, 0).expect("cipher");
            let phone_info = Message::new(
                0x01,
                0x10,
                Tlv::encode(&[
                    TlvField::new(0x02, Vec::new()),
                    TlvField::new(0x08, Vec::new()),
                    TlvField::new(0x11, Vec::new()),
                ]),
            );
            let reply = Message::new(0x01, 0x07, vec![0x03, 0x01, 0xaa]);
            let mut bytes = Vec::new();
            for message in [phone_info, reply] {
                let sealed = cipher
                    .seal(&message.payload, &SeededRandom::from_u64(11))
                    .expect("seal");
                let wire_message = Message::new(message.service, message.command, sealed);
                for frame in encode_frames(&wire_message, 244).expect("encode") {
                    bytes.extend_from_slice(&frame);
                }
            }
            watch.write(&bytes).await.expect("batch");

            // The host answered `01/10` with Gadgetbridge's forced values before moving on.
            let answer = watch.read().await.expect("phone-info answer");
            let mut decoder = FrameDecoder::new();
            let messages = decoder.push(&answer).expect("decode");
            assert_eq!((messages[0].service, messages[0].command), (0x01, 0x10));
            assert_eq!(
                cipher.open(&messages[0].payload).expect("open"),
                vec![
                    0x02, 0x00, // manufacturer ""
                    0x08, 0x02, 0x31, 0x34, // "14"
                    0x11, 0x04, 0x5f, 0x5f, 0xa3, 0x98, // int 1600103320
                ]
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
    }

    /// The bytes a watch-side DataSync config request carries, as Gadgetbridge parses them.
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

    /// A sealed `37/01` plus bytes batch and the cipher that seals it.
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
            Intent::Fetch(huawei_proto::policy::Area::Device),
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
    async fn the_datasync_experiment_answers_every_config_copy() {
        let (transport, mut watch) = MemoryLink::pair();
        let (mut channel, key) = encrypted_device_channel(transport);
        channel
            .wire_mut()
            .set_experiment(policy::Experiment::DATASYNC_REPLY);
        channel.wire_mut().set_datasync_reply(DataSyncReply::Ack);

        let responder = async move {
            let _request = watch.read().await.expect("host request");
            let request = Message::new(
                0x37,
                0x01,
                config_request(
                    "example.source",
                    "example.sink",
                    900_000_001,
                    2,
                    &[0xde, 0xad, 0xbe, 0xef],
                ),
            );
            let reply = Message::new(0x01, 0x07, vec![0x03, 0x01, 0xaa]);
            let batch = sealed_batch(&key, &[request.clone(), request.clone(), request, reply]);
            watch.write(&batch).await.expect("batch");

            // One answer per copy, sealed, before the awaited reply is delivered.
            let cipher = EnvelopeCipher::new(key, 0x01, 0x04, 0).expect("cipher");
            for _ in 0..3 {
                let answer = watch.read().await.expect("datasync answer");
                let mut decoder = FrameDecoder::new();
                let messages = decoder.push(&answer).expect("decode");
                assert_eq!((messages[0].service, messages[0].command), (0x37, 0x01));
                assert_eq!(
                    cipher.open(&messages[0].payload).expect("open"),
                    Tlv::encode(&[
                        TlvField::new(0x01, b"example.sink".to_vec()),
                        TlvField::new(0x02, b"example.source".to_vec()),
                        TlvField::new(0x7f, 100_000_u32.to_be_bytes().to_vec()),
                    ])
                );
            }
        };
        let (response, ()) = tokio::join!(
            channel.request(EncryptedRequest::new(0x01, 0x07, &[])),
            responder
        );
        assert_eq!(
            response.expect("the awaited reply").payload,
            vec![0x03, 0x01, 0xaa]
        );
        // The three copies were the same request, so the trace's copy count is 3.
        assert_eq!(channel.wire().datasync_request_copies(), vec![3]);
    }

    /// A `37/01` the session cipher cannot open is a push, not a reply: it is logged and skipped,
    /// and the awaited reply still arrives. This is the shape the watch sent during the 2026-11-23
    /// `device` area, where the push was sealed for a key this host did not hold.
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

    /// The same rule for the `01/10` phone-info hook under the main-device experiment: an
    /// undecryptable request is skipped instead of failing the stage.
    #[tokio::test]
    async fn an_undecryptable_phone_info_is_skipped_after_the_key_exists() {
        let (transport, mut watch) = MemoryLink::pair();
        let mut wire = Channel::new(
            transport,
            Duration::from_secs(1),
            Intent::Fetch(huawei_proto::policy::Area::Device),
        );
        wire.set_experiment(policy::Experiment::MAIN_DEVICE);
        wire.set_ignores_unhandled_pushes(true);
        let key = vec![0x42_u8; 32];
        let mut channel = EncryptedChannel::new(
            wire,
            key.clone(),
            0x01,
            0x04,
            0,
            Arc::new(SeededRandom::from_u64(7)),
            Duration::from_secs(1),
        )
        .expect("encrypted channel");

        let responder = async move {
            let _ = watch.read().await.expect("host request");
            let foreign = {
                let mut cipher =
                    EnvelopeCipher::new(vec![0x24_u8; 32], 0x01, 0x04, 0).expect("foreign cipher");
                cipher
                    .seal(&[0x08, 0x00], &SeededRandom::from_u64(3))
                    .expect("seal foreign request")
            };
            let mut bytes = Vec::new();
            for frame in encode_frames(&Message::new(0x01, 0x10, foreign), 244).expect("encode") {
                bytes.extend_from_slice(&frame);
            }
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
    }

    #[tokio::test]
    async fn without_the_datasync_experiment_the_config_request_is_not_answered() {
        let (transport, mut watch) = MemoryLink::pair();
        let (mut channel, key) = encrypted_device_channel(transport);
        // The reply mode alone grants nothing: the experiment row must be on too.
        channel.wire_mut().set_datasync_reply(DataSyncReply::Ack);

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
                "with the experiment off the host must not answer 37/01"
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

    #[tokio::test]
    async fn gadgetbridge_mode_answers_only_the_feature_manager() {
        let (transport, mut watch) = MemoryLink::pair();
        let (mut channel, key) = encrypted_device_channel(transport);
        channel
            .wire_mut()
            .set_experiment(policy::Experiment::DATASYNC_REPLY);
        channel
            .wire_mut()
            .set_datasync_reply(DataSyncReply::Gadgetbridge);

        let responder = async move {
            let _request = watch.read().await.expect("host request");
            let foreign = Message::new(
                0x37,
                0x01,
                config_request(
                    "hw.watch.health.osa",
                    "hw.unitedevice.configManager",
                    900_300_007,
                    2,
                    &[],
                ),
            );
            let feature = Message::new(
                0x37,
                0x01,
                config_request("featureManager", "example.host", 900_100_007, 2, &[]),
            );
            let reply = Message::new(0x01, 0x07, vec![0x03, 0x01, 0xaa]);
            watch
                .write(&sealed_batch(&key, &[foreign, feature, reply]))
                .await
                .expect("batch");

            // Only the featureManager request is answered, with Gadgetbridge's feature payload.
            let answer = watch.read().await.expect("feature answer");
            let mut decoder = FrameDecoder::new();
            let messages = decoder.push(&answer).expect("decode");
            assert_eq!(
                huawei_proto::codec::device::parse_datasync_config(
                    &EnvelopeCipher::new(key, 0x01, 0x04, 0)
                        .expect("cipher")
                        .open(&messages[0].payload)
                        .expect("open")
                )
                .expect("answer is a config command"),
                huawei_proto::codec::device::DataSyncConfig {
                    source: "hw.unitedevice.configManager".to_owned(),
                    destination: "featureManager".to_owned(),
                    code: None,
                    items: vec![huawei_proto::codec::device::DataSyncConfigItem {
                        config_id: Some(900_100_007),
                        action: Some(2),
                        data_len: 2,
                        unknown: None,
                    }],
                }
            );
            assert!(
                tokio::time::timeout(Duration::from_millis(50), watch.read())
                    .await
                    .is_err(),
                "Gadgetbridge answers no package it has no callback for"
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
        assert_eq!(channel.wire().datasync_request_copies(), vec![1, 1]);
    }

    #[tokio::test]
    async fn without_the_main_device_experiment_phone_info_is_not_answered() {
        use huawei_proto::crypto::random::SeededRandom;

        let (transport, mut watch) = MemoryLink::pair();
        let mut wire = Channel::new(
            transport,
            Duration::from_secs(1),
            Intent::Fetch(huawei_proto::policy::Area::Device),
        );
        wire.set_ignores_unhandled_pushes(true);
        let key = vec![0x42_u8; 32];
        let mut channel = EncryptedChannel::new(
            wire,
            key.clone(),
            0x01,
            0x04,
            0,
            Arc::new(SeededRandom::from_u64(7)),
            Duration::from_secs(1),
        )
        .expect("encrypted channel");

        let responder = async move {
            let _request = watch.read().await.expect("host request");
            let mut cipher = EnvelopeCipher::new(key, 0x01, 0x04, 0).expect("cipher");
            let phone_info =
                Message::new(0x01, 0x10, Tlv::encode(&[TlvField::new(0x08, Vec::new())]));
            let reply = Message::new(0x01, 0x07, vec![0x03, 0x01, 0xaa]);
            let mut bytes = Vec::new();
            for message in [phone_info, reply] {
                let sealed = cipher
                    .seal(&message.payload, &SeededRandom::from_u64(11))
                    .expect("seal");
                for frame in
                    encode_frames(&Message::new(message.service, message.command, sealed), 244)
                        .expect("encode")
                {
                    bytes.extend_from_slice(&frame);
                }
            }
            watch.write(&bytes).await.expect("batch");
            // Nothing else arrives from the host: the request only waited for its own reply.
            assert!(
                tokio::time::timeout(Duration::from_millis(50), watch.read())
                    .await
                    .is_err(),
                "with the switch off the host must not answer 01/10"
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
