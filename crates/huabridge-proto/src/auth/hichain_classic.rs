//! Classic HiChain 3 authentication (`01/28` JSON steps). Lane B2.
//!
//! Port of `HuaweiHiChainClassicExchange` and `HuaweiHiChainClassicFlow`
//! (`macos/Sources/HuaweiWatchCore/HuaweiHiChainClassic.swift`); spec:
//! `service/devices/huawei/requests/GetHiChainRequest.java` and
//! `devices/huawei/packets/DeviceConfig.java` (`HiChain`). The documented Fit 4 quirks in
//! `docs/fit4-connection-flow.md` are implemented here:
//!
//! - HiChain JSON is NUL-terminated; trailing `0x00` bytes are stripped before parsing.
//! - JSON steps require an exact request-ID echo.
//! - A non-JSON result frame (framing tag `04` ≠ `0`) is matched by its tag-`02` operation code,
//!   because the Fit 4 echoes `0000000000000000` in op 2.
//! - A step can be **refused**: the watch answers with `errorCode` ≠ 0 instead of the step's
//!   fields. The Fit 4 sends `-1` at the first op-2 step once Huawei Health on the phone took the
//!   watch back (`docs/fit4-connection-flow.md`, credential lifecycle). That reply carries no
//!   request-id echo, so it answers whichever HiChain step is outstanding and surfaces as
//!   [`ClassicError::PeerRefused`].
//!
//! The flow is sans-IO: [`ClassicExchange`] mirrors the Swift exchange (`start`/`receive`) and
//! [`ClassicFlow`] runs op 1 and op 2 in sequence and reports credential events. Session-1 feeds
//! the replies over a transport.

use std::collections::BTreeMap;
use std::fmt;
use std::fmt::Write as _;

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Nonce, Payload};
use serde_json::{Map, Value, json};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

use crate::crypto::pin::Pin;
use crate::crypto::primitives::{self, AuthToken, CryptoError, SessionKey};
use crate::crypto::random::{RandomError, SecureRandom};
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

use super::path::{AuthEvent, PairingIntent};

/// Service id of the classic HiChain operation.
pub const SERVICE: u8 = 0x01;
/// Command id of the classic HiChain operation (`01/28`).
pub const COMMAND: u8 = 0x28;
/// Gadgetbridge's `HuaweiConstants.GROUP_ID`.
pub const GROUP_ID: &str = "7B0BC0CBCE474F6C238D9661C63400B797B166EA7849B3A370FC73A9A236E989";

/// Classic HiChain rejected its inputs or a peer response.
///
/// Port of `HuaweiHiChainClassicError` (`HuaweiHiChainClassic.swift`). Descriptions match the
/// Swift `errorDescription` strings because the auth fixtures record them verbatim.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ClassicError {
    /// The operation code is neither `0x01` (auth) nor `0x02` (bind/reconnect).
    #[error("Unsupported classic Huawei HiChain operation 0x{0:02x}.")]
    InvalidOperation(u8),
    /// The self auth id is not 32 uppercase-hex ASCII bytes.
    #[error("The Huawei HiChain client identity is malformed.")]
    InvalidIdentity,
    /// A first bind has no PIN.
    #[error("The Huawei HiChain first-bind PIN is missing.")]
    InvalidPinCode,
    /// A JSON step or result frame has an unexpected shape.
    #[error("Malformed classic Huawei HiChain response: {0}")]
    MalformedResponse(String),
    /// The watch refused a HiChain step with a nonzero `errorCode`.
    ///
    /// The Fit 4 answers the first op-2 step this way (`errorCode` `-1`) when it no longer holds
    /// this Mac's token, for example after Huawei Health on the phone reconnected
    /// (`docs/fit4-connection-flow.md`, credential lifecycle).
    #[error(
        "The watch refused the authentication step {step} (code {code}){}",
        refusal_suffix(reason)
    )]
    PeerRefused {
        /// HiChain protocol step (1–4) the refusal answered.
        step: u8,
        /// The watch's `errorCode`; a protocol status, never a secret.
        code: i64,
        /// Redacted `groupErrorMsg`, when the watch sent a non-empty string.
        reason: Option<String>,
    },
    /// The reply belongs to a different step or operation.
    #[error("Huawei HiChain returned a response for a different protocol step.")]
    UnexpectedResponseStep,
    /// A peer proof did not match, or the auth token failed to authenticate.
    #[error("A Huawei HiChain peer proof did not match.")]
    PeerProofRejected,
    /// The response framing byte has no known meaning.
    #[error("Unsupported classic Huawei HiChain response framing 0x{0:02x}.")]
    UnsupportedResponseType(u8),
    /// The decrypted auth token is not 16, 24 or 32 bytes.
    #[error("Huawei HiChain returned an invalid authentication credential.")]
    InvalidCredential,
    /// An op-2 exchange was started without a stored auth token.
    #[error("This Huawei authentication mode requires a stored credential.")]
    MissingSecretKey,
    /// The random source returned a value of the wrong length.
    #[error("Malformed Huawei packet: {0}")]
    Protocol(String),
    /// A crypto primitive rejected its inputs.
    #[error(transparent)]
    Crypto(#[from] CryptoError),
    /// The random source failed or ran out of scripted chunks.
    #[error(transparent)]
    Random(#[from] RandomError),
}

impl ClassicError {
    /// The Swift enum case name, as recorded in `fixtures/auth/*.json`.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::InvalidOperation(_) => "invalidOperation",
            Self::InvalidIdentity => "invalidIdentity",
            Self::InvalidPinCode => "invalidPinCode",
            Self::MalformedResponse(_) => "malformedResponse",
            Self::PeerRefused { .. } => "peerRefused",
            Self::UnexpectedResponseStep => "unexpectedResponseStep",
            Self::PeerProofRejected => "peerProofRejected",
            Self::UnsupportedResponseType(_) => "unsupportedResponseType",
            Self::InvalidCredential => "invalidCredential",
            Self::MissingSecretKey => "missingSecretKey",
            Self::Protocol(_) => "malformed",
            Self::Crypto(_) => "cryptographicOperationFailed",
            Self::Random(_) => "malformed",
        }
    }
}

