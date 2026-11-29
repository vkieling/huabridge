//! P2P data-dictionary frames and page loop.
//!
//! The `data.p2p` fixture cases come from the frozen Swift exporter. The reader cases are driven
//! through [`P2pReader`] with a scripted peer that mirrors the Swift fixture channel.

use std::collections::BTreeMap;

use huabridge_test_fixtures::Case;
use serde_json::{Value, json};

use huabridge_proto::codec::p2p::{
    ACK_CODE, ClassOutput, DictionaryClass, DictionaryPage, MAXIMUM_PAGES, MODULE, P2P_COMMAND_ACK,
    P2P_COMMAND_DATA, P2P_COMMAND_PING, P2P_COMMAND_VERSION, P2pError, P2pOutput, P2pPacket,
    P2pReader, PING_CODE_OK, PING_PACKAGE, SERVICE, TRANSPORT_COMMAND, WATCH_FINGERPRINT,
    WATCH_PACKAGE, acknowledge, dictionary_request, parse_dictionary_page, ping_request,
};
use huabridge_proto::tlv::{Tlv, TlvField};

#[test]
fn loads_every_p2p_fixture_case() {
    let suite = huabridge_test_fixtures::load("data", "p2p");
    suite.assert_all(|case| match case.name.as_str() {
        "packet-parse" => packet_parse(case),
        "read-temperature-and-hrv"
        | "page-two-ack-without-data"
        | "ping-without-ca-is-unavailable" => {
            let actual = serde_json::to_value(run_fixture_reader(case))
                .map_err(|error| format!("serialize output: {error}"))?;
            assert_eq!(&actual, case.json_out("output"));
            Ok(())
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

fn packet_parse(case: &Case) -> Result<(), String> {
    let payload = case.hex_in("payloadHex");
    let packet = P2pPacket::parse(&payload).map_err(debug)?;
    let expected = case.json_out("packet");
    assert_eq!(u64::from(packet.command), expected["command"]);
    assert_eq!(u64::from(packet.sequence), expected["sequence"]);
    assert_eq!(Value::String(packet.source.clone()), expected["source"]);
    assert_eq!(
        Value::String(packet.destination.clone()),
        expected["destination"]
    );
    assert_eq!(
        packet.data.clone().unwrap_or_default(),
        hex::decode(expected["dataHex"].as_str().must("packet.dataHex")).must("valid fixture hex")
    );
    assert_eq!(
        Value::from(u64::try_from(packet.code.must("code")).map_err(debug)?),
        expected["code"]
    );
    // The fixture payload is also the ground truth for the encoder.
    assert_eq!(packet.encode(), payload);
    Ok(())
}

/// Mirrors the Swift exporter's scripted P2P peer.
struct Script {
    ping_code: i64,
    second_page: SecondPage,
    pages: BTreeMap<u32, u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SecondPage {
    EmptyData,
    AckWithoutData,
}

impl Script {
    fn respond(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
        let request = P2pPacket::parse(payload).must("outbound payload is a P2P packet");
        match request.command {
            P2P_COMMAND_PING => Some(reply_frame(&request, 3, self.ping_code).encode()),
            P2P_COMMAND_DATA => {
                let class = request_class(&request).must("dictionary request class");
                let page = self.pages.entry(class).or_default();
                let index = *page;
                *page += 1;
                if index == 0 {
                    Some(data_frame(&request, class, 1_700_000_000_000).encode())
                } else if self.second_page == SecondPage::EmptyData {
                    Some(empty_data_frame(&request, class).encode())
                } else {
                    Some(reply_frame(&request, 3, ACK_CODE).encode())
                }
            }
            _ => None,
        }
    }
}

fn run_fixture_reader(case: &Case) -> P2pOutput {
    let null = Value::Null;
    let script_input = case.input.get("script").unwrap_or(&null);
    let ping_code = script_input
        .get("pingCode")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let second_page = match script_input.get("page2").and_then(Value::as_str) {
        Some("command-3 acknowledgement without a data field") => SecondPage::AckWithoutData,
        _ => SecondPage::EmptyData,
    };
    let since = case
        .input
        .get("since")
        .and_then(Value::as_i64)
        .unwrap_or(1_700_000_000);
    let until = case
        .input
        .get("until")
        .and_then(Value::as_i64)
        .unwrap_or(1_700_003_600);
    let expanded = expanded_ids(case.input.get("expandedIds").unwrap_or(&null));
    let mut reader = P2pReader::new(since * 1_000, until * 1_000, &expanded);
    let mut script = Script {
        ping_code,
        second_page,
        pages: BTreeMap::new(),
    };
    let mut sends = 0_u32;
    while let Some(outbound) = reader.poll_send() {
        sends += 1;
        assert!(sends < 100, "the reader did not settle");
        if let Some(reply) = script.respond(&outbound) {
            reader.on_packet(&reply);
        }
    }
    assert!(reader.is_finished(), "the reader must finish");
    reader.output()
}

fn expanded_ids(value: &Value) -> Vec<u16> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_u64)
                .filter_map(|id| u16::try_from(id).ok())
                .collect()
        })
        .unwrap_or_default()
}

fn reply_frame(request: &P2pPacket, command: u8, code: i64) -> P2pPacket {
    P2pPacket {
        command,
        sequence: request.sequence,
        source: request.destination.clone(),
        destination: request.source.clone(),
        source_fingerprint: None,
        destination_fingerprint: None,
        data: None,
        code: Some(code),
    }
}

fn empty_data_frame(request: &P2pPacket, class: u32) -> P2pPacket {
    let body = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x02, minimal_bytes(class)),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&body);
    reply_with_data(request, data)
}

