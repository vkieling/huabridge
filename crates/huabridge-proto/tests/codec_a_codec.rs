//! Fixture tests for the lane-A codecs: link parameters, security negotiation, DeviceStatus,
//! capability discovery, the account command, DeviceConfig reads and the `0x7f` result tag.
//!
//! Every case is loaded from `fixtures/codec/*.json` through the `huabridge-test-fixtures` crate.

use std::collections::{BTreeMap, BTreeSet};

use huabridge_proto::FrameDecoder;
use huabridge_proto::codec::{account, capabilities, device, encoding, link, security};
use huabridge_proto::error::ProtoError;
use huabridge_proto::tlv::Tlv;
use huabridge_test_fixtures::{Case, load};
use proptest::prelude::*;
use serde_json::{Map, Value, json};

// ---------------------------------------------------------------------------------------------
// Shared assertions.
// ---------------------------------------------------------------------------------------------

fn eq<T: PartialEq + std::fmt::Debug>(actual: T, expected: T, what: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!("{what}: expected {expected:?}, got {actual:?}"))
    }
}

fn eq_text(actual: impl AsRef<str>, expected: &str, what: &str) -> Result<(), String> {
    if actual.as_ref() == expected {
        Ok(())
    } else {
        Err(format!(
            "{what}: expected {expected:?}, got {:?}",
            actual.as_ref()
        ))
    }
}

fn eq_json(actual: &Value, expected: &Value, what: &str) -> Result<(), String> {
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "{what}:\n  expected {}\n  actual   {}",
            serde_json::to_string(expected).unwrap_or_default(),
            serde_json::to_string(actual).unwrap_or_default()
        ))
    }
}

fn expected_error<'a>(case: &'a Case, key: &str) -> Result<(&'a str, &'a str), String> {
    let error = case
        .expected
        .get(key)
        .ok_or_else(|| format!("{key} is missing"))?;
    let kind = error
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key}.kind is missing"))?;
    let description = error
        .get("description")
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{key}.description is missing"))?;
    Ok((kind, description))
}

/// The Rust error text starts with a lowercase crate name; the Swift one starts the sentence with
/// a capital. Compare everything after `packet: ` so the stable detail is still asserted.
fn details_match(actual: &str, expected: &str) -> bool {
    fn detail(text: &str) -> &str {
        text.split_once("packet: ")
            .map_or(text, |(_, detail)| detail)
    }
    detail(actual) == detail(expected)
}

fn numbers(value: &Value) -> Result<Vec<u64>, String> {
    value
        .as_array()
        .ok_or_else(|| "expected an array".to_owned())?
        .iter()
        .map(|item| {
            item.as_u64()
                .ok_or_else(|| "array element is not an unsigned integer".to_owned())
        })
        .collect()
}

fn parse_needed(payload: &[u8]) -> Result<Tlv, String> {
    Tlv::parse(payload).map_err(|error| error.to_string())
}

fn fields_json(payload: &[u8]) -> Result<Value, String> {
    let tlv = parse_needed(payload)?;
    Ok(Value::Array(
        tlv.fields()
            .iter()
            .map(|field| json!({"tag": field.tag, "valueHex": hex::encode(&field.value)}))
            .collect(),
    ))
}

// ---------------------------------------------------------------------------------------------
// codec.link-params
// ---------------------------------------------------------------------------------------------

#[test]
fn link_parameters_fixtures() {
    let suite = load("codec", "link-params");
    suite.assert_all(link_case);
}