/// One incoming HiChain protocol step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResponseStep {
    One,
    Two,
    Three,
    Four,
}

/// A parsed `01/28` watch reply.
enum ParsedKind {
    /// The step's own fields, ready for verification.
    Step(ParsedResponse),
    /// The watch refused the step with a nonzero `errorCode`.
    ///
    /// The protocol step is not in the reply; the exchange fills it from the step it was
    /// waiting for.
    Refused {
        /// The watch's `errorCode`.
        code: i64,
        /// Redacted free text, when the watch sent a non-empty string.
        reason: Option<String>,
    },
}

/// The parsed form of a watch reply, before the exchange verifies anything.
struct ParsedResponse {
    step: ResponseStep,
    request_id: Option<[u8; 8]>,
    is_result_frame: bool,
    operation_code: Option<u8>,
    iso_salt: Option<[u8; 16]>,
    peer_auth_id: Option<Vec<u8>>,
    peer_token: Option<[u8; 32]>,
    return_code_mac: Option<[u8; 32]>,
    nonce: Option<[u8; 12]>,
    encrypted_auth_token: Option<Vec<u8>>,
}

impl ParsedResponse {
    /// Port of `HuaweiHiChainResponse.correlates(requestID:operationCode:)`.
    ///
    /// Gadgetbridge never correlates by request id. JSON steps keep the strict echo check; the
    /// final non-JSON result frame is matched by operation code instead, because the Watch Fit 4's
    /// op-2 result frame does not echo the request id (`docs/fit4-connection-flow.md`).
    fn correlates(&self, request_id: u64, operation_code: u8) -> bool {
        if self.is_result_frame {
            return self
                .operation_code
                .is_none_or(|code| code == operation_code);
        }
        self.request_id
            .is_none_or(|echo| echo == request_id.to_be_bytes())
    }
}

/// Parses a HiChain watch reply payload.
///
/// Port of `HuaweiHiChainClassicExchange.parseResponse(_:)` (`HuaweiHiChainClassic.swift`); spec:
/// `DeviceConfig.HiChain.Response.parseTlv` and Gadgetbridge's `GetHiChainRequest.processResponse`.
fn parse_response(payload: &[u8]) -> Result<ParsedKind, ClassicError> {
    let tlv =
        Tlv::parse(payload).map_err(|error| ClassicError::MalformedResponse(error.to_string()))?;
    let type_value = unique_value(&tlv, 0x04)?.ok_or_else(|| {
        ClassicError::MalformedResponse("missing or invalid framing type".to_owned())
    })?;
    if type_value.len() != 1 {
        return Err(ClassicError::MalformedResponse(
            "missing or invalid framing type".to_owned(),
        ));
    }
    let request_id = match unique_value(&tlv, 0x03)? {
        Some(value) if value.len() == 8 => Some(<[u8; 8]>::try_from(value).map_err(|_| {
            ClassicError::MalformedResponse("request ID must be eight bytes".to_owned())
        })?),
        Some(_) => {
            return Err(ClassicError::MalformedResponse(
                "request ID must be eight bytes".to_owned(),
            ));
        }
        None => None,
    };

    if type_value[0] != 0x00 {
        let operation_code = match unique_value(&tlv, 0x02)? {
            Some(value) if value.len() == 1 => Some(value[0]),
            _ => None,
        };
        return Ok(ParsedKind::Step(ParsedResponse {
            step: ResponseStep::Four,
            request_id,
            is_result_frame: true,
            operation_code,
            iso_salt: None,
            peer_auth_id: None,
            peer_token: None,
            return_code_mac: None,
            nonce: None,
            encrypted_auth_token: None,
        }));
    }

    // The Watch Fit 4 NUL-terminates the JSON string (observed). Android's org.json, used by
    // Gadgetbridge, ignores trailing bytes; Foundation's JSONSerialization does not.
    let raw_json = unique_value(&tlv, 0x01)?
        .ok_or_else(|| ClassicError::MalformedResponse("missing JSON payload".to_owned()))?;
    let json = json_payload(raw_json)?;
    let envelope = json.envelope;
    let body = json.payload;
    if let Some(error_code) = body.get("errorCode").and_then(Value::as_i64)
        && error_code != 0
    {
        // The code is a protocol status, not a secret; it is the only clue to why the watch
        // refused the step, so keep it in the error.
        log_non_string_refusal_fields(&body, &envelope);
        let reason = body
            .get("groupErrorMsg")
            .and_then(Value::as_str)
            .map(redact_peer_text)
            .filter(|text| !text.is_empty());
        return Ok(ParsedKind::Refused {
            code: error_code,
            reason,
        });
    }

    if body.contains_key("isoSalt") {
        let salt = hex_field(&body, "isoSalt")?;
        let auth_id = hex_field(&body, "peerAuthId")?;
        let token = hex_field(&body, "token")?;
        let user_type = body
            .get("peerUserType")
            .and_then(Value::as_i64)
            .filter(|value| *value >= 0);
        if salt.len() != 16 || auth_id.is_empty() || token.len() != 32 || user_type.is_none() {
            return Err(ClassicError::MalformedResponse(
                "invalid step-one fields".to_owned(),
            ));
        }
        return Ok(ParsedKind::Step(ParsedResponse {
            step: ResponseStep::One,
            request_id,
            is_result_frame: false,
            operation_code: None,
            iso_salt: Some(fixed::<16>(&salt, "invalid step-one fields")?),
            peer_auth_id: Some(auth_id),
            peer_token: Some(fixed::<32>(&token, "invalid step-one fields")?),
            return_code_mac: None,
            nonce: None,
            encrypted_auth_token: None,
        }));
    }
    if body.contains_key("returnCodeMac") {
        let mac = hex_field(&body, "returnCodeMac")?;
        if mac.len() != 32 {
            return Err(ClassicError::MalformedResponse(
                "invalid step-two proof".to_owned(),
            ));
        }
        return Ok(ParsedKind::Step(ParsedResponse {
            step: ResponseStep::Two,
            request_id,
            is_result_frame: false,
            operation_code: None,
            iso_salt: None,
            peer_auth_id: None,
            peer_token: None,
            return_code_mac: Some(fixed::<32>(&mac, "invalid step-two proof")?),
            nonce: None,
            encrypted_auth_token: None,
        }));
    }
    if body.contains_key("encAuthToken") {
        let nonce = hex_field(&body, "nonce")?;
        let token = hex_field(&body, "encAuthToken")?;
        if nonce.len() != 12 || token.len() < 16 {
            return Err(ClassicError::MalformedResponse(
                "invalid step-three fields".to_owned(),
            ));
        }
        return Ok(ParsedKind::Step(ParsedResponse {
            step: ResponseStep::Three,
            request_id,
            is_result_frame: false,
            operation_code: None,
            iso_salt: None,
            peer_auth_id: None,
            peer_token: None,
            return_code_mac: None,
            nonce: Some(fixed::<12>(&nonce, "invalid step-three fields")?),
            encrypted_auth_token: Some(token),
        }));
    }
    Err(ClassicError::MalformedResponse(
        "unrecognized JSON step".to_owned(),
    ))
}

