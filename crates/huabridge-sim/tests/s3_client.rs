#![allow(dead_code, reason = "shared helpers are not used by every test binary")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! Test-only raw-frame client for the virtual watch.
//!
//! Written from `docs/fit4-connection-flow.md` and the S1 peer fixtures, not from
//! `huabridge_proto::{auth, codec}`: the client is the independent half that proves the simulator
//! answers like a watch. It speaks frames, TLV and HiChain classic JSON, and opens the transaction
//! envelope with `huabridge_proto::crypto` (allowed by the simulator's rules).
//!
//! Both integration suites share it: `s3_engine.rs` asks for the engine state through
//! [`huabridge_sim::transport::SimWatchHandle`], and `s3_helper.rs` only needs frames.

use aes_gcm::Aes256Gcm;
use aes_gcm::aead::{Aead, KeyInit, Nonce as AeadNonce, Payload as AeadPayload};
use huabridge_proto::crypto::digest;
use huabridge_proto::crypto::envelope::{EnvelopeCipher, is_encrypted_envelope};
use huabridge_proto::crypto::primitives;
use huabridge_proto::crypto::random::SeededRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_transport::{Transport, TransportError};
use serde_json::{Value, json};

/// Client HiChain self identity used by every test.
pub const CLIENT_AUTH_ID: [u8; 16] = [0x11; 16];
/// Client `isoSalt` (per-handshake random) used by every test.
pub const CLIENT_SALT: [u8; 16] = [0x21; 16];
/// Client `seed` (32-byte nonce) used by every test.
pub const CLIENT_SEED: [u8; 32] = [0x31; 32];
/// Request ID every HiChain step echoes.
pub const REQUEST_ID: [u8; 8] = [0, 0, 0, 0, 0, 0, 0, 0x07];
/// HKDF info for the 32-byte HiChain session key.
const SESSION_KEY_INFO: &[u8] = b"hichain_iso_session_key";
/// HKDF info for the op-2 returned credential (the transaction key).
const RETURN_KEY_INFO: &[u8] = b"hichain_return_key";
/// Additional data of the step-3 exchange cipher.
const EXCHANGE_AAD: &[u8] = b"hichain_iso_exchange";
/// Additional data of the step-4 result cipher.
const RESULT_AAD: &[u8] = b"hichain_iso_result";

/// Parameters the watch reported in its `01/01` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkInfo {
    /// Negotiated slice size (replies are framed at it after the handshake starts).
    pub slice_size: u16,
    /// Authentication version (tag `05`, first byte after the marker).
    pub authentication_version: u8,
    /// Device support type; `0` when the reply omits tag `07`, as the client defaults it.
    pub support_type: u8,
    /// The `01/01` server nonce (tag `05`, last 16 bytes), used by the legacy digest.
    pub server_nonce: [u8; 16],
}

/// Client over any byte [`Transport`], with a decoded-message queue.
pub struct Client<T: Transport> {
    link: T,
    decoder: FrameDecoder,
    slice: u16,
    cipher: Option<EnvelopeCipher>,
    random: SeededRandom,
    extras: Vec<Message>,
    pub closed: bool,
}

impl<T: Transport> Client<T> {
    /// Wraps one open link.
    pub fn new(link: T) -> Self {
        Self {
            link,
            decoder: FrameDecoder::new(),
            slice: 244,
            cipher: None,
            random: SeededRandom::from_u64(0xc11e_0001),
            extras: Vec::new(),
            closed: false,
        }
    }

    /// The negotiated slice size.
    pub fn slice_size(&self) -> u16 {
        self.slice
    }

    /// True once the transaction envelope is open.
    pub fn has_session(&self) -> bool {
        self.cipher.is_some()
    }

