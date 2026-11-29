#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! The credential lifecycle against the Swift-recorded credential events.
//!
//! `fixtures/auth/*.json` record every slot write the Swift coordinator performed during its
//! handshake replays (`credentialEvents`), and `fixtures/credentials/file-store.json` records the
//! exact record fields `FileHuaweiCredentialStore` persists. The session's lifecycle must produce
//! the same writes, the same fingerprint and the same record shape, without depending on
//! `huabridge-store`.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};

type RecordKey = (String, Option<String>);

/// In-memory store with a record log, so a test can compare the exact write/delete sequence.
#[derive(Default)]
struct MemoryStore {
    records: Mutex<HashMap<RecordKey, Vec<u8>>>,
    log: Mutex<Vec<String>>,
}

impl MemoryStore {
    fn new() -> Self {
        Self::default()
    }

    fn record(&self, slot: CredentialSlot, address: &str) -> Option<Vec<u8>> {
        let key = (slot.as_str().to_owned(), Some(address.to_owned()));
        self.records.lock().expect("records").get(&key).cloned()
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().expect("log").clone()
    }
}

impl CredentialStore for MemoryStore {
    fn read(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<Option<Vec<u8>>, CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        Ok(self.records.lock().expect("records").get(&key).cloned())
    }

    fn write(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
        value: &[u8],
    ) -> Result<(), CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        self.records
            .lock()
            .expect("records")
            .insert(key, value.to_vec());
        self.log
            .lock()
            .expect("log")
            .push(format!("write:{}", slot.as_str()));
        Ok(())
    }

    fn delete(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<(), CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        self.records.lock().expect("records").remove(&key);
        self.log
            .lock()
            .expect("log")
            .push(format!("delete:{}", slot.as_str()));
        Ok(())
    }
}

fn decode_hex(text: &str) -> Vec<u8> {
    assert!(
        text.len().is_multiple_of(2),
        "hex field has an odd length: {text}"
    );
    let mut bytes = Vec::with_capacity(text.len() / 2);
    for pair in text.as_bytes().chunks(2) {
        let pair = std::str::from_utf8(pair).expect("hex is ASCII");
        bytes.push(u8::from_str_radix(pair, 16).expect("hex pair"));
    }
    bytes
}

fn slot_from_name(name: &str) -> CredentialSlot {
    CredentialSlot::parse_name(name).expect("known slot name")
}

/// Replays the Swift-recorded credential events through the lifecycle.
///
/// A `write:pending-auth-credential` is `beginRegistration`; the immediately following
/// `write:persistent-auth-credential` plus `delete:pending-auth-credential` is one
/// `promotePending` (which does both). Every event must match, in order.
fn assert_credential_events(name: &str, case: &Value) {
    let Some(events) = case["expected"]["credentialEvents"].as_array() else {
        return;
    };
    if events.is_empty() {
        return;
    }
    let input = &case["input"];
    let account_id = input["accountID"].as_str().expect("account id");
    let address = input["deviceAddress"].as_str().expect("device address");
    let store = MemoryStore::new();
    let lifecycle = CredentialLifecycle::new(&store);

    let mut index = 0_usize;
    while index < events.len() {
        let event = &events[index];
        match event["event"].as_str().expect("event kind") {
            "write" if event["slot"] == "pending-auth-credential" => {
                let credential = AuthToken::new(decode_hex(
                    event["credentialHex"].as_str().expect("credential"),
                ));
                // The event records the mode the pairing code registered the credential with,
                // which for legacy/lite is the selected mode rather than the fixture input's.
                let mode = event["authenticationMode"].as_object().map(|value| {
                    serde_json::from_value(Value::Object(value.clone()))
                        .expect("authentication mode")
                });
                assert_eq!(
                    event["accountFingerprint"].as_str(),
                    Some(fingerprint(account_id).as_str()),
                    "{name}: {event:?}"
                );
                lifecycle
                    .begin_registration(&credential, account_id, Some(address), mode.as_ref())
                    .unwrap_or_else(|error| panic!("{name}: beginRegistration failed: {error}"));
                let record = store
                    .record(CredentialSlot::PendingAuthCredential, address)
                    .expect("pending record");
                assert_record(name, &record, event);
                index += 1;

                // The promotion is recorded as persistent write + pending delete.
                if events.get(index).is_some_and(|next| {
                    next["event"] == "write" && next["slot"] == "persistent-auth-credential"
                }) {
                    let promoted = lifecycle
                        .promote_pending(
                            account_id,
                            Some(address),
                            PromotionEvidence::ClassicHiChainBindProofsVerified,
                        )
                        .unwrap_or_else(|error| panic!("{name}: promotion failed: {error}"));
                    assert_eq!(promoted.as_bytes(), credential.as_bytes(), "{name}");
                    assert_record(
                        name,
                        &store
                            .record(CredentialSlot::PersistentAuthCredential, address)
                            .expect("persistent record"),
                        &events[index],
                    );
                    index += 1;
                    assert_eq!(events[index]["event"], "delete", "{name}");
                    assert_eq!(events[index]["slot"], "pending-auth-credential", "{name}");
                    assert!(
                        store
                            .record(CredentialSlot::PendingAuthCredential, address)
                            .is_none(),
                        "{name}: promotion must delete the pending record"
                    );
                    index += 1;
                }
            }
            other => panic!("{name}: unexpected credential event {other}: {event:?}"),
        }
    }

    // The event log is exactly what the fixture recorded.
    let expected_log: Vec<String> = events
        .iter()
        .map(|event| {
            format!(
                "{}:{}",
                event["event"].as_str().expect("event"),
                event["slot"].as_str().expect("slot")
            )
        })
        .collect();
    assert_eq!(store.log(), expected_log, "{name}");
}

