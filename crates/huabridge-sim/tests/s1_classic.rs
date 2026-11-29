#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! Fixture replay for the watch side of HiChain classic.
//!
//! Every `fixtures/auth/hichain-classic-*.json` transcript is replayed against
//! [`huabridge_sim::auth::hichain_classic::HiChainClassicPeer`]: each recorded client message is fed
//! to the peer and its replies must equal the recorded watch messages byte for byte. Watch-side
//! randomness (op-1 auth token, step-3 response nonce) comes from `ScriptedRandom`; the peer
//! identity and `isoSalt` come from the fixture `input` block.
//!
//! The shipped fixtures were generated from `MockClassicHiChainPeer`, which echoes the request ID
//! in the op-2 result frame; the real Fit 4 sends eight zero bytes
//! (`docs/fit4-connection-flow.md`). Replay therefore selects
//! [`Op2ResultRequestId::EchoRequest`] and a separate test checks the Fit 4 default.

use huabridge_proto::Message;
use huabridge_proto::crypto::pin::Pin;
use huabridge_proto::crypto::random::ScriptedRandom;
use huabridge_proto::tlv::Tlv;
use huabridge_sim::auth::hichain_classic::{
    HiChainClassicConfig, HiChainClassicPeer, Op2ResultRequestId,
};
use huabridge_sim::auth::{SERVICE, WEAR_STATUS, WEAR_STATUS_PAYLOAD};
use huabridge_sim::{AuthPeer, PeerState};
use huabridge_test_fixtures::Case;
use serde_json::Value;

/// One recorded direction of a transcript.
struct Entry {
    from_client: bool,
    message: Message,
}

fn transcript(case: &Case) -> Vec<Entry> {
    case.expected
        .get("transcript")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{}: transcript is missing", case.name))
        .iter()
        .map(|entry| Entry {
            from_client: entry["from"].as_str() == Some("client"),
            message: Message::new(
                entry["service"].as_u64().unwrap() as u8,
                entry["command"].as_u64().unwrap() as u8,
                hex::decode(entry["payloadHex"].as_str().unwrap()).unwrap(),
            ),
        })
        .collect()
}

fn hex16(case: &Case, key: &str, fallback: &str) -> [u8; 16] {
    let text = case
        .input
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or(fallback);
    hex::decode(text).unwrap().try_into().unwrap()
}

/// Replays a transcript, requiring every peer reply to equal the recording.
fn replay(peer: &mut dyn AuthPeer, case: &Case) -> Result<(), String> {
    let entries = transcript(case);
    let mut index = 0;
    while index < entries.len() {
        let entry = &entries[index];
        if !entry.from_client {
            return Err(format!("transcript starts with a watch message at {index}"));
        }
        let replies = peer
            .handle(&entry.message)
            .map_err(|error| format!("client message {index}: {error}"))?;
        index += 1;
        let mut expected = Vec::new();
        while index < entries.len() && !entries[index].from_client {
            expected.push(&entries[index].message);
            index += 1;
        }

        if replies.len() < expected.len() {
            return Err(format!(
                "client message {index}: expected {} replies, got {}",
                expected.len(),
                replies.len()
            ));
        }
        for (reply, want) in replies.iter().zip(expected.iter()) {
            if reply != *want {
                return Err(format!(
                    "client message {index}: reply {:02x}/{:02x} {} != recorded {:02x}/{:02x} {}",
                    reply.service,
                    reply.command,
                    hex::encode(&reply.payload),
                    want.service,
                    want.command,
                    hex::encode(&want.payload)
                ));
            }
        }
        for extra in &replies[expected.len()..] {
            if extra.service != SERVICE || extra.command != WEAR_STATUS {
                return Err(format!(
                    "unexpected unsolicited {:02x}/{:02x} {}",
                    extra.service,
                    extra.command,
                    hex::encode(&extra.payload)
                ));
            }
            if extra.payload != WEAR_STATUS_PAYLOAD {
                return Err(format!(
                    "WearStatus payload {} is not the documented one",
                    hex::encode(&extra.payload)
                ));
            }
        }
    }
    Ok(())
}

fn base_config(case: &Case) -> HiChainClassicConfig {
    HiChainClassicConfig {
        peer_auth_id: hex16(case, "peerAuthIDHex", &"ab".repeat(16)),
        peer_rand_peer: hex16(case, "peerRandPeerHex", &"cd".repeat(16)),
        op2_result_request_id: Op2ResultRequestId::EchoRequest,
        unsolicited_wear_status: false,
        ..HiChainClassicConfig::default()
    }
}

