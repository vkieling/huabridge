//! Legacy `01/13` digest challenge authentication, the shared PIN/bond exchanges and the
//! legacy authentication flow. Lane B2.
//!
//! Port of `HuaweiLegacyAuthentication`, `HuaweiAuthExchange`, `HuaweiLegacyAuthenticationFlow`
//! and the `HuaweiAuthenticationExchanges` builders (`HuaweiAuthentication.swift`,
//! `HuaweiAuthenticationExchanges.swift`), plus `HuaweiPairingCoordinator.authenticateLegacy` for
//! the flow shape; spec: `devices/huawei/HuaweiCrypto.java`,
//! `service/devices/huawei/requests/{GetAuthRequest,GetBondParamsRequest,GetBondRequest,GetPincodeRequest}.java`.
//!
//! The PIN, bond-parameters and bond builders live here because both the legacy and the HiChain
//! Lite flows use them; `huabridge-proto` declares one module per auth family up front, so the shared
//! exchanges stay in this module instead of adding a module behind the coordinator's back.

use thiserror::Error;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::codec::link::LinkParameters;
use crate::crypto::digest::{self, DigestError};
use crate::crypto::envelope::{self, EnvelopeError};
use crate::crypto::pin::{self, Pin, PinError};
use crate::crypto::primitives::{self, AuthToken, CryptoError, SessionKey, constant_time_eq};
use crate::crypto::random::{RandomError, SecureRandom};
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

use super::path::{AuthEvent, Authenticated, PairingIntent};

/// Service id used by every authentication message.
pub const SERVICE: u8 = 0x01;
/// Command id of the legacy / HiChain Lite challenge (`01/13`).
pub const AUTH_COMMAND: u8 = 0x13;
/// Command id of the PIN request (`01/2c`).
pub const PIN_CODE_COMMAND: u8 = 0x2c;
/// Command id of the bond-parameters exchange (`01/0f`).
pub const BOND_PARAMETERS_COMMAND: u8 = 0x0f;
/// Command id of the bond exchange (`01/0e`).
pub const BOND_COMMAND: u8 = 0x0e;

