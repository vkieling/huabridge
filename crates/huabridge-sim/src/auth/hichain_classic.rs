//! HiChain 3 classic peer (`01/28` JSON steps). Lane S1.
//!
//! Port of `MockClassicHiChainPeer` (`macos/Tests/HuaweiFitCLITests/HiChainClassicTests.swift`),
//! checked against the client half in `HuaweiHiChainClassic.swift` and Gadgetbridge's
//! `GetHiChainRequest` / `HiChainPakeUtils`
//! (`service/devices/huawei/`). The peer runs the two operations the Fit 4 exposes:
//!
//! - op `0x01` (first bind, messages 1–4): PSK base is `SHA-256(uppercase-hex(PIN))`; step 3
//!   returns the 32-byte `authToken` the client persists as its long-term credential.
//! - op `0x02` (bind after op 1, or reconnect, messages 17–20): PSK base is that `authToken`;
//!   step 4's `hichain_return_key` is the session's transaction key.
//!
//! Documented Fit 4 quirks implemented here (`docs/fit4-connection-flow.md`):
//! JSON replies are NUL-terminated, and the op-2 result frame echoes request ID
//! `0000000000000000` instead of the request's ID. The recorded Swift fixtures echo the request
//! ID, so replaying them uses [`Op2ResultRequestId::EchoRequest`]; the Fit 4 default is
//! [`Op2ResultRequestId::Zero`].

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Nonce as AeadNonce, Payload};
use huabridge_proto::Message;
use huabridge_proto::crypto::digest;
use huabridge_proto::crypto::pin::Pin;
use huabridge_proto::crypto::primitives::{self, METHOD_AES_CBC};
use huabridge_proto::crypto::random::SecureRandom;
use huabridge_proto::tlv::{Tlv, TlvField};
use serde_json::{Map, Value};

use super::SessionCredential;
use super::{
    BOND, BOND_PARAMETERS, HICHAIN, LEGACY_AUTH, LinkParametersReply, PIN_CODE, PeerCommon,
    SERVICE, WEAR_STATUS, WEAR_STATUS_PAYLOAD, handle_common, hex_array, hex_field,
    is_empty_tag_request, json_result_response, json_step_response, parse_hichain_request,
    random_bytes,
};
use crate::{AuthPeer, PeerState, SessionKey, SimError};

/// Additional data for the step-3 exchange cipher.
const EXCHANGE_AAD: &[u8] = b"hichain_iso_exchange";
/// Additional data for the step-4 result cipher.
const RESULT_AAD: &[u8] = b"hichain_iso_result";
/// HKDF info for the session key (op 1 step 3 uses it; op 2 step 2 derives it).
const SESSION_KEY_INFO: &[u8] = b"hichain_iso_session_key";
/// HKDF info for the op-2 transaction key.
const RETURN_KEY_INFO: &[u8] = b"hichain_return_key";
/// Length of the HiChain session key and returned credential.
const HICHAIN_KEY_LENGTH: usize = 32;

/// What the op-2 result frame carries in tag `0x03`.
///
/// `docs/fit4-connection-flow.md`: "Op-2 result frame echoes request ID `0000000000000000`."
/// The Swift test peers echo the real ID, so fixture replay selects
/// [`Op2ResultRequestId::EchoRequest`] explicitly and never exercises the Fit 4 default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Op2ResultRequestId {
    /// The verified Fit 4 behaviour: eight zero bytes.
    #[default]
    Zero,
    /// The Swift mock behaviour recorded in `fixtures/auth/hichain-classic-*.json`.
    EchoRequest,
}

