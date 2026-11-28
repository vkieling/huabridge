//! Simulator authentication peers. Lane S1.
//!
//! Watch-side ports of the synthetic peers in the frozen Swift reference:
//! `MockClassicHiChainPeer` (`macos/Tests/HuaweiFitCLITests/HiChainClassicTests.swift`),
//! `MockHuaweiHiChainLitePeer` (`macos/Tests/HuaweiFitCLITests/AuthenticationCoordinatorTests.swift`)
//! and `MockHuaweiWatch` (`macos/Tests/HuaweiFitCLITests/Support/MockWatch.swift`).
//!
//! The peers are deliberately independent of the client state machines in
//! `huabridge_proto::auth`: this crate only uses `huabridge_proto::{tlv, message, frame, crc, crypto}`,
//! so a shared client/watch bug cannot make a replay test pass twice
//! (`docs/architecture.md`, "Simulator").
//!
//! The link-parameters, device-status and security-negotiation replies are shared by the three
//! authentication paths because the Fit 4 answers them identically whatever path it negotiates
//! (`docs/fit4-connection-flow.md`, message sequence steps 1–3).

pub mod hichain_classic;
pub mod hichain_lite;
pub mod legacy;

use huabridge_proto::Message;
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::tlv::{Tlv, TlvField};
use serde_json::Value;

use crate::SimError;

/// Service id carried by every authentication command.
pub const SERVICE: u8 = 0x01;
/// `01/01` link parameters.
pub const LINK_PARAMETERS: u8 = 0x01;
/// `01/16` device status.
pub const DEVICE_STATUS: u8 = 0x16;
/// `01/33` security negotiation.
pub const SECURITY_NEGOTIATION: u8 = 0x33;
/// `01/2c` PIN code.
pub const PIN_CODE: u8 = 0x2c;
/// `01/13` legacy challenge/response.
pub const LEGACY_AUTH: u8 = 0x13;
/// `01/28` HiChain classic JSON exchange.
pub const HICHAIN: u8 = 0x28;
/// `01/0f` bond parameters.
pub const BOND_PARAMETERS: u8 = 0x0f;
/// `01/0e` bond request.
pub const BOND: u8 = 0x0e;
/// `01/3d` WearStatus, pushed unsolicited right after the HiChain bind result.
pub const WEAR_STATUS: u8 = 0x3d;

/// Security-negotiation reply value while the watch has no verified bind.
pub const NEGOTIATION_UNBOUND: u8 = 0x01;
/// Security-negotiation reply value once a bind was verified.
pub const NEGOTIATION_BOUND: u8 = 0x02;

/// A peer's session credential with its real length.
///
/// [`crate::AuthPeer::session_key`] is the fixed 16-byte contract from `docs/architecture.md`, but
/// classic HiChain's transaction key is the 32-byte op-2 `hichain_return_key`
/// (`docs/fit4-connection-flow.md`) while the legacy and Lite paths use the 16-byte bonded
/// credential. Engine code that configures the transaction envelope should use this lane-local
/// trait so the classic key is not truncated.
pub trait SessionCredential {
    /// The transaction key bytes, once the handshake completed.
    fn session_credential(&self) -> Option<&[u8]>;
}

/// `01/3d` WearStatus body: one tag `0x01` holding the wear state (`docs/data/device.md`).
pub const WEAR_STATUS_PAYLOAD: [u8; 3] = [0x01, 0x01, 0x00];

/// The parameters the watch reports in the `01/01` reply.
///
/// Port of the reply built by `MockHuaweiWatch` (`Support/MockWatch.swift`) and
/// `MockHuaweiHiChainLitePeer` (`AuthenticationCoordinatorTests.swift`), plus the verified Fit 4
/// values from `docs/fit4-connection-flow.md`: protocol 2, slice 1022, MTU 666, authentication
/// version 1, support type 4, bond state 0, and no tags `08` (authentication algorithm) or `0c`
/// (encryption method), both of which default to `0x00`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkParametersReply {
    /// Tag `0x01`: link protocol version.
    pub protocol_version: u8,
    /// Tag `0x02`: response slice size in bytes.
    pub slice_size: u16,
    /// Tag `0x03`: MTU.
    pub mtu: u16,
    /// Tag `0x05`, first byte: authentication version.
    pub authentication_version: u8,
    /// Tag `0x07`: device support type, which selects the authentication path.
    pub support_type: u8,
    /// Tag `0x09`: bond state.
    pub bond_state: u8,
    /// Tag `0x08` when present. The Fit 4 omits it.
    pub authentication_algorithm: Option<u8>,
    /// Tag `0x0c` when present. The Fit 4 omits it.
    pub encryption_method: Option<u8>,
}