/// The legacy exchange or a shared unauthenticated exchange failed.
///
/// Port of `HuaweiAuthenticationError`, the `HuaweiAuthenticationExchanges` errors and the
/// `HuaweiPairingCoordinatorError` bond guards. Descriptions match the Swift strings because the
/// auth fixtures record them verbatim.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum LegacyError {
    /// The device support type has no legacy exchange.
    #[error("Unsupported Huawei authentication support mode 0x{0:02x}.")]
    UnsupportedMode(u8),
    /// The link parameters advertised no support type.
    #[error("Malformed Huawei authentication response: {0}")]
    MalformedResponse(String),
    /// The auth version is outside `0x01`–`0x04`.
    #[error("Unsupported Huawei authentication version 0x{0:02x}.")]
    UnsupportedAuthenticationVersion(u8),
    /// HiChain Lite's PBKDF2 algorithm selector is neither `0x00` nor `0x01`.
    #[error("Unsupported Huawei authentication algorithm 0x{0:02x}.")]
    UnsupportedAuthenticationAlgorithm(u8),
    /// The server or client nonce is not 16 bytes.
    #[error("Huawei authentication requires 16-byte nonces.")]
    InvalidNonce,
    /// A stored credential is not 16 bytes.
    #[error("The stored Huawei authentication credential has an invalid length.")]
    InvalidSecretKey,
    /// Auth mode `0x02` was started without a credential.
    #[error("This Huawei authentication mode requires a stored credential.")]
    MissingSecretKey,
    /// The watch's proof did not match the expected digest.
    #[error("The watch's Huawei authentication proof did not match.")]
    RejectedResponse,
    /// A PIN, bond-parameters or bond reply has an unexpected shape.
    #[error("Malformed Huawei authentication exchange: {0}")]
    MalformedPacket(String),
    /// The new bond credential or first-session key is not 16 bytes.
    #[error("The Huawei credential or first-session key has an invalid length.")]
    InvalidBondCredential,
    /// BondParams reported a status other than 0 or 1.
    #[error("Huawei BondParams returned an unrecognized status 0x{0:02x}.")]
    UnsupportedBondingStatus(u8),
    /// A reconnect found no existing bond on the watch.
    #[error("The watch did not report an existing bond; reconnect will not initiate a new bond.")]
    BondRequiredForReconnect,
    /// A first bind found an existing bond but no local credential.
    #[error(
        "The watch reports an existing bond but no verified local credential is available; bind stopped."
    )]
    BondStatusDoesNotMatchIntent,
    /// Legacy and HiChain Lite never leave a resumable token; `resumeBind` is classic-HiChain only.
    #[error("An interrupted Huawei credential registration is pending; no new bind was started.")]
    PendingCredentialExists,
    /// A reply arrived after the flow already finished.
    #[error("Huawei authentication returned a response for a different protocol step.")]
    UnexpectedStep,
    /// A digest helper rejected its inputs.
    #[error(transparent)]
    Digest(#[from] DigestError),
    /// A crypto primitive rejected its inputs.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    /// The PIN response failed to decrypt.
    #[error(transparent)]
    Pin(#[from] PinError),
    /// The transaction IV/counter could not be produced.
    #[error(transparent)]
    Envelope(#[from] EnvelopeError),
    /// The random source failed or ran out of scripted chunks.
    #[error(transparent)]
    Random(#[from] RandomError),
}

impl LegacyError {
    /// The Swift enum case name, as recorded in `fixtures/auth/*.json`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::UnsupportedMode(_) => "unsupportedMode",
            Self::MalformedResponse(_) => "malformedResponse",
            Self::UnsupportedAuthenticationVersion(_) => "unsupportedAuthenticationVersion",
            Self::UnsupportedAuthenticationAlgorithm(_) => "unsupportedAuthenticationAlgorithm",
            Self::InvalidNonce => "invalidNonce",
            Self::InvalidSecretKey => "invalidSecretKey",
            Self::MissingSecretKey => "missingSecretKey",
            Self::RejectedResponse => "rejectedResponse",
            Self::MalformedPacket(_) => "malformedPacket",
            Self::InvalidBondCredential => "invalidBondCredential",
            Self::UnsupportedBondingStatus(_) => "unsupportedBondingStatus",
            Self::BondRequiredForReconnect => "bondRequiredForReconnect",
            Self::BondStatusDoesNotMatchIntent => "bondStatusDoesNotMatchIntent",
            Self::PendingCredentialExists => "pendingCredentialExists",
            Self::UnexpectedStep => "unexpectedResponseStep",
            Self::Digest(_) => "digest",
            Self::Crypto(_) => "cryptographicOperationFailed",
            Self::Pin(_) => "malformedPacket",
            Self::Envelope(_) => "cryptographicOperationFailed",
            Self::Random(_) => "malformed",
        }
    }
}

/// The digest challenge the host sends in `01/13`.
///
/// Port of `HuaweiAuthExchange` (`HuaweiAuthentication.swift`). The first key and expected proof
/// are key material: `Debug` reports their lengths only and they are zeroed on drop.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct LegacyExchange {
    request_payload: Vec<u8>,
    client_nonce: [u8; 16],
    first_key: [u8; 16],
    expected_response: [u8; 32],
}

impl std::fmt::Debug for LegacyExchange {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LegacyExchange")
            .field("request_payload_len", &self.request_payload.len())
            .field("client_nonce", &"[REDACTED; 16]")
            .field("first_key", &"[REDACTED; 16]")
            .field("expected_response", &"[REDACTED; 32]")
            .finish()
    }
}