fn link_case(case: &Case) -> Result<(), String> {
    if case.input.get("service").is_some() {
        let frame = link::request();
        eq_text(
            hex::encode(&frame),
            case.str_out("payloadHex"),
            "request frame",
        )?;
        let mut decoder = FrameDecoder::default();
        let messages = decoder.push(&frame).map_err(|error| error.to_string())?;
        eq(messages.len(), 1, "one request frame")?;
        eq(
            u64::from(messages[0].service),
            case.u64_in("service"),
            "service",
        )?;
        eq(
            u64::from(messages[0].command),
            case.u64_in("command"),
            "command",
        )?;
        return Ok(());
    }

    let payload = case.hex_in("payloadHex");

    if case.expected.get("parse").is_some() {
        let summary = link::parse(&payload).map_err(|error| error.to_string())?;
        let actual = serde_json::to_value(&summary).map_err(|error| error.to_string())?;
        eq_json(&actual, case.json_out("parse"), "parse")?;
    } else {
        let (kind, description) = expected_error(case, "parseError")?;
        match link::parse(&payload) {
            Ok(_) => return Err("parse unexpectedly succeeded".to_owned()),
            Err(error) => {
                eq(proto_kind(&error), kind, "parse error kind")?;
                if !details_match(&error.to_string(), description) {
                    return Err(format!(
                        "parse error description: expected {description:?}, got {:?}",
                        error.to_string()
                    ));
                }
            }
        }
    }

    if case.expected.get("typed").is_some() {
        let parameters = link::parse_typed(&payload).map_err(|error| error.to_string())?;
        eq_json(&typed_json(&parameters), case.json_out("typed"), "typed")?;
    } else {
        let (kind, description) = expected_error(case, "typedError")?;
        match link::parse_typed(&payload) {
            Ok(_) => return Err("typed parse unexpectedly succeeded".to_owned()),
            Err(error) => {
                eq(proto_kind(&error), kind, "typed error kind")?;
                if !details_match(&error.to_string(), description) {
                    return Err(format!(
                        "typed error description: expected {description:?}, got {:?}",
                        error.to_string()
                    ));
                }
            }
        }
    }
    Ok(())
}

fn typed_json(parameters: &link::LinkParameters) -> Value {
    let mut object = Map::new();
    object.insert(
        "authVersion".to_owned(),
        json!(parameters.authentication_version),
    );
    object.insert(
        "serverNonceHex".to_owned(),
        json!(hex::encode(parameters.server_nonce)),
    );
    if let Some(value) = parameters.protocol_version {
        object.insert("protocolVersion".to_owned(), json!(value));
    }
    if let Some(value) = parameters.slice_size {
        object.insert("sliceSize".to_owned(), json!(value));
    }
    if let Some(value) = parameters.mtu {
        object.insert("mtu".to_owned(), json!(value));
    }
    if let Some(value) = parameters.interval {
        object.insert("interval".to_owned(), json!(value));
    }
    if let Some(value) = parameters.device_support_type {
        object.insert("deviceSupportType".to_owned(), json!(value));
    }
    object.insert(
        "authenticationAlgorithm".to_owned(),
        json!(parameters.authentication_algorithm),
    );
    if let Some(value) = parameters.bond_state {
        object.insert("bondState".to_owned(), json!(value));
    }
    object.insert(
        "encryptionMethod".to_owned(),
        json!(parameters.encryption_method),
    );
    Value::Object(object)
}

fn proto_kind(error: &ProtoError) -> &'static str {
    match error {
        ProtoError::Malformed(_) => "malformed",
        ProtoError::Unsupported(_) => "unsupported",
        ProtoError::Checksum { .. } => "checksum",
        ProtoError::Unimplemented(_) => "unimplemented",
    }
}

// ---------------------------------------------------------------------------------------------
// codec.security-negotiation
// ---------------------------------------------------------------------------------------------

#[test]
fn security_negotiation_fixtures() {
    let suite = load("codec", "security-negotiation");
    suite.assert_all(security_case);
}

