//! Replays `fixtures/auth/legacy.json` and `fixtures/auth/hichain-lite.json`.
//!
//! The fixture transcripts also contain the link-parameters, DeviceStatus and security-negotiation
//! messages that session-1 owns. This suite parses the link reply and negotiation reply, selects
//! the authentication path, then replays every authentication-owned host message through the
//! sans-IO flow and compares it with the transcript byte for byte.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

mod auth_support;

use huabridge_proto::auth::hichain_lite::{LiteFlow, LiteProgress};
use huabridge_proto::auth::legacy::{LegacyBondPolicy, LegacyFlow, LegacyProgress};
use huabridge_proto::auth::path::{AuthEvent, AuthPath, PairingIntent, select};
use huabridge_proto::codec::link::{self, LinkParameters};
use huabridge_proto::codec::security;
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::crypto::random::ScriptedRandom;
use huabridge_test_fixtures::Case;
use serde_json::Value;

use auth_support::WireMessage;

const AUTH_COMMANDS: [u8; 4] = [0x2c, 0x13, 0x0f, 0x0e];

fn client_and_watch(case: &Case) -> (Vec<WireMessage>, Vec<WireMessage>) {
    let transcript = auth_support::transcript(case);
    (
        transcript
            .iter()
            .filter(|entry| entry.is_client())
            .cloned()
            .collect(),
        transcript
            .iter()
            .filter(|entry| entry.is_watch())
            .cloned()
            .collect(),
    )
}

fn auth_messages(messages: &[WireMessage]) -> Vec<WireMessage> {
    messages
        .iter()
        .filter(|entry| AUTH_COMMANDS.contains(&entry.command))
        .cloned()
        .collect()
}

fn link_reply(watches: &[WireMessage]) -> Result<LinkParameters, String> {
    let reply = watches
        .iter()
        .find(|entry| entry.command == 0x01)
        .ok_or("the fixture has no link-parameters reply")?;
    link::parse_typed(&reply.payload).map_err(|error| format!("link reply: {error}"))
}

fn assert_message(label: &str, wire: &WireMessage, service: u8, command: u8, payload: &[u8]) {
    assert_eq!(
        (wire.service, wire.command),
        (service, command),
        "{label}: service/command"
    );
    assert_eq!(wire.payload, payload, "{label}: payload");
}

fn expected_kind(case: &Case) -> &str {
    case.expected["error"]["kind"]
        .as_str()
        .expect("fixture error has no kind")
}

fn expected_description(case: &Case) -> &str {
    case.expected["error"]["description"]
        .as_str()
        .expect("fixture error has no description")
}

fn check_error(case: &Case, kind: &str, description: String) -> Result<(), String> {
    if expected_kind(case) != kind {
        return Err(format!(
            "expected error kind {}, got {kind}",
            expected_kind(case)
        ));
    }
    if expected_description(case) != description {
        return Err(format!(
            "expected description {:?}, got {description:?}",
            expected_description(case)
        ));
    }
    Ok(())
}

fn intent(case: &Case) -> PairingIntent {
    match case.input.get("intent").and_then(Value::as_str) {
        Some("firstBind") => PairingIntent::FirstBind,
        Some("resumeBind") => PairingIntent::ResumeBind,
        Some("reconnect") => PairingIntent::Reconnect,
        // The unsupported-support-type case stops at the legacy guard before the intent matters.
        _ => PairingIntent::FirstBind,
    }
}

fn random_for(case: &Case) -> ScriptedRandom {
    if case.input.get("randomCalls").is_some() {
        auth_support::scripted_random(case)
    } else {
        ScriptedRandom::new(Vec::<Vec<u8>>::new())
    }
}

fn client_nonce(case: &Case) -> [u8; 16] {
    <[u8; 16]>::try_from(case.hex_in("clientNonceHex").as_slice()).expect("16-byte client nonce")
}

fn identity(case: &Case) -> (Vec<u8>, Vec<u8>) {
    if auth_support::transcript(case)
        .iter()
        .any(|entry| entry.is_client() && entry.command == 0x0f)
    {
        auth_support::bond_identity(case)
    } else {
        (Vec::new(), Vec::new())
    }
}

fn expected_credential(case: &Case) -> AuthToken {
    let events = case.json_out("credentialEvents");
    let first = &events.as_array().expect("credential events")[0];
    AuthToken::new(hex::decode(first["credentialHex"].as_str().expect("credential")).expect("hex"))
}