fn pin_of(case: &Case) -> Vec<u8> {
    case.str_in("pinUtf8").as_bytes().to_vec()
}

#[test]
fn first_bind_transcript_replays_byte_for_byte() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-first-bind");
    suite.assert_all(|case| {
        let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
        let config = HiChainClassicConfig {
            pin: Some(Pin::new(pin_of(case))),
            ..base_config(case)
        };
        let mut peer = HiChainClassicPeer::new(config, random);
        replay(&mut peer, case)?;
        assert_eq!(peer.state(), PeerState::Bound, "{}", case.name);

        let token = peer.issued_auth_token().expect("op-1 token");
        if hex::encode(token) != case.str_out("authTokenHex") {
            return Err("issued auth token differs from the fixture".to_owned());
        }
        let credential = peer.returned_credential().expect("op-2 credential");
        if hex::encode(credential) != case.str_out("finalCredentialHex") {
            return Err("returned credential differs from the fixture".to_owned());
        }
        // `session_key` carries the full 32-byte op-2 key.
        assert_eq!(
            huabridge_sim::auth::SessionCredential::session_credential(&peer),
            Some(credential.as_slice())
        );
        assert_eq!(
            peer.session_key().map(|key| key.as_bytes().to_vec()),
            Some(credential.to_vec())
        );
        Ok(())
    });
}

#[test]
fn resume_bind_transcript_replays_byte_for_byte() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-resume-bind");
    suite.assert_all(|case| {
        let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
        let config = HiChainClassicConfig {
            pin: Some(Pin::new(pin_of(case))),
            ..base_config(case)
        };
        let mut peer = HiChainClassicPeer::new(config, random);
        replay(&mut peer, case)?;
        assert_eq!(peer.state(), PeerState::Bound, "{}", case.name);
        let credential = peer.returned_credential().expect("op-2 credential");
        if hex::encode(credential) != case.str_out("finalCredentialHex") {
            return Err("returned credential differs from the fixture".to_owned());
        }
        Ok(())
    });
}

#[test]
fn reconnect_transcript_replays_byte_for_byte() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-reconnect");
    suite.assert_all(|case| {
        let stored: [u8; 32] = case.hex_in("storedCredentialHex").try_into().unwrap();
        let config = HiChainClassicConfig {
            stored_auth_token: Some(stored),
            stored_token_is_verified: true,
            ..base_config(case)
        };
        let mut peer = HiChainClassicPeer::new(config, ScriptedRandom::new(Vec::new()));
        replay(&mut peer, case)?;
        assert_eq!(peer.state(), PeerState::Bound, "{}", case.name);
        let credential = peer.returned_credential().expect("op-2 credential");
        if hex::encode(credential) != case.str_out("finalCredentialHex") {
            return Err("returned credential differs from the fixture".to_owned());
        }
        Ok(())
    });
}

#[test]
fn bad_proof_transcript_replays_and_never_binds() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-bad-proof");
    suite.assert_all(|case| {
        let config = HiChainClassicConfig {
            pin: Some(Pin::new(pin_of(case))),
            corrupt_first_peer_proof: case.bool_in("peerCorruptsFirstProof"),
            ..base_config(case)
        };
        let mut peer = HiChainClassicPeer::new(config, ScriptedRandom::new(Vec::new()));
        replay(&mut peer, case)?;
        if peer.state() == PeerState::Bound {
            return Err("a corrupted peer proof must not bind".to_owned());
        }
        if peer.returned_credential().is_some() {
            return Err("a corrupted peer proof must not produce a credential".to_owned());
        }
        Ok(())
    });
}

/// A client proof made with the wrong PIN must fail at step 2.
#[test]
fn wrong_pin_is_rejected() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-first-bind");
    let case = &suite.cases[0];
    let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
    let config = HiChainClassicConfig {
        pin: Some(Pin::new(b"654321".to_vec())),
        ..base_config(case)
    };
    let mut peer = HiChainClassicPeer::new(config, random);
    let entries = transcript(case);
    peer.handle(&entries[0].message).expect("step one");
    assert_eq!(
        peer.handle(&entries[2].message),
        Err(huabridge_sim::SimError::InvalidProof)
    );
    assert_eq!(peer.state(), PeerState::Rejected);
}