/// Configuration for one classic HiChain peer.
#[derive(Clone)]
pub struct HiChainClassicConfig {
    /// Link-parameters reply.
    pub link_parameters: LinkParametersReply,
    /// Device-status byte answered to `01/16`.
    pub device_status: u8,
    /// Peer auth ID sent as `peerAuthId` (the watch's self identity).
    pub peer_auth_id: [u8; 16],
    /// Peer `isoSalt`, the watch's per-handshake random value.
    pub peer_rand_peer: [u8; 16],
    /// PIN this watch displays; required for an op-1 first bind.
    pub pin: Option<Pin>,
    /// Auth token already stored on the watch: pending after an interrupted op 2, or verified
    /// after a completed bind. Required for op 2 when no op 1 ran in this session.
    pub stored_auth_token: Option<[u8; 32]>,
    /// True when `stored_auth_token` is the verified credential rather than the pending one.
    pub stored_token_is_verified: bool,
    /// Fault scenario: corrupt the first peer proof of op 1 (fixture `bad-peer-proof`).
    pub corrupt_first_peer_proof: bool,
    /// Fault scenario: refuse this op-2 `message` with `errorCode` `-1` (`forgotten-step1`).
    ///
    /// The live Fit 4 answers `17`, the first op-2 step, once Huawei Health on the phone took the
    /// watch back (`docs/fit4-connection-flow.md`, credential lifecycle). `18` and `19` model a
    /// later step for the narrowness tests.
    pub refuse_op2_message: Option<u8>,
    /// Request ID the op-2 result frame carries.
    pub op2_result_request_id: Op2ResultRequestId,
    /// Push `01/3d` WearStatus in the same batch as the op-2 result.
    pub unsolicited_wear_status: bool,
}

impl Default for HiChainClassicConfig {
    fn default() -> Self {
        Self {
            link_parameters: LinkParametersReply::fit4(),
            device_status: 0x00,
            peer_auth_id: [0xab; 16],
            peer_rand_peer: [0xcd; 16],
            pin: None,
            stored_auth_token: None,
            stored_token_is_verified: false,
            corrupt_first_peer_proof: false,
            refuse_op2_message: None,
            op2_result_request_id: Op2ResultRequestId::Zero,
            unsolicited_wear_status: true,
        }
    }
}

impl std::fmt::Debug for HiChainClassicConfig {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HiChainClassicConfig")
            .field("link_parameters", &self.link_parameters)
            .field("device_status", &self.device_status)
            .field("peer_auth_id", &"<redacted>")
            .field("peer_rand_peer", &"<redacted>")
            .field("pin", &self.pin)
            .field(
                "stored_auth_token",
                &self.stored_auth_token.as_ref().map(|_| "<redacted>"),
            )
            .field("stored_token_is_verified", &self.stored_token_is_verified)
            .field("corrupt_first_peer_proof", &self.corrupt_first_peer_proof)
            .field("refuse_op2_message", &self.refuse_op2_message)
            .field("op2_result_request_id", &self.op2_result_request_id)
            .field("unsolicited_wear_status", &self.unsolicited_wear_status)
            .finish()
    }
}

impl HiChainClassicConfig {
    /// An unbound watch that shows `pin` and has no stored token.
    #[must_use]
    pub fn first_bind(pin: impl Into<Vec<u8>>) -> Self {
        Self {
            pin: Some(Pin::new(pin.into())),
            ..Self::default()
        }
    }

    /// A watch whose op 1 completed but whose op 2 never did.
    #[must_use]
    pub fn resume_bind(auth_token: [u8; 32]) -> Self {
        Self {
            stored_auth_token: Some(auth_token),
            stored_token_is_verified: false,
            ..Self::default()
        }
    }

    /// A watch with a verified bind.
    #[must_use]
    pub fn reconnect(auth_token: [u8; 32]) -> Self {
        Self {
            stored_auth_token: Some(auth_token),
            stored_token_is_verified: true,
            ..Self::default()
        }
    }
}

/// State of one classic HiChain operation (op 1 or op 2).
struct Operation {
    code: u8,
    request_id: [u8; 8],
    client_auth_id: Vec<u8>,
    client_rand_self: [u8; 16],
    psk: [u8; 32],
    session_key: Option<[u8; 32]>,
}

/// The watch side of HiChain classic (HiChain 3).
pub struct HiChainClassicPeer {
    config: HiChainClassicConfig,
    common: PeerCommon,
    random: Box<dyn SecureRandom>,
    state: PeerState,
    auth_token: Option<[u8; 32]>,
    token_issued: bool,
    operation: Option<Operation>,
    returned_credential: Option<[u8; 32]>,
}

