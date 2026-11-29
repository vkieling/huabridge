//! The P2P dictionary responder against `fixtures/data/p2p.json`.
//!
//! The fixture's scripted peer (`P2PScript` in `DataFixtures.swift`) is replayed through the
//! test-only port of `HuaweiP2PReader.read` in `s2b_common`, which proves the reader semantics
//! used to judge the simulator. The simulator itself must reproduce the observed Fit 4: ping
//! `0xCA`, then `cmd 3` code `0xCF` with no data for every class, and no skin temperature because
//! bit 29 is not advertised.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "s2b_common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;
use huabridge_sim::areas::p2p::{
    ACK_CODE, COMMAND_ACK, DICTIONARY_CLASSES, EMOTION_CLASS, HRV_CLASS, P2pResponder, PING_CODE,
    SKIN_TEMPERATURE_CLASS, SLEEP_APNEA_CLASS,
};
use huabridge_sim::{Responder, SimContext};

use common::{
    Peer, ResponderPeer, be32, be64, check, context, dataset, handle_single, int, json_bool,
    json_path, json_text, json_u64, minimal_bytes, p2p_frame, p2p_read, parse_p2p, request,
};

/// Second page the fixture peer scripts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SecondPage {
    /// `cmd 3` with a data body that carries no records.
    EmptyData,
    /// `cmd 3` with no data field at all (the observed Fit 4 behaviour).
    AckWithoutData,
}

/// Port of `P2PScript`: answers the ping, one data page per class, then the scripted second page.
struct P2pScript {
    second_page: SecondPage,
    pages: BTreeMap<u32, u32>,
}

impl P2pScript {
    fn new(second_page: SecondPage) -> Self {
        Self {
            second_page,
            pages: BTreeMap::new(),
        }
    }
}

impl Peer for P2pScript {
    fn answer(&mut self, request: &Message) -> Vec<Message> {
        if request.service != 0x34 || request.command != 0x01 {
            return Vec::new();
        }
        let Some(packet) = parse_p2p(&request.payload) else {
            return Vec::new();
        };
        match packet.command {
            0x01 => vec![p2p_frame(
                COMMAND_ACK,
                packet.sequence,
                &packet.destination,
                &packet.source,
                None,
                Some(PING_CODE),
            )],
            0x02 => {
                let Some(data) = packet.data.as_deref() else {
                    return Vec::new();
                };
                let class = class_id(data);
                let page = self.pages.entry(class).or_insert(0);
                let this_page = *page;
                *page += 1;
                if this_page == 0 {
                    return vec![data_frame(packet.sequence, class, 1_700_000_000_000)];
                }
                match self.second_page {
                    SecondPage::EmptyData => {
                        let body = data_body(class);
                        vec![p2p_frame(
                            COMMAND_ACK,
                            packet.sequence,
                            &packet.destination,
                            &packet.source,
                            Some(&body),
                            Some(ACK_CODE),
                        )]
                    }
                    SecondPage::AckWithoutData => vec![p2p_frame(
                        COMMAND_ACK,
                        packet.sequence,
                        &packet.destination,
                        &packet.source,
                        None,
                        Some(ACK_CODE),
                    )],
                }
            }
            _ => Vec::new(),
        }
    }
}

/// Peer that answers the ping with code 0 (fixture case `ping-without-ca-is-unavailable`).
struct NoPing;

impl Peer for NoPing {
    fn answer(&mut self, request: &Message) -> Vec<Message> {
        let Some(packet) = parse_p2p(&request.payload) else {
            return Vec::new();
        };
        vec![p2p_frame(
            COMMAND_ACK,
            packet.sequence,
            &packet.destination,
            &packet.source,
            None,
            Some(0),
        )]
    }
}

/// Reads the dictionary class from a request body (`01` + TLV `02`).
fn class_id(data: &[u8]) -> u32 {
    match data.first() {
        Some(0x01) => Tlv::parse(&data[1..])
            .ok()
            .and_then(|tlv| tlv.first(0x02).map(int))
            .unwrap_or(0),
        _ => 0,
    }
}

/// The data body the fixture peer sends on page 2: `01` + TLV `{ 01 = 1, 02 = class }`.
fn data_body(class: u32) -> Vec<u8> {
    let mut body = vec![0x01];
    body.extend_from_slice(&Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, vec![0x01]),
        huabridge_proto::tlv::TlvField::new(0x02, minimal_bytes(class)),
    ]));
    body
}

