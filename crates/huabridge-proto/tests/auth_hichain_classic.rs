//! Replays `fixtures/auth/hichain-classic-*.json` through the classic HiChain exchange and flow.
//!
//! Every host payload must match the recorded transcript byte for byte, every watch reply is fed
//! back verbatim, and the credential events must occur at the recorded steps.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

mod auth_support;

use huabridge_proto::Message;
use huabridge_proto::auth::hichain_classic::{
    ClassicError, ClassicExchange, ClassicFlow, ClassicProgress, Progress,
};
use huabridge_proto::auth::path::{AuthEvent, PairingIntent};
use huabridge_proto::crypto::pin::Pin;
use huabridge_proto::crypto::primitives::{AuthToken, SessionKey};
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_test_fixtures::Case;
use serde_json::Value;

use auth_support::WireMessage;

fn assert_message(label: &str, wire: &WireMessage, message: &Message) -> Result<(), String> {
    if (wire.service, wire.command) != (message.service, message.command) {
        return Err(format!(
            "{label}: got {}/{} expected {}/{}",
            message.service, message.command, wire.service, wire.command
        ));
    }
    if wire.payload != message.payload {
        return Err(format!(
            "{label}: payload got {} expected {}",
            hex::encode(&message.payload),
            hex::encode(&wire.payload)
        ));
    }
    Ok(())
}

fn client_and_watch(case: &Case) -> (Vec<WireMessage>, Vec<WireMessage>) {
    let transcript = auth_support::transcript(case);
    let clients = transcript
        .iter()
        .filter(|entry| entry.is_client())
        .cloned()
        .collect();
    let watches = transcript
        .iter()
        .filter(|entry| entry.is_watch())
        .cloned()
        .collect();
    (clients, watches)
}

fn self_auth_id(case: &Case) -> Vec<u8> {
    auth_support::classic_self_auth_id(case)
}

fn operation_sequence(clients: &[WireMessage]) -> Vec<u64> {
    let mut operations = Vec::new();
    for client in clients {
        let tlv = Tlv::parse(&client.payload).expect("client payload is TLV");
        let operation = tlv.first(0x02).expect("operation tag")[0];
        if operations.last() != Some(&u64::from(operation)) {
            operations.push(u64::from(operation));
        }
    }
    operations
}

fn message_sequence(clients: &[WireMessage]) -> Vec<u64> {
    clients
        .iter()
        .map(|client| auth_support::hichain_message_id(&client.payload))
        .collect()
}

fn expected_numbers(case: &Case, key: &str) -> Vec<u64> {
    case.json_out(key)
        .as_array()
        .expect("expected array")
        .iter()
        .map(|value| value.as_u64().expect("number"))
        .collect()
}

/// Applies the credential-event mapping the session is expected to perform.
fn credential_events(events: &[AuthEvent]) -> Result<Vec<String>, String> {
    let mut output = Vec::new();
    let mut pending: Option<Vec<u8>> = None;
    for event in events {
        match event {
            AuthEvent::PendingCredentialIssued(token) => {
                output.push(format!(
                    "write:pending-auth-credential:{}",
                    hex::encode(token.as_bytes())
                ));
                pending = Some(token.as_bytes().to_vec());
            }
            AuthEvent::PeerProofsVerified => {
                let token = pending
                    .as_ref()
                    .ok_or("PeerProofsVerified was emitted before a pending token existed")?;
                output.push(format!(
                    "write:persistent-auth-credential:{}",
                    hex::encode(token)
                ));
                output.push("delete:pending-auth-credential:".to_owned());
            }
            AuthEvent::SessionKey(_) => {}
        }
    }
    Ok(output)
}

fn expect_error(case: &Case, error: &ClassicError) -> Result<(), String> {
    let expected = &case.expected["error"];
    let kind = expected["kind"]
        .as_str()
        .ok_or("fixture error has no kind")?;
    let description = expected["description"]
        .as_str()
        .ok_or("fixture error has no description")?;
    if error.kind() != kind {
        return Err(format!("expected error kind {kind}, got {}", error.kind()));
    }
    if error.to_string() != description {
        return Err(format!(
            "expected description {description:?}, got {:?}",
            error.to_string()
        ));
    }
    Ok(())
}

