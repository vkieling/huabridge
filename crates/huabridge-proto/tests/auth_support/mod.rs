//! Shared helpers for the `fixtures/auth/*.json` replay tests.
//!
//! The exporter records both directions of every exchange plus a `randomCalls` list per case. The
//! Swift `FixtureRandom` increments one byte per draw, so replaying the recorded chunk sizes with
//! the same starting value reconstructs every seed, salt and nonce. The starting value is not in
//! the fixture; classic HiChain's first step-one payload records the seed it produced, so its first
//! byte identifies the offset.

#![allow(dead_code, reason = "shared helpers are not used by every test binary")]

use huabridge_proto::Tlv;
use huabridge_proto::crypto::random::ScriptedRandom;
use huabridge_test_fixtures::Case;

/// One transcript entry, as written by `FixtureTransport`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireMessage {
    pub service: u8,
    pub command: u8,
    pub from: String,
    pub payload: Vec<u8>,
}

impl WireMessage {
    /// True for a host request.
    #[must_use]
    pub fn is_client(&self) -> bool {
        self.from == "client"
    }

    /// True for a watch reply.
    #[must_use]
    pub fn is_watch(&self) -> bool {
        self.from == "watch"
    }
}

/// Reads `expected.transcript` in wire order.
#[must_use]
pub fn transcript(case: &Case) -> Vec<WireMessage> {
    case.json_out("transcript")
        .as_array()
        .expect("expected.transcript is an array")
        .iter()
        .map(|entry| WireMessage {
            service: u8::try_from(entry["service"].as_u64().expect("service")).expect("byte"),
            command: u8::try_from(entry["command"].as_u64().expect("command")).expect("byte"),
            from: entry["from"].as_str().expect("direction").to_owned(),
            payload: hex::decode(entry["payloadHex"].as_str().expect("payloadHex"))
                .expect("payload hex"),
        })
        .collect()
}

/// Rebuilds the deterministic random source recorded by `FixtureRandom`.
#[must_use]
pub fn scripted_random(case: &Case) -> ScriptedRandom {
    let calls: Vec<usize> = case
        .json_in("randomCalls")
        .as_array()
        .expect("input.randomCalls is an array")
        .iter()
        .map(|value| usize::try_from(value.as_u64().expect("random call size")).expect("usize"))
        .collect();
    let mut next = random_start(case);
    let mut chunks = Vec::with_capacity(calls.len());
    for count in calls {
        let mut chunk = Vec::with_capacity(count);
        for _ in 0..count {
            next = next.wrapping_add(1);
            chunk.push(next);
        }
        chunks.push(chunk);
    }
    ScriptedRandom::new(chunks)
}

/// The byte `FixtureRandom` held before its first draw.
fn random_start(case: &Case) -> u8 {
    let Some(first) = transcript(case).into_iter().find(WireMessage::is_client) else {
        return 0;
    };
    if first.command != 0x28 {
        return 0;
    }
    let Ok(tlv) = Tlv::parse(&first.payload) else {
        return 0;
    };
    let Some(json) = tlv.first(0x01) else {
        return 0;
    };
    let mut json = json.to_vec();
    while json.last() == Some(&0) {
        json.pop();
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&json) else {
        return 0;
    };
    let Some(seed) = value
        .get("payload")
        .and_then(|payload| payload.get("seed"))
        .and_then(serde_json::Value::as_str)
    else {
        return 0;
    };
    let Ok(seed) = hex::decode(seed) else {
        return 0;
    };
    seed.first().map_or(0, |byte| byte.wrapping_sub(1))
}

/// The JSON `message` field of a classic HiChain request payload.
#[must_use]
pub fn hichain_message_id(payload: &[u8]) -> u64 {
    let tlv = Tlv::parse(payload).expect("HiChain payload is TLV");
    let json = tlv.first(0x01).expect("HiChain payload has JSON");
    let mut json = json.to_vec();
    while json.last() == Some(&0) {
        json.pop();
    }
    let value: serde_json::Value = serde_json::from_slice(&json).expect("HiChain JSON");
    value["message"].as_u64().expect("message id")
}

/// The 32-byte ASCII self auth id (`androidID`) used by a classic HiChain case.
///
/// Only the first-bind fixture records `clientIdentity` directly; the others record it in the
/// step-one `peerAuthId` field, so read whichever is present.
#[must_use]
pub fn classic_self_auth_id(case: &Case) -> Vec<u8> {
    if let Some(id) = case
        .input
        .get("clientIdentity")
        .and_then(|identity| identity.get("androidID"))
        .and_then(serde_json::Value::as_str)
    {
        return id.as_bytes().to_vec();
    }
    let first = transcript(case)
        .into_iter()
        .find(|entry| entry.is_client() && entry.command == 0x28)
        .expect("the fixture has a classic HiChain request");
    let tlv = Tlv::parse(&first.payload).expect("HiChain payload is TLV");
    let json = tlv.first(0x01).expect("HiChain payload has JSON");
    let mut json = json.to_vec();
    while json.last() == Some(&0) {
        json.pop();
    }
    let value: serde_json::Value = serde_json::from_slice(&json).expect("HiChain JSON");
    hex::decode(
        value["payload"]["peerAuthId"]
            .as_str()
            .expect("step-one peerAuthId"),
    )
    .expect("peerAuthId is hex")
}

/// Reads a bond-parameters request's serial (tag `03`) and address (tag `07`).
#[must_use]
pub fn bond_identity(case: &Case) -> (Vec<u8>, Vec<u8>) {
    let request = transcript(case)
        .into_iter()
        .find(|entry| entry.is_client() && entry.command == 0x0f)
        .expect("the fixture has a bond-parameters request");
    let tlv = Tlv::parse(&request.payload).expect("bond parameters TLV");
    (
        tlv.first(0x03).expect("serial").to_vec(),
        tlv.first(0x07).expect("address").to_vec(),
    )
}

/// The expected `credentialEvents` entries, as `kind:slot:credential`.
#[must_use]
pub fn expected_credential_events(case: &Case) -> Vec<String> {
    case.json_out("credentialEvents")
        .as_array()
        .expect("expected.credentialEvents is an array")
        .iter()
        .map(|event| {
            let kind = event["event"].as_str().expect("event");
            let slot = event["slot"].as_str().expect("slot");
            let credential = event["credentialHex"].as_str().unwrap_or("");
            format!("{kind}:{slot}:{credential}")
        })
        .collect()
}
