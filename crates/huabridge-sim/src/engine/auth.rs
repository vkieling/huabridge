//! The authentication peers and the handshake pushes.

use huabridge_proto::crypto::envelope::EnvelopeCipher;
use huabridge_proto::crypto::pin::Pin;
use huabridge_proto::crypto::random::SeededRandom;
use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use crate::auth::SessionCredential;
use crate::auth::hichain_classic::{HiChainClassicConfig, HiChainClassicPeer};
use crate::auth::hichain_lite::{HiChainLiteConfig, HiChainLitePeer};
use crate::auth::legacy::{LegacyConfig, LegacyPeer};
use crate::scenario::SIM_ADDRESS;
use crate::{AuthPeer, Scenario, SimModel};

use super::{
    Batch, DATASYNC_CONFIG_COMMAND, DATASYNC_EVENT_COMMAND, DATASYNC_SERVICE, EngineError,
    SimConfig, SimWatch,
};

/// The unsolicited DataSync pushes a watch interleaves with its handshake replies.
///
/// The Fit 4 starts sending `37/01`/`37/02` from the connection start once it treats this host as
/// its phone, before the session key exists (`docs/data/fit4-observed.md` quirk 14). The pushes are
/// sealed for a key the host does not hold yet, so they can only be recognised by their envelope
/// marker and skipped. Off by default, so every other scenario and the fixture export stay
/// byte-identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthPushes {
    /// `37/01` DataSync config copies in every handshake reply batch.
    pub config: u32,
    /// `37/02` DataSync event copies in every handshake reply batch.
    pub event: u32,
}

impl AuthPushes {
    /// One copy of each push per handshake step, the shape the 2026-11-23 run saw.
    pub const FIT4: Self = Self {
        config: 1,
        event: 1,
    };

    /// A flood: more pushes per batch than a client may skip, so the session must stop safely.
    pub const FLOOD: Self = Self {
        config: 70,
        event: 0,
    };
}

/// Builds one encrypted-looking DataSync push.
///
/// The body is a well-formed transaction envelope (`7c` marker `01`, a 12-byte IV, ciphertext) whose
/// ciphertext no client key can open. The bytes are synthetic and deterministic: the real pushes
/// were sealed for the watch's phone key and their body was never captured.
fn auth_push_payload(command: u8, seed: u64) -> Vec<u8> {
    let length = if command == DATASYNC_EVENT_COMMAND {
        96
    } else {
        128
    };
    let ciphertext: Vec<u8> = (0..length)
        .map(|index| {
            let mixed = seed
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add(u64::try_from(index).unwrap_or(0));
            (mixed >> 8) as u8
        })
        .collect();
    let iv: Vec<u8> = (0..12_u8)
        .map(|index| index.wrapping_add(command))
        .collect();
    Tlv::encode(&[
        TlvField::new(0x7c, vec![0x01]),
        TlvField::new(0x7d, iv),
        TlvField::new(0x7e, ciphertext),
    ])
}

/// Handshake commands the HiChain classic peer answers on service `0x01`.
const AUTH_COMMANDS: [u8; 8] = [0x01, 0x0e, 0x0f, 0x13, 0x16, 0x28, 0x2c, 0x33];

/// An authentication peer plus the transaction key only the engine needs.
///
/// [`AuthPeer`] exposes the redacted [`SessionKey`](crate::SessionKey) contract; the engine must configure the
/// envelope with the lane's real credential length (32 bytes for classic HiChain, 16 for Lite or
/// legacy).
pub(super) trait EngineAuthPeer: AuthPeer + SessionCredential + Send {}

impl EngineAuthPeer for HiChainClassicPeer {}
impl EngineAuthPeer for HiChainLitePeer {}
impl EngineAuthPeer for LegacyPeer {}

impl SimWatch {
    /// The handshake commands: whichever authentication peer the model selected answers them.
    pub(super) fn dispatch_auth(&mut self, request: &Message) -> Result<Batch, EngineError> {
        let mut replies = self.peer.handle(request)?;
        // The link reply fixes the slice size every later reply is framed at.
        if request.command == crate::auth::LINK_PARAMETERS {
            self.slice_size = self.link_parameters.slice_size;
        }
        // The pushes travel with the step reply, before the session key exists on the host side.
        replies.extend(self.auth_push_batch());
        self.open_envelope()?;
        Ok(Batch {
            messages: replies,
            close: false,
        })
    }

    /// The DataSync pushes this virtual watch interleaves with its handshake replies.
    fn auth_push_batch(&mut self) -> Vec<Message> {
        let Some(pushes) = self.config.auth_pushes else {
            return Vec::new();
        };
        let mut messages = Vec::new();
        for (command, count) in [
            (DATASYNC_CONFIG_COMMAND, pushes.config),
            (DATASYNC_EVENT_COMMAND, pushes.event),
        ] {
            for copy in 0..count {
                let seed = 0x5eed_f17a_u64
                    .wrapping_add(u64::from(self.auth_pushes_sent))
                    .wrapping_add(u64::from(copy));
                messages.push(Message::new(
                    DATASYNC_SERVICE,
                    command,
                    auth_push_payload(command, seed),
                ));
                self.auth_pushes_sent = self.auth_pushes_sent.saturating_add(1);
            }
        }
        messages
    }

