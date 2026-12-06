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

use thiserror::Error;

use huabridge_proto::ProtoError;
use huabridge_proto::crypto::envelope::EnvelopeError;
use huabridge_proto::message::Message;
use huabridge_proto::policy::Direction;
use huabridge_proto::trace::{self, TraceEvent};
use huabridge_transport::TransportError;

mod datasync;
mod encrypted;
mod plain;
mod request;

pub use encrypted::{EncryptedChannel, EncryptedRequest};
pub use plain::{Channel, DEFAULT_SLICE_SIZE, MAX_MESSAGES_PER_READ, MAX_UNMATCHED_MESSAGES};
pub use request::Request;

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

/// A trace event for one request, without the values.
///
/// Exposed for callers that print the trace themselves; the channel already emits through
/// [`huabridge_proto::trace`].
#[must_use]
pub fn summarize(direction: Direction, message: &Message) -> TraceEvent {
    trace::summarize(direction, message)
}

#[cfg(test)]
mod test_support {
    use huabridge_transport::{Transport, TransportError};

    /// Collects the exact buffers one channel writes, without a peer.
    pub(super) struct CaptureTransport {
        writes: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        fail_after: Option<usize>,
    }

    impl CaptureTransport {
        pub(super) fn new(writes: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>) -> Self {
            Self {
                writes,
                fail_after: None,
            }
        }

        pub(super) fn failing(
            writes: std::sync::Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
            after: usize,
        ) -> Self {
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

    pub(super) fn flattened(writes: &[Vec<u8>]) -> Vec<u8> {
        writes.iter().flatten().copied().collect()
    }
}