fn security_case(case: &Case) -> Result<(), String> {
    if case.input.get("authMode").is_some() {
        let encryption = match case.u64_in("encryptionMethod") {
            0 => None,
            1 => Some(0x01),
            other => return Err(format!("unexpected encryptionMethod {other}")),
        };
        let payload = security::negotiation_request_payload(
            u8::try_from(case.u64_in("authMode")).map_err(|_| "authMode out of range")?,
            &case.hex_in("deviceUUIDHex"),
            case.str_in("phoneModel"),
            encryption,
        );
        eq_text(hex::encode(&payload), case.str_out("payloadHex"), "payload")?;
        eq_json(&fields_json(&payload)?, case.json_out("fields"), "fields")?;
        return Ok(());
    }

    if case.input.get("payloadHex").is_some() {
        let payload = case.hex_in("payloadHex");
        if case.expected.get("error").is_some() {
            let (kind, description) = expected_error(case, "error")?;
            return match security::parse_negotiation_response(&payload) {
                Ok(_) => Err("parse unexpectedly succeeded".to_owned()),
                Err(error) => {
                    eq(security_kind(&error), kind, "error kind")?;
                    eq_text(error.to_string(), description, "description")
                }
            };
        }
        let result =
            security::parse_negotiation_response(&payload).map_err(|error| error.to_string())?;
        eq(
            i64::from(result.negotiated_auth_type),
            case.json_out("negotiatedAuthType")
                .as_i64()
                .ok_or_else(|| "negotiatedAuthType is not an integer".to_owned())?,
            "negotiatedAuthType",
        )?;
        if case.expected.get("responseNonceHex").is_some() {
            let nonce = result
                .response_nonce()
                .ok_or_else(|| "expected a response nonce".to_owned())?;
            eq_text(
                hex::encode(nonce),
                case.str_out("responseNonceHex"),
                "nonce",
            )?;
        } else {
            eq(result.response_nonce().is_none(), true, "no response nonce")?;
        }
        let debug = format!("{result:?}");
        if let Some(nonce) = result.response_nonce()
            && !nonce.is_empty()
            && debug.contains(&hex::encode(nonce))
        {
            return Err("Debug exposed the response nonce".to_owned());
        }
        return Ok(());
    }

    let negotiated = match case
        .json_in("negotiatedAuthType")
        .as_i64()
        .ok_or_else(|| "negotiatedAuthType is not an integer".to_owned())?
    {
        value if value < 0 => None,
        value => Some(i32::try_from(value).map_err(|_| "negotiatedAuthType out of range")?),
    };
    let support_type =
        u8::try_from(case.u64_in("deviceSupportType")).map_err(|_| "support type out of range")?;
    let result = security::select_authentication_path(support_type, negotiated);
    if case.expected.get("path").is_some() {
        let path = result.map_err(|error| error.to_string())?;
        eq_text(path.as_str(), case.str_out("path"), "path")
    } else {
        let (kind, description) = expected_error(case, "error")?;
        match result {
            Ok(path) => Err(format!(
                "selection unexpectedly succeeded: {}",
                path.as_str()
            )),
            Err(error) => {
                eq(security_kind(&error), kind, "error kind")?;
                eq_text(error.to_string(), description, "description")
            }
        }
    }
}

fn security_kind(error: &security::SecurityError) -> &'static str {
    match error {
        security::SecurityError::Protocol(_) => "malformed",
        security::SecurityError::MalformedResponse(_) => "malformedResponse",
        security::SecurityError::MalformedPacket(_) => "malformedPacket",
        security::SecurityError::AmbiguousDeviceStatus(_) => "ambiguousDeviceStatus",
        security::SecurityError::UnsupportedMode(_) => "unsupportedMode",
        security::SecurityError::UnsupportedNegotiatedType(_) => "unsupportedNegotiatedType",
    }
}

// ---------------------------------------------------------------------------------------------
// codec.device-status
// ---------------------------------------------------------------------------------------------

#[test]
fn device_status_fixtures() {
    let suite = load("codec", "device-status");
    suite.assert_all(device_status_case);
}

fn device_status_case(case: &Case) -> Result<(), String> {
    let payload = case.hex_in("payloadHex");
    if case.expected.get("error").is_some() {
        let (kind, description) = expected_error(case, "error")?;
        return match security::parse_device_status(&payload) {
            Ok(_) => Err("parse unexpectedly succeeded".to_owned()),
            Err(error) => {
                eq(security_kind(&error), kind, "error kind")?;
                eq_text(error.to_string(), description, "description")
            }
        };
    }
    let assessment = security::parse_device_status(&payload).map_err(|error| error.to_string())?;
    eq_text(case.str_out("status"), assessment_str(assessment), "status")?;
    if case.expected.get("value").is_some() {
        eq(
            case.u64_out("value"),
            u64::from(assessment.value().unwrap_or(0)),
            "value",
        )?;
    }
    Ok(())
}