impl LegacyExchange {
    /// Builds the challenge and the expected proof.
    ///
    /// Port of `HuaweiLegacyAuthentication.makeExchange(parameters:authMode:authAlgorithm:secretKey:clientNonce:)`
    /// (`HuaweiAuthentication.swift`); spec: `HuaweiCrypto.digestChallenge`/`digestResponse` and
    /// `GetAuthRequest`.
    ///
    /// # Errors
    ///
    /// The Swift guards, in order: [`LegacyError::UnsupportedAuthenticationVersion`],
    /// [`LegacyError::UnsupportedMode`], [`LegacyError::UnsupportedAuthenticationAlgorithm`],
    /// [`LegacyError::InvalidNonce`], [`LegacyError::MissingSecretKey`],
    /// [`LegacyError::InvalidSecretKey`], a digest error or a random failure.
    pub fn new(
        parameters: &LinkParameters,
        auth_mode: u8,
        auth_algorithm: u8,
        secret_key: Option<&[u8]>,
        client_nonce: Option<&[u8; 16]>,
        random: &dyn SecureRandom,
    ) -> Result<Self, LegacyError> {
        if !(0x01..=0x04).contains(&parameters.authentication_version) {
            return Err(LegacyError::UnsupportedAuthenticationVersion(
                parameters.authentication_version,
            ));
        }
        if auth_mode != 0x00 && auth_mode != 0x02 {
            return Err(LegacyError::UnsupportedMode(auth_mode));
        }
        if auth_mode == 0x02 && auth_algorithm != 0x00 && auth_algorithm != 0x01 {
            return Err(LegacyError::UnsupportedAuthenticationAlgorithm(
                auth_algorithm,
            ));
        }
        let client_nonce = match client_nonce {
            Some(nonce) => *nonce,
            None => {
                let nonce = random.bytes(16)?;
                <[u8; 16]>::try_from(nonce.as_slice()).map_err(|_| LegacyError::InvalidNonce)?
            }
        };
        let mut double_nonce = Vec::with_capacity(32);
        double_nonce.extend_from_slice(&parameters.server_nonce);
        double_nonce.extend_from_slice(&client_nonce);
        let mut packet_nonce = Vec::with_capacity(18);
        packet_nonce.extend_from_slice(&[0x00, parameters.authentication_version]);
        packet_nonce.extend_from_slice(&client_nonce);

        let (challenge, expected_response, first_key) = if auth_mode == 0x02 {
            let secret_key = secret_key
                .filter(|key| !key.is_empty())
                .ok_or(LegacyError::MissingSecretKey)?;
            if parameters.authentication_version == 0x02 {
                if secret_key.len() != 16 {
                    return Err(LegacyError::InvalidSecretKey);
                }
                let challenge =
                    digest::hi_chain_lite_v2_proof(secret_key, &[0x01, 0x00], &double_nonce)?;
                let response =
                    digest::hi_chain_lite_v2_proof(secret_key, &[0x01, 0x10], &double_nonce)?;
                let first_key =
                    <[u8; 16]>::try_from(secret_key).map_err(|_| LegacyError::InvalidSecretKey)?;
                (challenge, response, first_key)
            } else {
                let challenge_material = digest::hi_chain_lite_digest(
                    &[0x01, 0x00],
                    secret_key,
                    &double_nonce,
                    parameters.authentication_version,
                    auth_algorithm,
                )?;
                let response_material = digest::hi_chain_lite_digest(
                    &[0x01, 0x10],
                    secret_key,
                    &double_nonce,
                    parameters.authentication_version,
                    auth_algorithm,
                )?;
                (
                    challenge_material.proof,
                    response_material.proof,
                    challenge_material.first_key,
                )
            }
        } else {
            let marker: &[u8] = if parameters.authentication_version == 0x04 {
                &[0x04, 0x00]
            } else {
                &[0x01, 0x00]
            };
            let challenge_material =
                digest::direct_digest(marker, &double_nonce, parameters.authentication_version)?;
            let response_material = digest::direct_digest(
                &[0x01, 0x10],
                &double_nonce,
                parameters.authentication_version,
            )?;
            (
                challenge_material.proof,
                response_material.proof,
                challenge_material.first_key,
            )
        };

        let mut fields = vec![
            TlvField::new(0x01, challenge.to_vec()),
            TlvField::new(0x02, packet_nonce),
        ];
        if auth_mode == 0x02 {
            fields.push(TlvField::new(0x03, vec![auth_algorithm]));
        }
        Ok(Self {
            request_payload: Tlv::encode(&fields),
            client_nonce,
            first_key,
            expected_response,
        })
    }

    /// The serialised `01/13` request payload.
    #[must_use]
    pub fn request_payload(&self) -> &[u8] {
        &self.request_payload
    }

    /// The client nonce used in the packet nonce.
    #[must_use]
    pub fn client_nonce(&self) -> &[u8; 16] {
        &self.client_nonce
    }