impl LinkParametersReply {
    /// The verified Watch Fit 4 reply (`docs/fit4-connection-flow.md`, step 1).
    #[must_use]
    pub fn fit4() -> Self {
        Self {
            protocol_version: 0x02,
            slice_size: 1022,
            mtu: 666,
            authentication_version: 0x01,
            support_type: 0x04,
            bond_state: 0x00,
            authentication_algorithm: None,
            encryption_method: None,
        }
    }

    /// The virtual Honor MagicWatch 2 reply.
    ///
    /// Support type `0x01` is Gadgetbridge's older classic-HiChain family: `isHiChain()` accepts
    /// it, and the `01/33` reply carries tag `01 = 01` with no tag `02`, which
    /// `DeviceConfig.SecurityNegotiation.Response` maps to `0x0186a0`. The remaining values keep
    /// the Fit 4's documented link shape (protocol 2, slice 1022, MTU 666, auth version 1) because
    /// the two devices share the Classic protocol; no MagicWatch 2 link trace exists yet, so
    /// `docs/sim.md` records the assumption.
    #[must_use]
    pub fn magicwatch2() -> Self {
        Self {
            protocol_version: 0x02,
            slice_size: 1022,
            mtu: 666,
            authentication_version: 0x01,
            support_type: 0x01,
            bond_state: 0x00,
            authentication_algorithm: Some(0x00),
            encryption_method: Some(0x00),
        }
    }

    /// The reply the Swift test peers return, used by the fixture transcripts.
    ///
    /// `MockHuaweiWatch` and `MockHuaweiHiChainLitePeer` always report tags `08` and `0c` as
    /// `0x00` and use a 244-byte slice with MTU 20.
    #[must_use]
    pub fn swift_mock(
        slice_size: u16,
        mtu: u16,
        support_type: u8,
        authentication_version: u8,
    ) -> Self {
        Self {
            protocol_version: 0x02,
            slice_size,
            mtu,
            authentication_version,
            support_type,
            bond_state: 0x00,
            authentication_algorithm: Some(0x00),
            encryption_method: Some(0x00),
        }
    }

    /// Encodes the reply body with tags in ascending order.
    ///
    /// Port of the field list in `MockHuaweiWatch.receive` (`Support/MockWatch.swift`, command
    /// `0x01`), sorted by tag as the Swift peers sort it before `HuaweiTLV.encode`.
    fn encode(&self, server_nonce: &[u8; 16]) -> Vec<u8> {
        let mut authentication = vec![0x00, self.authentication_version];
        authentication.extend_from_slice(server_nonce);

        let mut fields = vec![
            TlvField::new(0x01, vec![self.protocol_version]),
            TlvField::new(0x02, self.slice_size.to_be_bytes().to_vec()),
            TlvField::new(0x03, self.mtu.to_be_bytes().to_vec()),
            TlvField::new(0x04, vec![0x00, 0x00]),
            TlvField::new(0x05, authentication),
            TlvField::new(0x07, vec![self.support_type]),
        ];
        if let Some(algorithm) = self.authentication_algorithm {
            fields.push(TlvField::new(0x08, vec![algorithm]));
        }
        fields.push(TlvField::new(0x09, vec![self.bond_state]));
        if let Some(method) = self.encryption_method {
            fields.push(TlvField::new(0x0c, vec![method]));
        }
        Tlv::encode(&fields)
    }
}

/// The shared handshake state of the three authentication peers.
///
/// The server nonce is drawn once, lazily, when `01/01` arrives. Classic HiChain transcripts do
/// not include `01/01`, so drawing it at construction would make their seeded random script
/// depend on a message the fixture never records.
#[derive(Debug, Clone)]
pub(crate) struct PeerCommon {
    link: LinkParametersReply,
    device_status: u8,
    server_nonce: Option<[u8; 16]>,
}