fn data_frame(request: &P2pPacket, class: u32, start_milliseconds: i64) -> P2pPacket {
    let (value_id, value) = if class == DictionaryClass::SkinTemperature.id() {
        (400_012_430_u32, 33.7_f64)
    } else {
        (500_044_831_u32, 42.5_f64)
    };
    let value_box = Tlv::encode(&[
        TlvField::new(0x09, be(u64::from(value_id), 4)),
        TlvField::new(0x0a, value.to_bits().to_be_bytes().to_vec()),
    ]);
    let record = Tlv::encode(&[
        TlvField::new(0x05, be_i64(start_milliseconds, 8)),
        TlvField::new(0x06, be_i64(start_milliseconds + 60_000, 8)),
        TlvField::new(0x0c, be_i64(start_milliseconds + 60_000, 8)),
        TlvField::new(0x87, Tlv::encode(&[TlvField::new(0x88, value_box)])),
    ]);
    let body = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x02, minimal_bytes(class)),
        TlvField::new(0x83, Tlv::encode(&[TlvField::new(0x84, record)])),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&body);
    reply_with_data(request, data)
}

fn reply_with_data(request: &P2pPacket, data: Vec<u8>) -> P2pPacket {
    P2pPacket {
        command: P2P_COMMAND_DATA,
        sequence: request.sequence,
        source: request.destination.clone(),
        destination: request.source.clone(),
        source_fingerprint: Some(WATCH_FINGERPRINT.to_owned()),
        destination_fingerprint: None,
        data: Some(data),
        code: None,
    }
}

fn request_class(request: &P2pPacket) -> Option<u32> {
    let data = request.data.as_ref()?;
    let (&marker, inner) = data.split_first()?;
    if marker != 0x01 {
        return None;
    }
    let tlv = Tlv::parse(inner).ok()?;
    Some(fold_u32(tlv.first(0x02)?))
}

#[test]
fn frame_constants_match_the_documents() {
    assert_eq!(SERVICE, 0x34);
    assert_eq!(TRANSPORT_COMMAND, 0x01);
    assert_eq!(P2P_COMMAND_PING, 0x01);
    assert_eq!(P2P_COMMAND_DATA, 0x02);
    assert_eq!(P2P_COMMAND_ACK, 0x03);
    assert_eq!(P2P_COMMAND_VERSION, 0x04);
    assert_eq!(PING_CODE_OK, 0xca);
    assert_eq!(ACK_CODE, 0xcf);
}