/// The decoded HiChain JSON envelope and its `payload` object.
struct HiChainJson {
    envelope: Map<String, Value>,
    payload: Map<String, Value>,
}

/// Strips trailing NUL bytes and returns the JSON envelope and its `payload` object.
fn json_payload(raw: &[u8]) -> Result<HiChainJson, ClassicError> {
    let mut json = raw.to_vec();
    while json.last() == Some(&0x00) {
        json.pop();
    }
    let value: Value = serde_json::from_slice(&json)
        .map_err(|_| ClassicError::MalformedResponse("missing JSON payload".to_owned()))?;
    let envelope = value
        .as_object()
        .cloned()
        .ok_or_else(|| ClassicError::MalformedResponse("missing JSON payload".to_owned()))?;
    let payload = envelope
        .get("payload")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| ClassicError::MalformedResponse("missing JSON payload".to_owned()))?;
    Ok(HiChainJson { envelope, payload })
}

/// Logs the JSON type of a refusal's free-text fields when they are not strings.
///
/// The live 2026-11-23 refusal carried `groupErrorMsg` and `message` but neither came out as a
/// non-empty string, so the text stays `None`; the type is the one clue. Never logs the value:
/// a real refusal could quote an identifier (`docs/fit4-connection-flow.md`, credential lifecycle).
fn log_non_string_refusal_fields(payload: &Map<String, Value>, envelope: &Map<String, Value>) {
    for key in ["groupErrorMsg", "message"] {
        let value = payload.get(key).or_else(|| envelope.get(key));
        let Some(value) = value else { continue };
        if !value.is_string() {
            tracing::debug!(
                field = key,
                json_type = json_type_name(value),
                "HiChain refusal field is not a string"
            );
        }
    }
}

/// The JSON type name of a value, for the refusal trace.
fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Appends a redacted refusal reason to the [`ClassicError::PeerRefused`] description.
fn refusal_suffix(reason: &Option<String>) -> String {
    reason
        .as_deref()
        .map(|text| format!(": {text}"))
        .unwrap_or_default()
}

/// Reads one hexadecimal JSON field, reproducing Swift's `hexField`/`decodeHex` errors.
fn hex_field(body: &Map<String, Value>, key: &str) -> Result<Vec<u8>, ClassicError> {
    let text = body
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| ClassicError::MalformedResponse(format!("missing {key}")))?;
    decode_hex(text)
}

/// Port of `HuaweiHiChainClassicExchange.decodeHex(_:)`.
fn decode_hex(value: &str) -> Result<Vec<u8>, ClassicError> {
    let bytes = value.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return Err(ClassicError::MalformedResponse(
            "odd-length hexadecimal field".to_owned(),
        ));
    }
    let mut output = Vec::with_capacity(bytes.len() / 2);
    let (pairs, _) = bytes.as_chunks::<2>();
    for [high, low] in pairs {
        let high = hex_nibble(*high);
        let low = hex_nibble(*low);
        match (high, low) {
            (Some(high), Some(low)) => output.push((high << 4) | low),
            _ => {
                return Err(ClassicError::MalformedResponse(
                    "non-hexadecimal field".to_owned(),
                ));
            }
        }
    }
    Ok(output)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        0x30..=0x39 => Some(byte - 0x30),
        0x41..=0x46 => Some(byte - 0x41 + 10),
        0x61..=0x66 => Some(byte - 0x61 + 10),
        _ => None,
    }
}

fn fixed<const N: usize>(value: &[u8], reason: &str) -> Result<[u8; N], ClassicError> {
    <[u8; N]>::try_from(value).map_err(|_| ClassicError::MalformedResponse(reason.to_owned()))
}

/// Reads at most one value for `tag`, as Swift's `uniqueValue` does.
fn unique_value(tlv: &Tlv, tag: u8) -> Result<Option<&[u8]>, ClassicError> {
    let mut values = tlv.all(tag);
    let first = values.next();
    if values.next().is_some() {
        return Err(ClassicError::MalformedResponse(format!(
            "tag 0x{tag:02x} is duplicated"
        )));
    }
    Ok(first)
}

/// One request the exchange wants to send on the shared byte session.
///
/// Port of `HuaweiHiChainOutboundRequest` (`HuaweiHiChainClassic.swift`). The session correlates
/// the reply with [`Self::matches`], then feeds the payload into
/// [`ClassicExchange::receive`].
#[derive(Clone)]
pub struct OutboundRequest {
    operation_code: u8,
    message_id: u8,
    request_id: u64,
    payload: Vec<u8>,
    correlation_id: Vec<u8>,
    expected_response: ResponseStep,
}

impl OutboundRequest {
    /// `0x01` for the first-bind auth operation, `0x02` for bind/reconnect.
    #[must_use]
    pub const fn operation_code(&self) -> u8 {
        self.operation_code
    }

    /// The protocol message number before the op-2 `0x10` encoding (1, 2, 3 or 4).
    #[must_use]
    pub const fn message_id(&self) -> u8 {
        self.message_id
    }

    /// The request id echoed by JSON steps.
    #[must_use]
    pub const fn request_id(&self) -> u64 {
        self.request_id
    }

    /// The `01/28` TLV payload.
    #[must_use]
    pub fn payload(&self) -> &[u8] {
        &self.payload
    }