impl PeerCommon {
    pub(crate) fn new(link: LinkParametersReply, device_status: u8) -> Self {
        Self {
            link,
            device_status,
            server_nonce: None,
        }
    }

    /// The server nonce from the `01/01` reply; authentication before it is out of order.
    pub(crate) fn server_nonce(&self) -> Result<[u8; 16], SimError> {
        self.server_nonce.ok_or(SimError::CommandOutOfOrder)
    }

    fn take_server_nonce(&mut self, random: &dyn SecureRandom) -> Result<[u8; 16], SimError> {
        if let Some(nonce) = self.server_nonce {
            return Ok(nonce);
        }
        let mut nonce = [0_u8; 16];
        random
            .fill(&mut nonce)
            .map_err(|_| SimError::MalformedRequest)?;
        self.server_nonce = Some(nonce);
        Ok(nonce)
    }

    /// Answers `01/01`.
    ///
    /// Port of the `(0x01, .awaitingLinkParameters)` branch of `MockHuaweiWatch.receive`
    /// (`Support/MockWatch.swift`): the request must be tags `01`–`04`, each empty.
    fn link_parameters_reply(
        &mut self,
        request: &Message,
        random: &dyn SecureRandom,
    ) -> Result<Message, SimError> {
        let tlv = Tlv::parse(&request.payload).map_err(|_| SimError::MalformedRequest)?;
        let tags: Vec<u8> = tlv.fields().iter().map(|field| field.tag).collect();
        if tags != [0x01, 0x02, 0x03, 0x04]
            || tlv.fields().iter().any(|field| !field.value.is_empty())
        {
            return Err(SimError::MalformedRequest);
        }
        let nonce = self.take_server_nonce(random)?;
        Ok(Message::new(
            SERVICE,
            LINK_PARAMETERS,
            self.link.encode(&nonce),
        ))
    }

    /// Answers `01/16`.
    ///
    /// Port of the `(0x16, .awaitingDeviceStatus)` branch of `MockHuaweiWatch.receive`
    /// (`Support/MockWatch.swift`): the request is a single empty tag `0x01`, the reply is a
    /// single tag `0x01` holding the device status byte.
    fn device_status_reply(&self, request: &Message) -> Result<Message, SimError> {
        let tlv = Tlv::parse(&request.payload).map_err(|_| SimError::MalformedRequest)?;
        let empty_single_tag =
            matches!(tlv.fields(), [field] if field.tag == 0x01 && field.value.is_empty());
        if !empty_single_tag {
            return Err(SimError::MalformedRequest);
        }
        Ok(Message::new(
            SERVICE,
            DEVICE_STATUS,
            Tlv::encode(&[TlvField::new(0x01, vec![self.device_status])]),
        ))
    }

    /// Answers `01/33`.
    ///
    /// Port of the `case 0x33` branch of `MockHuaweiHiChainLitePeer.receive`
    /// (`AuthenticationCoordinatorTests.swift`): tag `0x01` is the one-byte auth mode and tag
    /// `0x05` the 32-byte client secret-negotiation value. The Fit 4 sends auth mode `0x04`
    /// (support type 4) and a HiChain Lite client sends `0x02`
    /// (`HuaweiSecurityNegotiation.requestPayload`, `docs/fit4-connection-flow.md` step 3). The
    /// reply is tag `0x02` with `0x01` before a verified bind and `0x02` afterwards.
    fn security_negotiation_reply(
        &self,
        request: &Message,
        bound: bool,
    ) -> Result<Message, SimError> {
        let tlv = Tlv::parse(&request.payload).map_err(|_| SimError::MalformedRequest)?;
        let mode = tlv.first(0x01).ok_or(SimError::MalformedRequest)?;
        let secret = tlv.first(0x05).ok_or(SimError::MalformedRequest)?;
        if mode.len() != 1 || !matches!(mode[0], 0x02 | 0x04) || secret.len() != 32 {
            return Err(SimError::MalformedRequest);
        }
        let value = if bound {
            NEGOTIATION_BOUND
        } else {
            NEGOTIATION_UNBOUND
        };
        // The Fit 4 echoes auth mode 4 in tag 0x01; Gadgetbridge's `isHiChain3` XOR rule
        // (tag 0x02 ^ 0x04) then selects classic HiChain (docs/fit4-connection-flow.md step 3).
        //
        // A support-type-1 watch (the virtual MagicWatch 2) sends tag 0x01 = 0x01 and no tag 0x02:
        // `DeviceConfig.SecurityNegotiation.Response` maps that to 0x0186a0, Gadgetbridge's
        // classic-HiChain value. Do not add tag 0x02 there: it would overwrite the value and
        // select HiChain Lite. Every other support type keeps the Swift mock's tag 0x02 shape.
        let mut fields = Vec::with_capacity(2);
        if self.link.support_type == 0x01 {
            fields.push(TlvField::new(0x01, vec![0x01]));
        } else if mode[0] == 0x04 {
            fields.push(TlvField::new(0x01, vec![0x04]));
            fields.push(TlvField::new(0x02, vec![value]));
        } else {
            fields.push(TlvField::new(0x02, vec![value]));
        }
        Ok(Message::new(
            SERVICE,
            SECURITY_NEGOTIATION,
            Tlv::encode(&fields),
        ))
    }
}