#[test]
fn ping_request_matches_the_documented_exchange() {
    let ping = ping_request(1);
    assert_eq!(ping.command, P2P_COMMAND_PING);
    assert_eq!(ping.sequence, 1);
    let tlv = Tlv::parse(&ping.encode()).must("valid TLV");
    assert_eq!(
        tlv.fields(),
        &[
            TlvField::new(0x01, vec![0x01]),
            TlvField::new(0x02, vec![0x00, 0x01]),
            TlvField::new(0x03, PING_PACKAGE.as_bytes().to_vec()),
            TlvField::new(0x04, WATCH_PACKAGE.as_bytes().to_vec()),
        ]
    );
}

#[test]
fn dictionary_request_carries_the_class_and_window() {
    let request = dictionary_request(
        2,
        DictionaryClass::Hrv,
        1_700_000_000_000,
        1_700_003_600_000,
    );
    assert_eq!(request.command, P2P_COMMAND_DATA);
    let tlv = Tlv::parse(&request.encode()).must("valid TLV");
    assert_eq!(tlv.first(0x01), Some([0x02].as_slice()));
    assert_eq!(tlv.first(0x02), Some([0x00, 0x02].as_slice()));
    assert_eq!(tlv.first(0x03), Some(MODULE.as_bytes()));
    assert_eq!(tlv.first(0x04), Some(WATCH_PACKAGE.as_bytes()));
    assert_eq!(tlv.first(0x05), Some(b"UniteDeviceManagement".as_slice()));
    assert_eq!(tlv.first(0x06), Some(b"SystemApp".as_slice()));

    let data = tlv.first(0x07).must("data body");
    assert_eq!(data[0], 0x01);
    let inner = Tlv::parse(&data[1..]).must("inner TLV");
    assert_eq!(inner.first(0x01), Some([0x01].as_slice()));
    // 500044 = 0x07A14C, encoded with the minimal width the watch expects.
    assert_eq!(inner.first(0x02), Some([0x07, 0xa1, 0x4c].as_slice()));
    assert_eq!(inner.first(0x05), Some(be(1_700_000_000_000, 8).as_slice()));
    assert_eq!(inner.first(0x06), Some(be(1_700_003_600_000, 8).as_slice()));
    assert_eq!(inner.first(0x0d), Some([0x01].as_slice()));
}

#[test]
fn acknowledge_swaps_packages_and_uses_cf() {
    let received = P2pPacket {
        command: P2P_COMMAND_DATA,
        sequence: 7,
        source: WATCH_PACKAGE.to_owned(),
        destination: MODULE.to_owned(),
        source_fingerprint: Some(WATCH_FINGERPRINT.to_owned()),
        destination_fingerprint: None,
        data: Some(vec![0x01]),
        code: None,
    };
    let ack = acknowledge(9, &received);
    assert_eq!(ack.command, P2P_COMMAND_ACK);
    assert_eq!(ack.sequence, 9);
    assert_eq!(ack.source, received.destination);
    assert_eq!(ack.destination, received.source);
    assert_eq!(ack.code, Some(ACK_CODE));
    assert!(ack.data.is_none());
    let tlv = Tlv::parse(&ack.encode()).must("valid TLV");
    assert_eq!(tlv.first(0x08), Some([0x00, 0x00, 0x00, 0xcf].as_slice()));
    assert!(tlv.first(0x05).is_none());
    assert!(tlv.first(0x06).is_none());
    assert!(tlv.first(0x07).is_none());
}