fn run_first_bind(case: &Case) -> Result<(), String> {
    let random = auth_support::scripted_random(case);
    let pin = Pin::new(case.str_in("pinUtf8").as_bytes().to_vec());
    let self_auth_id = self_auth_id(case);
    let mut next_id = 100_u64;
    let mut ids = move || {
        let value = next_id;
        next_id += 1;
        value
    };
    let mut flow = ClassicFlow::new(
        PairingIntent::FirstBind,
        Some(&pin),
        &self_auth_id,
        None,
        &random,
        &mut ids,
    )
    .map_err(|error| format!("flow construction failed: {error}"))?;

    let (clients, watches) = client_and_watch(case);
    let mut events = Vec::new();
    let mut progress = flow
        .start()
        .map_err(|error| format!("start failed: {error}"))?;
    let mut client_index = 0_usize;
    let mut watch_index = 0_usize;
    let session_key = loop {
        match progress {
            ClassicProgress::Send {
                request,
                events: step_events,
            } => {
                events.extend(step_events);
                let client = clients
                    .get(client_index)
                    .ok_or("the flow sent more requests than the transcript")?;
                assert_message("client request", client, &request.message())?;
                client_index += 1;
                let watch = watches
                    .get(watch_index)
                    .ok_or("the transcript has no reply for this request")?;
                watch_index += 1;
                progress = flow
                    .receive(&watch.payload)
                    .map_err(|error| format!("receive failed: {error}"))?;
            }
            ClassicProgress::Complete {
                session_key,
                events: step_events,
            } => {
                events.extend(step_events);
                break session_key;
            }
        }
    };
    if client_index != clients.len() || watch_index != watches.len() {
        return Err(format!(
            "replayed {client_index}/{} requests and {watch_index}/{} replies",
            clients.len(),
            watches.len()
        ));
    }

    let token = AuthToken::new(case.hex_out("authTokenHex"));
    let final_key = SessionKey::new(case.hex_out("finalCredentialHex"));
    let expected_events = vec![
        AuthEvent::PendingCredentialIssued(token.clone()),
        AuthEvent::PeerProofsVerified,
        AuthEvent::SessionKey(final_key.clone()),
    ];
    if events != expected_events {
        return Err(format!(
            "events {events:?} do not match {expected_events:?}"
        ));
    }
    if session_key.as_bytes() != case.hex_out("finalCredentialHex") {
        return Err(format!(
            "final key {} does not match the fixture",
            hex::encode(session_key.as_bytes())
        ));
    }
    let produced = credential_events(&events)?;
    let expected = auth_support::expected_credential_events(case);
    if produced != expected {
        return Err(format!(
            "credential events {produced:?} do not match {expected:?}"
        ));
    }
    if operation_sequence(&clients) != expected_numbers(case, "operations") {
        return Err("operation sequence differs from the fixture".to_owned());
    }
    if message_sequence(&clients) != expected_numbers(case, "acceptedMessages") {
        return Err("accepted message sequence differs from the fixture".to_owned());
    }
    Ok(())
}

