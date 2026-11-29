//! Fixture tests for the `sequence_data` parser (`fixtures/files/sequence-data.json`).

use huabridge_proto::Tlv;
use huabridge_proto::parsers::sequence::{
    SequenceError, SequenceHeader, SequenceRecord, parse_sequence, sleep_stages, sleep_summary,
};
use huabridge_proto::tlv::TlvField;
use huabridge_test_fixtures as fixtures;
use proptest::prelude::*;
use serde_json::{Value, json};

/// Decodes one lowercase hex input field.
fn hex_input(case: &fixtures::Case, key: &str) -> Result<Vec<u8>, String> {
    let text = case
        .input
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("input.{key} is not a string"))?;
    hex::decode(text).map_err(|error| format!("input.{key}: {error}"))
}

/// The fixture's stable error `kind` for a Rust error.
fn error_kind(error: &SequenceError) -> &'static str {
    match error {
        SequenceError::Malformed(_) | SequenceError::Packet(_) => "malformed",
    }
}

/// Compares one expected object with the value the parsers produced.
fn check(case: &fixtures::Case, key: &str, actual: &Value) -> Result<(), String> {
    let expected = case.json_out(key);
    if expected == actual {
        Ok(())
    } else {
        Err(format!("{key}: expected {expected}, got {actual}"))
    }
}

/// Serializes a model before comparing it with the fixture.
fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

#[test]
fn sequence_fixture_cases_match_the_swift_parser() {
    let suite = fixtures::load("files", "sequence-data");
    suite.assert_all(|case| {
        if case.input.get("fileHex").is_some() {
            let data = hex_input(case, "fileHex")?;
            let expects_error = case.expected.get("error").is_some();
            let parsed = parse_sequence(&data);
            if expects_error {
                let error = parsed.err().ok_or("parsed a file the fixture rejects")?;
                return check(
                    case,
                    "error",
                    &json!({"kind": error_kind(&error), "description": error.to_string()}),
                );
            }
            let file = parsed.map_err(|error| error.to_string())?;
            if case.expected.get("recordCount").is_some() {
                return check(case, "recordCount", &json!(file.records.len()));
            }
            let record = file
                .records
                .first()
                .ok_or("fixture expects one complete record")?;
            check(case, "header", &header_json(&file.header))?;
            check(case, "records", &json!([record_json(record)]))?;
            let summary = sleep_summary(&record.summary).map_err(|error| error.to_string())?;
            check(case, "sleepSummary", &to_value(&summary)?)?;
            check(
                case,
                "sleepStages",
                &to_value(&sleep_stages(&record.details, i64::from(record.start)))?,
            )
        } else if case.input.get("summaryHex").is_some() {
            let summary = sleep_summary(&hex_input(case, "summaryHex")?)
                .map_err(|error| error.to_string())?;
            check(case, "output", &to_value(&summary)?)
        } else {
            let details = hex_input(case, "detailsHex")?;
            let start = i64::try_from(case.u64_in("start")).map_err(|error| error.to_string())?;
            check(case, "stages", &to_value(&sleep_stages(&details, start))?)
        }
    });
}

#[test]
fn short_files_keep_the_swift_description() {
    let error = parse_sequence(&[0x00; 10]).expect_err("too short");
    assert_eq!(error_kind(&error), "malformed");
    assert_eq!(
        error.to_string(),
        "Malformed Huawei data: sequence file is shorter than its header"
    );
}

#[test]
fn the_missing_float_marker_is_not_a_summary_value() {
    // Dictionary 700013786 is validData; `0xBF800000` is the watch's float -1 for "missing".
    let summary = summary_for(700_013_786, &[0xbf, 0x80, 0x00, 0x00]);
    let parsed = sleep_summary(&summary).expect("valid summary");
    assert_eq!(parsed.get("validData"), None);
    assert!(parsed.is_empty());
}

#[test]
fn an_unknown_dictionary_id_is_unmapped_and_unsigned_valid_data_stays_positive() {
    // 700013999 is not in the table.
    let summary = summary_for(700_013_999, &[0x00, 0x00, 0x00, 0x07]);
    let parsed = sleep_summary(&summary).expect("valid summary");
    let unmapped = parsed.unmapped().expect("unknown ids are kept");
    assert_eq!(
        unmapped.get("700013999"),
        Some(&huabridge_proto::parsers::sequence::SequenceValue::Integer(
            7
        ))
    );

    // `validData` is decoded as an unsigned integer, so the negative-value correction in
    // Gadgetbridge's `correctSummary` is unreachable; the Swift cast has the same result.
    let mut raw_valid = summary_for(700_013_786, &[0xff, 0xff, 0xff, 0xff]);
    raw_valid.extend_from_slice(&summary_for(700_013_245, &[0x00, 0x00, 0x00, 0x58]));
    let parsed = sleep_summary(&raw_valid).expect("valid summary");
    assert_eq!(parsed.integer("validData"), Some(4_294_967_295));
    assert_eq!(parsed.integer("sleepScore"), Some(88));
    assert_eq!(parsed.get("bedTime"), None);
}

#[test]
fn stage_blocks_that_are_not_whole_records_are_rejected() {
    assert!(sleep_stages(&[], 0).is_empty());
    assert!(sleep_stages(&[0x00; 6], 0).is_empty());
    // A zero status and a duration that is not a whole minute are both skipped.
    let details = [
        0x3c, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // 60 s, status 0
        0x2d, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, // 45 s, not a whole minute
    ];
    assert!(sleep_stages(&details, 0).is_empty());
}

/// Builds a one-entry summary TLV for `dict_id` with `value`.
fn summary_for(dict_id: u32, value: &[u8]) -> Vec<u8> {
    Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[TlvField::new(
            0x82,
            Tlv::encode(&[
                TlvField::new(0x03, dict_id.to_be_bytes().to_vec()),
                TlvField::new(0x04, vec![0x01]),
                TlvField::new(0x05, value.to_vec()),
            ]),
        )]),
    )])
}

/// Serializes a header with the fixture's key names.
fn header_json(header: &SequenceHeader) -> Value {
    json!({
        "dataSize": header.data_size,
        "dictID": header.dict_id,
        "fileType": header.file_type,
        "fileVersion": header.file_version,
        "extraHex": hex::encode(header.extra),
    })
}

/// Serializes a record with the fixture's key names.
fn record_json(record: &SequenceRecord) -> Value {
    json!({
        "start": record.start,
        "end": record.end,
        "dataVersion": record.data_version,
        "summaryType": record.summary_type,
        "summaryHex": hex::encode(&record.summary),
        "detailsHex": hex::encode(&record.details),
    })
}

proptest! {
    #[test]
    fn arbitrary_files_never_panic(data in proptest::collection::vec(any::<u8>(), 0..1024)) {
        if let Ok(file) = parse_sequence(&data) {
            for record in &file.records {
                let _ = sleep_summary(&record.summary);
                let _ = sleep_stages(&record.details, i64::from(record.start));
            }
        }
        let _ = sleep_summary(&data);
        let _ = sleep_stages(&data, i64::from(i32::MIN));
    }
}
