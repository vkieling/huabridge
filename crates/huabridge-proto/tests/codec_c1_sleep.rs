//! Fixture tests for the basic-sleep codec (`fixtures/data/sleep.json`).

use huabridge_proto::Tlv;
use huabridge_proto::codec::sleep::{
    assemble, parse_sleep_periods, parse_sleep_record, sleep_type_name,
};
use huabridge_test_fixtures as fixtures;
use proptest::prelude::*;
use serde::Serialize;
use serde_json::Value;

/// Serializes a model the way the CLI does before comparing it with the fixture.
fn to_value<T: Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|error| error.to_string())
}

/// Compares one expected object with one serialized model.
fn check(case: &fixtures::Case, key: &str, actual: &Value) -> Result<(), String> {
    let expected = case.json_out(key);
    if expected == actual {
        Ok(())
    } else {
        Err(format!("{key}: expected {expected}, got {actual}"))
    }
}

/// Decodes one lowercase hex input field.
fn hex_input(case: &fixtures::Case, key: &str) -> Result<Vec<u8>, String> {
    let text = case
        .input
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("input.{key} is not a string"))?;
    hex::decode(text).map_err(|error| format!("input.{key}: {error}"))
}

/// Decodes one response of a fixture case by its `service/command` key.
fn response(case: &fixtures::Case, key: &str) -> Result<Vec<u8>, String> {
    let text = case
        .input
        .get("responses")
        .and_then(|responses| responses.get(key))
        .and_then(Value::as_str)
        .ok_or_else(|| format!("input.responses.{key} is missing"))?;
    hex::decode(text).map_err(|error| format!("input.responses.{key}: {error}"))
}

#[test]
fn sleep_fixture_cases_match_the_swift_reader() {
    let suite = fixtures::load("data", "sleep");
    suite.assert_all(|case| {
        if case.input.get("payloadHex").is_some() {
            let payload = hex_input(case, "payloadHex")?;
            let container = Tlv::parse(&payload).map_err(|error| error.to_string())?;
            let periods = to_value(&parse_sleep_periods(&container))?;
            return check(case, "periods", &periods);
        }

        // `read-sleep-basic`: the count reply, then one indexed record reply.
        let count = huabridge_proto::codec::activity::parse_sleep_count(&response(case, "7/12")?)
            .map_err(|error| error.to_string())?;
        let record =
            parse_sleep_record(&response(case, "7/13")?, 0).map_err(|error| error.to_string())?;
        let since = i64::try_from(case.u64_in("since")).map_err(|error| error.to_string())?;
        let until = i64::try_from(case.u64_in("until")).map_err(|error| error.to_string())?;
        let max_records =
            usize::try_from(case.u64_in("maxRecords")).map_err(|error| error.to_string())?;
        let read = assemble(since, until, count, max_records, vec![record]);
        let actual = to_value(&read)?;
        check(case, "output", &actual)
    });
}

#[test]
fn truncation_compares_the_watch_count_with_the_limit() {
    let record = parse_sleep_record(
        &hex::decode("811102020000830b04010605066553f100005a").expect("fixture hex"),
        0,
    )
    .expect("valid reply");
    let read = assemble(1_700_000_000, 1_700_003_600, 3, 1, vec![record.clone()]);
    assert!(read.records_truncated);
    assert_eq!(read.record_count, 3);
    assert_eq!(read.periods, read.records[0].periods);

    let complete = assemble(1_700_000_000, 1_700_003_600, 1, 1, vec![record]);
    assert!(!complete.records_truncated);
}

#[test]
fn undocumented_stage_codes_are_unknown() {
    // docs/data/fit4-observed.md quirk 5: the Fit 4 uses 1/2/3 and TruSleep status 5.
    for code in [1, 2, 3, 5, 0x08] {
        assert_eq!(sleep_type_name(code), "unknown", "code {code}");
    }
    assert_eq!(sleep_type_name(0x06), "light");
    assert_eq!(sleep_type_name(0x07), "deep");
}

proptest! {
    #[test]
    fn arbitrary_payloads_never_panic(payload in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = parse_sleep_record(&payload, 0);
        let _ = parse_sleep_record(&payload, i64::MAX);
        if let Ok(container) = Tlv::parse(&payload) {
            let periods = parse_sleep_periods(&container);
            let _ = assemble(0, 0, 0, 0, vec![huabridge_proto::codec::sleep::SleepRecord {
                index: 0,
                periods,
            }]);
        }
    }
}