    /// The first-session key the bond request encrypts with (legacy and Lite mode `0x02`).
    #[must_use]
    pub fn first_key(&self) -> &[u8; 16] {
        &self.first_key
    }

    /// Verifies the `01/13` reply.
    ///
    /// Port of `HuaweiAuthExchange.verify(responsePayload:)` (`HuaweiAuthentication.swift`); spec:
    /// `GetAuthRequest.processResponse`. Exactly one 32-byte tag-`0x01` proof must match.
    ///
    /// # Errors
    ///
    /// [`LegacyError::MalformedResponse`] for a malformed TLV/proof and
    /// [`LegacyError::RejectedResponse`] for a mismatch.
    pub fn verify(&self, payload: &[u8]) -> Result<(), LegacyError> {
        let tlv = Tlv::parse(payload)
            .map_err(|error| LegacyError::MalformedResponse(error.to_string()))?;
        let mut proofs = tlv.all(0x01);
        let Some(actual) = proofs.next() else {
            return Err(LegacyError::MalformedResponse(
                "tag 0x01 must contain a 32-byte proof".to_owned(),
            ));
        };
        if proofs.next().is_some() || actual.len() != self.expected_response.len() {
            return Err(LegacyError::MalformedResponse(
                "tag 0x01 must contain a 32-byte proof".to_owned(),
            ));
        }
        if !constant_time_eq(actual, &self.expected_response) {
            return Err(LegacyError::RejectedResponse);
        }
        Ok(())
    }
}

/// The `01/2c` PIN request payload.
///
/// Port of `HuaweiAuthenticationExchanges.pinCodeRequestPayload()`
/// (`HuaweiAuthenticationExchanges.swift`); spec: `DeviceConfig.PinCode.Request`.
#[must_use]
pub fn pin_code_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Parses and decrypts a `01/2c` PIN reply.
///
/// Port of `HuaweiAuthenticationExchanges.parsePinCode(_:authVersion:encryptionMethod:)`
/// (`HuaweiAuthenticationExchanges.swift`); the decryption itself is lane B1's
/// [`crate::crypto::pin::parse_pin_code`].
///
/// # Errors
///
/// [`LegacyError::Pin`] with the Swift `malformedPacket` description.
pub fn parse_pin_code(
    payload: &[u8],
    auth_version: u8,
    encryption_method: u8,
) -> Result<Pin, LegacyError> {
    pin::parse_pin_code(payload, auth_version, encryption_method).map_err(LegacyError::from)
}

/// The `01/0f` bond-parameters reply.
///
/// Port of `HuaweiBondParameters` (`HuaweiAuthenticationExchanges.swift`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BondParameters {
    /// `0x00` or `0x01`; the Swift code does not infer their meaning.
    pub status: u8,
    /// The transaction-encryption counter the watch currently uses.
    pub encryption_counter: u32,
}

impl BondParameters {
    /// Port of `HuaweiBondParameters.requiresBondRequest(isHiChainLite:)`: legacy skips the bond
    /// request for status `0x01`, HiChain Lite always sends it.
    #[must_use]
    pub const fn requires_bond_request(&self, is_hi_chain_lite: bool) -> bool {
        is_hi_chain_lite || self.status != 0x01
    }
}

/// Builds the `01/0f` bond-parameters request.
///
/// Port of `HuaweiAuthenticationExchanges.bondParametersRequestPayload(identity:)`
/// (`HuaweiAuthenticationExchanges.swift`). The caller supplies the already-validated client
/// identity fields (serial and `FF:FF:FF:xx:xx:xx` address as ASCII) so this module stays free of
/// the credential-store identity type.
#[must_use]
pub fn bond_parameters_request_payload(serial: &[u8], address: &[u8]) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x01, Vec::new()),
        TlvField::new(0x03, serial.to_vec()),
        TlvField::new(0x04, vec![0x02]),
        TlvField::new(0x05, Vec::new()),
        TlvField::new(0x07, address.to_vec()),
        TlvField::new(0x09, Vec::new()),
    ])
}