fn run_reconnect(case: &Case) -> Result<(), String> {
    let random = auth_support::scripted_random(case);
    let self_auth_id = self_auth_id(case);
    let token = AuthToken::new(case.hex_in("storedCredentialHex"));
    let mut next_id = 100_u64;
    let mut ids = move || {
        let value = next_id;
        next_id += 1;
        value
    };
    let mut flow = ClassicFlow::new(
        PairingIntent::Reconnect,
        None,
        &self_auth_id,
        Some(&token),
        &random,
        &mut ids,
    )
    .map_err(|error| format!("flow construction failed: {error}"))?;

    let (clients, watches) = client_and_watch(case);
    let mut events = Vec::new();
    let mut progress = flow
        .start()
        .map_err(|error| format!("start failed: {error}"))?;
    let mut client_index = 0_usize;
    let mut watch_index = 0_usize;
    let session_key = loop {
        match progress {
            ClassicProgress::Send {
                request,
                events: step_events,
            } => {
                events.extend(step_events);
                let client = clients
                    .get(client_index)
                    .ok_or("the flow sent more requests than the transcript")?;
                assert_message("client request", client, &request.message())?;
                client_index += 1;
                let watch = watches
                    .get(watch_index)
                    .ok_or("the transcript has no reply for this request")?;
                watch_index += 1;
                progress = flow
                    .receive(&watch.payload)
                    .map_err(|error| format!("receive failed: {error}"))?;
            }
            ClassicProgress::Complete {
                session_key,
                events: step_events,
            } => {
                events.extend(step_events);
                break session_key;
            }
        }
    };
    if client_index != clients.len() || watch_index != watches.len() {
        return Err("the flow did not consume the whole transcript".to_owned());
    }
    let final_key = SessionKey::new(case.hex_out("finalCredentialHex"));
    if events != vec![AuthEvent::SessionKey(final_key)] {
        return Err(format!("unexpected reconnect events: {events:?}"));
    }
    if session_key.as_bytes() != case.hex_out("finalCredentialHex") {
        return Err("final key differs from the fixture".to_owned());
    }
    if !auth_support::expected_credential_events(case).is_empty() {
        return Err("reconnect must not write credentials".to_owned());
    }
    if operation_sequence(&clients) != expected_numbers(case, "operations") {
        return Err("operation sequence differs from the fixture".to_owned());
    }
    if message_sequence(&clients) != expected_numbers(case, "acceptedMessages") {
        return Err("accepted message sequence differs from the fixture".to_owned());
    }
    Ok(())
}

fn run_resume_bind(case: &Case) -> Result<(), String> {
    let random = auth_support::scripted_random(case);
    let self_auth_id = self_auth_id(case);
    let pin = Pin::new(case.str_in("pinUtf8").as_bytes().to_vec());
    let (clients, watches) = client_and_watch(case);

    // Op 1 completes and its token is the pending credential; op 2 was "interrupted".
    let mut exchange = ClassicExchange::new(
        0x01,
        100,
        &self_auth_id,
        &ClassicExchange::initial_bind_base_key(&pin)
            .map_err(|error| format!("base key failed: {error}"))?,
        &random,
    )
    .map_err(|error| format!("op 1 construction failed: {error}"))?;
    let mut events = Vec::new();
    let mut progress = Progress::Send(
        exchange
            .start()
            .map_err(|error| format!("op 1 start failed: {error}"))?,
        None,
    );
    let mut client_index = 0_usize;
    let mut watch_index = 0_usize;
    let token = loop {
        match progress {
            Progress::Send(request, issued) => {
                if let Some(token) = issued {
                    events.push(AuthEvent::PendingCredentialIssued(token));
                }
                let client = clients
                    .get(client_index)
                    .ok_or("op 1 sent more requests than the transcript")?;
                assert_message("op 1 request", client, &request.message())?;
                client_index += 1;
                let watch = watches.get(watch_index).ok_or("op 1 has no reply")?;
                watch_index += 1;
                progress = exchange
                    .receive(&watch.payload)
                    .map_err(|error| format!("op 1 receive failed: {error}"))?;
            }
            Progress::AuthenticationCredential(token) => break token,
            Progress::SessionCredential(_) => {
                return Err("op 1 returned a session credential".to_owned());
            }
        }
    };
    if hex::encode(token.as_bytes()) != case.str_out("pendingAfterOp1Hex") {
        return Err("op 1 token differs from pendingAfterOp1Hex".to_owned());
    }

    // The resumed flow runs op 2 with that token and a second request id.
    let mut next_id = 101_u64;
    let mut ids = move || {
        let value = next_id;
        next_id += 1;
        value
    };
    let mut flow = ClassicFlow::new(
        PairingIntent::ResumeBind,
        None,
        &self_auth_id,
        Some(&token),
        &random,
        &mut ids,
    )
    .map_err(|error| format!("resume construction failed: {error}"))?;
    let mut progress = flow
        .start()
        .map_err(|error| format!("resume start failed: {error}"))?;
    let session_key = loop {
        match progress {
            ClassicProgress::Send {
                request,
                events: step_events,
            } => {
                events.extend(step_events);
                let client = clients
                    .get(client_index)
                    .ok_or("resume sent more requests than the transcript")?;
                assert_message("resume request", client, &request.message())?;
                client_index += 1;
                let watch = watches.get(watch_index).ok_or("resume has no reply")?;
                watch_index += 1;
                progress = flow
                    .receive(&watch.payload)
                    .map_err(|error| format!("resume receive failed: {error}"))?;
            }
            ClassicProgress::Complete {
                session_key,
                events: step_events,
            } => {
                events.extend(step_events);
                break session_key;
            }
        }
    };
    if client_index != clients.len() || watch_index != watches.len() {
        return Err("resume did not consume the whole transcript".to_owned());
    }
    let final_key = SessionKey::new(case.hex_out("finalCredentialHex"));
    let expected_events = vec![
        AuthEvent::PendingCredentialIssued(token.clone()),
        AuthEvent::PeerProofsVerified,
        AuthEvent::SessionKey(final_key),
    ];
    if events != expected_events {
        return Err(format!("unexpected resume events: {events:?}"));
    }
    if session_key.as_bytes() != case.hex_out("finalCredentialHex") {
        return Err("final key differs from the fixture".to_owned());
    }
    let produced = credential_events(&events)?;
    let expected = auth_support::expected_credential_events(case);
    if produced != expected {
        return Err(format!(
            "credential events {produced:?} do not match {expected:?}"
        ));
    }
    if operation_sequence(&clients) != expected_numbers(case, "operations") {
        return Err("operation sequence differs from the fixture".to_owned());
    }
    if message_sequence(&clients) != expected_numbers(case, "acceptedMessages") {
        return Err("accepted message sequence differs from the fixture".to_owned());
    }
    Ok(())
}