    /// Operation code, request id and message id, used by the session's response matcher.
    #[must_use]
    pub fn correlation_id(&self) -> &[u8] {
        &self.correlation_id
    }

    /// The request as a protocol message.
    #[must_use]
    pub fn message(&self) -> Message {
        Message::new(SERVICE, COMMAND, self.payload.clone())
    }

    /// Port of `HuaweiHiChainOutboundRequest.matches(_:)`.
    ///
    /// # Errors
    ///
    /// Any malformed response the lookup had to parse.
    pub fn matches(&self, message: &Message) -> Result<bool, ClassicError> {
        if message.service != SERVICE || message.command != COMMAND {
            return Ok(false);
        }
        let response = match parse_response(&message.payload)? {
            // A refusal carries no request-id echo and no step fields, so it necessarily answers
            // the one HiChain request that is outstanding. `receive` turns it into `PeerRefused`;
            // treating it as "no match" here would hide the typed error behind a timeout.
            ParsedKind::Refused { .. } => return Ok(true),
            ParsedKind::Step(response) => response,
        };
        if response.step != self.expected_response {
            return Ok(false);
        }
        Ok(response.correlates(self.request_id, self.operation_code))
    }
}

impl fmt::Debug for OutboundRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OutboundRequest")
            .field("operation_code", &self.operation_code)
            .field("message_id", &self.message_id)
            .field("request_id", &self.request_id)
            .field("payload_len", &self.payload.len())
            .finish_non_exhaustive()
    }
}

/// What the exchange wants next.
///
/// Port of `HuaweiHiChainClassicProgress` (`HuaweiHiChainClassic.swift`). `issued_credential` is
/// the auth token the moment op 1 step 3 yields it; the caller persists it *before* sending the
/// returned request.
#[derive(Debug)]
pub enum Progress {
    /// Send `request`; persist `issued_credential` first when present.
    Send(OutboundRequest, Option<AuthToken>),
    /// Op 1 finished; the value is the auth token to store as the pending credential.
    AuthenticationCredential(AuthToken),
    /// Op 2 finished; the value is this session's transaction key.
    SessionCredential(SessionKey),
}

/// Stateful classic HiChain operation.
///
/// Port of `HuaweiHiChainClassicExchange` (`HuaweiHiChainClassic.swift`). Randomness comes only
/// from the injected [`SecureRandom`], exactly like Swift's `random:` closure. The exchange never
/// handles I/O and never logs key material.
pub struct ClassicExchange<'a> {
    operation_code: u8,
    request_id: u64,
    self_auth_id: Vec<u8>,
    base_key: Zeroizing<Vec<u8>>,
    seed: Zeroizing<Vec<u8>>,
    rand_self: [u8; 16],
    random: &'a dyn SecureRandom,
    step: u8,
    expected_response: ResponseStep,
    rand_peer: Option<[u8; 16]>,
    peer_auth_id: Option<Vec<u8>>,
    psk: Option<Zeroizing<Vec<u8>>>,
    session_key: Option<SessionKey>,
    challenge: Option<[u8; 16]>,
    auth_token: Option<AuthToken>,
    started: bool,
    finished: bool,
}

impl<'a> ClassicExchange<'a> {
    /// Derives the op-1 PSK base from the on-watch PIN.
    ///
    /// Port of `HuaweiHiChainClassicExchange.initialBindBaseKey(pinCode:)`; spec:
    /// `GetHiChainRequest` (`CryptoUtils.digest` over the uppercase hex PIN text).
    ///
    /// # Errors
    ///
    /// [`ClassicError::InvalidPinCode`] for an empty PIN.
    pub fn initial_bind_base_key(pin: &Pin) -> Result<Zeroizing<Vec<u8>>, ClassicError> {
        if pin.is_empty() {
            return Err(ClassicError::InvalidPinCode);
        }
        let mut upper_hex = String::with_capacity(pin.len() * 2);
        for byte in pin.as_bytes() {
            // Writing to a `String` cannot fail.
            let _ = write!(upper_hex, "{byte:02X}");
        }
        Ok(Zeroizing::new(
            primitives::sha256(upper_hex.as_bytes()).to_vec(),
        ))
    }

    /// Creates an exchange and draws its seed and self salt.
    ///
    /// Port of `HuaweiHiChainClassicExchange.init(operationCode:requestID:selfAuthID:baseKey:random:)`.
    ///
    /// # Errors
    ///
    /// [`ClassicError::InvalidOperation`], [`ClassicError::InvalidIdentity`],
    /// [`ClassicError::InvalidPinCode`], [`ClassicError::MissingSecretKey`], a random failure, or
    /// [`ClassicError::Protocol`] when the source returns a wrong-length seed/salt.
    pub fn new(
        operation_code: u8,
        request_id: u64,
        self_auth_id: &[u8],
        base_key: &[u8],
        random: &'a dyn SecureRandom,
    ) -> Result<Self, ClassicError> {
        if operation_code != 0x01 && operation_code != 0x02 {
            return Err(ClassicError::InvalidOperation(operation_code));
        }
        if self_auth_id.len() != 32
            || !self_auth_id
                .iter()
                .all(|byte| matches!(*byte, 0x30..=0x39 | 0x41..=0x46))
        {
            return Err(ClassicError::InvalidIdentity);
        }
        if base_key.is_empty() {
            return Err(if operation_code == 0x01 {
                ClassicError::InvalidPinCode
            } else {
                ClassicError::MissingSecretKey
            });
        }
        let seed = random.bytes(32)?;
        if seed.len() != 32 {
            return Err(ClassicError::Protocol(
                "secure random source returned an invalid HiChain value".to_owned(),
            ));
        }
        let rand_self = random.bytes(16)?;
        let rand_self: [u8; 16] = <[u8; 16]>::try_from(rand_self.as_slice()).map_err(|_| {
            ClassicError::Protocol(
                "secure random source returned an invalid HiChain value".to_owned(),
            )
        })?;
        Ok(Self {
            operation_code,
            request_id,
            self_auth_id: self_auth_id.to_vec(),
            base_key: Zeroizing::new(base_key.to_vec()),
            seed: Zeroizing::new(seed),
            rand_self,
            random,
            step: 1,
            expected_response: ResponseStep::One,
            rand_peer: None,
            peer_auth_id: None,
            psk: None,
            session_key: None,
            challenge: None,
            auth_token: None,
            started: false,
            finished: false,
        })
    }

