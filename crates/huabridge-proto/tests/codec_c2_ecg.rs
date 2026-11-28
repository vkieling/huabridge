//! Fixture and property tests for the ECG file parser (lane C2).
//!
//! The vectors come from `fixtures/files/ecg.json`, exported from the frozen Swift reference
//! (`macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift`). The `includeSamples` input
//! is the CLI's `--ecg-samples` switch.

use huabridge_proto::parsers::ecg::{parse, parse_with_limit};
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

#[test]
fn ecg_fixtures_match_the_swift_reference() {
    let suite = test_fixtures::load("files", "ecg");
    assert!(!suite.cases.is_empty());
    suite.assert_all(|case| {
        let parsed = parse(&case.hex_in("fileHex"), case.bool_in("includeSamples"));
        let actual =
            serde_json::to_value(&parsed).map_err(|error| format!("serialise ECG: {error}"))?;
        let expected = case.json_out("output");
        if json_matches(&actual, expected) {
            Ok(())
        } else {
            Err(format!("expected {expected}, got {actual}"))
        }
    });
}

#[test]
fn sample_cap_truncates_and_flags_the_record() {
    let mut body = Vec::new();
    body.extend_from_slice(&10u32.to_be_bytes());
    body.extend_from_slice(&20u32.to_be_bytes());
    body.extend_from_slice(&12u32.to_be_bytes());
    body.extend_from_slice(&[0u8; 32]);
    body.extend_from_slice(&0u32.to_be_bytes());
    body.extend_from_slice(&60u16.to_be_bytes());
    body.extend_from_slice(&[0, 0]);
    body.extend_from_slice(&0u32.to_be_bytes());
    for sample in [0.5f32, 1.5, 2.5] {
        body.extend_from_slice(&sample.to_le_bytes());
    }

    let mut file = Vec::new();
    file.extend_from_slice(&[0u8; 9]);
    file.extend_from_slice(&[0u8; 23]);
    file.extend_from_slice(&body);

    let parsed = parse_with_limit(&file, true, 2);
    let records = parsed.records.expect("records");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].sample_count, 3);
    assert_eq!(records[0].samples, Some(vec![0.5, 1.5]));
    assert_eq!(records[0].samples_truncated, Some(true));
}

proptest! {
    #[test]
    fn ecg_parser_never_panics(
        file in proptest::collection::vec(any::<u8>(), 0..1024),
        include_samples in any::<bool>(),
        maximum in 0usize..32,
    ) {
        let parsed = parse_with_limit(&file, include_samples, maximum);
        prop_assert!(parsed.error.is_some() || parsed.version.is_some());
    }

    #[test]
    fn ecg_default_parser_never_panics(
        file in proptest::collection::vec(any::<u8>(), 0..1024),
        include_samples in any::<bool>(),
    ) {
        let _ = parse(&file, include_samples);
    }
}