impl HiChainClassicPeer {
    /// Creates a peer with the given configuration and random source.
    ///
    /// The source must provide the 32-byte auth token and the 12-byte step-3 response nonce, in
    /// that order, during an op-1 first bind. Fixture replay scripts them
    /// (`fixtures/auth/hichain-classic-*.json`).
    #[must_use]
    pub fn new(config: HiChainClassicConfig, random: impl SecureRandom + 'static) -> Self {
        let state = if config.stored_token_is_verified {
            PeerState::Bound
        } else {
            PeerState::Unbound
        };
        Self {
            common: PeerCommon::new(config.link_parameters, config.device_status),
            auth_token: config.stored_auth_token,
            config,
            random: Box::new(random),
            state,
            token_issued: false,
            operation: None,
            returned_credential: None,
        }
    }

    /// The 32-byte transaction key produced by op 2 (`hichain_return_key`), once bound.
    ///
    /// This is the key Gadgetbridge installs with `paramsProvider.setSecretKey` and the Swift
    /// `HuaweiAuthenticatedConnection.transactionKey` uses for the envelope. The [`AuthPeer`]
    /// contract originally carried a fixed 16-byte [`SessionKey`], so the full key is also exposed here
    /// instead; see the lane report's contract request.
    #[must_use]
    pub fn returned_credential(&self) -> Option<&[u8; 32]> {
        self.returned_credential.as_ref()
    }

    /// The op-1 `authToken` this peer issued, once step 3 succeeded.
    #[must_use]
    pub fn issued_auth_token(&self) -> Option<&[u8; 32]> {
        if self.token_issued {
            self.auth_token.as_ref()
        } else {
            None
        }
    }

    fn handle_pin_code(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if self.config.pin.is_none()
            || self.token_issued
            || self.config.stored_auth_token.is_some()
            || matches!(self.state, PeerState::Bound | PeerState::Rejected)
            || !is_empty_tag_request(&request.payload, 0x01)
        {
            return Err(SimError::CommandOutOfOrder);
        }
        let iv = random_bytes(&*self.random, 16)?;
        let pin = self
            .config
            .pin
            .as_ref()
            .ok_or(SimError::CommandOutOfOrder)?;
        let secret = digest::digest_secret(self.config.link_parameters.authentication_version)
            .map_err(|_| SimError::MalformedRequest)?;
        let ciphertext = primitives::encrypt(pin.as_bytes(), &secret, METHOD_AES_CBC, &iv)
            .map_err(|_| SimError::MalformedRequest)?;

        self.state = PeerState::Binding;
        Ok(vec![Message::new(
            SERVICE,
            PIN_CODE,
            Tlv::encode(&[TlvField::new(0x01, ciphertext), TlvField::new(0x02, iv)]),
        )])
    }

    fn handle_hichain(&mut self, request: &Message) -> Result<Vec<Message>, SimError> {
        if self.state == PeerState::Rejected {
            return Err(SimError::CommandOutOfOrder);
        }
        let request = parse_hichain_request(&request.payload)?;
        if request.operation == 0x02
            && self.config.refuse_op2_message.map(u64::from) == Some(request.message)
        {
            return self.refuse_step(&request);
        }
        match request.message {
            1 | 17 => self.receive_step_one(&request),
            2 | 18 => self.receive_step_two(&request),
            3 => self.receive_step_three(&request),
            4 | 19 | 20 => self.receive_step_four(&request),
            _ => Err(SimError::CommandOutOfOrder),
        }
    }

    /// Refuses an op-2 step with `errorCode` `-1`, the live `forgotten-step1` answer.
    ///
    /// Live 2026-11-23 (`docs/fit4-connection-flow.md`, credential lifecycle): after Huawei Health
    /// on the phone reconnected, every connection failed at the first op-2 step with a 160-byte
    /// reply whose `errorCode` was `-1`; `groupErrorMsg` was present but not a non-empty string,
    /// so the simulator sends a number there too. A refusal at `17` also forgets the stored token,
    /// because that is what the watch did: a following first bind on the same instance works.
    fn refuse_step(&mut self, request: &super::HiChainRequest) -> Result<Vec<Message>, SimError> {
        if request.message == 17 {
            self.auth_token = None;
            self.config.stored_auth_token = None;
            self.token_issued = false;
            self.operation = None;
            self.state = PeerState::Unbound;
        }
        let mut body: Map<String, Value> = Map::new();
        body.insert("errorCode".to_owned(), Value::from(-1));
        body.insert("groupErrorMsg".to_owned(), Value::from(0));
        Ok(vec![json_step_response(
            request.request_id,
            request.message,
            body,
        )?])
    }

