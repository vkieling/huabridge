//! Activity responder against `fixtures/data/activity.json`.
//!
//! The fixture cases are canned replies for `HuaweiActivityReader`; the decoder below is written
//! from `docs/data/activity.md` and validated against every fixture case before it is used on the
//! simulator's own replies.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

#[path = "s2a_common/mod.rs"]
mod common;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_sim::areas::SESSION_COMMAND_LIMIT;
use huabridge_sim::areas::activity::ActivityResponder;
use huabridge_sim::dataset::ActivitySampleTruth;

use common::{
    Responder, assert_ok, check, containers, context, dataset, handle_single, int, int16, request,
    result_code, tlv,
};

/// One decoded per-minute sample. Absent fields stay `None`, like the Swift sparse JSON.
#[derive(Debug, Default, PartialEq, Eq)]
struct Sample {
    steps: Option<u16>,
    kcal_raw: Option<u16>,
    distance: Option<u16>,
    heart_rate: Option<u8>,
    spo2: Option<u8>,
    resting_heart_rate: Option<u8>,
}

/// One decoded `07/0B` record.
#[derive(Debug, PartialEq, Eq)]
struct Record {
    index: u16,
    base: u32,
    samples: Vec<(u32, Sample)>,
}

#[test]
fn activity_decoders_match_the_fixture_cases() {
    let suite = huabridge_test_fixtures::load("data", "activity");
    suite.assert_all(|case| match case.name.as_str() {
        name if name.starts_with("step-sample-") => {
            let sample = decode_sample(&case.hex_in("dataHex"));
            let expected = case.json_out("sample");
            check(expected_u16(expected, "steps") == sample.steps, "steps")?;
            check(
                expected_u16(expected, "kcalRaw") == sample.kcal_raw,
                "kcalRaw",
            )?;
            check(expected_u8(expected, "hr") == sample.heart_rate, "hr")?;
            check(expected_u8(expected, "spo2") == sample.spo2, "spo2")?;
            check(
                expected_u8(expected, "rhr") == sample.resting_heart_rate,
                "rhr",
            )?;
            if let Some(kcal) = expected.get("kcal").and_then(serde_json::Value::as_f64) {
                let raw = f64::from(sample.kcal_raw.unwrap_or(0)) / 1_000.0;
                check(
                    (raw - kcal).abs() < f64::EPSILON,
                    "kcal is the scaled raw value",
                )?;
            }
            check(
                expected.get("m").and_then(serde_json::Value::as_u64)
                    == sample.distance.map(u64::from),
                "m",
            )
        }
        "totals-sums-nested-containers" => {
            let payload = canned(case, "7/3");
            let (steps, calories, distance) = decode_totals(&payload);
            let expected = case.json_out("output");
            check(number(expected, "steps") == u64::from(steps), "steps")?;
            check(
                number(expected, "calories") == u64::from(calories),
                "calories",
            )?;
            check(
                number(expected, "distanceMeters") == u64::from(distance),
                "distanceMeters",
            )
        }
        "step-records-decode-per-minute-samples" => {
            let payload = canned(case, "7/11");
            let record = decode_record(&payload);
            let expected = case.json_out("output");
            let expected = expected.as_array().expect("array of records");
            check(expected.len() == 1, "one record")?;
            let entry = &expected[0];
            check(
                entry.get("index").and_then(serde_json::Value::as_u64)
                    == Some(u64::from(record.index)),
                "index",
            )?;
            check(
                entry
                    .get("baseTimestamp")
                    .and_then(serde_json::Value::as_u64)
                    == Some(u64::from(record.base)),
                "baseTimestamp",
            )?;
            compare_samples(&record.samples, entry.get("samples"))
        }
        "step-record-count" => {
            let payload = canned(case, "7/10");
            check(
                case.json_out("count").as_u64() == Some(42),
                "fixture declares 42",
            )?;
            check(decode_count(&payload) == 42, "count decodes")
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn totals_reply_carries_the_dataset_day_totals() {
    let dataset = dataset(31);
    let mut responder = ActivityResponder::new(dataset.clone());
    let mut ctx = context(true);
    let payload = Tlv::encode_empty_tags(&[0x01]);
    let reply = handle_single(&mut responder, &request(0x07, 0x03, payload), &mut ctx);
    assert_ok(&reply);
    let (steps, calories, distance) = decode_totals(&reply.payload);
    assert_eq!(steps, dataset.activity.totals.steps);
    assert_eq!(calories, dataset.activity.totals.calories);
    assert_eq!(distance, dataset.activity.totals.distance_meters);
}

#[test]
fn count_and_every_index_reply_inside_the_full_window_match_the_dataset() {
    let dataset = dataset(31);
    let mut responder = ActivityResponder::new(dataset.clone());
    let mut ctx = context(true);

    let window_start = dataset.activity.records[0].start();
    let window_end = dataset.activity.records.last().expect("records").end();
    let count = request_count(&mut responder, &mut ctx, window_start, window_end);
    assert_eq!(count as usize, dataset.activity.records.len());

    for (index, expected) in dataset.activity.records.iter().enumerate() {
        let reply = request_step_record(&mut responder, &mut ctx, index as u32);
        assert_ok(&reply);
        let record = decode_record(&reply.payload);
        assert_eq!(record.index, expected.index);
        assert_eq!(record.base, expected.base_timestamp);
        assert_eq!(record.samples.len(), expected.samples.len());
        for ((timestamp, sample), truth) in record.samples.iter().zip(&expected.samples) {
            assert_eq!(*timestamp, truth.timestamp);
            assert_eq!(*sample, sample_from_truth(truth));
        }
    }
}

#[test]
fn an_index_is_relative_to_the_last_count_window() {
    let dataset = dataset(31);
    let mut responder = ActivityResponder::new(dataset.clone());
    let mut ctx = context(true);

    // A ten-record window: indexes must resolve inside it, not against the whole history.
    let first = 100_usize;
    let last = first + 9;
    let since = dataset.activity.records[first].start();
    let until = dataset.activity.records[last].end();
    assert_eq!(request_count(&mut responder, &mut ctx, since, until), 10);

    for offset in 0..10_u32 {
        let reply = request_step_record(&mut responder, &mut ctx, offset);
        let record = decode_record(&reply.payload);
        let truth = &dataset.activity.records[first + offset as usize];
        assert_eq!(record.base, truth.base_timestamp);
        assert_eq!(record.samples[0].0, truth.samples[0].timestamp);
    }

    // An index past the window is echoed but carries no samples.
    let reply = request_step_record(&mut responder, &mut ctx, 10);
    let outer = tlv(&reply.payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1);
    assert_eq!(int16(container[0].first(0x02).expect("index")), 10);
    assert!(
        containers(&container[0], 0x84).is_empty(),
        "no samples for an index past the window"
    );
}

#[test]
fn an_empty_window_counts_zero() {
    let dataset = dataset(31);
    let mut responder = ActivityResponder::new(dataset.clone());
    let mut ctx = context(true);
    let since = dataset.activity.records.last().expect("records").end() + 3_600;
    assert_eq!(
        request_count(&mut responder, &mut ctx, since, since + 60),
        0
    );
}

#[test]
fn session_too_long_refuses_every_activity_command() {
    let dataset = dataset(31);
    let mut responder = ActivityResponder::new(dataset);
    let mut ctx = context(true);
    ctx.commands_served = SESSION_COMMAND_LIMIT;
    for command in [0x03u8, 0x0a, 0x0b] {
        let reply = handle_single(
            &mut responder,
            &request(0x07, command, Vec::new()),
            &mut ctx,
        );
        assert_eq!(result_code(&reply), Some(0x0001_86a4));
    }
}

fn request_count<R: Responder>(
    responder: &mut R,
    ctx: &mut common::SimContext,
    since: u32,
    until: u32,
) -> u16 {
    let payload = Tlv::encode(&[
        TlvField::new(0x81, Vec::new()),
        TlvField::new(0x03, since.to_be_bytes()),
        TlvField::new(0x04, until.to_be_bytes()),
    ]);
    let reply = handle_single(responder, &request(0x07, 0x0a, payload), ctx);
    assert_ok(&reply);
    decode_count(&reply.payload)
}

fn request_step_record<R: Responder>(
    responder: &mut R,
    ctx: &mut common::SimContext,
    index: u32,
) -> Message {
    let payload = Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[TlvField::new(
            0x02,
            u16::try_from(index).expect("index").to_be_bytes(),
        )]),
    )]);
    handle_single(responder, &request(0x07, 0x0b, payload), ctx)
}

