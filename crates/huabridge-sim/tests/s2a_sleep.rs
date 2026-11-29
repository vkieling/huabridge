//! Sleep responder against `fixtures/data/sleep.json`.
//!
//! Only the basic `07/0C`/`07/0D` periods are covered here; TruSleep files belong to `files`.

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
use huabridge_sim::areas::sleep::SleepResponder;
use huabridge_sim::dataset::SleepPeriodTruth;

use common::{
    Responder, SimContext, assert_ok, check, containers, context, dataset, handle_single, int,
    int16, request, result_code, tlv,
};

/// One decoded sleep period.
#[derive(Debug, PartialEq, Eq)]
struct Period {
    type_code: u8,
    start: u32,
    minutes: u16,
}

#[test]
fn sleep_decoders_match_the_fixture_cases() {
    let suite = huabridge_test_fixtures::load("data", "sleep");
    suite.assert_all(|case| match case.name.as_str() {
        "container-light-period" | "container-multiple-and-unknown-types" => {
            let periods = decode_periods(&case.hex_in("payloadHex"));
            compare_periods(&periods, case.json_out("periods"))
        }
        "read-sleep-basic" => {
            let count = decode_count(&canned(case, "7/12"));
            check(
                case.json_out("output")
                    .get("recordCount")
                    .and_then(serde_json::Value::as_u64)
                    == Some(u64::from(count)),
                "recordCount",
            )?;

            let (index, periods) = decode_record(&canned(case, "7/13"));
            check(index == 0, "index")?;
            let expected = case
                .json_out("output")
                .get("records")
                .and_then(serde_json::Value::as_array)
                .expect("records");
            check(expected.len() == 1, "one record")?;
            compare_periods(&periods, expected[0].get("periods").expect("periods"))
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn count_and_every_index_reply_match_the_dataset() {
    let dataset = dataset(41);
    assert_eq!(dataset.sleep.records.len(), 126);

    let mut responder = SleepResponder::new(dataset.clone());
    let mut ctx = context(true);
    let count = request_count(
        &mut responder,
        &mut ctx,
        dataset.sleep.since,
        dataset.sleep.until,
    );
    assert_eq!(usize::from(count), dataset.sleep.records.len());

    for (index, expected) in dataset.sleep.records.iter().enumerate() {
        let reply = request_record(&mut responder, &mut ctx, index as u32);
        assert_ok(&reply);
        let (decoded_index, periods) = decode_record(&reply.payload);
        assert_eq!(usize::from(decoded_index), index);
        assert_eq!(periods.len(), expected.periods.len());
        for (period, truth) in periods.iter().zip(&expected.periods) {
            assert_eq!(*period, period_from_truth(truth));
        }
    }
}

#[test]
fn an_index_is_relative_to_the_last_count_window() {
    let dataset = dataset(41);
    let mut responder = SleepResponder::new(dataset.clone());
    let mut ctx = context(true);

    let first = 40_usize;
    let last = first + 5;
    let since = dataset.sleep.records[first].start();
    let until = dataset.sleep.records[last].end();
    assert_eq!(request_count(&mut responder, &mut ctx, since, until), 6);

    for offset in 0..6_u32 {
        let reply = request_record(&mut responder, &mut ctx, offset);
        let (_, periods) = decode_record(&reply.payload);
        let truth = &dataset.sleep.records[first + offset as usize];
        assert_eq!(periods[0].start, truth.periods[0].start);
        assert_eq!(periods[0].type_code, truth.periods[0].type_code);
    }
}

#[test]
fn replies_carry_the_observed_stage_codes_and_keep_unknown_ones_raw() {
    let dataset = dataset(41);
    let mut responder = SleepResponder::new(dataset.clone());
    let mut ctx = context(true);
    let mut seen = std::collections::BTreeSet::new();
    for index in 0..dataset.sleep.records.len() {
        let reply = request_record(&mut responder, &mut ctx, index as u32);
        for period in decode_record(&reply.payload).1 {
            seen.insert(period.type_code);
        }
    }
    assert!(seen.contains(&6), "the demo still has light sleep");
    assert!(seen.contains(&7), "the demo still has deep sleep");
    assert!(seen.contains(&1));
    assert!(seen.contains(&2));
    assert!(seen.contains(&3));
    assert!(seen.iter().all(|code| (1..=7).contains(code)));
}

#[test]
fn session_too_long_refuses_every_sleep_command() {
    let dataset = dataset(41);
    let mut responder = SleepResponder::new(dataset);
    let mut ctx = context(true);
    ctx.commands_served = SESSION_COMMAND_LIMIT;
    for command in [0x0cu8, 0x0d] {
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
    ctx: &mut SimContext,
    since: u32,
    until: u32,
) -> u16 {
    let payload = Tlv::encode(&[
        TlvField::new(0x81, Vec::new()),
        TlvField::new(0x03, since.to_be_bytes()),
        TlvField::new(0x04, until.to_be_bytes()),
    ]);
    let reply = handle_single(responder, &request(0x07, 0x0c, payload), ctx);
    assert_ok(&reply);
    decode_count(&reply.payload)
}

fn request_record<R: Responder>(responder: &mut R, ctx: &mut SimContext, index: u32) -> Message {
    let payload = Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[TlvField::new(
            0x02,
            u16::try_from(index).expect("index").to_be_bytes(),
        )]),
    )]);
    handle_single(responder, &request(0x07, 0x0d, payload), ctx)
}

// Decoders written from `docs/data/sleep.md`.

fn decode_periods(container: &[u8]) -> Vec<Period> {
    let container = tlv(container);
    let mut periods = Vec::new();
    for sub in containers(&container, 0x83) {
        let type_code = sub.first(0x04).expect("type")[0];
        let stamp = sub.first(0x05).expect("timestamp");
        if stamp.len() != 6 {
            // The Swift parser skips periods whose tag 05 is not six bytes.
            continue;
        }
        periods.push(Period {
            type_code,
            start: int(&stamp[0..4]),
            minutes: int16(&stamp[4..6]),
        });
    }
    periods
}

fn decode_count(payload: &[u8]) -> u16 {
    let outer = tlv(payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1);
    int16(container[0].first(0x02).expect("count"))
}

fn decode_record(payload: &[u8]) -> (u16, Vec<Period>) {
    let outer = tlv(payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1);
    let index = int16(container[0].first(0x02).expect("index"));
    let mut periods = Vec::new();
    for sub in containers(&container[0], 0x83) {
        let stamp = sub.first(0x05).expect("timestamp");
        if stamp.len() != 6 {
            continue;
        }
        periods.push(Period {
            type_code: sub.first(0x04).expect("type")[0],
            start: int(&stamp[0..4]),
            minutes: int16(&stamp[4..6]),
        });
    }
    (index, periods)
}

fn period_from_truth(truth: &SleepPeriodTruth) -> Period {
    Period {
        type_code: truth.type_code,
        start: truth.start,
        minutes: truth.minutes,
    }
}

fn compare_periods(periods: &[Period], expected: &serde_json::Value) -> Result<(), String> {
    let expected = expected
        .as_array()
        .ok_or_else(|| "expected periods".to_owned())?;
    if periods.len() != expected.len() {
        return Err(format!(
            "period count {} vs {}",
            periods.len(),
            expected.len()
        ));
    }
    for (period, entry) in periods.iter().zip(expected) {
        check(
            entry.get("typeCode").and_then(serde_json::Value::as_u64)
                == Some(u64::from(period.type_code)),
            "typeCode",
        )?;
        check(
            entry.get("start").and_then(serde_json::Value::as_u64) == Some(u64::from(period.start)),
            "start",
        )?;
        check(
            entry.get("minutes").and_then(serde_json::Value::as_u64)
                == Some(u64::from(period.minutes)),
            "minutes",
        )?;
        let expected_type = match period.type_code {
            0x06 => "light",
            0x07 => "deep",
            _ => "unknown",
        };
        check(
            entry.get("type").and_then(serde_json::Value::as_str) == Some(expected_type),
            "type",
        )?;
        check(
            entry.get("end").and_then(serde_json::Value::as_u64)
                == Some(u64::from(period.start) + u64::from(period.minutes) * 60),
            "end",
        )?;
    }
    Ok(())
}

fn canned(case: &huabridge_test_fixtures::Case, key: &str) -> Vec<u8> {
    let value = case
        .json_in("responses")
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("{}: missing canned response {key}", case.name));
    hex::decode(value).expect("canned response is hex")
}