fn assessment_str(assessment: security::DeviceStatusAssessment) -> &'static str {
    match assessment {
        security::DeviceStatusAssessment::NotReported => "notReported",
        security::DeviceStatusAssessment::Reported(_) => "reported",
    }
}

// ---------------------------------------------------------------------------------------------
// codec.capabilities
// ---------------------------------------------------------------------------------------------

#[test]
fn capabilities_fixtures() {
    let suite = load("codec", "capabilities");
    suite.assert_all(capabilities_case);
}

fn capabilities_case(case: &Case) -> Result<(), String> {
    match case.name.as_str() {
        "supported-services-request" => {
            let payload = capabilities::supported_services_request_payload();
            eq_text(hex::encode(&payload), case.str_out("payloadHex"), "payload")?;
            eq(
                capabilities::KNOWN_SERVICES.len() as u64,
                case.u64_out("knownServiceCount"),
                "known service count",
            )
        }
        "supported-services-observed-27" => {
            let payload = case.hex_in("payloadHex");
            let services = capabilities::parse_supported_services(&payload)
                .map_err(|error| error.to_string())?;
            eq_json(
                &json!(services.iter().copied().collect::<Vec<_>>()),
                case.json_out("services"),
                "services",
            )?;
            eq(
                services.len() as u64,
                case.u64_out("count"),
                "service count",
            )?;
            let observed = numbers(case.json_out("observedIds"))?;
            eq(
                services
                    .iter()
                    .filter(|service| **service != 0x01)
                    .map(|service| u64::from(*service))
                    .collect::<Vec<_>>(),
                observed,
                "observed ids",
            )
        }
        "supported-services-rejects-short-bitmap"
        | "supported-services-rejects-non-binary-bitmap" => {
            let payload = case.hex_in("payloadHex");
            let (kind, description) = expected_error(case, "error")?;
            match capabilities::parse_supported_services(&payload) {
                Ok(_) => Err("parse unexpectedly succeeded".to_owned()),
                Err(error) => {
                    eq(capability_kind(&error), kind, "error kind")?;
                    eq_text(error.to_string(), description, "description")
                }
            }
        }
        "supported-commands-request-01-and-1a" => {
            let services: Vec<u8> = numbers(case.json_in("services"))?
                .into_iter()
                .map(|service| u8::try_from(service).map_err(|_| "service out of range"))
                .collect::<Result<_, _>>()?;
            let payload = capabilities::supported_commands_request_payload(&services)
                .map_err(|error| error.to_string())?;
            eq_text(hex::encode(&payload), case.str_out("payloadHex"), "payload")
        }
        "supported-commands-response-01-and-1a" => {
            let payload = case.hex_in("payloadHex");
            let requested = numbers(case.json_in("requestedServices"))?
                .into_iter()
                .map(|service| u8::try_from(service).map_err(|_| "service out of range"))
                .collect::<Result<Vec<_>, _>>()?;
            let commands = capabilities::parse_supported_commands(&payload, &requested, true)
                .map_err(|error| error.to_string())?;
            eq_json(
                &commands_json(&commands),
                case.json_out("commandsByService"),
                "commandsByService",
            )?;
            let expected_ids = case
                .json_out("commandIdsByService")
                .as_object()
                .ok_or_else(|| "commandIdsByService is not an object".to_owned())?;
            for (service, ids) in expected_ids {
                let service = service
                    .parse::<u8>()
                    .map_err(|_| "service key is not decimal".to_owned())?;
                let expected = numbers(ids)?;
                let actual: Vec<u64> = capabilities::known_commands(service)
                    .ok_or_else(|| format!("no command table for 0x{service:02x}"))?
                    .iter()
                    .map(|command| u64::from(*command))
                    .collect();
                eq(
                    actual,
                    expected,
                    &format!("command ids for 0x{service:02x}"),
                )?;
            }
            Ok(())
        }
        "supported-commands-rejects-missing-requested-service"
        | "supported-commands-rejects-short-bitmap" => {
            let payload = case.hex_in("payloadHex");
            let requested = numbers(case.json_in("requestedServices"))?
                .into_iter()
                .map(|service| u8::try_from(service).map_err(|_| "service out of range"))
                .collect::<Result<Vec<_>, _>>()?;
            let (kind, description) = expected_error(case, "error")?;
            match capabilities::parse_supported_commands(&payload, &requested, true) {
                Ok(_) => Err("parse unexpectedly succeeded".to_owned()),
                Err(error) => {
                    eq(capability_kind(&error), kind, "error kind")?;
                    eq_text(error.to_string(), description, "description")
                }
            }
        }
        "expanded-capabilities-request" => {
            let payload = capabilities::expanded_capabilities_request_payload();
            eq_text(hex::encode(&payload), case.str_out("payloadHex"), "payload")
        }
        "expanded-capabilities-bits" => {
            let payload = case.hex_in("payloadHex");
            let bits = capabilities::parse_expanded_capabilities(&payload)
                .map_err(|error| error.to_string())?;
            eq_json(
                &json!(bits.iter().copied().collect::<Vec<_>>()),
                case.json_out("ids"),
                "ids",
            )?;
            eq(bits.len() as u64, case.u64_out("count"), "bit count")
        }
        "expanded-capabilities-rejects-empty" => {
            let payload = case.hex_in("payloadHex");
            let (kind, description) = expected_error(case, "error")?;
            match capabilities::parse_expanded_capabilities(&payload) {
                Ok(_) => Err("parse unexpectedly succeeded".to_owned()),
                Err(error) => {
                    eq(capability_kind(&error), kind, "error kind")?;
                    eq_text(error.to_string(), description, "description")
                }
            }
        }
        "discover-observed-fit4-subset" => {
            let discovered = capabilities::discover(
                &case.hex_in("servicePayloadHex"),
                &case.hex_in("commandPayloadHex"),
                Some(&case.hex_in("expandedPayloadHex")),
            )
            .map_err(|error| error.to_string())?;
            eq(
                discovered.supports_expanded_capabilities,
                case.bool_out("supportsExpandedCapabilities"),
                "supportsExpandedCapabilities",
            )?;
            let caps = &discovered.capabilities;
            eq(
                caps.supports_same_account_pairing(),
                case.bool_out("supportsSameAccountPairing"),
                "supportsSameAccountPairing",
            )?;
            eq(
                caps.supports_diff_account_pairing_optimization(),
                case.bool_out("supportsDiffAccountPairingOptimization"),
                "supportsDiffAccountPairingOptimization",
            )?;
            eq(
                caps.supports_account_judgment(),
                case.bool_out("supportsAccountJudgment"),
                "supportsAccountJudgment",
            )?;
            eq(
                caps.supports_account_switch(),
                case.bool_out("supportsAccountSwitch"),
                "supportsAccountSwitch",
            )?;
            eq_json(
                &json!(caps.supported_services.iter().copied().collect::<Vec<_>>()),
                case.json_out("services"),
                "services",
            )?;
            eq_json(
                &commands_json(&caps.supported_commands_by_service),
                case.json_out("commandsByService"),
                "commandsByService",
            )?;
            eq_json(
                &json!(
                    caps.expanded_capability_ids
                        .iter()
                        .copied()
                        .collect::<Vec<_>>()
                ),
                case.json_out("expandedIds"),
                "expandedIds",
            )
        }
        "discover-rejects-unadvertised-account-service" => {
            let expanded = case.hex_in("expandedPayloadHex");
            let (kind, description) = expected_error(case, "error")?;
            let expanded = if expanded.is_empty() {
                None
            } else {
                Some(expanded.as_slice())
            };
            match capabilities::discover(
                &case.hex_in("servicePayloadHex"),
                &case.hex_in("commandPayloadHex"),
                expanded,
            ) {
                Ok(_) => Err("discover unexpectedly succeeded".to_owned()),
                Err(error) => {
                    eq(capability_kind(&error), kind, "error kind")?;
                    eq_text(error.to_string(), description, "description")
                }
            }
        }
        other => Err(format!("unhandled capability fixture {other}")),
    }
}

