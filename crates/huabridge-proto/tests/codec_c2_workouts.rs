//! Fixture and property tests for the workout codec (lane C2).
//!
//! The vectors come from `fixtures/data/workouts.json`, exported from the frozen Swift reference
//! (`macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift`).

use huabridge_proto::codec::workout::{
    CountReply, NumberListReply, SectionsReply, WINDOW_TOO_WIDE, count_request, decode_samples,
    parse_count, parse_number_list, parse_pace, parse_sample_page, parse_sections, parse_spo2,
    parse_supports_new_steps, parse_totals, parse_totals_container,
};
use huabridge_proto::tlv::Tlv;
use proptest::prelude::*;
use serde_json::Value;

/// Compares JSON numbers by value so `3` and `3.0` match, as they do in the Swift output.
fn json_matches(actual: &Value, expected: &Value) -> bool {
    match (actual, expected) {
        (Value::Number(actual), Value::Number(expected)) => {
            if let (Some(actual), Some(expected)) = (actual.as_i64(), expected.as_i64()) {
                actual == expected
            } else {
                match (actual.as_f64(), expected.as_f64()) {
                    (Some(actual), Some(expected)) => actual == expected,
                    _ => actual == expected,
                }
            }
        }
        (Value::Array(actual), Value::Array(expected)) => {
            actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(expected)
                    .all(|(actual, expected)| json_matches(actual, expected))
        }
        (Value::Object(actual), Value::Object(expected)) => {
            actual.len() == expected.len()
                && actual.iter().all(|(key, actual)| {
                    expected
                        .get(key)
                        .is_some_and(|expected| json_matches(actual, expected))
                })
        }
        _ => actual == expected,
    }
}

fn assert_json(actual: &Value, expected: &Value, context: &str) -> Result<(), String> {
    if json_matches(actual, expected) {
        Ok(())
    } else {
        Err(format!("{context}: expected {expected}, got {actual}"))
    }
}

fn object_keys(value: &Value) -> Vec<String> {
    value
        .as_object()
        .map(|object| object.keys().cloned().collect())
        .unwrap_or_default()
}

#[test]
fn workout_fixtures_match_the_swift_reference() {
    let suite = test_fixtures::load("data", "workouts");
    assert!(!suite.cases.is_empty());
    suite.assert_all(|case| {
        if let Some(hex) = case
            .input
            .get("containerPayloadHex")
            .and_then(Value::as_str)
        {
            let bytes = hex::decode(hex).map_err(|error| format!("bad hex: {error}"))?;
            let container = Tlv::parse(&bytes).map_err(|error| format!("bad TLV: {error}"))?;
            let summary = parse_totals_container(&container);
            let actual = serde_json::to_value(&summary)
                .map_err(|error| format!("serialise summary: {error}"))?;
            return assert_json(&actual, case.json_out("output"), "summary");
        }

        if let Some(hex) = case.input.get("rawHex").and_then(Value::as_str) {
            let raw = hex::decode(hex).map_err(|error| format!("bad hex: {error}"))?;
            let samples = decode_samples(
                &raw,
                case.u64_in("count") as usize,
                i64::try_from(case.u64_in("interval")).unwrap_or(0),
                i64::try_from(case.u64_in("base")).unwrap_or(0),
                u16::try_from(case.u64_in("bitmap")).unwrap_or(0),
                u32::try_from(case.u64_in("innerBitmap")).unwrap_or(0),
                case.u64_in("innerLength") as usize,
            );
            let actual = serde_json::to_value(&samples)
                .map_err(|error| format!("serialise samples: {error}"))?;
            return assert_json(&actual, case.json_out("samples"), "samples");
        }

        if let Some(responses) = case.input.get("responses").and_then(Value::as_object) {
            let Some(hex) = responses.get("23/8").and_then(Value::as_str) else {
                return Err(format!(
                    "responses has no 17/08 entry (keys: {:?})",
                    object_keys(case.json_in("responses"))
                ));
            };
            let bytes = hex::decode(hex).map_err(|error| format!("bad hex: {error}"))?;
            let summary = parse_totals(&bytes).map_err(|error| error.to_string())?;
            let actual = serde_json::to_value(&summary)
                .map_err(|error| format!("serialise summary: {error}"))?;
            return assert_json(&actual, case.json_out("output"), "17/08");
        }

        Err("unknown fixture case shape".to_owned())
    });
}