// Decoders written from `docs/data/activity.md`.

fn decode_sample(data: &[u8]) -> Sample {
    let mut sample = Sample::default();
    if data.is_empty() {
        return sample;
    }
    let mut offset = 0_usize;
    let bitmap1 = data[offset];
    offset += 1;
    let bitmap2 = if bitmap1 & 0x80 != 0 && data.len() > offset {
        offset += 1;
        data[offset - 1]
    } else {
        0
    };

    let mut bit = 0x01_u8;
    while bit != 0x80 {
        if bitmap1 & bit != 0 {
            let width = if bit == 0x20 || bit == 0x40 { 1 } else { 2 };
            let Some(value) = take(data, &mut offset, width) else {
                return sample;
            };
            let value = u16::try_from(value).expect("value fits u16");
            match bit {
                0x02 => sample.steps = Some(value),
                0x04 => sample.kcal_raw = Some(value),
                0x08 => sample.distance = Some(value),
                0x40 => sample.heart_rate = u8::try_from(value).ok(),
                _ => {}
            }
        }
        bit <<= 1;
    }

    if bitmap2 != 0 {
        let mut second = 0x01_u8;
        while second != 0x80 {
            if bitmap2 & second != 0 {
                let Some(value) = take(data, &mut offset, 1) else {
                    return sample;
                };
                let value = u8::try_from(value).expect("one byte");
                match second {
                    0x01 => sample.spo2 = Some(value),
                    0x02 => sample.resting_heart_rate = Some(value),
                    _ => {}
                }
            }
            second <<= 1;
        }
    }
    sample
}