fn capability_kind(error: &capabilities::CapabilityError) -> &'static str {
    match error {
        capabilities::CapabilityError::Protocol(_) => "malformed",
        capabilities::CapabilityError::MissingServiceList => "missingServiceList",
        capabilities::CapabilityError::MalformedServiceList => "malformedServiceList",
        capabilities::CapabilityError::ServiceNotAdvertised(_) => "serviceNotAdvertised",
        capabilities::CapabilityError::MalformedCommandList(_) => "malformedCommandList",
        capabilities::CapabilityError::CommandListMissingService(_) => "commandListMissingService",
        capabilities::CapabilityError::ExpandedCapabilitiesUnavailable => {
            "expandedCapabilitiesUnavailable"
        }
        capabilities::CapabilityError::MalformedExpandedCapabilities => {
            "malformedExpandedCapabilities"
        }
    }
}

fn commands_json(commands: &BTreeMap<u8, BTreeSet<u8>>) -> Value {
    Value::Object(
        commands
            .iter()
            .map(|(service, set)| {
                (
                    service.to_string(),
                    json!(set.iter().copied().collect::<Vec<_>>()),
                )
            })
            .collect(),
    )
}

// ---------------------------------------------------------------------------------------------
// codec.account
// ---------------------------------------------------------------------------------------------