/// The fixture peer's `cmd 2` data frame with one record per class.
fn data_frame(sequence: u16, class: u32, start_ms: u64) -> Message {
    let (value_id, value) = if class == SKIN_TEMPERATURE_CLASS {
        (400_012_430_u32, 33.7_f64)
    } else {
        (500_044_831_u32, 42.5_f64)
    };
    let value_box = Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x09, be32(value_id)),
        huabridge_proto::tlv::TlvField::new(0x0a, value.to_bits().to_be_bytes()),
    ]);
    let record = Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x05, be64(start_ms)),
        huabridge_proto::tlv::TlvField::new(0x06, be64(start_ms + 60_000)),
        huabridge_proto::tlv::TlvField::new(0x0c, be64(start_ms + 60_000)),
        huabridge_proto::tlv::TlvField::new(
            0x87,
            Tlv::encode(&[huabridge_proto::tlv::TlvField::new(0x88, value_box)]),
        ),
    ]);
    let body = Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, vec![0x01]),
        huabridge_proto::tlv::TlvField::new(0x02, minimal_bytes(class)),
        huabridge_proto::tlv::TlvField::new(
            0x83,
            Tlv::encode(&[huabridge_proto::tlv::TlvField::new(0x84, record)]),
        ),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&body);
    p2p_frame(
        0x02,
        sequence,
        "hw.watch.health.filesync",
        "hw.unitedevice.datadictionarysync",
        Some(&data),
        None,
    )
}

/// Expands the `expandedIds` fixture input.
fn expanded_ids(case: &huabridge_test_fixtures::Case) -> Vec<u16> {
    case.json_in("expandedIds")
        .as_array()
        .expect("expandedIds is an array")
        .iter()
        .map(|value| u16::try_from(value.as_u64().expect("id is an integer")).expect("bit"))
        .collect()
}