fn check_events(case: &Case, events: &[AuthEvent]) -> Result<(), String> {
    let expected_credential = expected_credential(case);
    let expected_events = vec![AuthEvent::PendingCredentialIssued(
        expected_credential.clone(),
    )];
    if events != expected_events.as_slice() {
        return Err(format!(
            "events {events:?} do not match {expected_events:?}"
        ));
    }
    let produced: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            AuthEvent::PendingCredentialIssued(token) => Some(format!(
                "write:pending-auth-credential:{}",
                hex::encode(token.as_bytes())
            )),
            _ => None,
        })
        .collect();
    let expected = auth_support::expected_credential_events(case);
    if produced != expected {
        return Err(format!(
            "credential events {produced:?} do not match {expected:?}"
        ));
    }
    Ok(())
}

fn check_connection(
    case: &Case,
    key: &[u8],
    encryption_counter: u32,
    path: AuthPath,
    parameters: &LinkParameters,
) -> Result<(), String> {
    let connection = &case.expected["connection"];
    if connection["authenticationPath"].as_str() != Some(path.as_str()) {
        return Err(format!(
            "expected path {}, got {}",
            connection["authenticationPath"],
            path.as_str()
        ));
    }
    if connection["transactionKeyHex"].as_str() != Some(hex::encode(key).as_str()) {
        return Err(format!(
            "transaction key {} does not match {:?}",
            hex::encode(key),
            connection["transactionKeyHex"]
        ));
    }
    if connection["encryptionCounter"].as_u64() != Some(u64::from(encryption_counter)) {
        return Err("encryption counter differs from the fixture".to_owned());
    }
    if connection["authenticationVersion"].as_u64()
        != Some(u64::from(parameters.authentication_version))
    {
        return Err("authentication version differs from the link reply".to_owned());
    }
    if connection["encryptionMethod"].as_u64() != Some(u64::from(parameters.encryption_method)) {
        return Err("encryption method differs from the link reply".to_owned());
    }
    Ok(())
}

fn run_legacy(case: &Case) -> Result<(), String> {
    let (clients, watches) = client_and_watch(case);
    let parameters = link_reply(&watches)?;
    let (serial, address) = identity(case);
    let device_address = case
        .input
        .get("deviceAddress")
        .and_then(Value::as_str)
        .unwrap_or("AA:BB:CC:DD:EE:FF");
    let bond_policy = match case.input.get("bondPolicy").and_then(Value::as_str) {
        Some("required") => LegacyBondPolicy::Required,
        _ => LegacyBondPolicy::NotRequired,
    };
    let random = random_for(case);
    let nonce = case.input.get("clientNonceHex").map(|_| client_nonce(case));

    let flow = LegacyFlow::new(
        &parameters,
        parameters.authentication_algorithm,
        nonce.as_ref(),
        intent(case),
        None,
        bond_policy,
        &serial,
        &address,
        device_address,
        &random,
    );
    let mut flow = match flow {
        Ok(flow) => flow,
        Err(error) => {
            // The unknown-auth-version and unsupported-support-type cases stop here.
            return check_error(case, error.kind(), error.to_string());
        }
    };

    let expected_clients = auth_messages(&clients);
    let expected_watches = auth_messages(&watches);
    let mut events = Vec::new();
    let mut client_index = 0_usize;
    let mut watch_index = 0_usize;
    let mut progress = flow.start();
    loop {
        match progress {
            LegacyProgress::Send {
                message,
                events: step_events,
            } => {
                events.extend(step_events);
                let client = expected_clients
                    .get(client_index)
                    .ok_or("the legacy flow sent more requests than the transcript")?;
                assert_message(
                    "legacy request",
                    client,
                    message.service,
                    message.command,
                    &message.payload,
                );
                client_index += 1;
                let watch = expected_watches
                    .get(watch_index)
                    .ok_or("the transcript has no reply for this request")?;
                watch_index += 1;
                match flow.receive(&watch.payload) {
                    Ok(next) => progress = next,
                    Err(error) => {
                        check_error(case, error.kind(), error.to_string())?;
                        check_events(case, &events)?;
                        return Ok(());
                    }
                }
            }
            LegacyProgress::Complete(authenticated) => {
                if client_index != expected_clients.len() || watch_index != expected_watches.len() {
                    return Err("the legacy flow did not consume the whole transcript".to_owned());
                }
                check_connection(
                    case,
                    authenticated.session_key.as_bytes(),
                    authenticated.encryption_counter,
                    AuthPath::Legacy,
                    &parameters,
                )?;
                check_events(case, &events)?;
                let commands: Vec<u8> =
                    expected_clients.iter().map(|entry| entry.command).collect();
                let expected_commands: Vec<u64> = case
                    .json_out("receivedCommands")
                    .as_array()
                    .expect("receivedCommands")
                    .iter()
                    .map(|value| value.as_u64().expect("command"))
                    .filter(|command| AUTH_COMMANDS.contains(&(*command as u8)))
                    .collect();
                if commands.iter().map(|c| u64::from(*c)).collect::<Vec<_>>() != expected_commands {
                    return Err("authentication command sequence differs".to_owned());
                }
                return Ok(());
            }
        }
    }
}