#[test]
fn account_fixtures() {
    let suite = load("codec", "account");
    suite.assert_all(account_case);
}

fn account_case(case: &Case) -> Result<(), String> {
    if case.expected.get("assessment").is_some() {
        let assessment = account::assess_response(&case.hex_in("payloadHex"))
            .map_err(|error| error.to_string())?;
        return eq(
            assessment.as_str(),
            case.str_out("assessment"),
            "assessment",
        );
    }

    let optimized = case.bool_in("supportsDiffAccountPairingOptimization");
    let expanded: BTreeSet<u16> = if optimized {
        BTreeSet::from([account::DIFF_ACCOUNT_PAIRING_OPTIMIZATION_BIT])
    } else {
        BTreeSet::new()
    };
    let switch_commands: &[u8] = if case.name == "request-rejects-missing-account-switch-command" {
        &[0x05]
    } else {
        &[0x05, 0x06]
    };
    let capabilities = capabilities::Capabilities::new(
        [account::SERVICE],
        [(account::SERVICE, switch_commands.to_vec())],
        expanded,
    );

    if case.expected.get("error").is_some() {
        let (kind, description) = expected_error(case, "error")?;
        return match account::request_payload(case.str_in("accountID"), &capabilities) {
            Ok(_) => Err("request unexpectedly succeeded".to_owned()),
            Err(error) => {
                eq(account_kind(&error), kind, "error kind")?;
                eq_text(error.to_string(), description, "description")
            }
        };
    }

    let payload = account::request_payload(case.str_in("accountID"), &capabilities)
        .map_err(|error| error.to_string())?;
    eq_text(hex::encode(&payload), case.str_out("payloadHex"), "payload")?;
    if let Some(account_id_hex) = case.expected.get("accountIDHex") {
        eq(
            hex::encode(case.str_in("accountID")),
            account_id_hex
                .as_str()
                .ok_or_else(|| "accountIDHex is not a string".to_owned())?
                .to_owned(),
            "account id",
        )?;
    }
    if case.expected.get("fields").is_some() {
        eq_json(&fields_json(&payload)?, case.json_out("fields"), "fields")?;
    }
    Ok(())
}

fn account_kind(error: &account::AccountCommandError) -> &'static str {
    match error {
        account::AccountCommandError::InvalidAccountId => "invalidAccountID",
        account::AccountCommandError::UnsupportedCapabilities => "unsupportedCapabilities",
    }
}

// ---------------------------------------------------------------------------------------------
// codec.device-info
// ---------------------------------------------------------------------------------------------