#[test]
fn p2p_frame_decoder_matches_the_fixture() {
    let suite = huabridge_test_fixtures::load("data", "p2p");
    suite.assert_all(|case| match case.name.as_str() {
        "packet-parse" => {
            let packet = parse_p2p(&case.hex_in("payloadHex")).expect("frame parses");
            let expected = case.json_out("packet");
            check(
                u64::from(packet.command) == json_u64(expected, &["command"]),
                "command",
            )?;
            check(
                u64::from(packet.sequence) == json_u64(expected, &["sequence"]),
                "sequence",
            )?;
            check(packet.source == json_text(expected, &["source"]), "source")?;
            check(
                packet.destination == json_text(expected, &["destination"]),
                "destination",
            )?;
            check(
                hex::encode(packet.data.as_deref().unwrap_or_default())
                    == json_text(expected, &["dataHex"]),
                "data",
            )?;
            check(
                u64::from(packet.code.unwrap_or(0)) == json_u64(expected, &["code"]),
                "code",
            )
        }
        // The reader cases are replayed below; `assert_all` still requires every case here.
        "read-temperature-and-hrv"
        | "page-two-ack-without-data"
        | "ping-without-ca-is-unavailable" => Ok(()),
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn fixture_reader_cases_replay() {
    let suite = huabridge_test_fixtures::load("data", "p2p");
    suite.assert_all(|case| match case.name.as_str() {
        "read-temperature-and-hrv" => {
            let mut script = P2pScript::new(SecondPage::EmptyData);
            let read = p2p_read(
                &mut script,
                &expanded_ids(case),
                case.u64_in("since") * 1_000,
                case.u64_in("until") * 1_000,
            )?;
            compare_reader_output(case, &read)
        }
        "page-two-ack-without-data" => {
            let mut script = P2pScript::new(SecondPage::AckWithoutData);
            let read = p2p_read(
                &mut script,
                &expanded_ids(case),
                case.u64_in("since") * 1_000,
                case.u64_in("until") * 1_000,
            )?;
            compare_reader_output(case, &read)
        }
        "ping-without-ca-is-unavailable" => {
            let read = p2p_read(&mut NoPing, &[29], 0, 0)?;
            compare_reader_output(case, &read)
        }
        // Decoded by `p2p_frame_decoder_matches_the_fixture`.
        "packet-parse" => Ok(()),
        other => Err(format!("unhandled fixture case {other}")),
    });
}

/// Compares a [`common::P2pRead`] with the fixture's `expected.output`.
fn compare_reader_output(
    case: &huabridge_test_fixtures::Case,
    read: &common::P2pRead,
) -> Result<(), String> {
    let expected = case.json_out("output");
    check(
        read.available == json_bool(expected, &["available"]),
        "available",
    )?;
    check(
        format!("0x{:02x}", read.ping_code) == json_text(expected, &["pingCode"]),
        "pingCode",
    )?;
    if let Some(expected_note) = expected.get("note").and_then(serde_json::Value::as_str) {
        check(read.note.as_deref() == Some(expected_note), "note")?;
    }
    let Some(expected_classes) = expected.get("classes") else {
        return Ok(());
    };
    let expected_classes = expected_classes
        .as_object()
        .ok_or("classes is not an object")?;
    for (name, expected) in expected_classes {
        let actual = read
            .classes
            .get(name.as_str())
            .ok_or_else(|| format!("the reader did not visit {name}"))?;
        if let Some(skipped) = expected.get("skipped").and_then(serde_json::Value::as_str) {
            let bit = actual
                .skipped
                .ok_or_else(|| format!("{name} should have been skipped"))?;
            check(
                format!("expanded capability {bit} is not set") == skipped,
                &format!("{name} skip reason"),
            )?;
            continue;
        }
        check(
            u64::from(actual.class) == json_u64(expected, &["class"]),
            &format!("{name} class"),
        )?;
        if let Some(value_count) = expected
            .get("valueCount")
            .and_then(serde_json::Value::as_u64)
        {
            check(
                actual.records.len() as u64 == value_count,
                &format!("{name} valueCount"),
            )?;
        }
        if let Some(empty) = expected.get("empty").and_then(serde_json::Value::as_bool) {
            check(actual.empty == empty, &format!("{name} empty flag"))?;
        }
        if let Some(note) = expected.get("note").and_then(serde_json::Value::as_str) {
            check(
                actual.note.as_deref() == Some(note),
                &format!("{name} note"),
            )?;
        }
        if let Some(pages) = expected.get("pages").and_then(serde_json::Value::as_u64) {
            check(u64::from(actual.pages) == pages, &format!("{name} pages"))?;
        }
        if let Some(expected_values) = expected.get("values").and_then(serde_json::Value::as_array)
            && let Some(expected_record) = expected_values.first()
        {
            let record = actual
                .records
                .first()
                .ok_or_else(|| format!("{name} has no record"))?;
            check(
                record.start == json_u64(expected_record, &["start"]),
                &format!("{name} start"),
            )?;
            let expected_value = json_path(expected_record, &["values"])
                .as_array()
                .and_then(|values| values.first())
                .ok_or_else(|| format!("{name} has no value"))?;
            let id = u32::try_from(json_u64(expected_value, &["id"])).expect("value id");
            check(
                record.values.contains_key(&id),
                &format!("{name} value {id}"),
            )?;
            if let Some(expected_number) = expected_value
                .get("value")
                .and_then(serde_json::Value::as_f64)
            {
                match record.values.get(&id) {
                    Some(common::P2pValue::Double(actual)) => check(
                        (actual - expected_number).abs() < 1e-9,
                        &format!("{name} value {id}"),
                    )?,
                    other => return Err(format!("{name} value {id} is not a double: {other:?}")),
                }
            }
        }
    }
    Ok(())
}

/// Builds the dictionary request body the CLI sends.
fn dictionary_request(class: u32, sequence: u16, start_ms: u64, now_ms: u64) -> Message {
    let body = Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, vec![0x01]),
        huabridge_proto::tlv::TlvField::new(0x02, minimal_bytes(class)),
        huabridge_proto::tlv::TlvField::new(0x05, be64(start_ms)),
        huabridge_proto::tlv::TlvField::new(0x06, be64(now_ms)),
        huabridge_proto::tlv::TlvField::new(0x0d, vec![0x01]),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&body);
    let payload = Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, vec![0x02]),
        huabridge_proto::tlv::TlvField::new(0x02, sequence.to_be_bytes()),
        huabridge_proto::tlv::TlvField::new(0x03, b"hw.unitedevice.datadictionarysync".to_vec()),
        huabridge_proto::tlv::TlvField::new(0x04, b"hw.watch.health.filesync".to_vec()),
        huabridge_proto::tlv::TlvField::new(0x05, b"UniteDeviceManagement".to_vec()),
        huabridge_proto::tlv::TlvField::new(0x06, b"SystemApp".to_vec()),
        huabridge_proto::tlv::TlvField::new(0x07, data),
    ]);
    request(0x34, 0x01, payload)
}