/// Dispatches the three commands every authentication peer answers.
///
/// Returns `None` when the command belongs to the peer's specific authentication path.
pub(crate) fn handle_common(
    common: &mut PeerCommon,
    request: &Message,
    random: &dyn SecureRandom,
    bound: bool,
) -> Option<Result<Vec<Message>, SimError>> {
    match request.command {
        LINK_PARAMETERS => Some(
            common
                .link_parameters_reply(request, random)
                .map(|reply| vec![reply]),
        ),
        DEVICE_STATUS => Some(common.device_status_reply(request).map(|reply| vec![reply])),
        SECURITY_NEGOTIATION => Some(
            common
                .security_negotiation_reply(request, bound)
                .map(|reply| vec![reply]),
        ),
        _ => None,
    }
}

/// Draws exactly `count` bytes from a peer's random source.
///
/// `SimError` has no random-source variant (it is a Phase 0a contract type), so a failing or
/// exhausted scripted source surfaces as a malformed request. Fixture replays script every draw,
/// so this only triggers on a test that under-scripts its source.
pub(crate) fn random_bytes(random: &dyn SecureRandom, count: usize) -> Result<Vec<u8>, SimError> {
    random.bytes(count).map_err(|_| SimError::MalformedRequest)
}

/// Parses a hex string field out of a HiChain JSON payload.
///
/// Port of `MockClassicHiChainPeer.decodeHex` (`HiChainClassicTests.swift`).
pub(crate) fn hex_field(payload: &Value, key: &str) -> Result<Vec<u8>, SimError> {
    let text = payload
        .get(key)
        .and_then(Value::as_str)
        .ok_or(SimError::MalformedRequest)?;
    hex::decode(text).map_err(|_| SimError::MalformedRequest)
}

/// Parses a fixed-width hex string field.
pub(crate) fn hex_array<const N: usize>(payload: &Value, key: &str) -> Result<[u8; N], SimError> {
    let bytes = hex_field(payload, key)?;
    bytes.try_into().map_err(|_| SimError::MalformedRequest)
}

/// One HiChain classic request, decoded from its TLV envelope.
///
/// Port of the request envelope checks at the top of `MockClassicHiChainPeer.receive`
/// (`HiChainClassicTests.swift`): tag `0x01` is the JSON object, tag `0x02` the one-byte operation
/// code and tag `0x03` the eight-byte request ID.
pub(crate) struct HiChainRequest {
    /// `message` from the JSON object.
    pub(crate) message: u64,
    /// Operation code from tag `0x02`.
    pub(crate) operation: u8,
    /// Request ID from tag `0x03`.
    pub(crate) request_id: [u8; 8],
    /// The whole JSON object, so steps can read `payload`.
    pub(crate) json: Value,
}

impl HiChainRequest {
    /// The nested `payload` object every step carries.
    pub(crate) fn payload(&self) -> Result<&Value, SimError> {
        self.json.get("payload").ok_or(SimError::MalformedRequest)
    }
}