/// A tampered client token must fail at step 2.
#[test]
fn wrong_token_is_rejected() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-first-bind");
    let case = &suite.cases[0];
    let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
    let config = HiChainClassicConfig {
        pin: Some(Pin::new(pin_of(case))),
        ..base_config(case)
    };
    let mut peer = HiChainClassicPeer::new(config, random);
    let entries = transcript(case);
    peer.handle(&entries[0].message).expect("step one");

    let request = &entries[2].message;
    let tlv = Tlv::parse(&request.payload).unwrap();
    let json = tlv.first(0x01).unwrap();
    let trimmed: &[u8] = if json.last() == Some(&0x00) {
        &json[..json.len() - 1]
    } else {
        json
    };
    let mut value: Value = serde_json::from_slice(trimmed).unwrap();
    let token = value["payload"]["token"].as_str().unwrap().to_owned();
    let mut flipped: Vec<u8> = token.into_bytes();
    flipped[0] = if flipped[0] == b'E' { b'D' } else { b'E' };
    value["payload"]["token"] = Value::String(String::from_utf8(flipped).unwrap());
    let mut json = serde_json::to_vec(&value).unwrap();
    json.push(0x00);
    let tampered = Message::new(
        0x01,
        0x28,
        Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, json),
            huabridge_proto::tlv::TlvField::new(0x02, vec![0x01]),
            huabridge_proto::tlv::TlvField::new(0x03, tlv.first(0x03).unwrap().to_vec()),
        ]),
    );
    assert_eq!(
        peer.handle(&tampered),
        Err(huabridge_sim::SimError::InvalidProof)
    );
    assert_eq!(peer.state(), PeerState::Rejected);
}

/// Out-of-order steps must surface as `SimError`, never silently succeed.
#[test]
fn out_of_order_steps_are_rejected() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-first-bind");
    let case = &suite.cases[0];
    let entries = transcript(case);
    let random = ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]);
    let config = HiChainClassicConfig {
        pin: Some(Pin::new(pin_of(case))),
        ..base_config(case)
    };
    let mut peer = HiChainClassicPeer::new(config, random);
    // Step 2 before step 1.
    assert_eq!(
        peer.handle(&entries[2].message),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
    // Step 4 before anything.
    assert_eq!(
        peer.handle(&entries[6].message),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
    // A legacy auth command is not part of the classic path.
    assert_eq!(
        peer.handle(&Message::new(0x01, 0x13, vec![0x01, 0x00])),
        Err(huabridge_sim::SimError::ForbiddenCommand {
            service: 0x01,
            command: 0x13
        })
    );
    // Another service is forbidden.
    assert_eq!(
        peer.handle(&Message::new(0x07, 0x01, Vec::new())),
        Err(huabridge_sim::SimError::ForbiddenCommand {
            service: 0x07,
            command: 0x01
        })
    );
}

/// The Fit 4 default: the op-2 result frame carries eight zero bytes, and a WearStatus push
/// follows in the same batch. The fixture records the Swift mock's echoed request ID, so the two
/// isolated differences are asserted explicitly.
#[test]
fn fit4_zeroes_the_op2_result_id_and_pushes_wear_status() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-reconnect");
    let case = &suite.cases[0];
    let entries = transcript(case);
    let client_messages: Vec<&Message> = entries
        .iter()
        .filter(|entry| entry.from_client)
        .map(|entry| &entry.message)
        .collect();
    let recorded: Vec<&Message> = entries
        .iter()
        .filter(|entry| !entry.from_client)
        .map(|entry| &entry.message)
        .collect();
    assert_eq!(client_messages.len(), 3);
    assert_eq!(recorded.len(), 3);

    let stored: [u8; 32] = case.hex_in("storedCredentialHex").try_into().unwrap();
    let config = HiChainClassicConfig {
        stored_auth_token: Some(stored),
        stored_token_is_verified: true,
        ..HiChainClassicConfig::default()
    };
    assert_eq!(config.op2_result_request_id, Op2ResultRequestId::Zero);
    assert!(config.unsolicited_wear_status);
    let mut peer = HiChainClassicPeer::new(config, ScriptedRandom::new(Vec::new()));

    assert_eq!(
        peer.handle(client_messages[0]).unwrap(),
        vec![recorded[0].clone()]
    );
    assert_eq!(
        peer.handle(client_messages[1]).unwrap(),
        vec![recorded[1].clone()]
    );

    let replies = peer.handle(client_messages[2]).unwrap();
    assert_eq!(replies.len(), 2, "result plus unsolicited WearStatus");
    let result = Tlv::parse(&replies[0].payload).unwrap();
    assert_eq!(result.first(0x03), Some([0x00; 8].as_slice()));
    assert_eq!(replies[1].service, SERVICE);
    assert_eq!(replies[1].command, WEAR_STATUS);
    assert_eq!(replies[1].payload, WEAR_STATUS_PAYLOAD);

    // Everything but the request ID matches the recorded result frame.
    let recorded_result = Tlv::parse(&recorded[2].payload).unwrap();
    assert_eq!(result.first(0x01), recorded_result.first(0x01));
    assert_eq!(result.first(0x04), recorded_result.first(0x04));
}