#[test]
fn dictionary_classes_carry_their_gate_and_value_names() {
    assert_eq!(
        DictionaryClass::ALL.map(DictionaryClass::id),
        [400_012, 500_044, 500_031, 500_002]
    );
    assert_eq!(
        DictionaryClass::ALL.map(DictionaryClass::expanded_capability),
        [29, 235, 206, 107]
    );
    assert_eq!(
        DictionaryClass::ALL.map(DictionaryClass::name),
        ["skinTemperature", "hrv", "emotion", "sleepApnea"]
    );
    assert!(DictionaryClass::SkinTemperature.is_supported(&[29]));
    assert!(!DictionaryClass::SkinTemperature.is_supported(&[235]));
    assert_eq!(
        DictionaryClass::SkinTemperature.value_name(400_012_430),
        Some("temperatureCelsius")
    );
    assert_eq!(
        DictionaryClass::Hrv.value_name(500_044_831),
        Some("rmssdMilliseconds")
    );
    assert_eq!(
        DictionaryClass::Emotion.value_name(500_031_195),
        Some("status")
    );
    assert_eq!(
        DictionaryClass::SleepApnea.value_name(500_002_847),
        Some("level")
    );
    assert_eq!(DictionaryClass::Hrv.value_name(1), None);
}

#[test]
fn packet_accepts_a_single_byte_code() {
    // The watch sends tag 08 as one byte; Gadgetbridge parses it as an integer.
    let payload = Tlv::encode(&[
        TlvField::new(0x01, vec![0x03]),
        TlvField::new(0x02, vec![0x00, 0x01]),
        TlvField::new(0x03, b"hw.watch.health.filesync".to_vec()),
        TlvField::new(0x04, b"com.huawei.health".to_vec()),
        TlvField::new(0x08, vec![0xca]),
    ]);
    let packet = P2pPacket::parse(&payload).must("valid packet");
    assert_eq!(packet.code, Some(202));

    let missing_header = Tlv::encode(&[
        TlvField::new(0x01, vec![0x03]),
        TlvField::new(0x02, vec![0x00, 0x01]),
    ]);
    assert_eq!(
        P2pPacket::parse(&missing_header),
        Err(P2pError::MissingHeader)
    );
}

#[test]
fn dictionary_page_decodes_records_and_tracks_the_last_timestamp() {
    let number_box = Tlv::encode(&[
        TlvField::new(0x09, be(400_012_430, 4)),
        TlvField::new(0x0a, 33.7_f64.to_bits().to_be_bytes().to_vec()),
    ]);
    let text_box = Tlv::encode(&[
        TlvField::new(0x09, be(500_031_195, 4)),
        TlvField::new(0x0b, b"calm".to_vec()),
    ]);
    let unknown_box = Tlv::encode(&[TlvField::new(0x09, be(999, 4))]);
    let record = Tlv::encode(&[
        TlvField::new(0x05, be(1_000, 8)),
        TlvField::new(0x06, be(61_000, 8)),
        TlvField::new(0x0c, be(62_000, 8)),
        TlvField::new(
            0x87,
            Tlv::encode(&[
                TlvField::new(0x88, number_box),
                TlvField::new(0x88, text_box),
            ]),
        ),
        TlvField::new(0x87, Tlv::encode(&[TlvField::new(0x88, unknown_box)])),
    ]);
    let body = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x02, minimal_bytes(400_012)),
        TlvField::new(0x83, Tlv::encode(&[TlvField::new(0x84, record)])),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&body);

    let page = parse_dictionary_page(&data).must("valid page");
    match page {
        DictionaryPage::Records {
            records,
            last_timestamp,
        } => {
            assert_eq!(last_timestamp, 62_000);
            assert_eq!(records.len(), 1);
            let record = &records[0];
            assert_eq!(record.start, 1_000);
            assert_eq!(record.end, Some(61_000));
            assert_eq!(record.modify, Some(62_000));
            assert_eq!(record.values.len(), 3);
            assert_eq!(record.values[0].id, 400_012_430);
            assert_eq!(record.values[0].number, Some(33.7));
            assert!(record.values[0].text.is_none());
            assert_eq!(record.values[1].id, 500_031_195);
            assert!(record.values[1].number.is_none());
            assert_eq!(record.values[1].text.as_deref(), Some("calm"));
            assert_eq!(record.values[2].id, 999);
            assert!(record.values[2].number.is_none());
            assert!(record.values[2].text.is_none());
        }
        other => fail(&format!("expected records, got {other:?}")),
    }

    let empty = {
        let body = Tlv::encode(&[
            TlvField::new(0x01, vec![0x01]),
            TlvField::new(0x02, minimal_bytes(400_012)),
        ]);
        let mut data = vec![0x01];
        data.extend_from_slice(&body);
        data
    };
    assert_eq!(
        parse_dictionary_page(&empty).must("valid page"),
        DictionaryPage::Empty
    );
    assert_eq!(
        parse_dictionary_page(&[0x02]).must("valid marker"),
        DictionaryPage::UnsupportedPayload
    );
    let other_operation = {
        let body = Tlv::encode(&[TlvField::new(0x01, vec![0x02])]);
        let mut data = vec![0x01];
        data.extend_from_slice(&body);
        data
    };
    assert_eq!(
        parse_dictionary_page(&other_operation).must("valid page"),
        DictionaryPage::UnsupportedOperation(2)
    );
    assert!(parse_dictionary_page(&[0x01, 0x83, 0x05]).is_err());
}

