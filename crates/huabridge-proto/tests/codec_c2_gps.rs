//! Fixture and property tests for the GPS track parser.
//!
//! The vectors come from `fixtures/files/gps.json`, exported from the frozen Swift reference
//! (`macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift`).

use huabridge_proto::parsers::gps::parse;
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
fn gps_fixtures_match_the_swift_reference() {
    let suite = huabridge_test_fixtures::load("files", "gps");
    assert!(!suite.cases.is_empty());
    suite.assert_all(|case| {
        let track = parse(&case.hex_in("fileHex"));
        let actual =
            serde_json::to_value(&track).map_err(|error| format!("serialise track: {error}"))?;
        let expected = case.json_out("output");
        if json_matches(&actual, expected) {
            Ok(())
        } else {
            Err(format!("expected {expected}, got {actual}"))
        }
    });
}

#[test]
fn an_empty_track_still_reports_the_altitude_flag() {
    let mut file = vec![0u8; 0x20];
    file.push(0x00);
    file.extend_from_slice(&0i32.to_le_bytes());
    file.extend_from_slice(&0.0f64.to_le_bytes());
    file.extend_from_slice(&0.0f64.to_le_bytes());
    while file.len() < 63 {
        file.push(0);
    }
    let track = parse(&file);
    assert_eq!(track.altitude_supported, Some(false));
    assert_eq!(track.points, Some(Vec::new()));
    assert_eq!(track.error, None);
}

proptest! {
    #[test]
    fn gps_parser_never_panics(file in proptest::collection::vec(any::<u8>(), 0..512)) {
        let track = parse(&file);
        prop_assert!(track.error.is_some() || track.points.is_some());
    }
}
