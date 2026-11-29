//! Capability responder against `fixtures/codec/capabilities.json`.
//!
//! The fixture mixes two kinds of cases: request payloads (in `expected.payloadHex`, produced by
//! `HuaweiCapabilityDiscovery.*RequestPayload`) and canned responses used by the client decoder
//! lane. This suite feeds every request payload to the simulator and decodes the reply with a
//! test-only decoder written from `docs/data/capabilities.md`; decoder-only cases are listed
//! explicitly so a new fixture case cannot be skipped silently.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

#[path = "s2a_common/mod.rs"]
mod common;

use std::collections::{BTreeMap, BTreeSet};

use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;
use huabridge_sim::areas::SESSION_COMMAND_LIMIT;
use huabridge_sim::areas::capabilities::CapabilitiesResponder;

use common::{
    Responder, SimDataset, assert_ok, check, containers, context, dataset, handle_single, int,
    request, tlv,
};

/// Fixture cases that are canned responses or discovery scenarios, not responder requests.
const DECODER_ONLY_CASES: [&str; 10] = [
    "supported-services-observed-27",
    "supported-services-rejects-short-bitmap",
    "supported-services-rejects-non-binary-bitmap",
    "supported-commands-response-01-and-1a",
    "supported-commands-rejects-missing-requested-service",
    "supported-commands-rejects-short-bitmap",
    "expanded-capabilities-bits",
    "expanded-capabilities-rejects-empty",
    "discover-observed-fit4-subset",
    "discover-rejects-unadvertised-account-service",
];

#[test]
fn capabilities_replies_match_the_fixture_requests_and_the_dataset() {
    let suite = huabridge_test_fixtures::load("codec", "capabilities");
    let dataset = dataset(11);

    suite.assert_all(|case| {
        let mut responder = CapabilitiesResponder::new(dataset.clone());
        let mut ctx = context(false);

        match case.name.as_str() {
            "supported-services-request" => {
                let payload = case.hex_out("payloadHex");
                let requested = requested_services(&payload);
                let reply = handle_single(&mut responder, &request(0x01, 0x02, payload), &mut ctx);
                assert_ok(&reply);
                let decoded = decode_services(&reply, &requested);
                let expected: BTreeSet<u8> = dataset.capabilities.services.clone();
                check(
                    decoded == expected,
                    "supported services differ from the dataset",
                )
            }
            "supported-commands-request-01-and-1a" => {
                let payload = case.hex_out("payloadHex");
                let requested = requested_commands(&payload);
                let reply = handle_single(&mut responder, &request(0x01, 0x03, payload), &mut ctx);
                assert_ok(&reply);

                // The observed Fit 4's own reply is the canned response case in the same fixture.
                let reason = suite
                    .cases
                    .iter()
                    .find(|other| other.name == "supported-commands-response-01-and-1a")
                    .expect("response case exists")
                    .hex_in("payloadHex");
                if reply.payload != reason {
                    return Err(format!(
                        "reply differs from the observed response: {} vs {}",
                        hex::encode(&reply.payload),
                        hex::encode(&reason)
                    ));
                }

                let decoded = decode_commands(&reply, &requested);
                let mut expected = BTreeMap::new();
                for (service, commands) in &requested {
                    let supported = dataset
                        .capabilities
                        .commands
                        .get(service)
                        .cloned()
                        .unwrap_or_default();
                    let advertised = commands
                        .iter()
                        .copied()
                        .filter(|command| supported.contains(command))
                        .collect::<BTreeSet<u8>>();
                    expected.insert(*service, advertised);
                }
                check(
                    decoded == expected,
                    "command bitmaps differ from the dataset",
                )
            }
            "expanded-capabilities-request" => {
                let payload = case.hex_out("payloadHex");
                let reply = handle_single(&mut responder, &request(0x01, 0x37, payload), &mut ctx);
                assert_ok(&reply);
                let decoded = decode_expanded(&reply);
                check(
                    decoded == dataset.capabilities.expanded,
                    "expanded bits differ from the dataset",
                )
            }
            other => check(
                DECODER_ONLY_CASES.contains(&other),
                &format!("unhandled fixture case {other}"),
            ),
        }
    });
}

#[test]
fn observed_service_and_command_sets_are_the_documented_fit4_ones() {
    let dataset = SimDataset::generate(11, common::now());
    let expected_services = BTreeSet::from([
        0x01, 0x02, 0x04, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0f, 0x14, 0x16, 0x17, 0x18, 0x19,
        0x1a, 0x1b, 0x20, 0x25, 0x27, 0x2a, 0x2b, 0x2e, 0x30, 0x32, 0x34, 0x35,
    ]);
    assert_eq!(dataset.capabilities.services, expected_services);
    assert_eq!(
        dataset.capabilities.commands[&0x1a],
        BTreeSet::from([0x05, 0x06])
    );
    assert!(dataset.capabilities.supports_command(0x01, 0x37));
    assert!(!dataset.capabilities.supports_command(0x1a, 0x03));
    assert!(dataset.capabilities.supports_command(0x1a, 0x05));
    assert!(!dataset.capabilities.services.contains(&0x03));
    assert!(!dataset.capabilities.expanded.contains(&29));
    assert!(!dataset.capabilities.expanded.contains(&106));
}