    /// Messages that arrived in the same batch as a reply but were not it (pushes).
    pub fn take_extras(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.extras)
    }

    /// Borrows the underlying link.
    pub fn link_mut(&mut self) -> &mut T {
        &mut self.link
    }

    /// Encodes and writes one message at the current slice size.
    pub async fn send_message(&mut self, message: &Message) -> Result<(), TransportError> {
        for frame in encode_frames(message, self.slice)
            .map_err(|_| TransportError::Failed("frame encode".to_owned()))?
        {
            self.link.write(&frame).await?;
        }
        Ok(())
    }

    /// Reads the next chunk and returns every message it completed.
    pub async fn read_batch(&mut self) -> Result<Vec<Message>, String> {
        loop {
            let Some(chunk) = self.link.read().await else {
                self.closed = true;
                return Err("link closed".to_owned());
            };
            let messages = self
                .decoder
                .push(&chunk)
                .map_err(|error| format!("frame decode: {error}"))?;
            if !messages.is_empty() {
                return Ok(messages);
            }
        }
    }

    /// Sends one message and returns the next batch of decoded messages.
    pub async fn batch(&mut self, message: &Message) -> Result<Vec<Message>, String> {
        self.send_message(message)
            .await
            .map_err(|error| format!("write: {error}"))?;
        self.read_batch().await
    }

    /// Sends one message and waits for the reply with `service`/`command`.
    ///
    /// Anything else in the same batch is kept in [`Client::take_extras`].
    pub async fn expect(
        &mut self,
        message: &Message,
        service: u8,
        command: u8,
    ) -> Result<Message, String> {
        self.send_message(message)
            .await
            .map_err(|error| format!("write: {error}"))?;
        loop {
            let batch = self.read_batch().await?;
            let mut batch = batch.into_iter();
            while let Some(candidate) = batch.next() {
                if candidate.service == service && candidate.command == command {
                    self.extras.extend(batch);
                    return Ok(candidate);
                }
                self.extras.push(candidate);
            }
        }
    }

    /// `01/01` link parameters.
    pub async fn link_parameters(&mut self) -> Result<LinkInfo, String> {
        let request = Message::new(
            0x01,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        );
        let reply = self.expect(&request, 0x01, 0x01).await?;
        let tlv = Tlv::parse(&reply.payload).map_err(|error| format!("link reply: {error}"))?;
        let slice_size = tlv
            .first(0x02)
            .and_then(two_bytes)
            .ok_or("link reply has no slice size")?;
        let authentication = tlv.first(0x05).ok_or("link reply has no auth block")?;
        if authentication.len() != 18 {
            return Err("link reply auth block is not version + 16-byte nonce".to_owned());
        }
        let mut server_nonce = [0_u8; 16];
        server_nonce.copy_from_slice(&authentication[2..]);
        // An absent support type (the Honor MagicWatch 2) defaults to 0, legacy authentication.
        let support_type = tlv
            .first(0x07)
            .and_then(|value| value.first().copied())
            .unwrap_or(0);
        self.slice = slice_size;
        Ok(LinkInfo {
            slice_size,
            authentication_version: authentication[1],
            support_type,
            server_nonce,
        })
    }

    /// `01/16` device status.
    pub async fn device_status(&mut self) -> Result<(), String> {
        let request = Message::new(0x01, 0x16, Tlv::encode_empty_tags(&[0x01]));
        self.expect(&request, 0x01, 0x16).await?;
        Ok(())
    }

    /// `01/33` security negotiation; returns the negotiated value (`1` unbound, `2` bound).
    pub async fn security_negotiation(&mut self) -> Result<u8, String> {
        let request = Message::new(
            0x01,
            0x33,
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
        let reply = self.expect(&request, 0x01, 0x33).await?;
        let tlv = Tlv::parse(&reply.payload).map_err(|error| format!("negotiation: {error}"))?;
        tlv.first(0x02)
            .and_then(|value| value.first().copied())
            .ok_or_else(|| "negotiation reply has no value".to_owned())
    }

    /// `01/2c` PIN fetch; decrypts the PIN with the auth-version digest secret.
    pub async fn pin(&mut self, authentication_version: u8) -> Result<Vec<u8>, String> {
        let request = Message::new(0x01, 0x2c, Tlv::encode_empty_tags(&[0x01]));
        let reply = self.expect(&request, 0x01, 0x2c).await?;
        let tlv = Tlv::parse(&reply.payload).map_err(|error| format!("pin reply: {error}"))?;
        let ciphertext = tlv.first(0x01).ok_or("pin reply has no ciphertext")?;
        let iv = tlv.first(0x02).ok_or("pin reply has no IV")?;
        let secret = digest::digest_secret(authentication_version)
            .map_err(|error| format!("digest secret: {error}"))?;
        primitives::decrypt(ciphertext, &secret, 0, iv)
            .map_err(|error| format!("PIN decryption: {error}"))
    }

    /// The whole reconnect handshake: link, device status, negotiation, op 2.
    pub async fn reconnect(&mut self, stored_token: &[u8; 32]) -> Result<(), String> {
        let link = self.link_parameters().await?;
        self.device_status().await?;
        let negotiated = self.security_negotiation().await?;
        if negotiated != 0x02 {
            return Err(format!("expected a bound negotiation, got {negotiated}"));
        }
        self.op2(stored_token, &link).await
    }

    /// The reconnect handshake for a watch whose negotiation reply is a classic type rather than a
    /// bind-state byte: link, device status, `01/33`, then op 2.
    ///
    /// The MagicWatch 2 answers tag `01 = 01` with no tag `02` (`0x0186a0`), so the Fit 4's
    /// `reconnect` bind-state check does not apply.
    pub async fn reconnect_classic(&mut self, stored_token: &[u8; 32]) -> Result<(), String> {
        let link = self.link_parameters().await?;
        self.device_status().await?;
        let request = Message::new(
            0x01,
            0x33,
            Tlv::encode(&[
                TlvField::new(0x01, vec![0x02]),
                TlvField::new(0x05, vec![0x44; 32]),
            ]),
        );
        self.expect(&request, 0x01, 0x33).await?;
        self.op2(stored_token, &link).await
    }

    /// The legacy `01/13` reconnect handshake the Honor MagicWatch 2 takes.
    ///
    /// Support type `0x00` sends no `01/33` and no bond: the client proves itself with the
    /// double-nonce digest and the watch answers with its own proof. The client then keeps its own
    /// 16-byte credential as the session key, so no envelope is opened here.
    pub async fn reconnect_legacy(&mut self) -> Result<(), String> {
        let link = self.link_parameters().await?;
        if link.support_type != 0 {
            return Err(format!(
                "expected the legacy support type, got {}",
                link.support_type
            ));
        }
        self.device_status().await?;

        let client_nonce = [0x51_u8; 16];
        let double_nonce = [link.server_nonce.as_slice(), client_nonce.as_slice()].concat();
        let challenge =
            digest::direct_digest(&[0x01, 0x00], &double_nonce, link.authentication_version)
                .map_err(|error| format!("legacy digest: {error}"))?;
        let mut packet_nonce = vec![0x00, link.authentication_version];
        packet_nonce.extend_from_slice(&client_nonce);
        let request = Message::new(
            0x01,
            0x13,
            Tlv::encode(&[
                TlvField::new(0x01, challenge.proof.to_vec()),
                TlvField::new(0x02, packet_nonce),
            ]),
        );
        let reply = self.expect(&request, 0x01, 0x13).await?;
        let tlv = Tlv::parse(&reply.payload).map_err(|error| format!("auth reply: {error}"))?;
        let proof = tlv.first(0x01).ok_or("legacy reply has no proof")?;
        let expected =
            digest::direct_digest(&[0x01, 0x10], &double_nonce, link.authentication_version)
                .map_err(|error| format!("legacy digest: {error}"))?;
        if !primitives::constant_time_eq(proof, &expected.proof) {
            return Err("the watch's legacy response proof does not verify".to_owned());
        }
        Ok(())
    }

    /// The resume handshake: link, device status, an unbound negotiation, then op 2.
    pub async fn resume(&mut self, pending_token: &[u8; 32]) -> Result<(), String> {
        let link = self.link_parameters().await?;
        self.device_status().await?;
        let negotiated = self.security_negotiation().await?;
        if negotiated != 0x01 {
            return Err(format!("expected an unbound negotiation, got {negotiated}"));
        }
        self.op2(pending_token, &link).await
    }

    /// The whole first bind: link, PIN, op 1, then op 2.
    pub async fn first_bind(&mut self) -> Result<Vec<u8>, String> {
        let link = self.link_parameters().await?;
        self.device_status().await?;
        let negotiated = self.security_negotiation().await?;
        if negotiated != 0x01 {
            return Err(format!("expected an unbound negotiation, got {negotiated}"));
        }
        let pin = self.pin(link.authentication_version).await?;
        let auth_token = self.op1(&pin, &link).await?;
        self.op2(&auth_token, &link).await?;
        Ok(pin)
    }

    /// HiChain op 1 (first bind); returns the issued `authToken`.
    pub async fn op1(&mut self, pin: &[u8], link: &LinkInfo) -> Result<[u8; 32], String> {
        let base = primitives::sha256(hex::encode_upper(pin).as_bytes());
        let _ = link;
        self.hichain_operation(1, 1, 2, 4, &base, true).await
    }

    /// HiChain op 2 (bind or reconnect); opens the transaction envelope.
    pub async fn op2(&mut self, auth_token: &[u8; 32], link: &LinkInfo) -> Result<(), String> {
        let returned = self
            .hichain_operation(2, 17, 18, 19, auth_token, false)
            .await?;
        self.cipher = Some(
            EnvelopeCipher::new(returned.to_vec(), 0, link.support_type, 0)
                .map_err(|error| format!("envelope cipher: {error}"))?,
        );
        Ok(())
    }

    /// Runs one HiChain classic operation.
    ///
    /// Op 1 sends messages 1–4 and returns the issued `authToken`; op 2 sends 17, 18 and 19 and
    /// returns the op-2 `hichain_return_key` (the transaction key).
    async fn hichain_operation(
        &mut self,
        operation: u8,
        step_one_message: u64,
        step_two_message: u64,
        result_message: u64,
        secret: &[u8; 32],
        issue_token: bool,
    ) -> Result<[u8; 32], String> {
        // Step 1: derive the PSK and answer the peer proof.
        let psk = hmac(secret, &CLIENT_SEED)?;
        let payload = json!({
            "isoSalt": hex::encode(CLIENT_SALT),
            "keyLength": 32,
            "operationCode": operation,
            "peerAuthId": hex::encode(CLIENT_AUTH_ID),
            "peerUserType": 0,
            "seed": hex::encode(CLIENT_SEED),
            "version": {"currentVersion": "2.0.16", "minVersion": "1.0.0"},
        });
        let reply = self
            .expect(
                &step_message(step_one_message, operation, payload),
                0x01,
                0x28,
            )
            .await?;
        let body = parse_step(&reply)?;
        let peer_auth_id = hex_field(&body, "peerAuthId")?;
        let peer_rand = hex_field(&body, "isoSalt")?;
        let proof = hex_field(&body, "token")?;
        let expected = hmac(
            &psk,
            &[
                peer_rand.as_slice(),
                &CLIENT_SALT,
                &CLIENT_AUTH_ID,
                &peer_auth_id,
            ]
            .concat(),
        )?;
        if !primitives::constant_time_eq(&proof, &expected) {
            return Err("the watch's first proof does not verify".to_owned());
        }

        // Step 2: prove the client and verify the return code MAC.
        let token = hmac(
            &psk,
            &[
                &CLIENT_SALT,
                peer_rand.as_slice(),
                &peer_auth_id,
                &CLIENT_AUTH_ID,
            ]
            .concat(),
        )?;
        let reply = self
            .expect(
                &step_message(
                    step_two_message,
                    operation,
                    json!({
                        "peerAuthId": hex::encode(CLIENT_AUTH_ID),
                        "token": hex::encode_upper(token),
                    }),
                ),
                0x01,
                0x28,
            )
            .await?;
        let body = parse_step(&reply)?;
        let return_mac = hex_field(&body, "returnCodeMac")?;
        let expected_mac = hmac(&psk, &[0x00, 0x00, 0x00, 0x00])?;
        if !primitives::constant_time_eq(&return_mac, &expected_mac) {
            return Err("the watch's return code MAC does not verify".to_owned());
        }

        let salt = [CLIENT_SALT.as_slice(), peer_rand.as_slice()].concat();
        let session_key = hkdf(&psk, &salt, SESSION_KEY_INFO)?;

        // Op 1 has a third message that returns the issued authToken. The watch seals the token
        // with the challenge plaintext as additional data (`HuaweiHiChainClassic.readStepThree`).
        let issued = if issue_token {
            let challenge = b"client challenge".to_vec();
            let exchange_nonce = [0x41_u8; 12];
            let encrypted = seal_gcm(&session_key, &exchange_nonce, &challenge, EXCHANGE_AAD)?;
            let reply = self
                .expect(
                    &step_message(
                        3,
                        operation,
                        json!({
                            "encData": hex::encode(encrypted),
                            "nonce": hex::encode(exchange_nonce),
                            "operationCode": operation,
                        }),
                    ),
                    0x01,
                    0x28,
                )
                .await?;
            let body = parse_step(&reply)?;
            let token_nonce = hex_field(&body, "nonce")?;
            let encrypted_token = hex_field(&body, "encAuthToken")?;
            Some(open_gcm(
                &session_key,
                &token_nonce,
                &encrypted_token,
                &challenge,
            )?)
        } else {
            None
        };

        // Final message: prove the result and read the closing frame.
        let result_nonce = [0x42_u8; 12];
        let encrypted_result = seal_gcm(
            &session_key,
            &result_nonce,
            &[0x00, 0x00, 0x00, 0x00],
            RESULT_AAD,
        )?;
        let reply = self
            .expect(
                &step_message(
                    result_message,
                    operation,
                    json!({
                        "encResult": hex::encode(encrypted_result),
                        "nonce": hex::encode(result_nonce),
                        "operationCode": operation,
                    }),
                ),
                0x01,
                0x28,
            )
            .await?;
        let result = Tlv::parse(&reply.payload).map_err(|error| format!("result: {error}"))?;
        if result.first(0x04) != Some([0x01].as_slice()) {
            return Err("the final HiChain frame is not a result frame".to_owned());
        }
        if operation == 2 {
            // The Fit 4 zeroes the op-2 result request ID (`docs/fit4-connection-flow.md`).
            if result.first(0x03) != Some([0x00; 8].as_slice()) {
                return Err("the op-2 result frame does not zero its request ID".to_owned());
            }
            return hkdf(&session_key, &salt, RETURN_KEY_INFO);
        }
        let issued = issued.ok_or_else(|| "op 1 issued no auth token".to_owned())?;
        let token: [u8; 32] = issued
            .try_into()
            .map_err(|_| "the issued auth token is not 32 bytes".to_owned())?;
        Ok(token)
    }

    /// Sends one encrypted request and returns the decrypted reply batch.
    pub async fn encrypted(
        &mut self,
        service: u8,
        command: u8,
        payload: impl Into<Vec<u8>>,
    ) -> Result<Vec<Message>, String> {
        self.encrypted_send(service, command, payload).await?;
        self.read_decrypted_batch().await
    }

    /// Seals and writes one message without waiting for a reply.
    ///
    /// Answers the watch expects but never answers itself (`37/01`, `01/10`) are sent this way.
    pub async fn encrypted_send(
        &mut self,
        service: u8,
        command: u8,
        payload: impl Into<Vec<u8>>,
    ) -> Result<(), String> {
        let sealed = {
            let cipher = self
                .cipher
                .as_mut()
                .ok_or_else(|| "no session cipher".to_owned())?;
            cipher
                .seal(&payload.into(), &self.random)
                .map_err(|error| format!("seal: {error}"))?
        };
        self.send_message(&Message::new(service, command, sealed))
            .await
            .map_err(|error| format!("write: {error}"))
    }

    /// Reads the next batch and decrypts every envelope in it.
    pub async fn read_decrypted_batch(&mut self) -> Result<Vec<Message>, String> {
        let batch = self.read_batch().await?;
        let cipher = self
            .cipher
            .as_ref()
            .ok_or_else(|| "no session cipher".to_owned())?;
        batch
            .into_iter()
            .map(|message| {
                if is_encrypted_envelope(&message.payload) {
                    Ok(Message::new(
                        message.service,
                        message.command,
                        cipher
                            .open(&message.payload)
                            .map_err(|error| format!("open: {error}"))?,
                    ))
                } else {
                    Ok(message)
                }
            })
            .collect()
    }

    /// A plaintext request, used to observe what the watch refuses.
    pub async fn plain(
        &mut self,
        service: u8,
        command: u8,
        payload: impl Into<Vec<u8>>,
    ) -> Result<Vec<Message>, String> {
        self.batch(&Message::new(service, command, payload.into()))
            .await
    }
}

