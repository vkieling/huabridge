//! Fixture and property tests for the PDR track parser.
//!
//! The vectors come from `fixtures/files/pdr.json`, exported from the frozen Swift reference
//! (`macos/Tests/HuaweiFitCLITests/FixtureExport/FileFixtures.swift`).

use huabridge_proto::parsers::pdr::parse;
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
fn pdr_fixtures_match_the_swift_reference() {
    let suite = huabridge_test_fixtures::load("files", "pdr");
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

proptest! {
    #[test]
    fn pdr_parser_never_panics(file in proptest::collection::vec(any::<u8>(), 0..512)) {
        let track = parse(&file);
        prop_assert!(track.error.is_some() || track.points.is_some());
    }
}
