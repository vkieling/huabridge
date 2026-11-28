//! HiChain Lite peer. Lane S1.
//!
//! Port of `MockHuaweiHiChainLitePeer` (`macos/Tests/HuaweiFitCLITests/AuthenticationCoordinatorTests.swift`)
//! and the HiChain Lite branch of `HuaweiAuthenticationCoordinator` /
//! `HuaweiLegacyAuthentication.hiChainLiteDigest` (`macos/Sources/HuaweiWatchCore/`); spec:
//! `HuaweiCrypto.computeDigestHiChainLite` (`devices/huawei/HuaweiCrypto.java`).
//!
//! The exchange is the legacy challenge/response (`01/13`) with the PIN-hashed digest secret, a
//! PIN fetch (`01/2c`) first, and the bond handshake (`01/0f`, `01/0e`). The client's 16-byte
//! credential, encrypted with the digest's first key, is the session's transaction key.

use huabridge_proto::Message;
use huabridge_proto::crypto::digest;
use huabridge_proto::crypto::pin::Pin;
use huabridge_proto::crypto::primitives::{self, METHOD_AES_CBC};
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::SessionCredential;
use super::{
    BOND, BOND_PARAMETERS, LEGACY_AUTH, LinkParametersReply, PIN_CODE, PeerCommon, SERVICE,
    bond_parameters_reply, handle_common, is_empty_tag_request, parse_bond_request, random_bytes,
    validate_bond_parameters_request,
};
use crate::{AuthPeer, PeerState, SessionKey, SimError};

/// The HiChain Lite challenge message and the response message the watch proves.
const CHALLENGE_MESSAGE: [u8; 2] = [0x01, 0x00];
const RESPONSE_MESSAGE: [u8; 2] = [0x01, 0x10];
/// HiChain Lite uses HMAC-SHA256; algorithm `0x01` (PBKDF2) is not used by the Fit 4.
const AUTH_ALGORITHM_HMAC: u8 = 0x00;

/// Configuration for one HiChain Lite peer.
#[derive(Clone)]
pub struct HiChainLiteConfig {
    /// Link-parameters reply. Support type `0x02` selects HiChain Lite.
    pub link_parameters: LinkParametersReply,
    /// Device-status byte answered to `01/16`.
    pub device_status: u8,
    /// Pin the watch displays for the `01/2c` reply.
    pub pin: Pin,
    /// Bond status reported by `01/0f`; `0x00` means a bond request is required.
    pub bond_status: u8,
    /// Encryption counter reported by `01/0f` before the client bonds.
    pub bond_counter: u32,
}

impl std::fmt::Debug for HiChainLiteConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HiChainLiteConfig")
            .field("link_parameters", &self.link_parameters)
            .field("device_status", &self.device_status)
            .field("pin", &self.pin)
            .field("bond_status", &self.bond_status)
            .field("bond_counter", &self.bond_counter)
            .finish()
    }
}

impl HiChainLiteConfig {
    /// The Swift mock's defaults: slice 244, MTU 20, support type 2, auth version 1.
    #[must_use]
    pub fn first_bind(pin: impl Into<Vec<u8>>) -> Self {
        Self {
            link_parameters: LinkParametersReply::swift_mock(244, 20, 0x02, 0x01),
            device_status: 0x00,
            pin: Pin::new(pin.into()),
            bond_status: 0x00,
            bond_counter: 0x0000_0007,
        }
    }
}

/// The watch side of HiChain Lite.
pub struct HiChainLitePeer {
    config: HiChainLiteConfig,
    common: PeerCommon,
    random: Box<dyn SecureRandom>,
    state: PeerState,
    client_nonce: Option<[u8; 16]>,
    first_key: Option<[u8; 16]>,
    bond_parameters_received: bool,
    session: Option<[u8; 16]>,
}

impl HiChainLitePeer {
    /// Creates a peer with the given configuration and random source.
    ///
    /// The source provides the 16-byte server nonce on `01/01` and the 16-byte PIN IV on `01/2c`,
    /// in that order.
    #[must_use]
    pub fn new(config: HiChainLiteConfig, random: impl SecureRandom + 'static) -> Self {
        Self {
            common: PeerCommon::new(config.link_parameters, config.device_status),
            config,
            random: Box::new(random),
            state: PeerState::Unbound,
            client_nonce: None,
            first_key: None,
            bond_parameters_received: false,
            session: None,
        }
    }

    fn handle_pin_code(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if self.state == PeerState::Bound || !is_empty_tag_request(&request.payload, 0x01) {
            return Err(SimError::CommandOutOfOrder);
        }
        let iv = random_bytes(&*self.random, 16)?;
        let secret = digest::digest_secret(self.config.link_parameters.authentication_version)
            .map_err(|_| SimError::MalformedRequest)?;
        let ciphertext =
            primitives::encrypt(self.config.pin.as_bytes(), &secret, METHOD_AES_CBC, &iv)
                .map_err(|_| SimError::MalformedRequest)?;
        self.state = PeerState::Binding;
        Ok(vec![Message::new(
            SERVICE,
            PIN_CODE,
            Tlv::encode(&[TlvField::new(0x01, ciphertext), TlvField::new(0x02, iv)]),
        )])
    }

