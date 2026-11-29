#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! Fixture replay for the watch side of the legacy digest path.
//!
//! `fixtures/auth/legacy.json` is replayed against
//! [`huabridge_sim::auth::legacy::LegacyPeer`]. The fixture input does not record two peer settings
//! the Swift mock was built with (the corrupted response proof and the reported authentication
//! version), so they are taken from the transcript/case name the exporter used: the
//! `invalid-peer-proof-closes-session` case corrupts the response byte and
//! `unknown-auth-version-stops-before-authentication` announces version `0x07`.

use huabridge_proto::Message;
use huabridge_proto::crypto::random::ScriptedRandom;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_sim::auth::LinkParametersReply;
use huabridge_sim::auth::legacy::{LegacyConfig, LegacyPeer};
use huabridge_sim::{AuthPeer, PeerState};
use huabridge_test_fixtures::Case;
use serde_json::Value;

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
        if replies.len() != expected.len() {
            return Err(format!(
                "expected {} replies, got {}",
                expected.len(),
                replies.len()
            ));
        }
        for (reply, want) in replies.iter().zip(expected.iter()) {
            if reply != *want {
                return Err(format!(
                    "reply {:02x}/{:02x} {} != recorded {:02x}/{:02x} {}",
                    reply.service,
                    reply.command,
                    hex::encode(&reply.payload),
                    want.service,
                    want.command,
                    hex::encode(&want.payload)
                ));
            }
        }
    }
    Ok(())
}

/// The authentication version the recorded watch claims in its link-parameters reply.
fn reported_auth_version(case: &Case) -> u8 {
    transcript(case)
        .iter()
        .filter(|entry| !entry.from_client && entry.message.command == 0x01)
        .find_map(|entry| {
            let tlv = Tlv::parse(&entry.message.payload).ok()?;
            tlv.first(0x05).and_then(|value| value.get(1)).copied()
        })
        .unwrap_or(1)
}

fn config_for(case: &Case) -> LegacyConfig {
    let support_type = case
        .input
        .get("supportType")
        .and_then(Value::as_u64)
        .unwrap_or(0) as u8;
    let auth_version = case
        .input
        .get("authVersion")
        .and_then(Value::as_u64)
        .unwrap_or(1) as u8;
    LegacyConfig {
        link_parameters: LinkParametersReply::swift_mock(244, 20, support_type, auth_version),
        device_status: 0x00,
        device_address: case
            .input
            .get("deviceAddress")
            .and_then(Value::as_str)
            .unwrap_or("AA:BB:CC:DD:EE:FF")
            .to_owned(),
        corrupt_peer_proof: case.name == "invalid-peer-proof-closes-session",
        bond_status: 0x00,
        bond_counter: 7,
    }
}

fn peer_for(case: &Case) -> LegacyPeer {
    let mut config = config_for(case);
    // The unknown-version case announces a version the fixture input does not repeat.
    if case.name == "unknown-auth-version-stops-before-authentication" {
        config.link_parameters.authentication_version = reported_auth_version(case);
    }
    let nonce: Vec<u8> = (0..16).collect();
    LegacyPeer::new(config, ScriptedRandom::new([nonce]))
}

#[test]
fn legacy_transcripts_replay_byte_for_byte() {
    let suite = huabridge_test_fixtures::load("auth", "legacy");
    suite.assert_all(|case| {
        let mut peer = peer_for(case);
        replay(&mut peer, case)?;
        if let Some(connection) = case.expected.get("connection") {
            let key = peer.session_key().ok_or("no session key after bond")?;
            let expected = connection["transactionKeyHex"].as_str().unwrap_or_default();
            if hex::encode(key.as_bytes()) != expected {
                return Err("session key differs from the transaction key".to_owned());
            }
            assert_eq!(
                huabridge_sim::auth::SessionCredential::session_credential(&peer),
                Some(key.as_bytes())
            );
            assert_eq!(peer.state(), PeerState::Bound);
        } else {
            assert_ne!(peer.state(), PeerState::Bound);
        }
        Ok(())
    });
}

/// Authentication before `01/01` has no server nonce and must not guess one.
#[test]
fn auth_before_link_parameters_is_out_of_order() {
    let suite = huabridge_test_fixtures::load("auth", "legacy");
    let case = &suite.cases[0];
    let entries = transcript(case);
    let mut peer = peer_for(case);
    assert_eq!(
        peer.handle(&entries[4].message),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
}

/// Bonding cannot start before the challenge/response completed.
#[test]
fn bond_before_authentication_is_out_of_order() {
    let suite = huabridge_test_fixtures::load("auth", "legacy");
    let case = &suite.cases[0];
    let mut peer = peer_for(case);
    let entries = transcript(case);
    peer.handle(&entries[0].message).expect("link reply");
    let parameters = Message::new(
        0x01,
        0x0f,
        Tlv::encode(&[
            TlvField::new(0x03, b"102030".to_vec()),
            TlvField::new(0x04, vec![0x02]),
            TlvField::new(0x07, b"FF:FF:FF:10:20:30".to_vec()),
        ]),
    );
    assert_eq!(
        peer.handle(&parameters),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
    let bond = Message::new(
        0x01,
        0x0e,
        Tlv::encode(&[
            TlvField::new(0x03, vec![0x00]),
            TlvField::new(0x05, b"102030".to_vec()),
            TlvField::new(0x06, vec![0x00; 32]),
            TlvField::new(0x07, vec![0x00; 16]),
        ]),
    );
    assert_eq!(
        peer.handle(&bond),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
}

/// A challenge made for another authentication version is malformed, not accepted.
#[test]
fn version_mismatch_is_malformed() {
    let suite = huabridge_test_fixtures::load("auth", "legacy");
    let case = &suite.cases[0];
    let mut peer = peer_for(case);
    let entries = transcript(case);
    peer.handle(&entries[0].message).expect("link reply");
    let mut nonce_field = [0x00_u8; 18];
    nonce_field[1] = 0x02;
    let request = Message::new(
        0x01,
        0x13,
        Tlv::encode(&[
            TlvField::new(0x01, vec![0x00; 32]),
            TlvField::new(0x02, nonce_field.to_vec()),
        ]),
    );
    assert_eq!(
        peer.handle(&request),
        Err(huabridge_sim::SimError::MalformedRequest)
    );
}