    /// Sends the first message of the operation.
    ///
    /// # Errors
    ///
    /// [`ClassicError::UnexpectedResponseStep`] after `start` already ran.
    pub fn start(&mut self) -> Result<OutboundRequest, ClassicError> {
        if self.started || self.finished {
            return Err(ClassicError::UnexpectedResponseStep);
        }
        self.started = true;
        let request = self.make_outbound(1, ResponseStep::One, &[], false)?;
        self.expected_response = ResponseStep::One;
        Ok(request)
    }

    /// Consumes one correlated watch reply.
    ///
    /// Port of `HuaweiHiChainClassicExchange.receive(_:)`. Proof mismatches surface as
    /// [`ClassicError::PeerProofRejected`] and leave the state unusable, so the caller must not
    /// promote anything.
    ///
    /// # Errors
    ///
    /// Any parsing or proof error the Swift exchange throws.
    pub fn receive(&mut self, payload: &[u8]) -> Result<Progress, ClassicError> {
        if !self.started || self.finished {
            return Err(ClassicError::UnexpectedResponseStep);
        }
        let response = match parse_response(payload)? {
            ParsedKind::Step(response) => response,
            ParsedKind::Refused { code, reason } => {
                return Err(ClassicError::PeerRefused {
                    step: self.step,
                    code,
                    reason,
                });
            }
        };
        if !response.correlates(self.request_id, self.operation_code) {
            return Err(ClassicError::UnexpectedResponseStep);
        }
        if response.step != self.expected_response {
            return Err(ClassicError::UnexpectedResponseStep);
        }

        match response.step {
            ResponseStep::One => {
                self.receive_step_one(&response)?;
                self.step = 2;
                let request = self.make_step_two()?;
                self.expected_response = ResponseStep::Two;
                Ok(Progress::Send(request, None))
            }
            ResponseStep::Two => {
                self.receive_step_two(&response)?;
                self.derive_session_key()?;
                if self.operation_code == 0x01 {
                    let challenge = self.random.bytes(16)?;
                    let challenge: [u8; 16] =
                        <[u8; 16]>::try_from(challenge.as_slice()).map_err(|_| {
                            ClassicError::Protocol(
                                "secure random source returned an invalid HiChain challenge"
                                    .to_owned(),
                            )
                        })?;
                    self.challenge = Some(challenge);
                    self.step = 3;
                    let request = self.make_step_three()?;
                    self.expected_response = ResponseStep::Three;
                    Ok(Progress::Send(request, None))
                } else {
                    // Gadgetbridge skips request message 0x13 on reconnect and sends the result
                    // message using messageID 3 while the internal protocol step advances to 4.
                    self.step = 4;
                    let request = self.make_step_four(3)?;
                    self.expected_response = ResponseStep::Four;
                    Ok(Progress::Send(request, None))
                }
            }
            ResponseStep::Three => {
                if self.operation_code != 0x01 {
                    return Err(ClassicError::UnexpectedResponseStep);
                }
                let token = self.receive_step_three(&response)?;
                self.auth_token = Some(token.clone());
                self.step = 4;
                let request = self.make_step_four(4)?;
                self.expected_response = ResponseStep::Four;
                Ok(Progress::Send(request, Some(token)))
            }
            ResponseStep::Four => {
                self.finished = true;
                let Some(session_key) = self.session_key.take() else {
                    return Err(ClassicError::UnexpectedResponseStep);
                };
                if self.operation_code == 0x01 {
                    let Some(auth_token) = self.auth_token.take() else {
                        return Err(ClassicError::InvalidCredential);
                    };
                    Ok(Progress::AuthenticationCredential(auth_token))
                } else {
                    Ok(Progress::SessionCredential(
                        self.derive_returned_credential(&session_key)?,
                    ))
                }
            }
        }
    }

    fn receive_step_one(&mut self, response: &ParsedResponse) -> Result<(), ClassicError> {
        let (Some(rand_peer), Some(peer_auth_id), Some(peer_token)) = (
            response.iso_salt,
            response.peer_auth_id.as_deref(),
            response.peer_token,
        ) else {
            return Err(ClassicError::MalformedResponse(
                "incomplete step-one data".to_owned(),
            ));
        };
        let psk = primitives::hmac_sha256(&self.base_key, &self.seed)?;
        let mut message =
            Vec::with_capacity(16 + 16 + self.self_auth_id.len() + peer_auth_id.len());
        message.extend_from_slice(&rand_peer);
        message.extend_from_slice(&self.rand_self);
        message.extend_from_slice(&self.self_auth_id);
        message.extend_from_slice(peer_auth_id);
        let expected = primitives::hmac_sha256(&psk, &message)?;
        if !primitives::constant_time_eq(&peer_token, &expected) {
            return Err(ClassicError::PeerProofRejected);
        }
        self.rand_peer = Some(rand_peer);
        self.peer_auth_id = Some(peer_auth_id.to_vec());
        self.psk = Some(Zeroizing::new(psk.to_vec()));
        Ok(())
    }

    fn receive_step_two(&mut self, response: &ParsedResponse) -> Result<(), ClassicError> {
        let (Some(psk), Some(received)) = (self.psk.as_deref(), response.return_code_mac) else {
            return Err(ClassicError::MalformedResponse(
                "incomplete step-two data".to_owned(),
            ));
        };
        let expected = primitives::hmac_sha256(psk, &[0x00, 0x00, 0x00, 0x00])?;
        if !primitives::constant_time_eq(&received, &expected) {
            return Err(ClassicError::PeerProofRejected);
        }
        Ok(())
    }

    fn receive_step_three(&self, response: &ParsedResponse) -> Result<AuthToken, ClassicError> {
        let (Some(session_key), Some(challenge), Some(nonce), Some(encrypted)) = (
            self.session_key.as_ref(),
            self.challenge,
            response.nonce,
            response.encrypted_auth_token.as_deref(),
        ) else {
            return Err(ClassicError::MalformedResponse(
                "incomplete step-three data".to_owned(),
            ));
        };
        let token = self.open_gcm(encrypted, session_key.as_bytes(), &nonce, &challenge)?;
        if !matches!(token.len(), 16 | 24 | 32) {
            return Err(ClassicError::InvalidCredential);
        }
        Ok(AuthToken::new(token))
    }

