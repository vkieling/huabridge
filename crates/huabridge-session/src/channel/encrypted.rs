//! The transaction-envelope channel above the plain framing channel.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use huabridge_proto::crypto::envelope::{EnvelopeCipher, is_encrypted_envelope};
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::message::Message;
use huabridge_proto::policy::Direction;
use huabridge_proto::trace;

use super::plain::{Channel, SharedEnvelope};
use super::request::Request;
use super::{ChannelError, DecryptedResponseMatcher, ResponseMatcher};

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

#[cfg(test)]
mod tests;