#[test]
fn device_info_fixtures() {
    let suite = load("codec", "device-info");
    suite.assert_all(device_case);
}

fn device_case(case: &Case) -> Result<(), String> {
    let responses = case
        .json_in("responses")
        .as_object()
        .ok_or_else(|| "responses is not an object".to_owned())?
        .iter()
        .map(|(key, value)| {
            let text = value
                .as_str()
                .ok_or_else(|| format!("responses.{key} is not a hex string"))?;
            let bytes = hex::decode(text).map_err(|error| error.to_string())?;
            Ok((key.clone(), bytes))
        })
        .collect::<Result<BTreeMap<_, _>, String>>()?;

    if case.name == "read-all-supported-device-config" {
        let capabilities = capabilities::Capabilities::new(
            [device::SERVICE],
            [(
                device::SERVICE,
                [
                    device::PRODUCT_INFORMATION_COMMAND,
                    device::BATTERY_COMMAND,
                    device::SETTING_RELATED_COMMAND,
                    device::WEAR_STATUS_COMMAND,
                    device::CONNECT_STATUS_COMMAND,
                ],
            )],
            BTreeSet::new(),
        );
        let mut output = Map::new();
        let mut channel_closed = false;
        for (key, command) in [
            ("productInformation", device::PRODUCT_INFORMATION_COMMAND),
            ("battery", device::BATTERY_COMMAND),
            ("settingRelated", device::SETTING_RELATED_COMMAND),
            ("wearStatus", device::WEAR_STATUS_COMMAND),
            ("connectStatus", device::CONNECT_STATUS_COMMAND),
        ] {
            if !capabilities.supports_command(device::SERVICE, command) {
                continue;
            }
            if channel_closed {
                output.insert(
                    format!("{key}Error"),
                    json!("The Huawei transport is closed."),
                );
                continue;
            }
            match responses.get(&format!("{}/{}", device::SERVICE, command)) {
                Some(payload) => {
                    output.insert(key.to_owned(), parse_device_reply(command, payload)?);
                }
                None => {
                    // The command session closes the transport on its first timeout.
                    channel_closed = true;
                    output.insert(
                        format!("{key}Error"),
                        json!("Timed out waiting for a Huawei response."),
                    );
                }
            }
        }
        return eq_json(&Value::Object(output), case.json_out("output"), "output");
    }

    let command = if case.name.contains("battery") {
        device::BATTERY_COMMAND
    } else if case.name.contains("setting") {
        device::SETTING_RELATED_COMMAND
    } else if case.name.contains("wear") {
        device::WEAR_STATUS_COMMAND
    } else if case.name.contains("connect") {
        device::CONNECT_STATUS_COMMAND
    } else {
        device::PRODUCT_INFORMATION_COMMAND
    };

    match responses.get(&format!("{}/{}", device::SERVICE, command)) {
        Some(payload) => {
            let actual = parse_device_reply(command, payload)?;
            eq_json(&actual, case.json_out("output"), "output")
        }
        None => {
            let (kind, description) = expected_error(case, "error")?;
            eq_text(kind, "timeout", "error kind")?;
            eq_text(
                description,
                "Timed out waiting for a Huawei response.",
                "error description",
            )
        }
    }
}

fn parse_device_reply(command: u8, payload: &[u8]) -> Result<Value, String> {
    let value = match command {
        device::PRODUCT_INFORMATION_COMMAND => serde_json::to_value(
            device::parse_product_information(payload).map_err(|error| error.to_string())?,
        ),
        device::BATTERY_COMMAND => {
            serde_json::to_value(device::parse_battery(payload).map_err(|error| error.to_string())?)
        }
        device::SETTING_RELATED_COMMAND => serde_json::to_value(
            device::parse_setting_related(payload).map_err(|error| error.to_string())?,
        ),
        device::WEAR_STATUS_COMMAND => serde_json::to_value(
            device::parse_wear_status(payload).map_err(|error| error.to_string())?,
        ),
        device::CONNECT_STATUS_COMMAND => serde_json::to_value(
            device::parse_connect_status(payload).map_err(|error| error.to_string())?,
        ),
        other => return Err(format!("no device parser for command 0x{other:02x}")),
    };
    value.map_err(|error| error.to_string())
}