fn lite_parameters_and_path(watches: &[WireMessage]) -> Result<(LinkParameters, AuthPath), String> {
    let parameters = link_reply(watches)?;
    let negotiation = watches
        .iter()
        .find(|entry| entry.command == 0x33)
        .ok_or("the fixture has no security-negotiation reply")?;
    let negotiation = security::parse_negotiation_response(&negotiation.payload)
        .map_err(|error| format!("negotiation reply: {error}"))?;
    let support_type = parameters
        .device_support_type
        .ok_or("the link reply has no support type")?;
    let path = select(support_type, Some(negotiation.negotiated_auth_type))
        .map_err(|error| error.to_string())?;
    Ok((parameters, path))
}

fn run_lite(case: &Case) -> Result<(), String> {
    let (clients, watches) = client_and_watch(case);
    if case.expected.get("error").is_some() && case.input.get("randomCalls").is_none() {
        // The unknown-support-type case stops at path selection, before any auth message.
        let parameters = link_reply(&watches)?;
        let support_type = parameters.device_support_type.expect("support type");
        return match select(support_type, None) {
            Ok(path) => Err(format!("expected a path error, got {path:?}")),
            Err(error) => check_error(case, error.kind(), error.to_string()),
        };
    }
    let (parameters, path) = lite_parameters_and_path(&watches)?;
    if path != AuthPath::HiChainLite {
        return Err(format!("expected the HiChain Lite path, got {path:?}"));
    }
    let (serial, address) = identity(case);
    let device_address = case.str_in("deviceAddress");
    let random = random_for(case);
    let mut flow = LiteFlow::new(
        &parameters,
        parameters.authentication_algorithm,
        Some(&client_nonce(case)),
        intent(case),
        None,
        &serial,
        &address,
        device_address,
        &random,
    )
    .map_err(|error| format!("lite flow construction failed: {error}"))?;

    let expected_clients = auth_messages(&clients);
    let expected_watches = auth_messages(&watches);
    let mut events = Vec::new();
    let mut client_index = 0_usize;
    let mut watch_index = 0_usize;
    let mut progress = flow.start();
    loop {
        match progress {
            LiteProgress::Send {
                message,
                events: step_events,
            } => {
                events.extend(step_events);
                let client = expected_clients
                    .get(client_index)
                    .ok_or("the lite flow sent more requests than the transcript")?;
                assert_message(
                    "lite request",
                    client,
                    message.service,
                    message.command,
                    &message.payload,
                );
                client_index += 1;
                let watch = expected_watches
                    .get(watch_index)
                    .ok_or("the transcript has no reply for this request")?;
                watch_index += 1;
                progress = flow
                    .receive(&watch.payload)
                    .map_err(|error| format!("lite receive failed: {error}"))?;
            }
            LiteProgress::Complete(authenticated) => {
                if client_index != expected_clients.len() || watch_index != expected_watches.len() {
                    return Err("the lite flow did not consume the whole transcript".to_owned());
                }
                check_connection(
                    case,
                    authenticated.session_key.as_bytes(),
                    authenticated.encryption_counter,
                    AuthPath::HiChainLite,
                    &parameters,
                )?;
                check_events(case, &events)?;
                if case.expected["bondedCredentialHex"].as_str()
                    != Some(hex::encode(authenticated.session_key.as_bytes()).as_str())
                {
                    return Err("the bonded credential differs from the session key".to_owned());
                }
                let commands: Vec<u64> = expected_clients
                    .iter()
                    .map(|entry| u64::from(entry.command))
                    .collect();
                let expected_commands: Vec<u64> = case
                    .json_out("receivedCommands")
                    .as_array()
                    .expect("receivedCommands")
                    .iter()
                    .map(|value| value.as_u64().expect("command"))
                    .filter(|command| AUTH_COMMANDS.contains(&(*command as u8)))
                    .collect();
                if commands != expected_commands {
                    return Err("authentication command sequence differs".to_owned());
                }
                return Ok(());
            }
        }
    }
}

#[test]
fn legacy_fixture_cases_replay() {
    huabridge_test_fixtures::load("auth", "legacy").assert_all(run_legacy);
}

#[test]
fn hichain_lite_fixture_cases_replay() {
    huabridge_test_fixtures::load("auth", "hichain-lite").assert_all(run_lite);
}

#[test]
fn legacy_and_lite_flows_are_send() {
    fn assert_send<T: Send>() {}
    assert_send::<LegacyFlow<'static>>();
    assert_send::<LiteFlow<'static>>();
}