/// An unbound peer answers security negotiation with `01`; a verified one answers `02`.
#[test]
fn security_negotiation_reports_bind_state() {
    let negotiation = Message::new(
        0x01,
        0x33,
        Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, vec![0x02]),
            huabridge_proto::tlv::TlvField::new(0x05, vec![0x44; 32]),
        ]),
    );
    let mut unbound = HiChainClassicPeer::new(
        HiChainClassicConfig::first_bind(b"123456".to_vec()),
        ScriptedRandom::new(Vec::new()),
    );
    let reply = unbound.handle(&negotiation).unwrap();
    assert_eq!(reply[0].payload, vec![0x02, 0x01, 0x01]);

    // A pending-only peer has no verified bind yet, so negotiation still answers `01`.
    let mut pending = HiChainClassicPeer::new(
        HiChainClassicConfig::resume_bind([0x73; 32]),
        ScriptedRandom::new(Vec::new()),
    );
    let reply = pending.handle(&negotiation).unwrap();
    assert_eq!(reply[0].payload, vec![0x02, 0x01, 0x01]);

    let mut bound = HiChainClassicPeer::new(
        HiChainClassicConfig::reconnect([0x73; 32]),
        ScriptedRandom::new(Vec::new()),
    );
    let reply = bound.handle(&negotiation).unwrap();
    assert_eq!(reply[0].payload, vec![0x02, 0x01, 0x02]);
}

/// A pending-only watch (op 1 finished, op 2 never did) accepts op 2 with the stored token and
/// needs no PIN. This is the `resumeBind` scenario from `docs/fit4-connection-flow.md`.
#[test]
fn pending_only_peer_resumes_with_the_stored_token() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-resume-bind");
    let case = &suite.cases[0];
    let entries = transcript(case);
    // The second half of the resume transcript is the op-2 exchange.
    let op2: Vec<&Message> = entries
        .iter()
        .filter(|entry| entry.from_client)
        .map(|entry| &entry.message)
        .filter(|message| {
            let tlv = Tlv::parse(&message.payload).unwrap();
            tlv.first(0x02) == Some([0x02].as_slice())
        })
        .collect();
    assert_eq!(op2.len(), 3);

    let token: [u8; 32] = case.hex_out("pendingAfterOp1Hex").try_into().unwrap();
    let config = HiChainClassicConfig {
        stored_auth_token: Some(token),
        stored_token_is_verified: false,
        ..base_config(case)
    };
    let mut peer = HiChainClassicPeer::new(config, ScriptedRandom::new(Vec::new()));
    assert_eq!(peer.state(), PeerState::Unbound);
    for request in &op2 {
        peer.handle(request).expect("op-2 step");
    }
    assert_eq!(peer.state(), PeerState::Bound);
    assert_eq!(
        hex::encode(peer.returned_credential().expect("credential")),
        case.str_out("finalCredentialHex")
    );
}

/// Op 2 cannot start on a watch that never ran op 1 and has no stored token.
#[test]
fn op2_without_a_token_is_out_of_order() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-first-bind");
    let case = &suite.cases[0];
    let entries = transcript(case);
    let op2 = entries
        .iter()
        .filter(|entry| entry.from_client)
        .map(|entry| &entry.message)
        .find(|message| {
            let tlv = Tlv::parse(&message.payload).unwrap();
            tlv.first(0x02) == Some([0x02].as_slice())
        })
        .expect("op-2 message");
    let config = HiChainClassicConfig {
        pin: Some(Pin::new(b"123456".to_vec())),
        ..base_config(case)
    };
    let mut peer = HiChainClassicPeer::new(config, ScriptedRandom::new(Vec::new()));
    assert_eq!(
        peer.handle(op2),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
}