/// Parses the `01/0f` bond-parameters reply.
///
/// Port of `HuaweiAuthenticationExchanges.parseBondParameters(_:)`
/// (`HuaweiAuthenticationExchanges.swift`); spec: `DeviceConfig.BondParams.Response`.
///
/// # Errors
///
/// [`LegacyError::MalformedPacket`] for a missing/duplicate/wrong-length field and
/// [`LegacyError::UnsupportedBondingStatus`] for a status outside `0x00`/`0x01`.
pub fn parse_bond_parameters(payload: &[u8]) -> Result<BondParameters, LegacyError> {
    let tlv =
        Tlv::parse(payload).map_err(|error| LegacyError::MalformedPacket(error.to_string()))?;
    let status = unique_exchange_value(&tlv, 0x01)?;
    let counter = unique_exchange_value(&tlv, 0x09)?;
    let (Some(status), Some(counter)) = (status, counter) else {
        return Err(LegacyError::MalformedPacket(
            "BondParams response requires status and encryption counter".to_owned(),
        ));
    };
    if status.len() != 1 {
        return Err(LegacyError::MalformedPacket(
            "BondParams status must be one byte".to_owned(),
        ));
    }
    if counter.len() != 4 {
        return Err(LegacyError::MalformedPacket(
            "BondParams encryption counter must be four bytes".to_owned(),
        ));
    }
    let status = status[0];
    if status != 0x00 && status != 0x01 {
        return Err(LegacyError::UnsupportedBondingStatus(status));
    }
    let encryption_counter = counter
        .iter()
        .fold(0_u32, |value, byte| (value << 8) | u32::from(*byte));
    Ok(BondParameters {
        status,
        encryption_counter,
    })
}

/// Builds the `01/0e` bond request.
///
/// Port of `HuaweiAuthenticationExchanges.bondRequestPayload(identity:credential:authenticationMode:authVersion:firstKey:encryptionMethod:deviceBluetoothAddress:iv:)`
/// (`HuaweiAuthenticationExchanges.swift`); spec: `DeviceConfig.Bond.Request`.
///
/// # Errors
///
/// [`LegacyError::InvalidBondCredential`] when the credential or first key is not 16 bytes, a
/// digest error from the address-key derivation, or a crypto error from encryption.
#[allow(clippy::too_many_arguments)]
pub fn bond_request_payload(
    serial: &[u8],
    credential: &[u8],
    authentication_mode: u8,
    auth_version: u8,
    first_key: &[u8],
    encryption_method: u8,
    device_bluetooth_address: &str,
    iv: &[u8],
) -> Result<Vec<u8>, LegacyError> {
    if credential.len() != 16 || first_key.len() != 16 {
        return Err(LegacyError::InvalidBondCredential);
    }
    let encryption_key = if authentication_mode == 0x02 {
        first_key.to_vec()
    } else {
        digest::derive_bond_encryption_key(auth_version, device_bluetooth_address)?.to_vec()
    };
    let encrypted_credential =
        primitives::encrypt(credential, &encryption_key, encryption_method, iv)?;
    Ok(Tlv::encode(&[
        TlvField::new(0x01, Vec::new()),
        TlvField::new(0x03, vec![0x00]),
        TlvField::new(0x05, serial.to_vec()),
        TlvField::new(0x06, encrypted_credential),
        TlvField::new(0x07, iv.to_vec()),
    ]))
}

/// Validates the `01/0e` bond reply.
///
/// Port of `HuaweiAuthenticationExchanges.parseBondResponse(_:)`
/// (`HuaweiAuthenticationExchanges.swift`); the watch replies with an empty body.
///
/// # Errors
///
/// [`LegacyError::MalformedPacket`] when the payload is not TLV.
pub fn parse_bond_response(payload: &[u8]) -> Result<(), LegacyError> {
    Tlv::parse(payload).map_err(|error| LegacyError::MalformedPacket(error.to_string()))?;
    Ok(())
}

/// Reads at most one value for `tag`, mirroring `HuaweiAuthenticationExchanges.uniqueValue`.
fn unique_exchange_value(tlv: &Tlv, tag: u8) -> Result<Option<&[u8]>, LegacyError> {
    let mut values = tlv.all(tag);
    let first = values.next();
    if values.next().is_some() {
        return Err(LegacyError::MalformedPacket(format!(
            "tag 0x{tag:02x} is duplicated"
        )));
    }
    Ok(first)
}

