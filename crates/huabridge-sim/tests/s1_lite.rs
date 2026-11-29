#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! Fixture replay for the watch side of HiChain Lite.
//!
//! `fixtures/auth/hichain-lite.json` is replayed against
//! [`huabridge_sim::auth::hichain_lite::HiChainLitePeer`]. The watch-side randomness (16-byte server
//! nonce, 16-byte PIN IV) comes from `ScriptedRandom`; the support type and authentication version
//! come from the fixture `input` block.

use huabridge_proto::Message;
use huabridge_proto::crypto::pin::Pin;
use huabridge_proto::crypto::random::ScriptedRandom;
use huabridge_sim::auth::LinkParametersReply;
use huabridge_sim::auth::hichain_lite::{HiChainLiteConfig, HiChainLitePeer};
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

fn config_for(case: &Case) -> HiChainLiteConfig {
    let support_type = case
        .input
        .get("supportType")
        .and_then(Value::as_u64)
        .unwrap_or(2) as u8;
    let auth_version = case
        .input
        .get("authVersion")
        .and_then(Value::as_u64)
        .unwrap_or(1) as u8;
    HiChainLiteConfig {
        link_parameters: LinkParametersReply::swift_mock(244, 20, support_type, auth_version),
        device_status: 0x00,
        pin: Pin::new(b"123456".to_vec()),
        bond_status: 0x00,
        bond_counter: 7,
    }
}

fn scripted_random(case: &Case) -> ScriptedRandom {
    let nonce = (0..16).collect::<Vec<u8>>();
    if case.input.get("pinUtf8").is_some() {
        ScriptedRandom::new([nonce, vec![0x5c; 16]])
    } else {
        ScriptedRandom::new([nonce])
    }
}

#[test]
fn lite_transcripts_replay_byte_for_byte() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-lite");
    suite.assert_all(|case| {
        let mut peer = HiChainLitePeer::new(config_for(case), scripted_random(case));
        replay(&mut peer, case)?;

        if let Some(expected) = case.expected.get("bondedCredentialHex") {
            let expected = expected
                .as_str()
                .unwrap_or_else(|| panic!("{}: bondedCredentialHex is not a string", case.name));
            let key = peer.session_key().ok_or("no session key after bond")?;
            if hex::encode(key.as_bytes()) != expected {
                return Err("session key differs from the bonded credential".to_owned());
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

/// The PIN reply must decrypt with the authentication-version-1 digest secret.
#[test]
fn pin_reply_uses_the_recorded_iv_and_secret() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-lite");
    let case = &suite.cases[0];
    let mut peer = HiChainLitePeer::new(config_for(case), scripted_random(case));
    let entries = transcript(case);
    let link = peer.handle(&entries[0].message).expect("link reply");
    assert_eq!(link[0], entries[1].message);
    assert_eq!(
        peer.handle(&entries[6].message),
        Ok(vec![Message::new(
            0x01,
            0x2c,
            hex::decode("011050d33532f9912ae98078ca9463cfdc6502105c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c")
                .unwrap()
        )])
    );
}

/// A wrong PIN makes the challenge fail.
#[test]
fn wrong_pin_is_rejected() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-lite");
    let case = &suite.cases[0];
    let mut config = config_for(case);
    config.pin = Pin::new(b"999999".to_vec());
    let mut peer = HiChainLitePeer::new(config, scripted_random(case));
    let entries = transcript(case);
    peer.handle(&entries[0].message).expect("link reply");
    peer.handle(&entries[4].message).expect("negotiation reply");
    // Fetch the PIN from the peer, then fail the challenge.
    peer.handle(&entries[6].message).expect("pin reply");
    let request = &entries[8].message;
    let tlv = huabridge_proto::tlv::Tlv::parse(&request.payload).unwrap();
    let nonce_field = tlv.first(0x02).unwrap();
    let mut client_nonce = [0_u8; 16];
    client_nonce.copy_from_slice(&nonce_field[2..]);
    let server_nonce: [u8; 16] = (0..16).collect::<Vec<u8>>().try_into().unwrap();
    let material = huabridge_proto::crypto::digest::hi_chain_lite_digest(
        &[0x01, 0x00],
        b"123456",
        &[server_nonce.to_vec(), client_nonce.to_vec()].concat(),
        1,
        0,
    )
    .unwrap();
    let challenged = Message::new(
        0x01,
        0x13,
        huabridge_proto::tlv::Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, material.proof.to_vec()),
            huabridge_proto::tlv::TlvField::new(0x02, nonce_field.to_vec()),
            huabridge_proto::tlv::TlvField::new(0x03, vec![0x00]),
        ]),
    );
    assert_eq!(
        peer.handle(&challenged),
        Err(huabridge_sim::SimError::InvalidProof)
    );
    assert_eq!(peer.state(), PeerState::Rejected);
}

/// Bonding before auth, and auth before link parameters, are out-of-order steps.
#[test]
fn out_of_order_steps_are_rejected() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-lite");
    let case = &suite.cases[0];
    let mut peer = HiChainLitePeer::new(config_for(case), scripted_random(case));
    let entries = transcript(case);
    assert_eq!(
        peer.handle(&entries[8].message),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
    assert_eq!(
        peer.handle(&entries[10].message),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
    assert_eq!(
        peer.handle(&entries[12].message),
        Err(huabridge_sim::SimError::CommandOutOfOrder)
    );
}