/// SHA-256 of the account id, lowercase hex: the value Swift's `fingerprint` produces.
fn fingerprint(account_id: &str) -> String {
    huabridge_proto::crypto::primitives::sha256(account_id.as_bytes())
        .iter()
        .fold(String::new(), |mut text, byte| {
            text.push_str(&format!("{byte:02x}"));
            text
        })
}

fn assert_record(name: &str, encoded: &[u8], event: &Value) {
    let value: Value = serde_json::from_slice(encoded).expect("record JSON");
    assert_eq!(value["version"], 1, "{name}");
    assert_eq!(
        value["accountFingerprint"], event["accountFingerprint"],
        "{name}"
    );
    assert_eq!(
        value["credential"],
        base64(decode_hex(event["credentialHex"].as_str().expect("credential")).as_slice()),
        "{name}"
    );
    assert_eq!(
        value["authenticationMode"], event["authenticationMode"],
        "{name}"
    );
}

/// Standard base64, so the test compares against Foundation's `Data` encoding.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0];
        let second = chunk.get(1).copied().unwrap_or(0);
        let third = chunk.get(2).copied().unwrap_or(0);
        text.push(char::from(ALPHABET[usize::from(first >> 2)]));
        text.push(char::from(
            ALPHABET[usize::from((first & 0x03) << 4 | second >> 4)],
        ));
        if chunk.len() > 1 {
            text.push(char::from(
                ALPHABET[usize::from((second & 0x0f) << 2 | third >> 6)],
            ));
        } else {
            text.push('=');
        }
        if chunk.len() > 2 {
            text.push(char::from(ALPHABET[usize::from(third & 0x3f)]));
        } else {
            text.push('=');
        }
    }
    text
}

/// Every auth fixture case that records credential writes.
#[test]
fn auth_fixtures_record_the_same_credential_writes() {
    let mut cases = 0_usize;
    for suite in [
        "hichain-classic-first-bind",
        "hichain-classic-resume-bind",
        "hichain-classic-reconnect",
        "hichain-classic-bad-proof",
        "hichain-lite",
        "legacy",
    ] {
        let loaded = huabridge_test_fixtures::load("auth", suite);
        for case in &loaded.cases {
            let value = serde_json::json!({
                "input": case.input.clone(),
                "expected": case.expected.clone(),
            });
            assert_credential_events(&format!("{suite}/{}", case.name), &value);
            cases += 1;
        }
    }
    assert!(
        cases >= 6,
        "expected the six auth suites' cases, got {cases}"
    );
}