fn run_bad_proof(case: &Case) -> Result<(), String> {
    let random = auth_support::scripted_random(case);
    let pin = Pin::new(case.str_in("pinUtf8").as_bytes().to_vec());
    let self_auth_id = self_auth_id(case);
    let mut next_id = 100_u64;
    let mut ids = move || {
        let value = next_id;
        next_id += 1;
        value
    };
    let mut flow = ClassicFlow::new(
        PairingIntent::FirstBind,
        Some(&pin),
        &self_auth_id,
        None,
        &random,
        &mut ids,
    )
    .map_err(|error| format!("flow construction failed: {error}"))?;
    let (clients, watches) = client_and_watch(case);
    let mut events = Vec::new();
    match flow
        .start()
        .map_err(|error| format!("start failed: {error}"))?
    {
        ClassicProgress::Send {
            request,
            events: step_events,
        } => {
            events.extend(step_events);
            assert_message("client request", &clients[0], &request.message())?;
        }
        ClassicProgress::Complete { .. } => {
            return Err("the flow finished before sending".to_owned());
        }
    }
    let error = flow
        .receive(&watches[0].payload)
        .expect_err("the corrupted peer proof must be rejected");
    expect_error(case, &error)?;
    if !events.is_empty() {
        return Err(format!(
            "no credential event may precede the rejected proof, got {events:?}"
        ));
    }
    if !matches!(error, ClassicError::PeerProofRejected) {
        return Err("the rejection must be PeerProofRejected".to_owned());
    }
    if operation_sequence(&clients) != expected_numbers(case, "operations") {
        return Err("operation sequence differs from the fixture".to_owned());
    }
    Ok(())
}

#[test]
fn classic_first_bind_fixture_replays() {
    huabridge_test_fixtures::load("auth", "hichain-classic-first-bind").assert_all(run_first_bind);
}

#[test]
fn classic_reconnect_fixture_replays() {
    huabridge_test_fixtures::load("auth", "hichain-classic-reconnect").assert_all(run_reconnect);
}