/// One `01/28` request with the envelope `message`/`payload` the peers parse.
fn open_operation_request(
    message: u64,
    operation: u8,
    request_id: [u8; 8],
    payload: Value,
) -> Message {
    let mut json = serde_json::to_vec(&serde_json::json!({
        "message": message,
        "payload": payload,
    }))
    .expect("request json");
    json.push(0x00);
    Message::new(
        0x01,
        0x28,
        Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, json),
            huabridge_proto::tlv::TlvField::new(0x02, vec![operation]),
            huabridge_proto::tlv::TlvField::new(0x03, request_id.to_vec()),
        ]),
    )
}

/// The payload of one JSON step reply.
fn json_body(reply: &Message) -> Value {
    let tlv = Tlv::parse(&reply.payload).expect("reply TLV");
    let json = tlv.first(0x01).expect("json");
    let trimmed: &[u8] = if json.last() == Some(&0x00) {
        &json[..json.len() - 1]
    } else {
        json
    };
    serde_json::from_slice(trimmed).expect("reply JSON")
}

fn base_payload() -> Value {
    serde_json::json!({
        "isoSalt": hex::encode([0x11_u8; 16]),
        "operationCode": 2,
        "peerAuthId": hex::encode([0x22_u8; 16]),
        "peerUserType": 0,
        "seed": hex::encode([0x33_u8; 32]),
        "token": hex::encode([0x44_u8; 32]),
        "version": { "currentVersion": "2.0.16", "minVersion": "1.0.0" },
    })
}

/// Live 2026-11-23 (`forgotten-step1`): the watch no longer holds this Mac's token and answers the
/// first op-2 step with `errorCode` `-1` and a non-string `groupErrorMsg`, then accepts a first
/// bind with the PIN.
#[test]
fn a_watch_that_forgot_the_token_refuses_the_first_op2_step() {
    let mut peer = HiChainClassicPeer::new(
        HiChainClassicConfig {
            pin: Some(Pin::new(b"123456".to_vec())),
            stored_auth_token: Some([0x5a; 32]),
            stored_token_is_verified: true,
            refuse_op2_message: Some(17),
            ..HiChainClassicConfig::default()
        },
        ScriptedRandom::new([vec![0x73; 32], vec![0x39; 12]]),
    );
    let replies = peer
        .handle(&open_operation_request(17, 2, [0x01; 8], base_payload()))
        .expect("a refusal is an answer, not an error");
    assert_eq!(replies.len(), 1);
    let body = json_body(&replies[0]);
    assert_eq!(body["message"], 17);
    assert_eq!(body["payload"]["errorCode"], -1);
    assert!(
        body["payload"]["groupErrorMsg"].is_number(),
        "the live refusal's groupErrorMsg was not a non-empty string"
    );
    // The token is gone, as on the watch, and the refusal did not leave a half-open operation.
    assert_eq!(peer.state(), PeerState::Unbound);

    // A first bind on the same watch now works: the PIN path can rebind.
    let first = open_operation_request(1, 1, [0x02; 8], base_payload());
    peer.handle(&first).expect("first-bind step one");
    assert_eq!(peer.state(), PeerState::Binding);
}

/// A refusal at a later op-2 step is still a refusal, but keeps the token: only the forgetting at
/// step 17 clears it.
#[test]
fn a_later_step_refusal_keeps_the_stored_token() {
    let mut peer = HiChainClassicPeer::new(
        HiChainClassicConfig {
            stored_auth_token: Some([0x5a; 32]),
            stored_token_is_verified: true,
            refuse_op2_message: Some(18),
            ..HiChainClassicConfig::default()
        },
        ScriptedRandom::new(Vec::new()),
    );
    peer.handle(&open_operation_request(17, 2, [0x01; 8], base_payload()))
        .expect("step one answers normally");
    let replies = peer
        .handle(&open_operation_request(18, 2, [0x01; 8], base_payload()))
        .expect("step two is refused as a reply");
    assert_eq!(json_body(&replies[0])["payload"]["errorCode"], -1);
    assert_eq!(peer.state(), PeerState::Bound);
}
