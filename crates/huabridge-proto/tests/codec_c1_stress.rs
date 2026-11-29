//! Fixture tests for the `rrisqi_data.bin` stress parser (`fixtures/files/stress.json`).

use huabridge_proto::parsers::stress::{StressParse, parse};
use huabridge_test_fixtures as fixtures;
use proptest::prelude::*;
use serde_json::Value;

#[test]
fn stress_fixture_cases_match_the_swift_parser() {
    let suite = fixtures::load("files", "stress");
    suite.assert_all(|case| {
        let text = case
            .input
            .get("fileHex")
            .and_then(Value::as_str)
            .ok_or_else(|| "input.fileHex is not a string".to_owned())?;
        let bytes = hex::decode(text).map_err(|error| error.to_string())?;
        let parsed = parse(&bytes);
        let actual = serde_json::to_value(&parsed).map_err(|error| error.to_string())?;
        let expected = case.json_out("output");
        if &actual == expected {
            Ok(())
        } else {
            Err(format!("expected {expected}, got {actual}"))
        }
    });
}

#[test]
fn the_fit4_version_is_a_typed_unsupported_result() {
    // docs/data/fit4-observed.md: the stress file uses an unparsed version (3584).
    let mut file = vec![0u8; 48];
    file[12..14].copy_from_slice(&3584u16.to_be_bytes());
    let parsed = parse(&file);
    assert!(parsed.is_unsupported_version());
    assert_eq!(parsed.header().map(|header| header.version), Some(3584));
    let json: Value = serde_json::to_value(&parsed).expect("serializes");
    assert_eq!(
        json,
        serde_json::json!({
            "version": 3584,
            "fileSize": 0,
            "bitmap": 0,
            "note": "only version 3 is parsed by Gadgetbridge",
        })
    );
}

#[test]
fn a_short_file_is_reported_not_thrown() {
    let parsed = parse(&[0x00; 20]);
    assert_eq!(parsed, StressParse::TooShort);
    assert_eq!(
        serde_json::to_value(&parsed).expect("serializes"),
        serde_json::json!({"error": "stress file is shorter than its header"})
    );
}

#[test]
fn zero_intervals_are_skipped_and_file_order_is_kept() {
    let mut file = vec![0u8; 48];
    file[13] = 3;
    for index in 0..3u32 {
        file.extend_from_slice(&index.to_be_bytes());
        file.extend_from_slice(&(1_700_000_060 + index * 60).to_be_bytes());
        file.extend_from_slice(&7u32.to_be_bytes());
        file.extend_from_slice(&[55, 2, 0, 0, 1, 1]);
        file.extend_from_slice(&[0u8; 48]);
    }
    let parsed = parse(&file);
    let entries = parsed.entries();
    // The entry with start == 0 is dropped; the others stay in file order (no sort).
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].end, 1_700_000_120);
    assert_eq!(entries[1].end, 1_700_000_180);
}

proptest! {
    #[test]
    fn arbitrary_files_never_panic(data in proptest::collection::vec(any::<u8>(), 0..2048)) {
        let parsed = parse(&data);
        let _ = serde_json::to_value(&parsed).expect("stress output serializes");
    }
}