#[test]
fn classic_resume_bind_fixture_replays() {
    huabridge_test_fixtures::load("auth", "hichain-classic-resume-bind")
        .assert_all(run_resume_bind);
}

#[test]
fn classic_bad_proof_fixture_replays() {
    huabridge_test_fixtures::load("auth", "hichain-classic-bad-proof").assert_all(run_bad_proof);
}

#[test]
fn classic_flows_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<ClassicExchange<'static>>();
    assert_send::<ClassicFlow<'static>>();
}

#[test]
fn classic_flows_require_their_credentials() {
    let self_auth_id = b"34343434343434343434343434343434".to_vec();
    let random = huabridge_proto::crypto::random::ScriptedRandom::new(Vec::<Vec<u8>>::new());
    let mut ids = || 1_u64;
    assert_eq!(
        ClassicFlow::new(
            PairingIntent::FirstBind,
            None,
            &self_auth_id,
            None,
            &random,
            &mut ids,
        )
        .map(|_| ()),
        Err(ClassicError::InvalidPinCode)
    );
    assert_eq!(
        ClassicFlow::new(
            PairingIntent::Reconnect,
            None,
            &self_auth_id,
            None,
            &random,
            &mut ids,
        )
        .map(|_| ()),
        Err(ClassicError::MissingSecretKey)
    );
}

fn json_step_response(request_id: [u8; 8], body: Value) -> Vec<u8> {
    let json = serde_json::to_vec(&serde_json::json!({ "payload": body })).expect("json");
    Tlv::encode(&[
        TlvField::new(0x03, request_id.to_vec()),
        TlvField::new(0x01, json),
        TlvField::new(0x04, vec![0x00]),
    ])
}

fn result_frame(request_id: [u8; 8], operation_code: Option<u8>) -> Vec<u8> {
    let mut fields = vec![
        TlvField::new(0x03, request_id.to_vec()),
        TlvField::new(0x01, b"{}".to_vec()),
        TlvField::new(0x04, vec![0x01]),
    ];
    if let Some(operation_code) = operation_code {
        fields.push(TlvField::new(0x02, vec![operation_code]));
    }
    Tlv::encode(&fields)
}

/// A watch refusal: `errorCode` in `payload`, no request-id echo, NUL-terminated JSON.
///
/// Shape of the live 2026-11-23 reply (`docs/fit4-connection-flow.md`, credential lifecycle):
/// keys `authForm`, `currentVersion`, `errorCode`, `groupErrorMsg`, `message`, `minVersion`,
/// `payload`, `version`, 160 bytes, `errorCode` `-1`.
fn refusal_frame(body: Value) -> Vec<u8> {
    let mut json = serde_json::to_vec(&serde_json::json!({
        "authForm": 0,
        "message": 17,
        "payload": body,
        "version": { "currentVersion": "2.0.16", "minVersion": "1.0.0" },
    }))
    .expect("refusal json");
    json.push(0x00);
    Tlv::encode(&[TlvField::new(0x01, json), TlvField::new(0x04, vec![0x00])])
}

fn op2_exchange(random: &dyn huabridge_proto::crypto::random::SecureRandom) -> ClassicExchange<'_> {
    ClassicExchange::new(
        0x02,
        100,
        b"34343434343434343434343434343434",
        &[0x33; 32],
        random,
    )
    .expect("op-2 exchange")
}

#[test]
fn a_refused_first_op2_step_is_a_typed_error() {
    // Live 2026-11-23: after the phone reconnected, the Fit 4 answered the first op-2 step with
    // `errorCode` -1 and no step fields. It must not read as a malformed reply, and the channel
    // matcher must hand it to the exchange instead of timing out.
    let random = scripted(vec![32, 16]);
    let mut exchange = op2_exchange(&random);
    let request = exchange.start().expect("start");
    let refusal = refusal_frame(serde_json::json!({ "errorCode": -1, "groupErrorMsg": 0 }));
    assert!(
        request
            .matches(&Message::new(0x01, 0x28, refusal.clone()))
            .expect("a refusal answers the outstanding request"),
        "the refusal must correlate with the first op-2 request"
    );

    let error = exchange
        .receive(&refusal)
        .expect_err("the watch refused step one");
    assert_eq!(
        error,
        ClassicError::PeerRefused {
            step: 1,
            code: -1,
            reason: None,
        }
    );
    assert_eq!(
        error.to_string(),
        "The watch refused the authentication step 1 (code -1)"
    );
}