/// Parses a `01/28` payload, stripping the trailing NUL bytes the Fit 4 appends.
///
/// Port of `MockClassicHiChainPeer.receive` (`HiChainClassicTests.swift`) plus the NUL rule in
/// `docs/fit4-connection-flow.md` ("HiChain JSON is NUL-terminated").
pub(crate) fn parse_hichain_request(payload: &[u8]) -> Result<HiChainRequest, SimError> {
    let tlv = Tlv::parse(payload).map_err(|_| SimError::MalformedRequest)?;
    let json_bytes = tlv.first(0x01).ok_or(SimError::MalformedRequest)?;
    let operation = tlv.first(0x02).ok_or(SimError::MalformedRequest)?;
    let request_id = tlv.first(0x03).ok_or(SimError::MalformedRequest)?;

    let trimmed = json_bytes
        .iter()
        .rposition(|byte| *byte != 0x00)
        .map_or(&[][..], |last| &json_bytes[..=last]);
    let json: Value = serde_json::from_slice(trimmed).map_err(|_| SimError::MalformedRequest)?;
    let message = json
        .get("message")
        .and_then(Value::as_u64)
        .ok_or(SimError::MalformedRequest)?;
    if operation.len() != 1 || request_id.len() != 8 {
        return Err(SimError::MalformedRequest);
    }
    let mut id = [0_u8; 8];
    id.copy_from_slice(request_id);
    Ok(HiChainRequest {
        message,
        operation: operation[0],
        request_id: id,
        json,
    })
}

/// Builds a HiChain step reply (`type` `0`, framing tag `0x04` = `0x00`).
///
/// Port of `MockClassicHiChainPeer.jsonResponse(requestID:type:message:body:)`
/// (`HiChainClassicTests.swift`): the JSON is serialised with sorted keys, NUL-terminated, and
/// wrapped in tags `03` (request ID), `01` (JSON) and `04` (result type).
pub(crate) fn json_step_response(
    request_id: [u8; 8],
    message: u64,
    body: serde_json::Map<String, Value>,
) -> Result<Message, SimError> {
    let mut object = serde_json::Map::new();
    object.insert("message".to_owned(), Value::from(message));
    object.insert("payload".to_owned(), Value::Object(body));
    let mut encoded =
        serde_json::to_vec(&Value::Object(object)).map_err(|_| SimError::MalformedRequest)?;
    encoded.push(0x00);

    Ok(Message::new(
        SERVICE,
        HICHAIN,
        Tlv::encode(&[
            TlvField::new(0x03, request_id.to_vec()),
            TlvField::new(0x01, encoded),
            TlvField::new(0x04, vec![0x00]),
        ]),
    ))
}

/// Builds a HiChain result frame (`type` `1`, framing tag `0x04` = `0x01`).
///
/// Port of the `type != 0` branch of `MockClassicHiChainPeer.jsonResponse`
/// (`HiChainClassicTests.swift`): an empty JSON object and no payload.
pub(crate) fn json_result_response(request_id: [u8; 8]) -> Message {
    Message::new(
        SERVICE,
        HICHAIN,
        Tlv::encode(&[
            TlvField::new(0x03, request_id.to_vec()),
            TlvField::new(0x01, b"{}".to_vec()),
            TlvField::new(0x04, vec![0x01]),
        ]),
    )
}

/// True when `payload` is a single empty tag, the shape of the PIN request.
pub(crate) fn is_empty_tag_request(payload: &[u8], tag: u8) -> bool {
    Tlv::parse(payload).is_ok_and(
        |tlv| matches!(tlv.fields(), [field] if field.tag == tag && field.value.is_empty()),
    )
}

/// The bond request's encrypted credential and IV.
pub(crate) struct BondRequest {
    /// Tag `0x06`: AES-CBC ciphertext of the 16-byte client credential.
    pub(crate) credential: Vec<u8>,
    /// Tag `0x07`: the 16-byte IV.
    pub(crate) iv: Vec<u8>,
}