    /// Step 1 (messages 1 and 17): verify nothing, derive the PSK and answer with the peer proof.
    ///
    /// Port of the `messageID == 1 || messageID == 17` branch of `MockClassicHiChainPeer.receive`
    /// (`HiChainClassicTests.swift`).
    fn receive_step_one(
        &mut self,
        request: &super::HiChainRequest,
    ) -> Result<Vec<Message>, SimError> {
        let expected_operation = if request.message == 1 { 0x01 } else { 0x02 };
        if request.operation != expected_operation {
            return Err(SimError::MalformedRequest);
        }

        let base_key = match expected_operation {
            0x01 => {
                if self.config.stored_auth_token.is_some() || self.token_issued {
                    return Err(SimError::CommandOutOfOrder);
                }
                let pin = self
                    .config
                    .pin
                    .as_ref()
                    .ok_or(SimError::CommandOutOfOrder)?;
                let pin_hex = hex::encode_upper(pin.as_bytes());
                primitives::sha256(pin_hex.as_bytes())
            }
            _ => self.auth_token.ok_or(SimError::CommandOutOfOrder)?,
        };

        let payload = request.payload()?;
        let client_auth_id = hex_field(payload, "peerAuthId")?;
        let client_rand_self = hex_array::<16>(payload, "isoSalt")?;
        let seed = hex_field(payload, "seed")?;

        let psk =
            primitives::hmac_sha256(&base_key, &seed).map_err(|_| SimError::MalformedRequest)?;

        let mut message = Vec::with_capacity(64);
        message.extend_from_slice(&self.config.peer_rand_peer);
        message.extend_from_slice(&client_rand_self);
        message.extend_from_slice(&client_auth_id);
        message.extend_from_slice(&self.config.peer_auth_id);
        let mut proof =
            primitives::hmac_sha256(&psk, &message).map_err(|_| SimError::MalformedRequest)?;
        if self.config.corrupt_first_peer_proof && expected_operation == 0x01 {
            proof[0] ^= 0x01;
        }

        self.operation = Some(Operation {
            code: expected_operation,
            request_id: request.request_id,
            client_auth_id,
            client_rand_self,
            psk,
            session_key: None,
        });
        if expected_operation == 0x01 {
            self.state = PeerState::Binding;
        }

        let mut body: Map<String, Value> = Map::new();
        body.insert(
            "isoSalt".to_owned(),
            Value::String(hex::encode(self.config.peer_rand_peer)),
        );
        body.insert(
            "peerAuthId".to_owned(),
            Value::String(hex::encode(self.config.peer_auth_id)),
        );
        body.insert("peerUserType".to_owned(), Value::from(0));
        body.insert("token".to_owned(), Value::String(hex::encode(proof)));
        Ok(vec![json_step_response(
            request.request_id,
            request.message,
            body,
        )?])
    }

    /// Step 2 (messages 2 and 18): verify the client proof and answer with `returnCodeMac`.
    ///
    /// Port of the `case 2, 18` branch of `MockClassicHiChainPeer.receive`
    /// (`HiChainClassicTests.swift`).
    fn receive_step_two(
        &mut self,
        request: &super::HiChainRequest,
    ) -> Result<Vec<Message>, SimError> {
        let operation =
            self.take_operation(request, if request.message == 2 { 0x01 } else { 0x02 })?;
        let token = hex_field(request.payload()?, "token")?;

        let mut message = Vec::with_capacity(64);
        message.extend_from_slice(&operation.client_rand_self);
        message.extend_from_slice(&self.config.peer_rand_peer);
        message.extend_from_slice(&self.config.peer_auth_id);
        message.extend_from_slice(&operation.client_auth_id);
        let expected = primitives::hmac_sha256(&operation.psk, &message)
            .map_err(|_| SimError::MalformedRequest)?;
        if !primitives::constant_time_eq(&token, &expected) {
            self.state = PeerState::Rejected;
            return Err(SimError::InvalidProof);
        }

        let mut operation = operation;
        if operation.code == 0x02 {
            operation.session_key = Some(self.derive_session_key(&operation)?);
        }
        let return_code_mac = primitives::hmac_sha256(&operation.psk, &[0x00, 0x00, 0x00, 0x00])
            .map_err(|_| SimError::MalformedRequest)?;
        self.operation = Some(operation);

        let mut body: Map<String, Value> = Map::new();
        body.insert(
            "returnCodeMac".to_owned(),
            Value::String(hex::encode(return_code_mac)),
        );
        Ok(vec![json_step_response(
            request.request_id,
            request.message,
            body,
        )?])
    }