// ---------------------------------------------------------------------------------------------
// codec.error-7f
// ---------------------------------------------------------------------------------------------

#[test]
fn error_7f_fixtures() {
    let suite = load("codec", "error-7f");
    suite.assert_all(error_7f_case);
}

fn error_7f_case(case: &Case) -> Result<(), String> {
    if case.input.get("payloadHex").is_some() {
        let payload = case.hex_in("payloadHex");
        let tlv = parse_needed(&payload)?;
        let request = case.str_in("request");
        let result = encoding::check_error(&tlv, request);
        eq(case.bool_out("threw"), result.is_err(), "threw")?;
        if let Err(error) = result {
            let (kind, description) = expected_error(case, "error")?;
            let code = match &error {
                encoding::EncodingError::Watch { code, .. } => code.code(),
            };
            eq(u64::from(code), case.u64_out("code"), "watch error code")?;
            eq_text(kind, &format!("watchError({code})"), "error kind")?;
            eq_text(error.to_string(), description, "description")?;
            eq_text(request, case.str_out("request"), "request label")?;
        }
        return Ok(());
    }

    // The last two cases belong to `HuaweiWorkoutReader.count`. Assert the documented
    // `0x7f` contract they depend on: a count container, or the wide-window code as "no workouts".
    let responses = case
        .json_in("responses")
        .as_object()
        .ok_or_else(|| "responses is not an object".to_owned())?;
    let payload_hex = responses
        .get("23/7")
        .and_then(Value::as_str)
        .ok_or_else(|| "responses.23/7 is missing".to_owned())?;
    let payload = hex::decode(payload_hex).map_err(|error| error.to_string())?;
    let tlv = parse_needed(&payload)?;
    let expected_count = case.u64_out("count");
    if expected_count == 0 {
        let error = match encoding::check_error(&tlv, "17/07") {
            Ok(()) => return Err("the fixture should carry a rejection code".to_owned()),
            Err(error) => error,
        };
        match error {
            encoding::EncodingError::Watch { code, .. } => eq(
                code,
                encoding::WatchError::WINDOW_TOO_WIDE,
                "wide-window code",
            ),
        }
    } else {
        let mut containers = tlv.all(0x81);
        let container = containers
            .next()
            .ok_or_else(|| "missing 0x81 container".to_owned())?;
        let inner = parse_needed(container)?;
        let count = inner
            .first(0x02)
            .and_then(encoding::int)
            .ok_or_else(|| "missing count field".to_owned())?;
        eq(count, expected_count, "count")
    }
}

// ---------------------------------------------------------------------------------------------
// Property tests: arbitrary bytes must not panic the parsers.
// ---------------------------------------------------------------------------------------------

proptest! {
    #[test]
    fn link_parsers_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..=512)) {
        let _ = link::parse(&bytes);
        let _ = link::parse_typed(&bytes);
    }

    #[test]
    fn capability_parsers_never_panic(
        bytes in prop::collection::vec(any::<u8>(), 0..=1024),
        requested in prop::collection::vec(any::<u8>(), 0..=8),
    ) {
        let _ = capabilities::parse_supported_services(&bytes);
        let _ = capabilities::parse_supported_commands(&bytes, &requested, true);
        let _ = capabilities::parse_expanded_capabilities(&bytes);
        let _ = capabilities::discover(&bytes, &bytes, Some(&bytes));
    }

    #[test]
    fn security_and_device_parsers_never_panic(bytes in prop::collection::vec(any::<u8>(), 0..=512)) {
        let _ = security::parse_negotiation_response(&bytes);
        let _ = security::parse_device_status(&bytes);
        let _ = device::parse_product_information(&bytes);
        let _ = device::parse_battery(&bytes);
        let _ = device::parse_setting_related(&bytes);
        let _ = device::parse_wear_status(&bytes);
        let _ = device::parse_connect_status(&bytes);
        let _ = account::assess_response(&bytes);
    }
}