/// Validates the `01/0f` bond-parameters request.
///
/// Port of the `(0x0f, .awaitingBondParameters)` branch of `MockHuaweiWatch.receive`
/// (`Support/MockWatch.swift`): tag `0x03` is the six-byte serial, tag `0x04` the authentication
/// mode `0x02`, tag `0x07` the 17-byte syntactically-masked Bluetooth address.
pub(crate) fn validate_bond_parameters_request(payload: &[u8]) -> Result<(), SimError> {
    let tlv = Tlv::parse(payload).map_err(|_| SimError::MalformedRequest)?;
    let serial = tlv.first(0x03).ok_or(SimError::MalformedRequest)?;
    let mode = tlv.first(0x04).ok_or(SimError::MalformedRequest)?;
    let address = tlv.first(0x07).ok_or(SimError::MalformedRequest)?;
    if serial.len() != 6 || mode != [0x02] || address.len() != 17 {
        return Err(SimError::MalformedRequest);
    }
    Ok(())
}

/// Encodes the `01/0f` reply: status and the next encryption counter.
///
/// Port of the reply at the end of the `(0x0f, .awaitingBondParameters)` branch of
/// `MockHuaweiWatch.receive` (`Support/MockWatch.swift`).
pub(crate) fn bond_parameters_reply(status: u8, counter: u32) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x01, vec![status]),
        TlvField::new(0x09, counter.to_be_bytes().to_vec()),
    ])
}