fn step_message(message: u64, operation: u8, payload: Value) -> Message {
    let mut json = serde_json::to_vec(&json!({"message": message, "payload": payload}))
        .expect("step JSON serialises");
    json.push(0x00);
    Message::new(
        0x01,
        0x28,
        Tlv::encode(&[
            TlvField::new(0x01, json),
            TlvField::new(0x02, vec![operation]),
            TlvField::new(0x03, REQUEST_ID.to_vec()),
        ]),
    )
}

fn parse_step(reply: &Message) -> Result<Value, String> {
    let tlv = Tlv::parse(&reply.payload).map_err(|error| format!("step TLV: {error}"))?;
    let json = tlv.first(0x01).ok_or("step has no JSON")?;
    let trimmed = json
        .iter()
        .rposition(|byte| *byte != 0x00)
        .map_or(&[][..], |last| &json[..=last]);
    serde_json::from_slice(trimmed).map_err(|error| format!("step JSON: {error}"))
}

fn hex_field(body: &Value, key: &str) -> Result<Vec<u8>, String> {
    let text = body
        .get("payload")
        .and_then(|payload| payload.get(key))
        .and_then(Value::as_str)
        .ok_or_else(|| format!("step payload has no {key}"))?;
    hex::decode(text).map_err(|error| format!("step {key}: {error}"))
}