#[test]
fn count_reply_turns_the_wide_window_code_into_a_typed_result() {
    // The fixture generator encodes 0x0001e079 as the complete 7f value.
    let mut payload = vec![0x7f, 0x04];
    payload.extend_from_slice(&WINDOW_TOO_WIDE.to_be_bytes());
    assert_eq!(parse_count(&payload), Ok(CountReply::WindowTooWide));
    assert_eq!(
        parse_number_list(&payload),
        Ok(NumberListReply::WindowTooWide)
    );

    // A normal count request is the same builder the list reader uses.
    let request = Tlv::parse(&count_request(1, 2)).expect("valid TLV");
    let inner = Tlv::parse(request.first(0x81).expect("container")).expect("valid TLV");
    assert_eq!(inner.first(0x03), Some([0, 0, 0, 1].as_slice()));
    assert_eq!(inner.first(0x04), Some([0, 0, 0, 2].as_slice()));
}

#[test]
fn request_builders_and_small_parsers_stay_consistent() {
    // The 14-byte header layout is documented in docs/data/workouts.md.
    let header = [
        0x00, 0x07, 0x00, 0x02, 0x00, 0x00, 0x03, 0xe8, 0x01, 0x00, 0x02, 0x00, 0x00, 0x03,
    ];
    let reply = Tlv::encode(&[huabridge_proto::tlv::TlvField::new(0x81, {
        Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x03, vec![0x00, 0x02]),
            huabridge_proto::tlv::TlvField::new(0x04, header.to_vec()),
            // Two samples: HR + speed (u16, tenths of m/s).
            huabridge_proto::tlv::TlvField::new(0x05, vec![0x5a, 0x00, 0x1c, 0x5b, 0x00, 0x1e]),
        ])
    })]);
    let page = parse_sample_page(&reply, 9).expect("sample page");
    assert_eq!(page.data_number, 2);
    assert_eq!(page.sample_count, 2);
    assert_eq!(page.samples.len(), 2);
    assert_eq!(page.samples[0].t, 1000);
    assert_eq!(page.samples[0].heart_rate, Some(90));
    assert_eq!(page.samples[0].speed_meters_per_second, Some(2.8));
    assert_eq!(page.samples[1].t, 1001);
    assert_eq!(page.samples[1].heart_rate, Some(91));
    assert_eq!(page.samples[1].speed_meters_per_second, Some(3.0));

    let boolean = Tlv::encode(&[huabridge_proto::tlv::TlvField::new(0x01, vec![0x02])]);
    assert!(parse_supports_new_steps(&boolean).expect("flags"));

    // Pace, SpO2 and sections treat a successful empty reply as an empty page.
    let ok = Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
        0x7f,
        vec![0x00, 0x01, 0x86, 0xa0],
    )]);
    assert!(parse_pace(&ok).expect("pace").is_empty());
    assert!(parse_spo2(&ok).expect("spo2").is_empty());
    assert_eq!(parse_sections(&ok), Ok(SectionsReply::Sections(Vec::new())));
}

proptest! {
    #[test]
    fn workout_parsers_never_panic_on_arbitrary_payloads(
        payload in proptest::collection::vec(any::<u8>(), 0..512)
    ) {
        let _ = parse_supports_new_steps(&payload);
        let _ = parse_count(&payload);
        let _ = parse_number_list(&payload);
        let _ = parse_totals(&payload);
        let _ = parse_sample_page(&payload, 7);
        let _ = parse_pace(&payload);
        let _ = parse_spo2(&payload);
        let _ = parse_sections(&payload);
    }

    #[test]
    fn sample_decoder_never_panics_on_arbitrary_parameters(
        raw in proptest::collection::vec(any::<u8>(), 0..256),
        count in 0usize..64,
        interval in -1000i64..1000,
        base in 0i64..2_000_000_000,
        bitmap in any::<u16>(),
        inner_bitmap in any::<u32>(),
        inner_length in 0usize..64,
    ) {
        let samples = decode_samples(&raw, count, interval, base, bitmap, inner_bitmap, inner_length);
        prop_assert!(samples.len() <= count);
    }
}