    /// Answers `01/13` with the HiChain Lite response proof.
    ///
    /// Port of `MockHuaweiHiChainLitePeer.validateAuthRequest` and `expectedAuthResponse`
    /// (`AuthenticationCoordinatorTests.swift`): tags `01`–`03` in that order, an 18-byte nonce
    /// field `[0x00, authVersion, clientNonce]` and the HMAC algorithm byte.
    fn handle_auth(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if self.state == PeerState::Rejected {
            return Err(SimError::CommandOutOfOrder);
        }
        let tlv = Tlv::parse(&request.payload).map_err(|_| SimError::MalformedRequest)?;
        let tags: Vec<u8> = tlv.fields().iter().map(|field| field.tag).collect();
        let challenge = tlv.first(0x01).ok_or(SimError::MalformedRequest)?;
        let nonce_field = tlv.first(0x02).ok_or(SimError::MalformedRequest)?;
        let algorithm = tlv.first(0x03).ok_or(SimError::MalformedRequest)?;
        let auth_version = self.config.link_parameters.authentication_version;
        if tags != [0x01, 0x02, 0x03]
            || challenge.len() != 32
            || nonce_field.len() != 18
            || nonce_field[0] != 0x00
            || nonce_field[1] != auth_version
            || algorithm != [AUTH_ALGORITHM_HMAC]
        {
            return Err(SimError::MalformedRequest);
        }

        let mut client_nonce = [0_u8; 16];
        client_nonce.copy_from_slice(&nonce_field[2..]);
        let double_nonce = [self.common.server_nonce()?, client_nonce].concat();
        let material = digest::hi_chain_lite_digest(
            &CHALLENGE_MESSAGE,
            self.config.pin.as_bytes(),
            &double_nonce,
            auth_version,
            AUTH_ALGORITHM_HMAC,
        )
        .map_err(|_| SimError::MalformedRequest)?;
        if !primitives::constant_time_eq(challenge, &material.proof) {
            self.state = PeerState::Rejected;
            return Err(SimError::InvalidProof);
        }

        let response = digest::hi_chain_lite_digest(
            &RESPONSE_MESSAGE,
            self.config.pin.as_bytes(),
            &double_nonce,
            auth_version,
            AUTH_ALGORITHM_HMAC,
        )
        .map_err(|_| SimError::MalformedRequest)?;
        self.client_nonce = Some(client_nonce);
        self.first_key = Some(material.first_key);
        self.state = PeerState::Binding;
        Ok(vec![Message::new(
            SERVICE,
            LEGACY_AUTH,
            Tlv::encode(&[TlvField::new(0x01, response.proof.to_vec())]),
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

    /// Answers `01/0e`: decrypt the client credential with the digest first key.
    ///
    /// Port of the `case 0x0e` branch of `MockHuaweiHiChainLitePeer.receive`
    /// (`AuthenticationCoordinatorTests.swift`), which decrypts with `expectedFirstKey`.
    fn handle_bond(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if !self.bond_parameters_received || self.state == PeerState::Rejected {
            return Err(SimError::CommandOutOfOrder);
        }
        let bond = parse_bond_request(&request.payload)?;
        let first_key = self.first_key.ok_or(SimError::CommandOutOfOrder)?;
        let credential = primitives::aes_cbc_decrypt(&first_key, &bond.iv, &bond.credential)
            .map_err(|_| SimError::MalformedRequest)?;
        let credential: [u8; 16] = credential
            .try_into()
            .map_err(|_| SimError::MalformedRequest)?;
        self.session = Some(credential);
        self.state = PeerState::Bound;
        Ok(vec![Message::new(SERVICE, BOND, Vec::new())])
    }
}

impl AuthPeer for HiChainLitePeer {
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
            PIN_CODE => self.handle_pin_code(request),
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

impl SessionCredential for HiChainLitePeer {
    fn session_credential(&self) -> Option<&[u8]> {
        self.session.as_ref().map(|key| key.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::crypto::random::ScriptedRandom;

    fn auth_request(challenge: [u8; 32], nonce: [u8; 18], algorithm: u8) -> Message {
        Message::new(
            SERVICE,
            LEGACY_AUTH,
            Tlv::encode(&[
                TlvField::new(0x01, challenge.to_vec()),
                TlvField::new(0x02, nonce.to_vec()),
                TlvField::new(0x03, vec![algorithm]),
            ]),
        )
    }

    fn server_and_client() -> ([u8; 16], [u8; 16]) {
        (
            [
                0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
                0x0e, 0x0f,
            ],
            [
                0x20, 0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x2b, 0x2c, 0x2d,
                0x2e, 0x2f,
            ],
        )
    }

    #[test]
    fn wrong_pin_rejects_the_challenge() {
        let (server, client) = server_and_client();
        let mut peer = HiChainLitePeer::new(
            HiChainLiteConfig::first_bind(b"246810".to_vec()),
            ScriptedRandom::new([server.to_vec()]),
        );
        let link = Message::new(
            SERVICE,
            crate::auth::LINK_PARAMETERS,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        );
        peer.handle(&link).expect("link reply");
        let material = digest::hi_chain_lite_digest(
            &CHALLENGE_MESSAGE,
            b"123456",
            &[server, client].concat(),
            1,
            AUTH_ALGORITHM_HMAC,
        )
        .expect("material");
        let mut nonce = [
            0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, 0x00, 0x00, 0x00,
        ];
        nonce[2..].copy_from_slice(&client);
        let request = auth_request(material.proof, nonce, AUTH_ALGORITHM_HMAC);
        assert_eq!(peer.handle(&request), Err(SimError::InvalidProof));
        assert_eq!(peer.state(), PeerState::Rejected);
    }

    #[test]
    fn bond_request_before_parameters_is_out_of_order() {
        let mut peer = HiChainLitePeer::new(
            HiChainLiteConfig::first_bind(b"123456".to_vec()),
            ScriptedRandom::new(Vec::new()),
        );
        let request = Message::new(SERVICE, BOND, vec![0x01, 0x00, 0x03, 0x01, 0x00]);
        assert_eq!(peer.handle(&request), Err(SimError::CommandOutOfOrder));
    }
}