fn hmac(key: &[u8], message: &[u8]) -> Result<[u8; 32], String> {
    primitives::hmac_sha256(key, message).map_err(|error| format!("hmac: {error}"))
}

fn hkdf(key: &[u8], salt: &[u8], info: &[u8]) -> Result<[u8; 32], String> {
    let derived = primitives::hkdf_sha256(key, Some(salt), info, 32)
        .map_err(|error| format!("hkdf: {error}"))?;
    derived
        .as_slice()
        .try_into()
        .map_err(|_| "hkdf output is not 32 bytes".to_owned())
}

fn seal_gcm(key: &[u8], nonce: &[u8], plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "gcm key".to_owned())?;
    let nonce = AeadNonce::<Aes256Gcm>::try_from(nonce).map_err(|_| "gcm nonce".to_owned())?;
    cipher
        .encrypt(
            &nonce,
            AeadPayload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| "gcm seal".to_owned())
}

fn open_gcm(key: &[u8], nonce: &[u8], ciphertext: &[u8], aad: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| "gcm key".to_owned())?;
    let nonce = AeadNonce::<Aes256Gcm>::try_from(nonce).map_err(|_| "gcm nonce".to_owned())?;
    cipher
        .decrypt(
            &nonce,
            AeadPayload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| "gcm open".to_owned())
}

/// Two-byte big-endian integer.
pub fn two_bytes(bytes: &[u8]) -> Option<u16> {
    let bytes: [u8; 2] = bytes.try_into().ok()?;
    Some(u16::from_be_bytes(bytes))
}

/// Big-endian integer of one to four bytes.
pub fn int(bytes: &[u8]) -> u32 {
    assert!(!bytes.is_empty() && bytes.len() <= 4, "integer width");
    bytes
        .iter()
        .fold(0_u32, |value, &byte| (value << 8) | u32::from(byte))
}