    fn derive_session_key(&mut self) -> Result<(), ClassicError> {
        let (Some(psk), Some(rand_peer)) = (self.psk.as_deref(), self.rand_peer) else {
            return Ok(());
        };
        let mut salt = [0_u8; 32];
        salt[..16].copy_from_slice(&self.rand_self);
        salt[16..].copy_from_slice(&rand_peer);
        let key = primitives::hkdf_sha256(psk, Some(&salt), b"hichain_iso_session_key", 32)?;
        self.session_key = Some(SessionKey::new(key.to_vec()));
        Ok(())
    }

    fn derive_returned_credential(
        &self,
        session_key: &SessionKey,
    ) -> Result<SessionKey, ClassicError> {
        let rand_peer = self.rand_peer.ok_or(ClassicError::UnexpectedResponseStep)?;
        let mut salt = [0_u8; 32];
        salt[..16].copy_from_slice(&self.rand_self);
        salt[16..].copy_from_slice(&rand_peer);
        let key = primitives::hkdf_sha256(
            session_key.as_bytes(),
            Some(&salt),
            b"hichain_return_key",
            32,
        )?;
        Ok(SessionKey::new(key.to_vec()))
    }

    fn make_step_two(&self) -> Result<OutboundRequest, ClassicError> {
        let (Some(rand_peer), Some(peer_auth_id), Some(psk)) = (
            self.rand_peer,
            self.peer_auth_id.as_deref(),
            self.psk.as_deref(),
        ) else {
            return Err(ClassicError::UnexpectedResponseStep);
        };
        let mut message =
            Vec::with_capacity(16 + 16 + peer_auth_id.len() + self.self_auth_id.len());
        message.extend_from_slice(&self.rand_self);
        message.extend_from_slice(&rand_peer);
        message.extend_from_slice(peer_auth_id);
        message.extend_from_slice(&self.self_auth_id);
        let token = primitives::hmac_sha256(psk, &message)?;
        self.make_outbound(
            2,
            ResponseStep::Two,
            &[
                ("peerAuthId", json!(hex_upper(&self.self_auth_id))),
                ("token", json!(hex_upper(&token))),
            ],
            self.operation_code == 0x02,
        )
    }

    fn make_step_three(&self) -> Result<OutboundRequest, ClassicError> {
        let (Some(session_key), Some(challenge)) = (self.session_key.as_ref(), self.challenge)
        else {
            return Err(ClassicError::UnexpectedResponseStep);
        };
        let nonce = self.random.bytes(12)?;
        let nonce: [u8; 12] = <[u8; 12]>::try_from(nonce.as_slice()).map_err(|_| {
            ClassicError::Protocol(
                "secure random source returned an invalid HiChain nonce".to_owned(),
            )
        })?;
        let encrypted = self.seal_gcm(
            &challenge,
            session_key.as_bytes(),
            &nonce,
            b"hichain_iso_exchange",
        )?;
        self.make_outbound(
            3,
            ResponseStep::Three,
            &[
                ("nonce", json!(hex_upper(&nonce))),
                ("encData", json!(hex_upper(&encrypted))),
            ],
            false,
        )
    }

    fn make_step_four(&self, message_id: u8) -> Result<OutboundRequest, ClassicError> {
        let Some(session_key) = self.session_key.as_ref() else {
            return Err(ClassicError::UnexpectedResponseStep);
        };
        let nonce = self.random.bytes(12)?;
        let nonce: [u8; 12] = <[u8; 12]>::try_from(nonce.as_slice()).map_err(|_| {
            ClassicError::Protocol(
                "secure random source returned an invalid HiChain nonce".to_owned(),
            )
        })?;
        let encrypted = self.seal_gcm(
            &[0x00, 0x00, 0x00, 0x00],
            session_key.as_bytes(),
            &nonce,
            b"hichain_iso_result",
        )?;
        self.make_outbound(
            message_id,
            ResponseStep::Four,
            &[
                ("nonce", json!(hex_upper(&nonce))),
                ("encResult", json!(hex_upper(&encrypted))),
                ("operationCode", json!(u64::from(self.operation_code))),
            ],
            false,
        )
    }

    fn make_outbound(
        &self,
        message_id: u8,
        response_step: ResponseStep,
        extra: &[(&str, Value)],
        device_level: bool,
    ) -> Result<OutboundRequest, ClassicError> {
        let mut payload: BTreeMap<String, Value> = BTreeMap::new();
        payload.insert(
            "version".to_owned(),
            json!({"minVersion": "1.0.0", "currentVersion": "2.0.16"}),
        );
        for (key, value) in extra {
            payload.insert((*key).to_owned(), value.clone());
        }

        if message_id == 1 {
            payload.insert("isoSalt".to_owned(), json!(hex_upper(&self.rand_self)));
            payload.insert(
                "peerAuthId".to_owned(),
                json!(hex_upper(&self.self_auth_id)),
            );
            payload.insert(
                "operationCode".to_owned(),
                json!(u64::from(self.operation_code)),
            );
            payload.insert("seed".to_owned(), json!(hex_upper(&self.seed)));
            payload.insert("peerUserType".to_owned(), json!(0));
            if self.operation_code == 0x02 {
                payload.insert("pkgName".to_owned(), json!("com.huawei.devicegroupmanage"));
                payload.insert("serviceType".to_owned(), json!(GROUP_ID));
                payload.insert("keyLength".to_owned(), json!(0x20));
            }
        }

        let mut message = u64::from(message_id);
        if self.operation_code == 0x02 {
            message |= 0x10;
        }
        let self_auth_text = String::from_utf8_lossy(&self.self_auth_id).into_owned();
        let mut value: BTreeMap<String, Value> = BTreeMap::new();
        value.insert("authForm".to_owned(), json!(0));
        value.insert(
            "payload".to_owned(),
            Value::Object(payload.into_iter().collect()),
        );
        value.insert("groupAndModuleVersion".to_owned(), json!("2.0.1"));
        value.insert("message".to_owned(), json!(message));
        if self.operation_code == 0x01 {
            value.insert("requestId".to_owned(), json!(self.request_id.to_string()));
            value.insert("groupId".to_owned(), json!(GROUP_ID));
            value.insert("groupName".to_owned(), json!("health_group_name"));
            value.insert("groupOp".to_owned(), json!(2));
            value.insert("groupType".to_owned(), json!(256));
            value.insert("peerDeviceId".to_owned(), json!(self_auth_text));
            value.insert("connDeviceId".to_owned(), json!(self_auth_text));
            value.insert("appId".to_owned(), json!("com.huawei.health"));
            value.insert("ownerName".to_owned(), json!(""));
        } else if device_level || message_id == 1 {
            value.insert("isDeviceLevel".to_owned(), json!(false));
        }

        let json_data =
            serde_json::to_vec(&Value::Object(value.into_iter().collect())).map_err(|_| {
                ClassicError::MalformedResponse("could not encode request JSON".to_owned())
            })?;
        let request_id_bytes = self.request_id.to_be_bytes();
        let tlv = Tlv::encode(&[
            TlvField::new(0x01, json_data),
            TlvField::new(0x02, vec![self.operation_code]),
            TlvField::new(0x03, request_id_bytes.to_vec()),
        ]);
        let mut correlation = Vec::with_capacity(10);
        correlation.push(self.operation_code);
        correlation.extend_from_slice(&request_id_bytes);
        correlation.push(message_id);
        Ok(OutboundRequest {
            operation_code: self.operation_code,
            message_id,
            request_id: self.request_id,
            payload: tlv,
            correlation_id: correlation,
            expected_response: response_step,
        })
    }