/// The record fields of `FileHuaweiCredentialStore`'s three-slot case.
#[test]
fn file_store_records_decode_to_the_recorded_fields() {
    let suite = huabridge_test_fixtures::load("credentials", "file-store");
    let case = suite
        .cases
        .iter()
        .find(|case| case.name == "file-with-all-three-slots")
        .expect("the all-three-slots case");
    let account_id = case.str_in("accountID");
    let address = case.str_in("deviceAddress");
    let mode = serde_json::from_value(case.json_in("authenticationMode").clone())
        .expect("authentication mode");
    let pending = AuthToken::new(case.hex_in("pendingCredentialHex"));
    let verified = AuthToken::new(case.hex_in("verifiedCredentialHex"));
    let records = case.json_out("records");

    // The pending record.
    let store = MemoryStore::new();
    let lifecycle = CredentialLifecycle::new(&store);
    lifecycle
        .begin_registration(&pending, account_id, Some(address), Some(&mode))
        .expect("register pending");
    let pending_record: Value = serde_json::from_slice(
        &store
            .record(CredentialSlot::PendingAuthCredential, address)
            .expect("pending record"),
    )
    .expect("pending JSON");
    let expected_pending = &records["pending-auth-credential"];
    assert_eq!(pending_record["version"], expected_pending["version"]);
    assert_eq!(
        pending_record["accountFingerprint"],
        expected_pending["accountFingerprint"]
    );
    assert_eq!(pending_record["credential"], base64(pending.as_bytes()));
    assert_eq!(
        pending_record["authenticationMode"],
        expected_pending["authenticationMode"]
    );

    // The persistent record, reached the way the session reaches it.
    lifecycle
        .promote_pending(
            account_id,
            Some(address),
            PromotionEvidence::ClassicHiChainBindProofsVerified,
        )
        .expect("promote pending");
    assert_eq!(
        lifecycle
            .verified_credential(account_id, Some(address))
            .expect("verified")
            .expect("credential")
            .as_bytes(),
        pending.as_bytes()
    );
    let persistent_record: Value = serde_json::from_slice(
        &store
            .record(CredentialSlot::PersistentAuthCredential, address)
            .expect("persistent record"),
    )
    .expect("persistent JSON");
    let expected_persistent = &records["persistent-auth-credential"];
    assert_eq!(
        persistent_record["accountFingerprint"],
        expected_persistent["accountFingerprint"]
    );
    assert_eq!(
        persistent_record["authenticationMode"],
        expected_persistent["authenticationMode"]
    );

    // The fixture's verified credential is the one its persistent record carries.
    assert_ne!(pending.as_bytes(), verified.as_bytes());
    assert_eq!(
        decode_hex(
            expected_persistent["credentialHex"]
                .as_str()
                .expect("verified hex")
        ),
        verified.as_bytes()
    );
}

/// The account fingerprint is SHA-256 of the id, as Swift computes it.
#[test]
fn the_fingerprint_matches_the_recorded_value() {
    // fixtures/credentials/file-store.json input.accountID → expected fingerprint.
    assert_eq!(
        fingerprint("12345678901234567890"),
        "6ed645ef0e1abea1bf1e4e935ff04f9e18d39812387f63cda3415b46240f0405"
    );
    let store = MemoryStore::new();
    CredentialLifecycle::new(&store)
        .begin_registration(
            &AuthToken::new(vec![0xa5; 32]),
            "12345678901234567890",
            Some("AA:BB:CC:DD:EE:FF"),
            None,
        )
        .expect("registration");
    let record: Value = serde_json::from_slice(
        &store
            .record(CredentialSlot::PendingAuthCredential, "AA:BB:CC:DD:EE:FF")
            .expect("record"),
    )
    .expect("record JSON");
    assert_eq!(
        record["accountFingerprint"],
        "6ed645ef0e1abea1bf1e4e935ff04f9e18d39812387f63cda3415b46240f0405"
    );
}

/// A record written by the previous implementation without a mode still decodes.
#[test]
fn a_record_without_an_authentication_mode_decodes() {
    let store = MemoryStore::new();
    let address = "AA:BB:CC:DD:EE:FF";
    store
        .write(
            CredentialSlot::PersistentAuthCredential,
            Some(address),
            br#"{"version":1,"accountFingerprint":"6ed645ef0e1abea1bf1e4e935ff04f9e18d39812387f63cda3415b46240f0405","credential":"WlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlpaWlo="}"#,
        )
        .expect("seed");
    let lifecycle = CredentialLifecycle::new(&store);
    assert_eq!(
        lifecycle
            .verified_credential("12345678901234567890", Some(address))
            .expect("verified"),
        Some(AuthToken::new(vec![0x5a; 32]))
    );
    assert_eq!(
        lifecycle
            .verified_authentication_mode("12345678901234567890", Some(address))
            .expect("mode"),
        None
    );
}

/// The slot names are the on-disk keys.
#[test]
fn slot_names_stay_stable() {
    let names: Vec<&str> = CredentialSlot::ALL
        .iter()
        .map(|slot| slot.as_str())
        .collect();
    assert_eq!(
        names,
        vec![
            "client-identity",
            "persistent-auth-credential",
            "pending-auth-credential",
            "peer-auth-identity"
        ]
    );
    for name in names {
        assert_eq!(slot_from_name(name).as_str(), name);
    }
}