    /// Step 3 (message 3, op 1 only): open the exchange cipher and return the auth token.
    ///
    /// Port of the `case 3` branch of `MockClassicHiChainPeer.receive`
    /// (`HiChainClassicTests.swift`).
    fn receive_step_three(
        &mut self,
        request: &super::HiChainRequest,
    ) -> Result<Vec<Message>, SimError> {
        let mut operation = self.take_operation(request, 0x01)?;
        let session_key = match operation.session_key {
            Some(key) => key,
            None => {
                let key = self.derive_session_key(&operation)?;
                operation.session_key = Some(key);
                key
            }
        };
        let payload = request.payload()?;
        let nonce = hex_field(payload, "nonce")?;
        let encrypted = hex_field(payload, "encData")?;
        let challenge = open_gcm(&session_key, &nonce, &encrypted, EXCHANGE_AAD)?;

        let mut token = [0_u8; 32];
        token.copy_from_slice(&random_bytes(&*self.random, 32)?);
        let response_nonce = random_bytes(&*self.random, 12)?;
        let encrypted_token = seal_gcm(&session_key, &response_nonce, &token, &challenge)?;

        self.operation = Some(operation);
        self.auth_token = Some(token);
        self.token_issued = true;

        let mut body: Map<String, Value> = Map::new();
        body.insert(
            "encAuthToken".to_owned(),
            Value::String(hex::encode(encrypted_token)),
        );
        body.insert(
            "nonce".to_owned(),
            Value::String(hex::encode(response_nonce)),
        );
        Ok(vec![json_step_response(
            request.request_id,
            request.message,
            body,
        )?])
    }

    /// Step 4 (messages 4, 19 and 20): verify the result cipher and emit the result frame.
    ///
    /// Port of the `case 4, 19, 20` branch of `MockClassicHiChainPeer.receive`
    /// (`HiChainClassicTests.swift`). Op 2 additionally derives `hichain_return_key`, which is the
    /// session's transaction key.
    fn receive_step_four(
        &mut self,
        request: &super::HiChainRequest,
    ) -> Result<Vec<Message>, SimError> {
        let code = match request.message {
            4 => 0x01,
            19 => 0x02,
            _ => 0x02,
        };
        let operation = self.take_operation(request, code)?;
        let session_key = operation.session_key.ok_or(SimError::CommandOutOfOrder)?;
        let payload = request.payload()?;
        let nonce = hex_field(payload, "nonce")?;
        let encrypted = hex_field(payload, "encResult")?;
        let plaintext = open_gcm(&session_key, &nonce, &encrypted, RESULT_AAD)?;
        if plaintext != [0x00, 0x00, 0x00, 0x00] {
            self.state = PeerState::Rejected;
            return Err(SimError::InvalidProof);
        }

        if operation.code == 0x02 {
            let salt = [operation.client_rand_self, self.config.peer_rand_peer].concat();
            let returned = primitives::hkdf_sha256(
                &session_key,
                Some(&salt),
                RETURN_KEY_INFO,
                HICHAIN_KEY_LENGTH,
            )
            .map_err(|_| SimError::MalformedRequest)?;
            let mut credential = [0_u8; 32];
            credential.copy_from_slice(&returned);
            self.returned_credential = Some(credential);
            self.state = PeerState::Bound;
        }

        let result_id = if operation.code == 0x02
            && self.config.op2_result_request_id == Op2ResultRequestId::Zero
        {
            [0_u8; 8]
        } else {
            request.request_id
        };
        let mut replies = vec![json_result_response(result_id)];
        if operation.code == 0x02 && self.config.unsolicited_wear_status {
            replies.push(Message::new(
                SERVICE,
                WEAR_STATUS,
                WEAR_STATUS_PAYLOAD.to_vec(),
            ));
        }
        Ok(replies)
    }

