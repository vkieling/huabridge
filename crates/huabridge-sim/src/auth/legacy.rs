//! Legacy `01/13` digest peer. Lane S1.
//!
//! Port of the `(0x13, .awaitingAuthentication)`, `(0x0f, .awaitingBondParameters)` and
//! `(0x0e, .awaitingBond)` branches of `MockHuaweiWatch` (`macos/Tests/HuaweiFitCLITests/Support/MockWatch.swift`);
//! spec: `HuaweiLegacyAuthentication.directDigest` (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`)
//! and `HuaweiCrypto.computeDigest` (`devices/huawei/HuaweiCrypto.java`).
//!
//! The legacy path is used by support type `0x00`. The watch proves the client challenge with a
//! double HMAC over the digest secret, then accepts the bond request encrypted with the
//! address-derived bond key (`HuaweiAuthenticationExchanges.bondRequestPayload`, auth mode `0`).

use huabridge_proto::Message;
use huabridge_proto::crypto::digest;
use huabridge_proto::crypto::primitives;
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::SessionCredential;
use super::{
    BOND, BOND_PARAMETERS, LEGACY_AUTH, LinkParametersReply, PeerCommon, SERVICE,
    bond_parameters_reply, handle_common, parse_bond_request, validate_bond_parameters_request,
};
use crate::{AuthPeer, PeerState, SessionKey, SimError};

/// The client challenge message.
const CHALLENGE_MESSAGE: [u8; 2] = [0x01, 0x00];
/// The watch response message.
const RESPONSE_MESSAGE: [u8; 2] = [0x01, 0x10];

/// Configuration for one legacy authentication peer.
#[derive(Clone)]
pub struct LegacyConfig {
    /// Link-parameters reply. Support type `0x00` selects the legacy path.
    pub link_parameters: LinkParametersReply,
    /// Device-status byte answered to `01/16`.
    pub device_status: u8,
    /// Bluetooth address used to derive the bond encryption key.
    pub device_address: String,
    /// Fault scenario: corrupt the first byte of the response proof
    /// (`MockHuaweiWatch(sendInvalidProof: true)`).
    pub corrupt_peer_proof: bool,
    /// Bond status reported by `01/0f`.
    pub bond_status: u8,
    /// Encryption counter reported by `01/0f`.
    pub bond_counter: u32,
}

impl Default for LegacyConfig {
    fn default() -> Self {
        Self {
            link_parameters: LinkParametersReply::swift_mock(244, 20, 0x00, 0x01),
            device_status: 0x00,
            device_address: "AA:BB:CC:DD:EE:FF".to_owned(),
            corrupt_peer_proof: false,
            bond_status: 0x00,
            bond_counter: 0x0000_0007,
        }
    }
}

impl std::fmt::Debug for LegacyConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LegacyConfig")
            .field("link_parameters", &self.link_parameters)
            .field("device_status", &self.device_status)
            .field("device_address", &"<redacted>")
            .field("corrupt_peer_proof", &self.corrupt_peer_proof)
            .field("bond_status", &self.bond_status)
            .field("bond_counter", &self.bond_counter)
            .finish()
    }
}

/// The watch side of the legacy challenge/response path.
pub struct LegacyPeer {
    config: LegacyConfig,
    common: PeerCommon,
    random: Box<dyn SecureRandom>,
    state: PeerState,
    first_key: Option<[u8; 16]>,
    bond_parameters_received: bool,
    session: Option<[u8; 16]>,
}

impl LegacyPeer {
    /// Creates a peer with the given configuration and random source.
    ///
    /// The source provides the 16-byte server nonce on `01/01`.
    #[must_use]
    pub fn new(config: LegacyConfig, random: impl SecureRandom + 'static) -> Self {
        Self {
            common: PeerCommon::new(config.link_parameters, config.device_status),
            config,
            random: Box::new(random),
            state: PeerState::Unbound,
            first_key: None,
            bond_parameters_received: false,
            session: None,
        }
    }

    /// Answers `01/13` with the double-HMAC response proof.
    ///
    /// Port of the `(0x13, .awaitingAuthentication)` branch of `MockHuaweiWatch.receive`
    /// (`Support/MockWatch.swift`): tags `01` and `02` in that order, a 32-byte challenge and an
    /// 18-byte nonce field `[0x00, authVersion, clientNonce]`.
    fn handle_auth(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if self.state == PeerState::Rejected {
            return Err(SimError::CommandOutOfOrder);
        }
        let tlv = Tlv::parse(&request.payload).map_err(|_| SimError::MalformedRequest)?;
        let tags: Vec<u8> = tlv.fields().iter().map(|field| field.tag).collect();
        let challenge = tlv.first(0x01).ok_or(SimError::MalformedRequest)?;
        let nonce_field = tlv.first(0x02).ok_or(SimError::MalformedRequest)?;
        let auth_version = self.config.link_parameters.authentication_version;
        if tags != [0x01, 0x02]
            || challenge.len() != 32
            || nonce_field.len() != 18
            || nonce_field[0] != 0x00
            || nonce_field[1] != auth_version
        {
            return Err(SimError::MalformedRequest);
        }

        let mut client_nonce = [0_u8; 16];
        client_nonce.copy_from_slice(&nonce_field[2..]);
        let double_nonce = [self.common.server_nonce()?, client_nonce].concat();
        let material = digest::direct_digest(&CHALLENGE_MESSAGE, &double_nonce, auth_version)
            .map_err(|_| SimError::MalformedRequest)?;
        if !primitives::constant_time_eq(challenge, &material.proof) {
            self.state = PeerState::Rejected;
            return Err(SimError::InvalidProof);
        }

        let response = digest::direct_digest(&RESPONSE_MESSAGE, &double_nonce, auth_version)
            .map_err(|_| SimError::MalformedRequest)?;
        let mut proof = response.proof;
        if self.config.corrupt_peer_proof {
            proof[0] ^= 0xff;
        }
        self.first_key = Some(material.first_key);
        self.state = PeerState::Binding;
        Ok(vec![Message::new(
            SERVICE,
            LEGACY_AUTH,
            Tlv::encode(&[TlvField::new(0x01, proof.to_vec())]),
        )])
    }