    /// Opens the transaction envelope once the peer has a session credential.
    fn open_envelope(&mut self) -> Result<(), EngineError> {
        if self.cipher.is_some() || !self.config.model.transactions_encrypted() {
            // A plaintext-transaction model keeps the session key but skips the envelope: its
            // profile sets `transactions_encrypted = false`.
            return Ok(());
        }
        let Some(key) = self.peer.session_credential() else {
            return Ok(());
        };
        let method = self.link_parameters.encryption_method.unwrap_or(0);
        self.cipher = Some(EnvelopeCipher::new(
            key.to_vec(),
            method,
            self.link_parameters.support_type.unwrap_or_default(),
            0,
        )?);
        Ok(())
    }
}

/// True when `request` belongs to an authentication handshake (`01/01`, `01/16`, `01/33`, the
/// `01/13` digest, classic HiChain's `01/28`, the `01/2c` PIN and the `01/0f`/`01/0e` bond).
pub(super) fn is_auth_command(request: &Message) -> bool {
    request.service == crate::auth::SERVICE && AUTH_COMMANDS.contains(&request.command)
}

/// The authentication peer this connection plays.
///
/// A scenario that names a protocol keeps its peer: `hichain-lite` selects the Lite peer for any
/// model. Otherwise the model decides: the Honor MagicWatch 2 omits the link support type and
/// takes the legacy `01/13` digest peer (the client's bond policy stays `NotRequired`), and every
/// Fit family model keeps the classic HiChain peer.
pub(super) fn auth_peer(
    config: &SimConfig,
    link_parameters: crate::auth::LinkParametersReply,
) -> Box<dyn EngineAuthPeer> {
    if config.scenario == Scenario::HiChainLite {
        return Box::new(HiChainLitePeer::new(
            HiChainLiteConfig {
                link_parameters,
                device_status: 0x00,
                pin: Pin::new(config.pin.clone()),
                // A first bind needs `0x00` (the client then sends `01/0e`); a watch that already
                // holds this host's credential reports `0x01`.
                bond_status: u8::from(config.bonded),
                bond_counter: 0x0000_0007,
            },
            SeededRandom::from_u64(config.seed),
        ));
    }
    if config.model == SimModel::MagicWatch2 {
        return Box::new(LegacyPeer::new(
            LegacyConfig {
                link_parameters,
                device_status: 0x00,
                // The bond-encryption key derives from the device address. Only a client that asks
                // for the bond (`LegacyBondPolicy::Required`) reaches `01/0e`; the CLI does not.
                device_address: SIM_ADDRESS.to_owned(),
                corrupt_peer_proof: config.scenario == Scenario::BadProof,
                bond_status: 0x00,
                bond_counter: 0x0000_0007,
            },
            SeededRandom::from_u64(config.seed),
        ));
    }
    Box::new(HiChainClassicPeer::new(
        peer_config(config, link_parameters),
        SeededRandom::from_u64(config.seed),
    ))
}

/// Auth peer configuration for one scenario.
fn peer_config(
    config: &SimConfig,
    link_parameters: crate::auth::LinkParametersReply,
) -> HiChainClassicConfig {
    let pinned = || Some(Pin::new(config.pin.clone()));
    let base = HiChainClassicConfig {
        link_parameters,
        pin: None,
        ..HiChainClassicConfig::default()
    };
    match config.scenario {
        Scenario::FirstBind => HiChainClassicConfig {
            pin: pinned(),
            // The engine has no memory between processes. Issue the same fixed token the bound
            // scenarios store, so `pair --sim first-bind` followed by a `--sim default` read
            // reconnects exactly as a watch that kept the credential would.
            issued_auth_token: Some(config.stored_token),
            ..base
        },
        Scenario::BadProof => HiChainClassicConfig {
            pin: pinned(),
            corrupt_first_peer_proof: true,
            ..base
        },
        Scenario::ResumeBind => HiChainClassicConfig {
            stored_auth_token: Some(config.stored_token),
            stored_token_is_verified: false,
            ..base
        },
        Scenario::ForgottenStep1 => HiChainClassicConfig {
            pin: pinned(),
            stored_auth_token: Some(config.stored_token),
            stored_token_is_verified: true,
            refuse_op2_message: Some(17),
            ..base
        },
        Scenario::Default
        | Scenario::PhoneBusy
        | Scenario::DropMidFile
        | Scenario::SlowLink
        | Scenario::UnknownModel
        | Scenario::HiChainLite
        | Scenario::DropAfterLinkParameters
        | Scenario::DropMidHandshake
        | Scenario::DropAfterFirstRead
        | Scenario::TruncatedReply
        | Scenario::DuplicatedReply
        | Scenario::PushesBeforeReply
        | Scenario::PushesNextBatch
        | Scenario::SessionCut => HiChainClassicConfig {
            stored_auth_token: Some(config.stored_token),
            stored_token_is_verified: true,
            ..base
        },
    }
}