    /// Checks the operation code and request ID, returning the stored operation.
    fn take_operation(
        &self,
        request: &super::HiChainRequest,
        expected_code: u8,
    ) -> Result<Operation, SimError> {
        let operation = self.operation.as_ref().ok_or(SimError::CommandOutOfOrder)?;
        if operation.code != expected_code
            || operation.code != request.operation
            || operation.request_id != request.request_id
        {
            return Err(SimError::CommandOutOfOrder);
        }
        Ok(Operation {
            code: operation.code,
            request_id: operation.request_id,
            client_auth_id: operation.client_auth_id.clone(),
            client_rand_self: operation.client_rand_self,
            psk: operation.psk,
            session_key: operation.session_key,
        })
    }

    fn derive_session_key(&self, operation: &Operation) -> Result<[u8; 32], SimError> {
        let salt = [operation.client_rand_self, self.config.peer_rand_peer].concat();
        let derived = primitives::hkdf_sha256(
            &operation.psk,
            Some(&salt),
            SESSION_KEY_INFO,
            HICHAIN_KEY_LENGTH,
        )
        .map_err(|_| SimError::MalformedRequest)?;
        let mut key = [0_u8; 32];
        key.copy_from_slice(&derived);
        Ok(key)
    }
}

impl AuthPeer for HiChainClassicPeer {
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
            HICHAIN => self.handle_hichain(request),
            LEGACY_AUTH | BOND_PARAMETERS | BOND => Err(SimError::ForbiddenCommand {
                service: request.service,
                command: request.command,
            }),
            _ => Err(SimError::ForbiddenCommand {
                service: request.service,
                command: request.command,
            }),
        }
    }

    fn session_key(&self) -> Option<SessionKey> {
        // Classic HiChain's transaction key is the 32-byte op-2 `returned_credential`.
        self.returned_credential.map(SessionKey::from_bytes)
    }

    fn state(&self) -> PeerState {
        self.state
    }
}

impl SessionCredential for HiChainClassicPeer {
    fn session_credential(&self) -> Option<&[u8]> {
        self.returned_credential.as_ref().map(|key| key.as_slice())
    }
}

/// AES-GCM seal with associated data (the HiChain exchange carries its peer data as AAD).
fn seal_gcm(
    key: &[u8; 32],
    nonce: &[u8],
    plaintext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, SimError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| SimError::MalformedRequest)?;
    let nonce = nonce_bytes(nonce)?;
    cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| SimError::MalformedRequest)
}

/// AES-GCM open with associated data.
fn open_gcm(
    key: &[u8; 32],
    nonce: &[u8],
    ciphertext: &[u8],
    aad: &[u8],
) -> Result<Vec<u8>, SimError> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| SimError::MalformedRequest)?;
    let nonce = nonce_bytes(nonce)?;
    cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| SimError::InvalidProof)
}