#[test]
fn lite_and_legacy_flows_require_stored_credentials() {
    let payload = hex::decode(
        "010102020200f4030200140402000005120001000102030405060708090a0b0c0d0e0f0701020801000901000c0100",
    )
    .expect("hex");
    let parameters = link::parse_typed(&payload).expect("link parameters");
    let random = ScriptedRandom::new(Vec::<Vec<u8>>::new());
    assert_eq!(
        LiteFlow::new(
            &parameters,
            0,
            Some(&[0x22; 16]),
            PairingIntent::Reconnect,
            None,
            b"A1B2C3",
            b"FF:FF:FF:A1:B2:C3",
            "11:22:33:44:55:66",
            &random,
        )
        .map(|_| ())
        .map_err(|error| error.kind()),
        Err("missingSecretKey")
    );
    let legacy_parameters = link::parse_typed(
        &hex::decode(
            "010102020200f4030200140402000005120001000102030405060708090a0b0c0d0e0f0701000801000901000c0100",
        )
        .expect("hex"),
    )
    .expect("link parameters");
    assert_eq!(
        LegacyFlow::new(
            &legacy_parameters,
            0,
            Some(&[0x22; 16]),
            PairingIntent::ResumeBind,
            None,
            LegacyBondPolicy::NotRequired,
            b"102030",
            b"FF:FF:FF:10:20:30",
            "AA:BB:CC:DD:EE:FF",
            &random,
        )
        .map(|_| ())
        .map_err(|error| error.kind()),
        Err("pendingCredentialExists")
    );
}

#[test]
fn legacy_rejects_a_bond_reply_before_the_challenge() {
    let suite = huabridge_test_fixtures::load("auth", "legacy");
    let case = &suite.cases[0];
    let (_, watches) = client_and_watch(case);
    let parameters = link_reply(&watches).expect("link reply");
    let (serial, address) = identity(case);
    let random = random_for(case);
    let mut flow = LegacyFlow::new(
        &parameters,
        parameters.authentication_algorithm,
        Some(&client_nonce(case)),
        PairingIntent::FirstBind,
        None,
        LegacyBondPolicy::Required,
        &serial,
        &address,
        case.str_in("deviceAddress"),
        &random,
    )
    .expect("flow");
    let _ = flow.start();
    let bond_params = hex::decode("010100090400000007").expect("hex");
    let error = flow
        .receive(&bond_params)
        .expect_err("a bond reply cannot verify the auth challenge");
    assert_eq!(error.kind(), "malformedResponse");
}

#[test]
fn lite_rejects_a_bond_reply_while_awaiting_the_pin() {
    let suite = huabridge_test_fixtures::load("auth", "hichain-lite");
    let case = &suite.cases[0];
    let (_, watches) = client_and_watch(case);
    let (parameters, path) = lite_parameters_and_path(&watches).expect("path");
    assert_eq!(path, AuthPath::HiChainLite);
    let (serial, address) = identity(case);
    let random = random_for(case);
    let mut flow = LiteFlow::new(
        &parameters,
        parameters.authentication_algorithm,
        Some(&client_nonce(case)),
        PairingIntent::FirstBind,
        None,
        &serial,
        &address,
        case.str_in("deviceAddress"),
        &random,
    )
    .expect("flow");
    let _ = flow.start();
    let bond_params = hex::decode("010100090400000007").expect("hex");
    let error = flow
        .receive(&bond_params)
        .expect_err("a bond reply is not a PIN reply");
    assert_eq!(error.kind(), "malformedPacket");
}

#[test]
fn lite_pin_failure_is_a_typed_error() {
    let payload = hex::decode(
        "010102020200f4030200140402000005120001000102030405060708090a0b0c0d0e0f0701020801000901000c0100",
    )
    .expect("hex");
    let parameters = link::parse_typed(&payload).expect("link parameters");
    let random = ScriptedRandom::new([vec![0x01_u8; 16], vec![0x02_u8; 16]]);
    let mut flow = LiteFlow::new(
        &parameters,
        0,
        Some(&[0x22; 16]),
        PairingIntent::FirstBind,
        None,
        b"A1B2C3",
        b"FF:FF:FF:A1:B2:C3",
        "11:22:33:44:55:66",
        &random,
    )
    .expect("flow");
    match flow.start() {
        LiteProgress::Send { message, events } => {
            assert_eq!(message.command, 0x2c);
            assert_eq!(events.len(), 1);
        }
        LiteProgress::Complete(_) => panic!("the flow must not finish without a reply"),
    }
    // A malformed PIN reply keeps the typed exchange error.
    let error = flow
        .receive(&[0x01, 0x01, 0xff])
        .expect_err("a malformed PIN reply must fail");
    assert_eq!(error.kind(), "malformedPacket");
}