    fn handle_bond_parameters(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if self.first_key.is_none() || self.state == PeerState::Rejected {
            return Err(SimError::CommandOutOfOrder);
        }
        validate_bond_parameters_request(&request.payload)?;
        self.bond_parameters_received = true;
        Ok(vec![Message::new(
            SERVICE,
            BOND_PARAMETERS,
            bond_parameters_reply(self.config.bond_status, self.config.bond_counter),
        )])
    }

    /// Answers `01/0e`: decrypt the client credential with the address-derived bond key.
    ///
    /// Spec: `HuaweiAuthenticationExchanges.bondRequestPayload`, which encrypts mode-0
    /// credentials with `HuaweiTransactionCrypto.deriveBondEncryptionKey`
    /// (`macos/Sources/HuaweiWatchCore/`).
    fn handle_bond(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if !self.bond_parameters_received || self.state == PeerState::Rejected {
            return Err(SimError::CommandOutOfOrder);
        }
        let bond = parse_bond_request(&request.payload)?;
        let auth_version = self.config.link_parameters.authentication_version;
        let key = digest::derive_bond_encryption_key(auth_version, &self.config.device_address)
            .map_err(|_| SimError::MalformedRequest)?;
        let credential = primitives::aes_cbc_decrypt(&key, &bond.iv, &bond.credential)
            .map_err(|_| SimError::MalformedRequest)?;
        let credential: [u8; 16] = credential
            .try_into()
            .map_err(|_| SimError::MalformedRequest)?;
        self.session = Some(credential);
        self.state = PeerState::Bound;
        Ok(vec![Message::new(SERVICE, BOND, Vec::new())])
    }
}

impl AuthPeer for LegacyPeer {
    fn handle(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if request.service != SERVICE {
            return Err(SimError::ForbiddenCommand {
                service: request.service,
                command: request.command,
            });
        }
        let bound = self.state == PeerState::Bound;
        if let Some(replies) = handle_common(&mut self.common, request, &*self.random, bound) {
            return replies;
        }
        match request.command {
            LEGACY_AUTH => self.handle_auth(request),
            BOND_PARAMETERS => self.handle_bond_parameters(request),
            BOND => self.handle_bond(request),
            _ => Err(SimError::ForbiddenCommand {
                service: request.service,
                command: request.command,
            }),
        }
    }

    fn session_key(&self) -> Option<SessionKey> {
        self.session.map(SessionKey::from_bytes)
    }

    fn state(&self) -> PeerState {
        self.state
    }
}

impl SessionCredential for LegacyPeer {
    fn session_credential(&self) -> Option<&[u8]> {
        self.session.as_ref().map(|key| key.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::crypto::random::ScriptedRandom;

    fn link_request() -> Message {
        Message::new(
            SERVICE,
            super::super::LINK_PARAMETERS,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        )
    }

    fn auth_request(challenge: [u8; 32], nonce: [u8; 18]) -> Message {
        Message::new(
            SERVICE,
            LEGACY_AUTH,
            Tlv::encode(&[
                TlvField::new(0x01, challenge.to_vec()),
                TlvField::new(0x02, nonce.to_vec()),
            ]),
        )
    }

    #[test]
    fn auth_before_link_parameters_is_out_of_order() {
        let mut peer = LegacyPeer::new(LegacyConfig::default(), ScriptedRandom::new(Vec::new()));
        let mut nonce = [0x00_u8; 18];
        nonce[1] = 0x01;
        let request = auth_request([0x00; 32], nonce);
        assert_eq!(peer.handle(&request), Err(SimError::CommandOutOfOrder));
    }

    #[test]
    fn a_tampered_challenge_rejects_the_peer() {
        let nonce = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let mut peer = LegacyPeer::new(
            LegacyConfig::default(),
            ScriptedRandom::new([nonce.to_vec()]),
        );
        peer.handle(&link_request()).expect("link reply");
        let mut nonce_field = [0x00_u8; 18];
        nonce_field[1] = 0x01;
        // The server nonce and a zero client nonce produce the real challenge; flip one byte.
        let material = digest::direct_digest(&CHALLENGE_MESSAGE, &[nonce, [0x00; 16]].concat(), 1)
            .expect("material");
        let mut challenge = material.proof;
        challenge[0] ^= 0x01;
        let request = auth_request(challenge, nonce_field);
        assert_eq!(peer.handle(&request), Err(SimError::InvalidProof));
        assert_eq!(peer.state(), PeerState::Rejected);
    }

    #[test]
    fn bond_parameters_before_auth_is_out_of_order() {
        let mut peer = LegacyPeer::new(LegacyConfig::default(), ScriptedRandom::new(Vec::new()));
        let request = Message::new(SERVICE, BOND_PARAMETERS, Tlv::encode_empty_tags(&[0x03]));
        assert_eq!(peer.handle(&request), Err(SimError::CommandOutOfOrder));
    }
}