/// Whether a legacy bind must perform the bond exchange.
///
/// Port of `HuaweiLegacyBondPolicy` (`HuaweiPairingCoordinator.swift`). The CLI never bonds during
/// reconnect; `Required` is the pairing default.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LegacyBondPolicy {
    /// Run `01/0f`/`01/0e` after authentication.
    Required,
    /// Stop after `01/13` (the Swift `notRequired` policy).
    NotRequired,
}

/// A legacy authentication flow step.
#[derive(Debug)]
pub enum LegacyProgress {
    /// Send this message; apply `events` first.
    Send {
        /// The next `0x01` service request.
        message: Message,
        /// Credential events produced by the reply that was just consumed.
        events: Vec<AuthEvent>,
    },
    /// Authentication, and the requested bond, finished.
    Complete(Authenticated),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LegacyStep {
    AwaitAuth,
    AwaitBondParameters,
    AwaitBond,
    Done,
}

/// Sans-IO legacy authentication flow.
///
/// Port of `HuaweiAuthenticationCoordinator.authenticateLegacy` (`HuaweiPairingCoordinator.swift`):
/// `01/13`, then `01/0f`/`01/0e` when the policy requires it. Session-1 supplies the parsed link
/// parameters, the client identity bytes and the stored credential; the flow never does I/O.
pub struct LegacyFlow<'a> {
    parameters: LinkParameters,
    random: &'a dyn SecureRandom,
    intent: PairingIntent,
    bond_policy: LegacyBondPolicy,
    serial: Vec<u8>,
    bond_address: Vec<u8>,
    device_address: String,
    credential: AuthToken,
    pending_issued: bool,
    exchange: LegacyExchange,
    step: LegacyStep,
    next_counter: u32,
}