/// Validates the `01/0e` bond request and returns its ciphertext and IV.
///
/// Port of the `(0x0e, .awaitingBond)` guard in `MockHuaweiWatch.receive`
/// (`Support/MockWatch.swift`): tag `0x03` is `0x00`, tag `0x05` the six-byte serial, tag `0x06`
/// a non-empty encrypted credential and tag `0x07` a 16-byte IV.
pub(crate) fn parse_bond_request(payload: &[u8]) -> Result<BondRequest, SimError> {
    let tlv = Tlv::parse(payload).map_err(|_| SimError::MalformedRequest)?;
    let request_type = tlv.first(0x03).ok_or(SimError::MalformedRequest)?;
    let serial = tlv.first(0x05).ok_or(SimError::MalformedRequest)?;
    let credential = tlv.first(0x06).ok_or(SimError::MalformedRequest)?;
    let iv = tlv.first(0x07).ok_or(SimError::MalformedRequest)?;
    if request_type != [0x00] || serial.len() != 6 || credential.is_empty() || iv.len() != 16 {
        return Err(SimError::MalformedRequest);
    }
    Ok(BondRequest {
        credential: credential.to_vec(),
        iv: iv.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::crypto::random::ScriptedRandom;

    #[test]
    fn fit4_link_parameters_omit_the_security_defaults() {
        let nonce = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let encoded = LinkParametersReply::fit4().encode(&nonce);
        assert_eq!(
            hex::encode(encoded),
            "010102020203fe0302029a0402000005120001000102030405060708090a0b0c0d0e0f070104090100"
        );
    }

    #[test]
    fn swift_mock_link_parameters_match_the_recorded_reply() {
        let nonce = [
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ];
        let encoded = LinkParametersReply::swift_mock(244, 20, 0, 1).encode(&nonce);
        assert_eq!(
            hex::encode(encoded),
            "010102020200f4030200140402000005120001000102030405060708090a0b0c0d0e0f0701000801000901000c0100"
        );
    }

    #[test]
    fn security_negotiation_answers_one_before_and_two_after_bind() {
        let common = PeerCommon::new(LinkParametersReply::fit4(), 0);
        let request = Message::new(
            SERVICE,
            SECURITY_NEGOTIATION,
            Tlv::encode(&[
                TlvField::new(0x01, vec![0x02]),
                TlvField::new(0x05, vec![0x44; 32]),
            ]),
        );
        assert_eq!(
            common
                .security_negotiation_reply(&request, false)
                .expect("unbound reply")
                .payload,
            vec![0x02, 0x01, 0x01]
        );
        assert_eq!(
            common
                .security_negotiation_reply(&request, true)
                .expect("bound reply")
                .payload,
            vec![0x02, 0x01, 0x02]
        );

        // The Fit 4 sends auth mode 4 and gets it echoed in tag 0x01 (isHiChain3 XOR rule).
        let fit4_request = Message::new(
            SERVICE,
            SECURITY_NEGOTIATION,
            Tlv::encode(&[
                TlvField::new(0x01, vec![0x04]),
                TlvField::new(0x02, vec![0x01]),
                TlvField::new(0x05, vec![0x44; 32]),
                TlvField::new(0x03, vec![0x01]),
                TlvField::new(0x04, vec![0x00]),
                TlvField::new(0x06, Vec::new()),
                TlvField::new(0x07, b"phone".to_vec()),
            ]),
        );
        assert_eq!(
            common
                .security_negotiation_reply(&fit4_request, false)
                .expect("fit4 reply")
                .payload,
            vec![0x01, 0x01, 0x04, 0x02, 0x01, 0x01]
        );
    }

    #[test]
    fn link_parameters_draw_the_server_nonce_once() {
        let random = ScriptedRandom::new([vec![
            0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f,
        ]]);
        let mut common = PeerCommon::new(LinkParametersReply::fit4(), 0);
        let request = Message::new(
            SERVICE,
            LINK_PARAMETERS,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        );
        let first = common
            .link_parameters_reply(&request, &random)
            .expect("first reply");
        let second = common
            .link_parameters_reply(&request, &random)
            .expect("second reply");
        assert_eq!(first, second);
        assert_eq!(random.remaining(), 0);
        assert_eq!(
            common.server_nonce().expect("nonce"),
            [
                0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
                0x0e, 0x0f
            ]
        );
    }

    #[test]
    fn device_status_replies_with_one_status_byte() {
        let common = PeerCommon::new(LinkParametersReply::fit4(), 0x00);
        let reply = common
            .device_status_reply(&Message::new(SERVICE, DEVICE_STATUS, vec![0x01, 0x00]))
            .expect("device status reply");
        assert_eq!(reply.command, DEVICE_STATUS);
        assert_eq!(reply.payload, vec![0x01, 0x01, 0x00]);
    }

    #[test]
    fn malformed_common_requests_are_rejected() {
        let random = ScriptedRandom::new([vec![0x00; 16]]);
        let mut common = PeerCommon::new(LinkParametersReply::fit4(), 0);
        assert_eq!(
            common
                .link_parameters_reply(
                    &Message::new(SERVICE, LINK_PARAMETERS, vec![0x01, 0x01, 0xff]),
                    &random
                )
                .map(|reply| reply.payload),
            Err(SimError::MalformedRequest)
        );
        assert_eq!(
            common
                .device_status_reply(&Message::new(
                    SERVICE,
                    DEVICE_STATUS,
                    vec![0x01, 0x01, 0x00]
                ))
                .map(|reply| reply.payload),
            Err(SimError::MalformedRequest)
        );
    }

    #[test]
    fn hichain_json_requests_tolerate_the_fit4_nul_terminator() {
        let mut json = br#"{"message":1,"payload":{"isoSalt":"00"}}"#.to_vec();
        json.extend_from_slice(&[0x00, 0x00]);
        let payload = Tlv::encode(&[
            TlvField::new(0x01, json),
            TlvField::new(0x02, vec![0x01]),
            TlvField::new(0x03, vec![0x00; 8]),
        ]);
        let request = parse_hichain_request(&payload).expect("NUL-terminated JSON");
        assert_eq!(request.message, 1);
        assert_eq!(request.operation, 1);
        assert_eq!(request.request_id, [0_u8; 8]);
        assert_eq!(
            request.payload().expect("payload").get("isoSalt"),
            Some(&Value::String("00".to_owned()))
        );
    }

    #[test]
    fn hichain_step_and_result_frames_match_the_recorded_shape() {
        let step = json_step_response(
            [0x00; 8],
            2,
            serde_json::Map::from_iter([(
                "returnCodeMac".to_owned(),
                Value::String("00ff".to_owned()),
            )]),
        )
        .expect("step reply");
        assert_eq!(
            step.payload,
            Tlv::encode(&[
                TlvField::new(0x03, vec![0x00; 8]),
                TlvField::new(
                    0x01,
                    b"{\"message\":2,\"payload\":{\"returnCodeMac\":\"00ff\"}}\x00".to_vec()
                ),
                TlvField::new(0x04, vec![0x00]),
            ])
        );
        let result = json_result_response([0x00; 8]);
        assert_eq!(
            result.payload,
            Tlv::encode(&[
                TlvField::new(0x03, vec![0x00; 8]),
                TlvField::new(0x01, b"{}".to_vec()),
                TlvField::new(0x04, vec![0x01]),
            ])
        );
    }
}