    /// AES-GCM with associated data, returning ciphertext followed by the 16-byte tag.
    ///
    /// Port of `HuaweiHiChainClassicExchange.sealGCM`; spec: `CryptoUtils.encryptAES_GCM_NoPad`'s
    /// Android `Cipher.updateAAD` path used by `GetHiChainRequest`.
    fn seal_gcm(
        &self,
        plaintext: &[u8],
        key: &[u8],
        nonce: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, ClassicError> {
        let cipher = Aes256Gcm::new_from_slice(key)
            .map_err(|_| ClassicError::MalformedResponse("AES-GCM encryption failed".to_owned()))?;
        let nonce = Nonce::<Aes256Gcm>::try_from(nonce)
            .map_err(|_| ClassicError::MalformedResponse("AES-GCM encryption failed".to_owned()))?;
        cipher
            .encrypt(
                &nonce,
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .map_err(|_| ClassicError::MalformedResponse("AES-GCM encryption failed".to_owned()))
    }

    /// Port of `HuaweiHiChainClassicExchange.openGCM`; a failed tag is a rejected peer proof.
    fn open_gcm(
        &self,
        sealed: &[u8],
        key: &[u8],
        nonce: &[u8],
        aad: &[u8],
    ) -> Result<Vec<u8>, ClassicError> {
        if sealed.len() < 16 {
            return Err(ClassicError::MalformedResponse(
                "AES-GCM token is too short".to_owned(),
            ));
        }
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| ClassicError::PeerProofRejected)?;
        let nonce =
            Nonce::<Aes256Gcm>::try_from(nonce).map_err(|_| ClassicError::PeerProofRejected)?;
        cipher
            .decrypt(&nonce, Payload { msg: sealed, aad })
            .map_err(|_| ClassicError::PeerProofRejected)
    }
}

impl Drop for ClassicExchange<'_> {
    fn drop(&mut self) {
        if let Some(challenge) = self.challenge.as_mut() {
            challenge.zeroize();
        }
        self.self_auth_id.zeroize();
    }
}

/// A classic HiChain flow step.
#[derive(Debug)]
pub enum ClassicProgress {
    /// Send `request` and feed its reply back into [`ClassicFlow::receive`]. `events` must be
    /// applied before the request is written (that is how the pending token survives an
    /// interruption).
    Send {
        /// The next `01/28` request.
        request: OutboundRequest,
        /// Credential events produced by the reply that was just consumed.
        events: Vec<AuthEvent>,
    },
    /// The flow finished with this session's transaction key.
    Complete {
        /// The key for the encrypted command channel.
        session_key: SessionKey,
        /// `PeerProofsVerified` (for a bind/resume) followed by `SessionKey`.
        events: Vec<AuthEvent>,
    },
}

/// The classic HiChain intent flow: op 1 then op 2, resume op 2, or reconnect op 2.
///
/// Port of `HuaweiHiChainClassicFlow.bindOrReconnect` (`HuaweiHiChainClassic.swift`), minus the
/// credential store and the transport: the caller supplies the stored token and applies the
/// returned [`AuthEvent`]s.
pub struct ClassicFlow<'a> {
    intent: PairingIntent,
    self_auth_id: Vec<u8>,
    random: &'a dyn SecureRandom,
    next_request_id: &'a mut (dyn FnMut() -> u64 + Send),
    exchange: ClassicExchange<'a>,
}

impl<'a> ClassicFlow<'a> {
    /// Prepares the flow and draws its first exchange's seed and salt.
    ///
    /// Port of the intent switch in `HuaweiHiChainClassicFlow.bindOrReconnect`. Session-1 checks
    /// the credential lifecycle beforehand (no verified credential for a bind, a pending one for a
    /// resume, a verified one for a reconnect).
    ///
    /// # Errors
    ///
    /// [`ClassicError::InvalidPinCode`] for a first bind without a PIN,
    /// [`ClassicError::MissingSecretKey`] for a resume/reconnect without a token, and every
    /// [`ClassicExchange::new`] error.
    pub fn new(
        intent: PairingIntent,
        pin: Option<&Pin>,
        self_auth_id: &[u8],
        stored_token: Option<&AuthToken>,
        random: &'a dyn SecureRandom,
        next_request_id: &'a mut (dyn FnMut() -> u64 + Send),
    ) -> Result<Self, ClassicError> {
        let (operation_code, base_key) = match intent {
            PairingIntent::FirstBind => {
                let pin = pin
                    .filter(|pin| !pin.is_empty())
                    .ok_or(ClassicError::InvalidPinCode)?;
                (0x01, ClassicExchange::initial_bind_base_key(pin)?)
            }
            PairingIntent::ResumeBind | PairingIntent::Reconnect => {
                let token = stored_token.ok_or(ClassicError::MissingSecretKey)?;
                (0x02, Zeroizing::new(token.as_bytes().to_vec()))
            }
        };
        let exchange = ClassicExchange::new(
            operation_code,
            next_request_id(),
            self_auth_id,
            &base_key,
            random,
        )?;
        Ok(Self {
            intent,
            self_auth_id: self_auth_id.to_vec(),
            random,
            next_request_id,
            exchange,
        })
    }

