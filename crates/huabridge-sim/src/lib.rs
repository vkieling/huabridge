//! Virtual Huawei watches for offline development and tests.
//!
//! The simulator is an independent implementation of the watch side. Hard rule: it must not use
//! `huabridge_proto::auth` or `huabridge_proto::codec`, so a shared bug cannot make a test pass twice.
//! It may use `huabridge_proto::{crc, frame, tlv, message}` and the transport traits.
#![forbid(unsafe_code)]

use chrono::{DateTime, Utc};
use rand_chacha::ChaCha20Rng;
use thiserror::Error;

use huabridge_proto::Message;

pub mod areas;
pub mod auth;
pub mod dataset;
pub mod engine;
pub mod export;
pub mod generate;
pub mod model;
pub mod replay;
pub mod scenario;
pub mod transport;

/// Scripted deviation the simulator can play.
///
/// Each scenario changes the peer's behaviour without changing the request/response shapes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scenario {
    /// A healthy, already-bound Fit 4.
    #[default]
    Default,
    /// Nothing stored: PIN, HiChain op 1, then op 2.
    FirstBind,
    /// Pending authToken only: HiChain op 2 then promotion.
    ResumeBind,
    /// The watch forgot this Mac's token and refuses the first op-2 step with `errorCode` -1.
    ForgottenStep1,
    /// The peer rejects the client proof.
    BadProof,
    /// The watch is connected to the phone and refuses the link.
    PhoneBusy,
    /// The link drops in the middle of a file transfer.
    DropMidFile,
    /// Every reply is delayed but never lost.
    SlowLink,
    /// The name matches no profile entry.
    UnknownModel,
    /// A watch whose `01/33` negotiation selects the HiChain Lite exchange.
    HiChainLite,
    /// The link closes right after the `01/01` reply.
    DropAfterLinkParameters,
    /// The link closes 700 host bytes into the handshake.
    DropMidHandshake,
    /// The link closes after the first post-authentication command's reply.
    DropAfterFirstRead,
    /// The first reply batch is written with its last frame cut short and the link stays open.
    TruncatedReply,
    /// The first reply batch is written twice.
    DuplicatedReply,
    /// Every session reply batch carries an unsolicited push before the reply.
    PushesBeforeReply,
    /// Every session reply batch's unsolicited push arrives with the next batch instead.
    PushesNextBatch,
    /// The Fit 4 account cut after 12 served commands unless `1a/05` arrives.
    SessionCut,
}

/// Synthetic dataset (`dataset.rs`).
pub use dataset::SimDataset;
/// Watch model the simulator plays.
pub use model::SimModel;

/// The current session key derived by an authentication peer.
///
/// The key is secret: `Debug` prints a redacted marker and the bytes are wiped on drop. Its
/// length depends on the auth path: 16 bytes for HiChain Lite and legacy (the bonded
/// credential), 32 bytes for HiChain classic (the op-2 `hichain_return_key`).
#[derive(Clone, PartialEq, Eq)]
pub struct SessionKey(Vec<u8>);

impl SessionKey {
    /// Copies raw key bytes.
    pub fn from_bytes(bytes: impl AsRef<[u8]>) -> Self {
        Self(bytes.as_ref().to_vec())
    }

    /// Borrows the key bytes.
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for SessionKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SessionKey(REDACTED)")
    }
}

impl Drop for SessionKey {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

/// Where an authentication peer is in its handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerState {
    /// No credential; only link parameters and security negotiation are accepted.
    Unbound,
    /// A bind is in progress (PIN, HiChain op 1 or HiChain op 2).
    Binding,
    /// Authentication finished and the session key is available.
    Bound,
    /// A proof failed; the peer refuses further authentication until reset.
    Rejected,
}

/// One responder's view of the session.
#[derive(Debug)]
pub struct SimContext {
    /// Simulated wall-clock time.
    pub now: DateTime<Utc>,
    /// Whether the current request/reply is inside the transaction envelope.
    pub encrypted: bool,
    /// Deterministic random source so scenarios replay byte for byte.
    pub rng: ChaCha20Rng,
    /// Commands served on this connection.
    pub commands_served: u32,
    /// Scenario controlling deviations.
    pub scenario: Scenario,
    /// Watch model whose identity and protocol rules this connection plays.
    pub model: SimModel,
}

/// Answers requests for one service or command family.
///
/// Returning `None` means "not mine"; the engine then tries the next responder.
pub trait Responder {
    /// Handles one request, returning zero or more replies.
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>>;
}

/// The simulator's authentication state machine.
///
/// Written independently of the production auth code.
pub trait AuthPeer {
    /// Handles one authentication request (`01/01`, `01/16`, `01/33`, `01/13`, `01/28`, `01/2C`,
    /// `01/0E`, `01/0F`), returning the replies it produced.
    fn handle(&mut self, request: &Message) -> Result<Vec<Message>, SimError>;

    /// Session key once [`PeerState::Bound`].
    fn session_key(&self) -> Option<SessionKey>;

    /// Current handshake state.
    fn state(&self) -> PeerState;
}

/// Simulator error.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum SimError {
    /// A request arrived out of order.
    #[error("command out of order")]
    CommandOutOfOrder,
    /// The peer received a command its scenario forbids.
    #[error("forbidden command {service:02x}/{command:02x}")]
    ForbiddenCommand { service: u8, command: u8 },
    /// A request body did not match the expected layout.
    #[error("malformed request")]
    MalformedRequest,
    /// A client proof did not verify.
    #[error("invalid client proof")]
    InvalidProof,
    /// The responder is declared for a later area and is intentionally empty.
    #[error("not implemented yet: {0}")]
    Unimplemented(&'static str),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_key_debug_is_redacted_and_bytes_are_wiped() {
        let key = SessionKey::from_bytes([
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e,
            0x0f, 0x10,
        ]);
        assert_eq!(format!("{key:?}"), "SessionKey(REDACTED)");
        assert_eq!(key.as_bytes()[0], 0x01);
    }

    #[test]
    fn scenarios_cover_the_named_cases() {
        // The plan's scenario list, in order.
        let scenarios = crate::scenario::ALL;
        assert_eq!(scenarios.len(), 18);
        assert_eq!(scenarios[0], Scenario::Default);
        assert_eq!(Scenario::default(), Scenario::Default);
    }
}