impl<'a> LegacyFlow<'a> {
    /// Resolves the credential and builds the `01/13` challenge.
    ///
    /// Port of the guards and `resolveCredential` call in
    /// `HuaweiAuthenticationCoordinator.authenticateLegacy`. A first bind without a supplied
    /// credential draws a fresh 16-byte credential, exactly as `resolveCredential` does; the
    /// resulting [`AuthEvent::PendingCredentialIssued`] arrives from [`Self::start`].
    ///
    /// # Errors
    ///
    /// [`LegacyError::UnsupportedMode`] when the support type is not `0x00`,
    /// [`LegacyError::PendingCredentialExists`] for `resumeBind`,
    /// [`LegacyError::MissingSecretKey`] for a reconnect without a credential,
    /// [`LegacyError::InvalidBondCredential`] for a wrong-length credential, and every
    /// [`LegacyExchange::new`] error.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        parameters: &LinkParameters,
        auth_algorithm: u8,
        client_nonce: Option<&[u8; 16]>,
        intent: PairingIntent,
        credential: Option<&AuthToken>,
        bond_policy: LegacyBondPolicy,
        serial: &[u8],
        bond_address: &[u8],
        device_address: &str,
        random: &'a dyn SecureRandom,
    ) -> Result<Self, LegacyError> {
        if parameters.device_support_type != Some(0x00) {
            return Err(match parameters.device_support_type {
                Some(mode) => LegacyError::UnsupportedMode(mode),
                None => LegacyError::MalformedResponse(
                    "link-parameters response is missing device support type".to_owned(),
                ),
            });
        }
        // The coordinator validates the auth version before any credential is drawn.
        if !(0x01..=0x04).contains(&parameters.authentication_version) {
            return Err(LegacyError::UnsupportedAuthenticationVersion(
                parameters.authentication_version,
            ));
        }
        if intent == PairingIntent::ResumeBind {
            return Err(LegacyError::PendingCredentialExists);
        }
        let (credential, pending_issued) = resolve_credential(intent, credential, random)?;
        let exchange =
            LegacyExchange::new(parameters, 0x00, auth_algorithm, None, client_nonce, random)?;
        Ok(Self {
            parameters: parameters.clone(),
            random,
            intent,
            bond_policy,
            serial: serial.to_vec(),
            bond_address: bond_address.to_vec(),
            device_address: device_address.to_owned(),
            credential,
            pending_issued,
            exchange,
            step: LegacyStep::AwaitAuth,
            next_counter: 0,
        })
    }

    /// Sends the challenge.
    pub fn start(&mut self) -> LegacyProgress {
        let events = self.pending_event();
        LegacyProgress::Send {
            message: Message::new(
                SERVICE,
                AUTH_COMMAND,
                self.exchange.request_payload().to_vec(),
            ),
            events,
        }
    }

    /// Consumes the reply to the last request.
    ///
    /// # Errors
    ///
    /// [`LegacyError::RejectedResponse`] for a bad proof, the bond guards, and every exchange
    /// parsing error.
    pub fn receive(&mut self, payload: &[u8]) -> Result<LegacyProgress, LegacyError> {
        match self.step {
            LegacyStep::AwaitAuth => {
                self.exchange.verify(payload)?;
                if self.bond_policy == LegacyBondPolicy::NotRequired {
                    self.step = LegacyStep::Done;
                    return Ok(LegacyProgress::Complete(self.authenticated(0)));
                }
                self.step = LegacyStep::AwaitBondParameters;
                Ok(LegacyProgress::Send {
                    message: Message::new(
                        SERVICE,
                        BOND_PARAMETERS_COMMAND,
                        bond_parameters_request_payload(&self.serial, &self.bond_address),
                    ),
                    events: Vec::new(),
                })
            }
            LegacyStep::AwaitBondParameters => {
                let parameters = parse_bond_parameters(payload)?;
                if !parameters.requires_bond_request(false) {
                    if self.intent == PairingIntent::FirstBind {
                        return Err(LegacyError::BondStatusDoesNotMatchIntent);
                    }
                    self.step = LegacyStep::Done;
                    return Ok(LegacyProgress::Complete(
                        self.authenticated(parameters.encryption_counter),
                    ));
                }
                if self.intent != PairingIntent::FirstBind {
                    return Err(LegacyError::BondRequiredForReconnect);
                }
                let support_type = self.parameters.device_support_type.unwrap_or_default();
                let (iv, next_counter) =
                    envelope::next_iv(parameters.encryption_counter, support_type, self.random)?;
                let payload = bond_request_payload(
                    &self.serial,
                    self.credential.as_bytes(),
                    0x00,
                    self.parameters.authentication_version,
                    self.exchange.first_key(),
                    self.parameters.encryption_method,
                    &self.device_address,
                    &iv,
                )?;
                self.next_counter = next_counter;
                self.step = LegacyStep::AwaitBond;
                Ok(LegacyProgress::Send {
                    message: Message::new(SERVICE, BOND_COMMAND, payload),
                    events: Vec::new(),
                })
            }
            LegacyStep::AwaitBond => {
                parse_bond_response(payload)?;
                self.step = LegacyStep::Done;
                Ok(LegacyProgress::Complete(
                    self.authenticated(self.next_counter),
                ))
            }
            LegacyStep::Done => Err(LegacyError::UnexpectedStep),
        }
    }

    fn authenticated(&self, encryption_counter: u32) -> Authenticated {
        Authenticated {
            session_key: SessionKey::new(self.credential.as_bytes().to_vec()),
            encryption_counter,
        }
    }

    fn pending_event(&mut self) -> Vec<AuthEvent> {
        if self.pending_issued {
            self.pending_issued = false;
            vec![AuthEvent::PendingCredentialIssued(self.credential.clone())]
        } else {
            Vec::new()
        }
    }
}