#[test]
fn reader_pings_gates_and_skips_ungated_classes() {
    // Only skin temperature is gated on; the other three are reported without a request.
    let mut reader = P2pReader::new(0, 1_000, &[29]);
    let ping = reader.poll_send().must("ping is queued");
    let request = P2pPacket::parse(&ping).must("ping packet");
    assert_eq!(request.command, P2P_COMMAND_PING);

    let reply = reply_frame(&request, P2P_COMMAND_ACK, PING_CODE_OK).encode();
    reader.on_packet(&reply);
    let class_request = reader.poll_send().must("one class request");
    let class_packet = P2pPacket::parse(&class_request).must("class packet");
    assert_eq!(request_class(&class_packet), Some(400_012));

    let output = reader.output();
    assert!(output.available);
    assert_eq!(output.ping_code.as_deref(), Some("0xca"));
    let classes = output.classes.must("classes");
    // The gated class is in flight; the other three are already reported as skipped.
    assert_eq!(classes.len(), 3);
    for name in ["hrv", "emotion", "sleepApnea"] {
        assert!(matches!(
            classes.get(name),
            Some(ClassOutput::Skipped { .. })
        ));
    }
    assert!(!classes.contains_key("skinTemperature"));
}

#[test]
fn reader_stops_at_twenty_pages() {
    struct AlwaysData {
        pages: u32,
    }
    impl AlwaysData {
        fn respond(&mut self, payload: &[u8]) -> Option<Vec<u8>> {
            let request = P2pPacket::parse(payload).must("outbound packet");
            match request.command {
                P2P_COMMAND_PING => {
                    Some(reply_frame(&request, P2P_COMMAND_ACK, PING_CODE_OK).encode())
                }
                P2P_COMMAND_DATA => {
                    let class = request_class(&request).must("class");
                    let start = 1_700_000_000_000 + i64::from(self.pages) * 61_000;
                    self.pages += 1;
                    Some(data_frame(&request, class, start).encode())
                }
                _ => None,
            }
        }
    }

    let mut reader = P2pReader::new(1_700_000_000_000, 1_700_003_600_000, &[235]);
    let mut script = AlwaysData { pages: 0 };
    while let Some(outbound) = reader.poll_send() {
        if let Some(reply) = script.respond(&outbound) {
            reader.on_packet(&reply);
        }
    }
    assert!(reader.is_finished());
    assert_eq!(script.pages, MAXIMUM_PAGES);
    let output = reader.output();
    let classes = output.classes.must("classes");
    match classes.get("hrv") {
        Some(ClassOutput::Read {
            pages,
            empty,
            value_count,
            ..
        }) => {
            assert_eq!(*pages, Some(MAXIMUM_PAGES));
            assert_eq!(*empty, None);
            assert_eq!(*value_count, MAXIMUM_PAGES as usize);
        }
        other => fail(&format!("expected a capped read, got {other:?}")),
    }
}

