//! Fixture tests for the activity codec (`fixtures/data/activity.json`).

use huabridge_proto::codec::activity::{
    StepSample, decode_step_sample, parse_sleep_count, parse_step_count, parse_step_record,
    parse_totals,
};
use huabridge_test_fixtures as fixtures;
use proptest::prelude::*;
use serde::Serialize;
use serde_json::{Value, json};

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

/// Returns the only response of a fixture case and decodes it.
fn single_response(case: &fixtures::Case) -> Result<(String, Vec<u8>), String> {
    let responses = case
        .input
        .get("responses")
        .and_then(Value::as_object)
        .ok_or_else(|| "input.responses is not an object".to_owned())?;
    let (key, value) = responses
        .iter()
        .next()
        .ok_or_else(|| "input.responses is empty".to_owned())?;
    let text = value
        .as_str()
        .ok_or_else(|| format!("input.responses.{key} is not a string"))?;
    let payload = hex::decode(text).map_err(|error| format!("input.responses.{key}: {error}"))?;
    Ok((key.clone(), payload))
}

#[test]
fn activity_fixture_cases_match_the_swift_reader() {
    let suite = fixtures::load("data", "activity");
    suite.assert_all(|case| {
        if case.input.get("dataHex").is_some() {
            let bytes = hex_input(case, "dataHex")?;
            let mut sample = StepSample::new(1);
            decode_step_sample(&bytes, &mut sample);
            let actual = to_value(&sample)?;
            return check(case, "sample", &actual);
        }

        let (request, payload) = single_response(case)?;
        match request.as_str() {
            "7/3" => {
                let totals = to_value(&parse_totals(&payload).map_err(|error| error.to_string())?)?;
                check(case, "output", &totals)
            }
            "7/10" => check(
                case,
                "count",
                &json!(parse_step_count(&payload).map_err(|error| error.to_string())?),
            ),
            "7/11" => {
                let record = parse_step_record(&payload, 0).map_err(|error| error.to_string())?;
                let records = to_value(&vec![record])?;
                check(case, "output", &records)
            }
            other => Err(format!("unhandled response key {other}")),
        }
    });
}

#[test]
fn sleep_record_count_parser_is_the_same_exchange() {
    // The sleep count command shares `recordCount`; the fixture lives in data/sleep.json but the
    // parser is this module's, so a wrong error label would otherwise go unnoticed.
    let payload = hex::decode("810402020001").expect("fixture hex");
    assert_eq!(parse_sleep_count(&payload).expect("valid reply"), 1);
    let wrong = hex::decode("7f04000186aa").expect("fixture hex");
    assert_eq!(
        parse_sleep_count(&wrong).expect_err("refused").to_string(),
        "The watch rejected 07/0C (0x000186aa)."
    );
}

proptest! {
    #[test]
    fn arbitrary_payloads_never_panic(payload in proptest::collection::vec(any::<u8>(), 0..512)) {
        let _ = parse_totals(&payload);
        let _ = parse_step_count(&payload);
        let _ = parse_sleep_count(&payload);
        let _ = parse_step_record(&payload, 0);
        let _ = parse_step_record(&payload, u16::MAX);
        let mut sample = StepSample::new(0);
        decode_step_sample(&payload, &mut sample);
    }
}