#[test]
fn a_refusal_reason_keeps_the_redacted_text() {
    let random = scripted(vec![32, 16]);
    let mut exchange = op2_exchange(&random);
    exchange.start().expect("start");
    let refusal = refusal_frame(serde_json::json!({
        "errorCode": -1,
        "groupErrorMsg": "group 0123456789ABCDEF busy, err 42",
    }));
    let error = exchange.receive(&refusal).expect_err("refused");
    assert_eq!(
        error,
        ClassicError::PeerRefused {
            step: 1,
            code: -1,
            reason: Some("group <id> busy, err 42".to_owned()),
        }
    );
    assert_eq!(
        error.to_string(),
        "The watch refused the authentication step 1 (code -1): group <id> busy, err 42"
    );
}

#[test]
fn a_later_step_refusal_reports_that_step() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-reconnect");
    let case = &suite.cases[0];
    let (_, watches) = client_and_watch(case);
    let random = auth_support::scripted_random(case);
    let stored = AuthToken::new(case.hex_in("storedCredentialHex"));
    let self_auth_id = self_auth_id(case);
    let mut exchange = ClassicExchange::new(0x02, 100, &self_auth_id, stored.as_bytes(), &random)
        .expect("op-2 exchange");
    exchange.start().expect("start");
    exchange.receive(&watches[0].payload).expect("step one");

    let refusal = refusal_frame(serde_json::json!({ "errorCode": -2 }));
    let error = exchange.receive(&refusal).expect_err("refused at step two");
    assert_eq!(
        error,
        ClassicError::PeerRefused {
            step: 2,
            code: -2,
            reason: None,
        }
    );
}

fn op1_exchange(random: &dyn huabridge_proto::crypto::random::SecureRandom) -> ClassicExchange<'_> {
    ClassicExchange::new(
        0x01,
        100,
        b"34343434343434343434343434343434",
        &[0x33; 32],
        random,
    )
    .expect("exchange")
}

fn scripted(chunks: Vec<usize>) -> huabridge_proto::crypto::random::ScriptedRandom {
    let mut next = 0_u8;
    let mut out = Vec::new();
    for count in chunks {
        let mut chunk = Vec::new();
        for _ in 0..count {
            next = next.wrapping_add(1);
            chunk.push(next);
        }
        out.push(chunk);
    }
    huabridge_proto::crypto::random::ScriptedRandom::new(out)
}

#[test]
fn unexpected_json_step_is_rejected() {
    let random = scripted(vec![32, 16, 16, 12]);
    let mut exchange = op1_exchange(&random);
    exchange.start().expect("start");
    let step_two = json_step_response(
        100_u64.to_be_bytes(),
        serde_json::json!({
            "returnCodeMac": hex::encode([0x11_u8; 32]),
        }),
    );
    assert_eq!(
        exchange.receive(&step_two).map(|_| ()),
        Err(ClassicError::UnexpectedResponseStep)
    );
}

#[test]
fn wrong_request_id_echo_is_rejected() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-first-bind");
    let case = &suite.cases[0];
    let (_, watches) = client_and_watch(case);
    let random = scripted(vec![32, 16, 16, 12, 12]);
    let mut exchange = op1_exchange(&random);
    exchange.start().expect("start");
    let tlv = Tlv::parse(&watches[0].payload).expect("TLV");
    let mut fields: Vec<TlvField> = tlv
        .fields()
        .iter()
        .map(|field| TlvField::new(field.tag, field.value.clone()))
        .collect();
    for field in &mut fields {
        if field.tag == 0x03 {
            field.value = 999_u64.to_be_bytes().to_vec();
        }
    }
    let mutated = Tlv::encode(&fields);
    let error = exchange
        .receive(&mutated)
        .expect_err("a different request id must be rejected");
    assert_eq!(error, ClassicError::UnexpectedResponseStep);
}