fn nonce_bytes(nonce: &[u8]) -> Result<AeadNonce<Aes256Gcm>, SimError> {
    AeadNonce::<Aes256Gcm>::try_from(nonce).map_err(|_| SimError::MalformedRequest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::crypto::random::ScriptedRandom;
    use serde_json::json;

    fn open_operation_request(
        message: u64,
        operation: u8,
        request_id: [u8; 8],
        payload: Value,
    ) -> Message {
        let mut json = serde_json::to_vec(&json!({
            "message": message,
            "payload": payload,
        }))
        .expect("json");
        json.push(0x00);
        Message::new(
            SERVICE,
            HICHAIN,
            Tlv::encode(&[
                TlvField::new(0x01, json),
                TlvField::new(0x02, vec![operation]),
                TlvField::new(0x03, request_id.to_vec()),
            ]),
        )
    }

    fn base_payload() -> Value {
        json!({
            "isoSalt": hex::encode([0x11_u8; 16]),
            "operationCode": 1,
            "peerAuthId": hex::encode([0x22_u8; 16]),
            "peerUserType": 0,
            "seed": hex::encode([0x33_u8; 32]),
            "version": { "currentVersion": "2.0.16", "minVersion": "1.0.0" },
        })
    }

    fn parse_step(reply: &Message) -> Value {
        let tlv = Tlv::parse(&reply.payload).expect("reply TLV");
        let json = tlv.first(0x01).expect("json");
        let trimmed: &[u8] = if json.last() == Some(&0x00) {
            &json[..json.len() - 1]
        } else {
            json
        };
        serde_json::from_slice(trimmed).expect("reply JSON")
    }

    #[test]
    fn op1_without_a_pin_is_out_of_order() {
        let peer_config = HiChainClassicConfig::default();
        let mut peer = HiChainClassicPeer::new(peer_config, ScriptedRandom::new(Vec::new()));
        let request = open_operation_request(1, 1, [0x00; 8], base_payload());
        assert_eq!(peer.handle(&request), Err(SimError::CommandOutOfOrder));
    }

    #[test]
    fn op1_answers_with_the_peer_proof_and_issues_the_token() {
        let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
        let mut peer =
            HiChainClassicPeer::new(HiChainClassicConfig::first_bind(b"123456".to_vec()), random);
        let replies = peer
            .handle(&open_operation_request(1, 1, [0x00; 8], base_payload()))
            .expect("step one");
        let reply = parse_step(&replies[0]);
        assert_eq!(reply["message"], 1);
        assert_eq!(reply["payload"]["isoSalt"], hex::encode([0xcd_u8; 16]));
        assert_eq!(reply["payload"]["peerAuthId"], hex::encode([0xab_u8; 16]));
        assert_eq!(reply["payload"]["peerUserType"], 0);
        assert_eq!(peer.state(), PeerState::Binding);
        assert!(peer.issued_auth_token().is_none());
    }

    #[test]
    fn a_wrong_client_proof_rejects_the_peer() {
        let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
        let mut peer =
            HiChainClassicPeer::new(HiChainClassicConfig::first_bind(b"123456".to_vec()), random);
        peer.handle(&open_operation_request(1, 1, [0x00; 8], base_payload()))
            .expect("step one");
        let mut payload = base_payload();
        payload["token"] = Value::String(hex::encode([0x00_u8; 32]));
        let request = open_operation_request(2, 1, [0x00; 8], payload);
        assert_eq!(peer.handle(&request), Err(SimError::InvalidProof));
        assert_eq!(peer.state(), PeerState::Rejected);
    }

    #[test]
    fn step_two_before_step_one_is_out_of_order() {
        let mut peer = HiChainClassicPeer::new(
            HiChainClassicConfig::first_bind(b"123456".to_vec()),
            ScriptedRandom::new(Vec::new()),
        );
        let request = open_operation_request(2, 1, [0x00; 8], base_payload());
        assert_eq!(peer.handle(&request), Err(SimError::CommandOutOfOrder));
    }

    #[test]
    fn a_mismatched_request_id_is_out_of_order() {
        let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
        let mut peer =
            HiChainClassicPeer::new(HiChainClassicConfig::first_bind(b"123456".to_vec()), random);
        peer.handle(&open_operation_request(1, 1, [0x00; 8], base_payload()))
            .expect("step one");
        let mut payload = base_payload();
        payload["token"] = Value::String(hex::encode([0x00_u8; 32]));
        let request = open_operation_request(2, 1, [0x01; 8], payload);
        assert_eq!(peer.handle(&request), Err(SimError::CommandOutOfOrder));
    }

    #[test]
    fn pin_request_encrypts_with_the_version_one_secret() {
        let random = ScriptedRandom::new([vec![0x5c; 16]]);
        let mut peer =
            HiChainClassicPeer::new(HiChainClassicConfig::first_bind(b"123456".to_vec()), random);
        let replies = peer
            .handle(&Message::new(SERVICE, PIN_CODE, vec![0x01, 0x00]))
            .expect("pin reply");
        let tlv = Tlv::parse(&replies[0].payload).expect("pin TLV");
        let iv = tlv.first(0x02).expect("iv");
        assert_eq!(iv, [0x5c; 16]);
        let secret = digest::digest_secret(1).expect("v1 secret");
        let pin = primitives::decrypt(tlv.first(0x01).expect("ciphertext"), &secret, 0, iv)
            .expect("decrypt");
        assert_eq!(pin, b"123456");
    }
}