    /// Sends the first request.
    ///
    /// # Errors
    ///
    /// As [`ClassicExchange::start`].
    pub fn start(&mut self) -> Result<ClassicProgress, ClassicError> {
        Ok(ClassicProgress::Send {
            request: self.exchange.start()?,
            events: Vec::new(),
        })
    }

    /// Consumes one watch reply and returns the next request or the finished key.
    ///
    /// # Errors
    ///
    /// As [`ClassicExchange::receive`]; a proof mismatch is [`ClassicError::PeerProofRejected`]
    /// and never produces `PeerProofsVerified`.
    pub fn receive(&mut self, payload: &[u8]) -> Result<ClassicProgress, ClassicError> {
        match self.exchange.receive(payload)? {
            Progress::Send(request, issued) => {
                let events = issued
                    .map(AuthEvent::PendingCredentialIssued)
                    .into_iter()
                    .collect();
                Ok(ClassicProgress::Send { request, events })
            }
            Progress::AuthenticationCredential(token) => {
                // Op 1 finished: start op 2 with the token issued at step 3.
                self.exchange = ClassicExchange::new(
                    0x02,
                    (self.next_request_id)(),
                    &self.self_auth_id,
                    token.as_bytes(),
                    self.random,
                )?;
                Ok(ClassicProgress::Send {
                    request: self.exchange.start()?,
                    events: Vec::new(),
                })
            }
            Progress::SessionCredential(session_key) => {
                let mut events = Vec::new();
                if matches!(
                    self.intent,
                    PairingIntent::FirstBind | PairingIntent::ResumeBind
                ) {
                    // Promote only now: both op-2 peer proofs verified inside the exchange.
                    events.push(AuthEvent::PeerProofsVerified);
                }
                events.push(AuthEvent::SessionKey(session_key.clone()));
                Ok(ClassicProgress::Complete {
                    session_key,
                    events,
                })
            }
        }
    }
}

/// Uppercase hexadecimal text, the form Swift's `hex(_:)` writes into HiChain JSON.
fn hex_upper(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing to a `String` cannot fail.
        let _ = write!(text, "{byte:02X}");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::random::ScriptedRandom;

    const SELF_AUTH_ID: &[u8] = b"34343434343434343434343434343434";

    #[test]
    fn initial_bind_base_key_hashes_the_uppercase_hex_pin() {
        // HuaweiHiChainClassicExchange.initialBindBaseKey.
        let pin = Pin::new(b"123456".to_vec());
        let base = ClassicExchange::initial_bind_base_key(&pin).expect("base key");
        let expected = primitives::sha256(b"313233343536");
        assert_eq!(base.as_slice(), expected.as_slice());
        assert_eq!(
            ClassicExchange::initial_bind_base_key(&Pin::new(Vec::new())),
            Err(ClassicError::InvalidPinCode)
        );
    }

    #[test]
    fn exchange_rejects_bad_constructor_inputs() {
        let random = ScriptedRandom::new([vec![0x11; 32], vec![0x22; 16]]);
        let error = |operation_code, self_auth_id: &[u8], base_key: &[u8]| {
            ClassicExchange::new(operation_code, 1, self_auth_id, base_key, &random).map(|_| ())
        };
        assert_eq!(
            error(0x03, SELF_AUTH_ID, &[0x33; 32]),
            Err(ClassicError::InvalidOperation(0x03))
        );
        assert_eq!(
            error(0x01, b"lowercase-hex-is-rejected", &[0x33; 32]),
            Err(ClassicError::InvalidIdentity)
        );
        assert_eq!(
            error(0x01, SELF_AUTH_ID, &[]),
            Err(ClassicError::InvalidPinCode)
        );
        assert_eq!(
            error(0x02, SELF_AUTH_ID, &[]),
            Err(ClassicError::MissingSecretKey)
        );
    }

    #[test]
    fn start_twice_is_an_unexpected_step() {
        let random = ScriptedRandom::new([vec![0x11; 32], vec![0x22; 16], vec![0x44; 12]]);
        let mut exchange =
            ClassicExchange::new(0x01, 7, SELF_AUTH_ID, &[0x33; 32], &random).expect("exchange");
        exchange.start().expect("first start");
        assert_eq!(
            exchange.start().map(|_| ()),
            Err(ClassicError::UnexpectedResponseStep)
        );
    }
}

/// Makes the watch's free-text HiChain error safe to show: printable ASCII only, at most 120
/// characters, and every run of 6 or more hex digits (a possible identifier) masked as `<id>`.
fn redact_peer_text(text: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.len() >= 6 {
            out.push_str("<id>");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for ch in text
        .chars()
        .filter(|ch| ch.is_ascii() && !ch.is_ascii_control())
    {
        if ch.is_ascii_hexdigit() {
            run.push(ch);
        } else {
            flush(&mut run, &mut out);
            out.push(ch);
        }
    }
    flush(&mut run, &mut out);
    out.trim().chars().take(120).collect()
}

#[cfg(test)]
mod redact_tests {
    use super::redact_peer_text;

    #[test]
    fn peer_text_masks_long_hex_runs_and_keeps_words() {
        assert_eq!(redact_peer_text("Group not exist"), "Group not exist");
        assert_eq!(
            redact_peer_text("group 0123456789ABCDEF busy, err 42"),
            "group <id> busy, err 42"
        );
        assert_eq!(redact_peer_text("\u{7}x\u{e9}y"), "xy");
        assert_eq!(redact_peer_text(&"a ".repeat(200)).len(), 120);
    }
}