#[test]
fn responder_answers_the_ping_like_the_fit4() {
    let dataset = dataset(41);
    let ping = p2p_frame(
        0x01,
        7,
        "com.huawei.health",
        "hw.watch.health.filesync",
        None,
        None,
    );
    let mut responder = P2pResponder::new();
    let mut ctx: SimContext = context(true);
    let reply = handle_single(&mut responder, &ping, &mut ctx);
    let packet = parse_p2p(&reply.payload).expect("reply frame parses");
    assert_eq!(reply.service, 0x34);
    assert_eq!(reply.command, 0x01);
    assert_eq!(packet.command, 0x03);
    assert_eq!(packet.sequence, 7);
    assert_eq!(packet.code, Some(PING_CODE));
    assert_eq!(packet.source, "hw.watch.health.filesync");
    assert_eq!(packet.destination, "com.huawei.health");
    assert!(packet.data.is_none());

    // The observed watch does not advertise skin temperature or ECG.
    assert!(!dataset.capabilities.expanded.contains(&29));
    assert!(dataset.capabilities.expanded.contains(&235));
}

#[test]
fn dictionary_requests_are_acknowledged_without_data() {
    let mut responder = P2pResponder::new();
    let mut ctx = context(true);
    for (index, class) in [
        HRV_CLASS,
        EMOTION_CLASS,
        SLEEP_APNEA_CLASS,
        SKIN_TEMPERATURE_CLASS,
    ]
    .into_iter()
    .enumerate()
    {
        let sequence = u16::try_from(index + 1).expect("sequence");
        let request = dictionary_request(class, sequence, 1_700_000_000_000, 1_700_003_600_000);
        let reply = handle_single(&mut responder, &request, &mut ctx);
        let packet = parse_p2p(&reply.payload).expect("reply frame parses");
        assert_eq!(packet.command, COMMAND_ACK);
        assert_eq!(packet.sequence, sequence);
        assert_eq!(packet.code, Some(ACK_CODE), "class {class} is acknowledged");
        assert!(
            packet.data.is_none(),
            "class {class} has no data on the Fit 4"
        );
        assert_eq!(packet.source, "hw.watch.health.filesync");
        assert_eq!(packet.destination, "hw.unitedevice.datadictionarysync");
    }
}

#[test]
fn the_whole_dictionary_reads_as_empty() {
    let dataset = dataset(41);
    let expanded: Vec<u16> = dataset.capabilities.expanded.iter().copied().collect();
    let mut responder = P2pResponder::new();
    let mut peer = ResponderPeer::new(&mut responder, true);
    let read = p2p_read(&mut peer, &expanded, 1_700_000_000_000, 1_700_003_600_000)
        .expect("the dictionary read completes");
    assert!(read.available);
    assert_eq!(format!("0x{:02x}", read.ping_code), "0xca");
    for name in ["skinTemperature", "hrv", "emotion", "sleepApnea"] {
        let class = read.classes.get(name).expect("every class is visited");
        if class.skipped.is_some() {
            continue;
        }
        assert!(class.empty, "{name} is empty");
        assert_eq!(
            class.note.as_deref(),
            Some("the watch did not acknowledge this class"),
            "{name} note"
        );
    }
    // Bit 29 is absent, so the temperature class is skipped rather than requested.
    let temperature = read.classes.get("skinTemperature").expect("visited");
    assert_eq!(temperature.skipped, Some(29));
    let hrv = read.classes.get("hrv").expect("visited");
    assert_eq!(hrv.class, HRV_CLASS);
    assert_eq!(hrv.skipped, None);
    let emotion = read.classes.get("emotion").expect("visited");
    assert_eq!(emotion.class, EMOTION_CLASS);
    assert_eq!(emotion.skipped, None);
    let apnea = read.classes.get("sleepApnea").expect("visited");
    assert_eq!(apnea.class, SLEEP_APNEA_CLASS);
    assert_eq!(apnea.skipped, None);
    assert_eq!(DICTIONARY_CLASSES.len(), 4);
}

#[test]
fn malformed_frames_get_no_reply() {
    let mut responder = P2pResponder::new();
    let mut ctx = context(true);
    let replies = responder
        .handle(&request(0x34, 0x01, vec![0x01, 0x02]), &mut ctx)
        .expect("the P2P service is ours");
    assert!(replies.is_empty());

    // A service or command outside `34/01` is left for the engine.
    assert!(
        responder
            .handle(&request(0x34, 0x02, Vec::new()), &mut ctx)
            .is_none()
    );
    assert!(
        responder
            .handle(&request(0x35, 0x01, Vec::new()), &mut ctx)
            .is_none()
    );
}