/// Resolves the stored credential or draws a new one, as `resolveCredential` does.
///
/// Port of `HuaweiAuthenticationCoordinator.resolveCredential`
/// (`HuaweiPairingCoordinator.swift`). Shared with the HiChain Lite flow.
pub(super) fn resolve_credential(
    intent: PairingIntent,
    credential: Option<&AuthToken>,
    random: &dyn SecureRandom,
) -> Result<(AuthToken, bool), LegacyError> {
    match intent {
        PairingIntent::FirstBind => {
            let credential = match credential {
                Some(credential) => credential.clone(),
                None => {
                    let bytes = random.bytes(16)?;
                    if bytes.len() != 16 {
                        return Err(LegacyError::InvalidBondCredential);
                    }
                    AuthToken::new(bytes)
                }
            };
            if credential.len() != 16 {
                return Err(LegacyError::InvalidBondCredential);
            }
            // A first bind always registers a pending credential, even when the caller supplied
            // the bytes (the fixture replay does), exactly like `resolveCredential`.
            Ok((credential, true))
        }
        PairingIntent::Reconnect => {
            let credential = credential.ok_or(LegacyError::MissingSecretKey)?;
            if credential.len() != 16 {
                return Err(LegacyError::InvalidBondCredential);
            }
            Ok((credential.clone(), false))
        }
        PairingIntent::ResumeBind => Err(LegacyError::PendingCredentialExists),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::link;

    fn parameters(payload: &[u8]) -> LinkParameters {
        link::parse_typed(payload).expect("link parameters")
    }

    #[test]
    fn bond_parameters_accept_only_the_two_reference_statuses() {
        // HuaweiAuthenticationExchanges.parseBondParameters; AuthenticationExchangeTests.
        let parsed = parse_bond_parameters(&[0x01, 0x01, 0x00, 0x09, 0x04, 0x01, 0x02, 0x03, 0x04])
            .expect("bond parameters");
        assert_eq!(
            parsed,
            BondParameters {
                status: 0,
                encryption_counter: 0x0102_0304
            }
        );
        assert!(parsed.requires_bond_request(false));
        assert!(
            !BondParameters {
                status: 1,
                encryption_counter: 0
            }
            .requires_bond_request(false)
        );
        assert!(
            BondParameters {
                status: 1,
                encryption_counter: 0
            }
            .requires_bond_request(true)
        );
        assert_eq!(
            parse_bond_parameters(&[0x01, 0x01, 0x02, 0x09, 0x04, 0, 0, 0, 0]),
            Err(LegacyError::UnsupportedBondingStatus(2))
        );
    }

    #[test]
    fn pin_request_and_bond_request_use_the_reference_field_order() {
        assert_eq!(pin_code_request_payload(), vec![0x01, 0x00]);
        let payload = bond_parameters_request_payload(b"102030", b"FF:FF:FF:10:20:30");
        assert_eq!(
            payload,
            vec![
                0x01, 0x00, 0x03, 0x06, b'1', b'0', b'2', b'0', b'3', b'0', 0x04, 0x01, 0x02, 0x05,
                0x00, 0x07, 0x11, b'F', b'F', b':', b'F', b'F', b':', b'F', b'F', b':', b'1', b'0',
                b':', b'2', b'0', b':', b'3', b'0', 0x09, 0x00,
            ]
        );
        assert_eq!(
            bond_request_payload(
                b"102030",
                &[0u8; 15],
                0x00,
                0x01,
                &[0x77; 16],
                0x00,
                "AA:BB:CC:DD:EE:FF",
                &[0x33; 16]
            ),
            Err(LegacyError::InvalidBondCredential)
        );
    }

    #[test]
    fn exchange_guards_follow_the_swift_order() {
        // The legacy fixture's link-parameters reply (auth version 1, support type 0).
        let payload = hex::decode(
            "010102020200f4030200140402000005120001000102030405060708090a0b0c0d0e0f0701000801000901000c0100",
        )
        .expect("hex");
        let parameters = parameters(&payload);
        let random = crate::crypto::random::ScriptedRandom::new([vec![0x11; 16]]);
        assert_eq!(
            LegacyExchange::new(&parameters, 0x02, 0x00, None, Some(&[0x22; 16]), &random),
            Err(LegacyError::MissingSecretKey)
        );
        assert_eq!(
            LegacyExchange::new(
                &parameters,
                0x02,
                0x02,
                Some(&[0x33; 16]),
                Some(&[0x22; 16]),
                &random
            ),
            Err(LegacyError::UnsupportedAuthenticationAlgorithm(0x02))
        );
        assert_eq!(
            LegacyExchange::new(&parameters, 0x01, 0x00, None, Some(&[0x22; 16]), &random),
            Err(LegacyError::UnsupportedMode(0x01))
        );
    }
}