#[test]
fn operation_code_matches_a_zero_echo_result_frame() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-reconnect");
    let case = &suite.cases[0];
    let (_, watches) = client_and_watch(case);
    let random = auth_support::scripted_random(case);
    let stored = AuthToken::new(case.hex_in("storedCredentialHex"));
    let self_auth_id = auth_support::classic_self_auth_id(case);

    let mut accepted = ClassicExchange::new(0x02, 100, &self_auth_id, stored.as_bytes(), &random)
        .expect("exchange");
    accepted.start().expect("start");
    accepted.receive(&watches[0].payload).expect("step one");
    accepted.receive(&watches[1].payload).expect("step two");
    let progress = accepted
        .receive(&result_frame([0; 8], Some(0x02)))
        .expect("the operation code must correlate the Fit 4 result frame");
    match progress {
        Progress::SessionCredential(key) => {
            assert_eq!(
                hex::encode(key.as_bytes()),
                case.str_out("finalCredentialHex")
            );
        }
        other => panic!("expected a session credential, got {other:?}"),
    }

    // A different operation code must not correlate.
    let random = auth_support::scripted_random(case);
    let mut rejected = ClassicExchange::new(0x02, 100, &self_auth_id, stored.as_bytes(), &random)
        .expect("exchange");
    rejected.start().expect("start");
    rejected.receive(&watches[0].payload).expect("step one");
    rejected.receive(&watches[1].payload).expect("step two");
    assert_eq!(
        rejected
            .receive(&result_frame([0; 8], Some(0x01)))
            .map(|_| ()),
        Err(ClassicError::UnexpectedResponseStep)
    );
}

#[test]
fn outbound_request_matches_only_its_own_reply() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-classic-first-bind");
    let case = &suite.cases[0];
    let (_, watches) = client_and_watch(case);
    let random = auth_support::scripted_random(case);
    let pin = Pin::new(case.str_in("pinUtf8").as_bytes().to_vec());
    let self_auth_id = self_auth_id(case);
    let mut exchange = ClassicExchange::new(
        0x01,
        100,
        &self_auth_id,
        &ClassicExchange::initial_bind_base_key(&pin).expect("base key"),
        &random,
    )
    .expect("exchange");
    let request = exchange.start().expect("start");
    let step_one = Message::new(0x01, 0x28, watches[0].payload.clone());
    let step_two = Message::new(0x01, 0x28, watches[1].payload.clone());
    assert!(request.matches(&step_one).expect("match"));
    assert!(!request.matches(&step_two).expect("parse"));
    assert!(
        !request
            .matches(&Message::new(0x02, 0x28, watches[0].payload.clone()))
            .expect("service mismatch")
    );
}

#[test]
fn malformed_replies_are_typed_errors() {
    let random = scripted(vec![32, 16, 16, 12]);
    let mut exchange = op1_exchange(&random);
    exchange.start().expect("start");
    assert!(matches!(
        exchange.receive(b"not tlv at all"),
        Err(ClassicError::MalformedResponse(_))
    ));
    let random = scripted(vec![32, 16, 16, 12]);
    let mut exchange = op1_exchange(&random);
    exchange.start().expect("start");
    assert!(matches!(
        exchange.receive(&Tlv::encode(&[
            TlvField::new(0x04, vec![0x00]),
            TlvField::new(0x01, b"not json".to_vec()),
        ])),
        Err(ClassicError::MalformedResponse(_))
    ));
    let random = scripted(vec![32, 16, 16, 12]);
    let mut exchange = op1_exchange(&random);
    exchange.start().expect("start");
    assert!(matches!(
        exchange.receive(&Tlv::encode(&[
            TlvField::new(0x04, vec![0x00]),
            TlvField::new(0x04, vec![0x00]),
        ])),
        Err(ClassicError::MalformedResponse(_))
    ));
}