#[test]
fn unadvertised_services_are_omitted_from_the_command_reply() {
    let dataset = dataset(11);
    let mut responder = CapabilitiesResponder::new(dataset);
    let mut ctx = context(false);
    // Request 0x03 (contacts, absent) and 0x28 (documented only as a comment).
    let entries = Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x02, [0x03]),
        huabridge_proto::tlv::TlvField::new(0x03, [0x01, 0x03, 0x04]),
        huabridge_proto::tlv::TlvField::new(0x02, [0x28]),
        huabridge_proto::tlv::TlvField::new(0x03, [0x01]),
    ]);
    let payload = Tlv::encode(&[huabridge_proto::tlv::TlvField::new(0x81, entries)]);
    let reply = handle_single(&mut responder, &request(0x01, 0x03, payload), &mut ctx);
    assert_ok(&reply);
    let outer = tlv(&reply.payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1);
    assert!(
        container[0].fields().is_empty(),
        "no bitmap may be returned for an unadvertised service"
    );
}

#[test]
fn unknown_commands_are_not_handled() {
    let dataset = dataset(11);
    let mut responder = CapabilitiesResponder::new(dataset);
    let mut ctx = context(false);
    assert!(
        responder
            .handle(&request(0x01, 0x31, Vec::new()), &mut ctx)
            .is_none()
    );
    assert!(
        responder
            .handle(&request(0x07, 0x02, Vec::new()), &mut ctx)
            .is_none()
    );
}

#[test]
fn session_too_long_refuses_every_capability_command() {
    let dataset = dataset(11);
    let mut responder = CapabilitiesResponder::new(dataset);
    let mut ctx = context(false);
    ctx.commands_served = SESSION_COMMAND_LIMIT;

    for command in [0x02u8, 0x03, 0x37] {
        let reply = handle_single(
            &mut responder,
            &request(0x01, command, Vec::new()),
            &mut ctx,
        );
        assert_eq!(common::result_code(&reply), Some(0x0001_86a4));
    }
}

// Decoders written from `docs/data/capabilities.md`.

fn requested_services(payload: &[u8]) -> Vec<u8> {
    tlv(payload)
        .first(0x01)
        .expect("request carries the service ids")
        .to_vec()
}

fn requested_commands(payload: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let outer = tlv(payload);
    let mut result = Vec::new();
    for container in containers(&outer, 0x81) {
        let mut service = None;
        for field in container.fields() {
            match field.tag {
                0x02 => service = Some(field.value[0]),
                0x03 => {
                    let service = service.take().expect("service precedes its command list");
                    result.push((service, field.value.clone()));
                }
                _ => {}
            }
        }
    }
    result
}

fn decode_services(reply: &Message, requested: &[u8]) -> BTreeSet<u8> {
    let outer = tlv(&reply.payload);
    let bitmap = outer.first(0x02).expect("tag 02 bitmap");
    assert_eq!(
        bitmap.len(),
        requested.len(),
        "one flag per requested service"
    );
    // `0x01` is implicit: `HuaweiCapabilityDiscovery.parseSupportedServices` always inserts it.
    let mut services = BTreeSet::from([0x01]);
    for (&service, &flag) in requested.iter().zip(bitmap) {
        assert!(flag == 0 || flag == 1, "bitmap is binary");
        if flag == 1 {
            services.insert(service);
        }
    }
    services
}

fn decode_commands(reply: &Message, requested: &[(u8, Vec<u8>)]) -> BTreeMap<u8, BTreeSet<u8>> {
    let outer = tlv(&reply.payload);
    let replies = containers(&outer, 0x81);
    assert_eq!(replies.len(), 1, "one 0x81 container");
    let fields = replies[0].fields();
    assert_eq!(fields.len() % 2, 0, "service/bitmap pairs");
    let mut result = BTreeMap::new();
    for pair in fields.chunks(2) {
        assert_eq!(pair[0].tag, 0x02);
        assert_eq!(pair[1].tag, 0x04);
        let service = pair[0].value[0];
        let commands = requested
            .iter()
            .find(|(candidate, _)| *candidate == service)
            .map_or_else(Vec::new, |(_, commands)| commands.clone());
        let bitmap = &pair[1].value;
        assert_eq!(bitmap.len(), commands.len(), "one bit per command");
        let supported = commands
            .iter()
            .zip(bitmap)
            .filter_map(|(&command, &flag)| {
                assert!(flag == 0 || flag == 1, "bitmap is binary");
                (flag == 1).then_some(command)
            })
            .collect();
        result.insert(service, supported);
    }
    result
}

fn decode_expanded(reply: &Message) -> BTreeSet<u16> {
    let outer = tlv(&reply.payload);
    let bitmap = outer.first(0x01).expect("expanded bitmap");
    assert!(!bitmap.is_empty());
    let mut bits = BTreeSet::new();
    for (byte_index, &byte) in bitmap.iter().enumerate() {
        for bit in 0..8_u16 {
            if byte & (1 << bit) != 0 {
                bits.insert(u16::try_from(byte_index).expect("index") * 8 + bit);
            }
        }
    }
    bits
}

#[test]
fn be_int_helper_matches_wire_widths() {
    assert_eq!(int(&[0x00, 0x01, 0x86, 0xaa]), 100_010);
}