#[test]
fn reader_reports_a_ping_timeout() {
    let mut reader = P2pReader::new(0, 1, &[29]);
    assert!(reader.poll_send().is_some());
    assert_eq!(reader.on_timeout(), Err(P2pError::Timeout));
    assert!(reader.is_finished());
    let output = reader.output();
    assert!(!output.available);
    assert_eq!(output.ping_code.as_deref(), Some("0x00"));
    assert!(output.classes.is_none());
}

#[test]
fn reader_acknowledges_watch_initiated_packets() {
    let mut reader = P2pReader::new(0, 1, &[]);
    let ping = reader.poll_send().must("ping");
    let watch_push = P2pPacket {
        command: P2P_COMMAND_DATA,
        sequence: 99,
        source: WATCH_PACKAGE.to_owned(),
        destination: MODULE.to_owned(),
        source_fingerprint: Some(WATCH_FINGERPRINT.to_owned()),
        destination_fingerprint: None,
        data: Some(vec![0x01]),
        code: None,
    };
    reader.on_packet(&watch_push.encode());
    let ack_payload = reader.poll_send().must("ack is queued");
    let ack = P2pPacket::parse(&ack_payload).must("ack packet");
    assert_eq!(ack.command, P2P_COMMAND_ACK);
    assert_eq!(ack.code, Some(ACK_CODE));

    let ping_packet = P2pPacket::parse(&ping).must("ping packet");
    let reply = reply_frame(&ping_packet, P2P_COMMAND_ACK, PING_CODE_OK).encode();
    reader.on_packet(&reply);
    assert!(reader.is_finished());
    let output = reader.output();
    assert!(output.available);
    assert_eq!(
        output.classes.must("classes").len(),
        DictionaryClass::ALL.len()
    );
}

#[test]
fn serialized_output_keeps_the_swift_keys() {
    let mut reader = P2pReader::new(0, 1, &[]);
    let ping = reader.poll_send().must("ping");
    let ping_packet = P2pPacket::parse(&ping).must("ping packet");
    let reply = reply_frame(&ping_packet, P2P_COMMAND_ACK, PING_CODE_OK).encode();
    reader.on_packet(&reply);
    let value = serde_json::to_value(reader.output()).must("serialize");
    assert_eq!(
        value,
        json!({
            "available": true,
            "pingCode": "0xca",
            "classes": {
                "skinTemperature": { "skipped": "expanded capability 29 is not set" },
                "hrv": { "skipped": "expanded capability 235 is not set" },
                "emotion": { "skipped": "expanded capability 206 is not set" },
                "sleepApnea": { "skipped": "expanded capability 107 is not set" }
            }
        })
    );
}

fn minimal_bytes(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    match bytes.iter().position(|&byte| byte != 0) {
        Some(index) => bytes[index..].to_vec(),
        None => vec![0],
    }
}

fn be(value: u64, width: usize) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    bytes[bytes.len() - width..].to_vec()
}

fn be_i64(value: i64, width: usize) -> Vec<u8> {
    be(value as u64, width)
}

fn fold_u32(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(0_u32, |value, &byte| (value << 8) | u32::from(byte))
}

fn debug(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Test-only extraction that keeps `unwrap`/`expect` out of the integration-test crate.
trait Must<T> {
    fn must(self, what: &str) -> T;
}

impl<T> Must<T> for Option<T> {
    fn must(self, what: &str) -> T {
        match self {
            Some(value) => value,
            None => fail(what),
        }
    }
}

impl<T, E: std::fmt::Display> Must<T> for Result<T, E> {
    fn must(self, what: &str) -> T {
        match self {
            Ok(value) => value,
            Err(error) => fail(&format!("{what}: {error}")),
        }
    }
}

/// Fails the test without using the `panic!` macro, which the workspace lints deny outside
/// `#[cfg(test)]` modules.
fn fail(message: &str) -> ! {
    assert!(message.is_empty(), "{message}");
    std::process::abort()
}