fn take(data: &[u8], offset: &mut usize, width: usize) -> Option<u32> {
    if data.len() < *offset + width {
        return None;
    }
    let mut value = 0_u32;
    for &byte in &data[*offset..*offset + width] {
        value = (value << 8) | u32::from(byte);
    }
    *offset += width;
    Some(value)
}

fn decode_totals(payload: &[u8]) -> (u32, u16, u32) {
    let outer = tlv(payload);
    let mut steps = 0_u32;
    let mut calories = 0_u16;
    let mut distance = 0_u32;
    for container in containers(&outer, 0x81) {
        for item in containers(&container, 0x83) {
            if let Some(value) = item.first(0x05) {
                steps += int(value);
            }
            if let Some(value) = item.first(0x06) {
                calories = calories.saturating_add(int16(value));
            }
            if let Some(value) = item.first(0x07) {
                distance += int(value);
            }
        }
    }
    (steps, calories, distance)
}

fn decode_count(payload: &[u8]) -> u16 {
    let outer = tlv(payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1, "one 0x81 container");
    int16(container[0].first(0x02).expect("count"))
}

fn decode_record(payload: &[u8]) -> Record {
    let outer = tlv(payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1, "one 0x81 container");
    let container = &container[0];
    let index = int16(container.first(0x02).expect("index"));
    let base = int(container.first(0x03).expect("base timestamp"));
    let mut samples = Vec::new();
    for sub in containers(container, 0x84) {
        let offset = int(sub.first(0x05).expect("minute offset"));
        let data = sub.first(0x06).expect("sample data");
        samples.push((base + 60 * offset, decode_sample(data)));
    }
    Record {
        index,
        base,
        samples,
    }
}

fn sample_from_truth(truth: &ActivitySampleTruth) -> Sample {
    Sample {
        steps: Some(truth.steps),
        kcal_raw: Some(truth.calories_millicalories),
        distance: Some(truth.distance_meters),
        heart_rate: Some(truth.heart_rate),
        spo2: Some(truth.spo2),
        resting_heart_rate: Some(truth.resting_heart_rate),
    }
}

fn canned(case: &huabridge_test_fixtures::Case, key: &str) -> Vec<u8> {
    let value = case
        .json_in("responses")
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("{}: missing canned response {key}", case.name));
    hex::decode(value).expect("canned response is hex")
}

fn compare_samples(
    samples: &[(u32, Sample)],
    expected: Option<&serde_json::Value>,
) -> Result<(), String> {
    let expected = expected
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "expected samples".to_owned())?;
    if samples.len() != expected.len() {
        return Err(format!(
            "sample count {} vs {}",
            samples.len(),
            expected.len()
        ));
    }
    for ((timestamp, sample), entry) in samples.iter().zip(expected) {
        check(
            entry.get("t").and_then(serde_json::Value::as_u64) == Some(u64::from(*timestamp)),
            "sample time",
        )?;
        let pairs = [
            ("steps", sample.steps.map(u64::from)),
            ("kcalRaw", sample.kcal_raw.map(u64::from)),
            ("hr", sample.heart_rate.map(u64::from)),
            ("spo2", sample.spo2.map(u64::from)),
            ("rhr", sample.resting_heart_rate.map(u64::from)),
            ("m", sample.distance.map(u64::from)),
        ];
        for (key, actual) in pairs {
            let expected_value = entry.get(key).and_then(serde_json::Value::as_u64);
            check(actual == expected_value, key)?;
        }
    }
    Ok(())
}

fn number(value: &serde_json::Value, key: &str) -> u64 {
    value
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_else(|| panic!("missing {key}"))
}

fn expected_number(value: &serde_json::Value, key: &str) -> Option<u64> {
    value.get(key).and_then(serde_json::Value::as_u64)
}

fn expected_u16(value: &serde_json::Value, key: &str) -> Option<u16> {
    expected_number(value, key).and_then(|number| u16::try_from(number).ok())
}

fn expected_u8(value: &serde_json::Value, key: &str) -> Option<u8> {
    expected_number(value, key).and_then(|number| u8::try_from(number).ok())
}
