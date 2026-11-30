//! Workouts responder against `fixtures/data/workouts.json`.
//!
//! The fixture holds canned `17/08` containers and `17/0A` sample payloads. Both decoders are
//! written from `docs/data/workouts.md` and proven against those cases before the same decoders
//! are applied to the simulator's replies.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

#[path = "s2a_common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_sim::areas::SESSION_COMMAND_LIMIT;
use huabridge_sim::areas::workouts::{WORKOUT_WINDOW_LIMIT_SECONDS, WorkoutsResponder};
use huabridge_sim::dataset::{LONG_RUN_MAX_MET, PaceBlockTruth, Spo2PointTruth};

use common::{
    Responder, SimContext, assert_ok, check, containers, context, dataset, handle_single, int,
    signed32, tlv,
};

/// Decoded `17/08` summary.
#[derive(Debug, Default)]
struct Summary {
    number: Option<u16>,
    status: Option<u8>,
    start: Option<u32>,
    end: Option<u32>,
    calories: Option<u32>,
    distance: Option<u32>,
    steps: Option<u32>,
    total_time: Option<u32>,
    duration: Option<u32>,
    elevation_gain: Option<i32>,
    elevation_loss: Option<i32>,
    max_altitude: Option<i32>,
    min_altitude: Option<i32>,
    min_heart_rate: Option<u8>,
    max_heart_rate: Option<u8>,
    workout_load: Option<u16>,
    aerobic_effect_tenths: Option<u16>,
    anaerobic_effect_tenths: Option<u8>,
    max_met: Option<u32>,
    recovery_time_minutes: Option<u16>,
    activity_type: Option<u8>,
}

impl Summary {
    fn vo2_max(&self) -> f64 {
        f64::from(self.max_met.unwrap_or(0)) * 3.5 / 65_536.0
    }
}

/// One decoded `17/0A` page.
#[derive(Debug)]
struct SamplePage {
    workout: u16,
    data_number: u16,
    base: u32,
    interval: u8,
    bitmap: u16,
    samples: Vec<BTreeMap<&'static str, f64>>,
}

#[test]
fn workout_decoders_match_the_fixture_cases() {
    let suite = huabridge_test_fixtures::load("data", "workouts");
    suite.assert_all(|case| match case.name.as_str() {
        "summary-computes-vo2max-from-max-met"
        | "summary-activity-type-table"
        | "summary-unknown-activity-type" => {
            let summary = summary_from_container(&case.hex_in("containerPayloadHex"));
            compare_summary(&summary, case.json_out("output"))
        }
        "samples-heart-rate-speed-altitude" | "samples-inner-block" => {
            let raw = case.hex_in("rawHex");
            let samples = decode_samples(
                &raw,
                u32::try_from(case.u64_in("count")).expect("count"),
                u8::try_from(case.u64_in("interval")).expect("interval"),
                u32::try_from(case.u64_in("base")).expect("base"),
                u16::try_from(case.u64_in("bitmap")).expect("bitmap"),
                u32::try_from(case.u64_in("innerBitmap")).expect("inner bitmap") as u16,
                u32::try_from(case.u64_in("innerLength")).expect("inner length"),
            );
            compare_sample_maps(&samples, case.json_out("samples"))
        }
        "summary-via-17-08" => {
            let payload = canned(case, "23/8");
            let summary = summary_from_reply(&payload);
            compare_summary(&summary, case.json_out("output"))
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn capability_advertises_new_steps() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset);
    let mut ctx = context(true);
    let reply = handle_single(
        &mut responder,
        &request_top_level(0x15, Vec::new()),
        &mut ctx,
    );
    assert_ok(&reply);
    let flags = tlv(&reply.payload).first(0x01).map(int).expect("flags");
    assert_eq!(flags & 0x02, 0x02);
}

#[test]
fn count_and_list_cover_the_thirty_day_window() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset.clone());
    let mut ctx = context(true);

    let now_epoch = u32::try_from(common::NOW_EPOCH).expect("epoch");
    let since = dataset.workouts.workouts[0].start.saturating_sub(3_600);
    let (count, entries) = request_count(&mut responder, &mut ctx, since, now_epoch);
    assert_eq!(usize::from(count), dataset.workouts.workouts.len());
    assert_eq!(entries.len(), dataset.workouts.workouts.len());

    for (entry, truth) in entries.iter().zip(&dataset.workouts.workouts) {
        assert_eq!(entry.number, truth.number);
        assert_eq!(usize::from(entry.data_count), truth.data_pages.len());
        assert_eq!(usize::from(entry.pace_count), truth.pace_pages.len());
        assert_eq!(usize::from(entry.spo2_count), truth.spo2_pages.len());
        assert_eq!(
            usize::from(entry.sections_count),
            truth.sections_pages.len()
        );
        assert_eq!(entry.trajectories, truth.has_trajectory());
        assert!(!entry.diving);
    }
}

#[test]
fn a_window_wider_than_the_limit_returns_the_no_data_code() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset);
    let mut ctx = context(true);
    let now_epoch = u32::try_from(common::NOW_EPOCH).expect("epoch");

    let (reply, _) = request_count_raw(&mut responder, &mut ctx, 0, now_epoch);
    assert_eq!(common::result_code(&reply), Some(0x0001_e079));
    assert!(now_epoch > WORKOUT_WINDOW_LIMIT_SECONDS);

    let (reply, _) = request_count_raw(&mut responder, &mut ctx, 100, 100);
    assert_eq!(common::result_code(&reply), Some(0x0001_e079));
}

#[test]
fn every_summary_reply_matches_the_dataset() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset.clone());
    let mut ctx = context(true);

    for truth in &dataset.workouts.workouts {
        let payload = Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(0x02, truth.number.to_be_bytes())]),
        )]);
        let reply = handle_single(&mut responder, &request_container(0x08, payload), &mut ctx);
        assert_ok(&reply);
        let summary = summary_from_reply(&reply.payload);
        assert_eq!(summary.number, Some(truth.number));
        assert_eq!(summary.status, Some(truth.status));
        assert_eq!(summary.start, Some(truth.start));
        assert_eq!(summary.end, Some(truth.end));
        assert_eq!(summary.calories, Some(truth.calories));
        assert_eq!(summary.distance, Some(truth.distance_meters));
        assert_eq!(summary.steps, Some(truth.steps));
        assert_eq!(summary.total_time, Some(truth.total_time));
        assert_eq!(summary.duration, Some(truth.duration_seconds));
        assert_eq!(summary.elevation_gain, Some(truth.elevation_gain_tenths));
        assert_eq!(summary.elevation_loss, Some(truth.elevation_loss_tenths));
        assert_eq!(summary.max_altitude, Some(truth.max_altitude_tenths));
        assert_eq!(summary.min_altitude, Some(truth.min_altitude_tenths));
        assert_eq!(summary.min_heart_rate, Some(truth.min_heart_rate));
        assert_eq!(summary.max_heart_rate, Some(truth.max_heart_rate));
        assert_eq!(summary.workout_load, Some(truth.workout_load));
        assert_eq!(
            summary.aerobic_effect_tenths,
            Some(truth.aerobic_effect_tenths)
        );
        assert_eq!(
            summary.anaerobic_effect_tenths,
            Some(truth.anaerobic_effect_tenths)
        );
        assert_eq!(summary.max_met, Some(truth.max_met));
        assert_eq!(
            summary.recovery_time_minutes,
            Some(truth.recovery_time_minutes)
        );
        assert_eq!(summary.activity_type, Some(truth.activity_type));
        assert!((summary.vo2_max() - truth.vo2_max_ml_kg_min()).abs() < f64::EPSILON);
    }
}

#[test]
fn the_synthetic_long_run_reports_its_vo2max() {
    let dataset = dataset(51);
    let truth = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| workout.max_met == LONG_RUN_MAX_MET)
        .expect("long run");
    let mut responder = WorkoutsResponder::new(dataset.clone());
    let mut ctx = context(true);
    let payload = Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[TlvField::new(0x02, truth.number.to_be_bytes())]),
    )]);
    let reply = handle_single(&mut responder, &request_container(0x08, payload), &mut ctx);
    let summary = summary_from_reply(&reply.payload);
    assert_eq!(summary.max_met, Some(LONG_RUN_MAX_MET));
    assert!(
        (summary.vo2_max() - 43.75).abs() < 0.01,
        "VO2max {}",
        summary.vo2_max()
    );
    assert!((truth.vo2_max_ml_kg_min() - 43.75).abs() < 0.01);
}

#[test]
fn every_sample_page_matches_the_dataset() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset.clone());
    let mut ctx = context(true);

    for truth in &dataset.workouts.workouts {
        for (data_number, page) in truth.data_pages.iter().enumerate() {
            let payload = Tlv::encode(&[TlvField::new(
                0x81,
                Tlv::encode(&[
                    TlvField::new(0x02, truth.number.to_be_bytes()),
                    TlvField::new(
                        0x03,
                        u16::try_from(data_number)
                            .expect("data number")
                            .to_be_bytes(),
                    ),
                    TlvField::new(0x06, [0x01]),
                    TlvField::new(0x07, Vec::new()),
                ]),
            )]);
            let reply = handle_single(&mut responder, &request_container(0x0a, payload), &mut ctx);
            assert_ok(&reply);
            let decoded = page_from_reply(&reply.payload);
            assert_eq!(decoded.workout, truth.number);
            assert_eq!(usize::from(decoded.data_number), data_number);
            assert_eq!(decoded.base, page.base_timestamp);
            assert_eq!(decoded.interval, page.interval_seconds);
            assert_eq!(decoded.bitmap, 0x0023);
            assert_eq!(decoded.samples.len(), page.samples.len());
            for (sample, expected) in decoded.samples.iter().zip(&page.samples) {
                assert_eq!(sample["t"], f64::from(expected.timestamp));
                assert_eq!(sample["heartRate"], f64::from(expected.heart_rate));
                assert_eq!(
                    sample["speedMetersPerSecond"],
                    f64::from(expected.speed_tenths_mps) / 10.0
                );
                assert_eq!(
                    sample["altitudeMeters"],
                    f64::from(expected.altitude_tenths_m) / 10.0
                );
            }
        }
    }
}

#[test]
fn pace_spo2_and_sections_match_the_dataset() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset.clone());
    let mut ctx = context(true);

    for truth in &dataset.workouts.workouts {
        for (pace_number, blocks) in truth.pace_pages.iter().enumerate() {
            let payload = Tlv::encode(&[TlvField::new(
                0x81,
                Tlv::encode(&[
                    TlvField::new(0x02, truth.number.to_be_bytes()),
                    TlvField::new(
                        0x08,
                        u16::try_from(pace_number)
                            .expect("pace number")
                            .to_be_bytes(),
                    ),
                ]),
            )]);
            let reply = handle_single(&mut responder, &request_container(0x0c, payload), &mut ctx);
            assert_ok(&reply);
            assert_eq!(pace_from_reply(&reply.payload), *blocks);
        }

        for (index, points) in truth.spo2_pages.iter().enumerate() {
            let payload = Tlv::encode(&[
                TlvField::new(0x01, truth.number.to_be_bytes()),
                TlvField::new(0x02, u16::try_from(index).expect("index").to_be_bytes()),
                TlvField::new(0x03, Vec::new()),
            ]);
            let reply = handle_single(&mut responder, &request_top_level(0x14, payload), &mut ctx);
            assert_ok(&reply);
            assert_eq!(spo2_from_reply(&reply.payload), *points);
        }

        for (index, sections) in truth.sections_pages.iter().enumerate() {
            let payload = Tlv::encode(&[
                TlvField::new(0x01, truth.number.to_be_bytes()),
                TlvField::new(0x02, u16::try_from(index).expect("index").to_be_bytes()),
                TlvField::new(0x03, Vec::new()),
            ]);
            let reply = handle_single(&mut responder, &request_top_level(0x16, payload), &mut ctx);
            assert_ok(&reply);
            let decoded = sections_from_reply(&reply.payload);
            assert_eq!(decoded.len(), sections.len());
            for (section, expected) in decoded.iter().zip(sections) {
                assert_eq!(section.get("number"), Some(&u64::from(expected.number)));
                assert_eq!(section.get("time"), Some(&u64::from(expected.time_seconds)));
                assert_eq!(
                    section.get("distance"),
                    Some(&u64::from(expected.distance_meters))
                );
                assert_eq!(
                    section.get("heartRate"),
                    Some(&u64::from(expected.heart_rate))
                );
                assert_eq!(section.get("cadence"), Some(&u64::from(expected.cadence)));
                assert_eq!(
                    section.get("intervalType"),
                    Some(&u64::from(expected.interval_type))
                );
            }
        }
    }
}

#[test]
fn missing_workouts_and_pages_return_the_no_data_code() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset);
    let mut ctx = context(true);
    let after_last = 999_u16;

    let payload = Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[TlvField::new(0x02, after_last.to_be_bytes())]),
    )]);
    let reply = handle_single(&mut responder, &request_container(0x08, payload), &mut ctx);
    assert_eq!(common::result_code(&reply), Some(0x0001_e079));

    let payload = Tlv::encode(&[
        TlvField::new(0x01, after_last.to_be_bytes()),
        TlvField::new(0x02, [0x00, 0x00]),
        TlvField::new(0x03, Vec::new()),
    ]);
    let reply = handle_single(&mut responder, &request_top_level(0x16, payload), &mut ctx);
    assert_eq!(common::result_code(&reply), Some(0x0001_e079));
}

#[test]
fn session_too_long_refuses_every_workout_command() {
    let dataset = dataset(51);
    let mut responder = WorkoutsResponder::new(dataset);
    let mut ctx = context(true);
    ctx.commands_served = SESSION_COMMAND_LIMIT;
    for command in [0x07u8, 0x08, 0x0a, 0x0c, 0x14, 0x15, 0x16] {
        let reply = handle_single(
            &mut responder,
            &request_top_level(command, Vec::new()),
            &mut ctx,
        );
        assert_eq!(common::result_code(&reply), Some(0x0001_86a4));
    }
}

fn request_top_level(command: u8, payload: impl Into<Vec<u8>>) -> Message {
    common::request(0x17, command, payload)
}

fn request_container(command: u8, payload: Vec<u8>) -> Message {
    common::request(0x17, command, payload)
}

struct ListEntry {
    number: u16,
    data_count: u16,
    pace_count: u16,
    spo2_count: u16,
    sections_count: u16,
    trajectories: bool,
    diving: bool,
}

fn request_count<R: Responder>(
    responder: &mut R,
    ctx: &mut SimContext,
    since: u32,
    until: u32,
) -> (u16, Vec<ListEntry>) {
    let (reply, entries) = request_count_raw(responder, ctx, since, until);
    assert_ok(&reply);
    let outer = tlv(&reply.payload);
    let container = containers(&outer, 0x81);
    let count = u16::try_from(int(container
        .first()
        .expect("count container")
        .first(0x02)
        .expect("count")))
    .expect("count fits u16");
    (count, entries)
}

fn request_count_raw<R: Responder>(
    responder: &mut R,
    ctx: &mut SimContext,
    since: u32,
    until: u32,
) -> (Message, Vec<ListEntry>) {
    let payload = Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[
            TlvField::new(0x03, since.to_be_bytes()),
            TlvField::new(0x04, until.to_be_bytes()),
        ]),
    )]);
    let reply = handle_single(responder, &request_container(0x07, payload), ctx);
    let outer = tlv(&reply.payload);
    let Some(container) = containers(&outer, 0x81).into_iter().next() else {
        return (reply, Vec::new());
    };
    let mut entries = Vec::new();
    for entry in containers(&container, 0x85) {
        entries.push(ListEntry {
            number: u16::try_from(int(entry.first(0x06).expect("number"))).expect("number"),
            data_count: u16::try_from(int(entry.first(0x07).expect("data count"))).expect("count"),
            pace_count: u16::try_from(int(entry.first(0x08).expect("pace count"))).expect("count"),
            spo2_count: u16::try_from(int(entry.first(0x0c).expect("spo2 count"))).expect("count"),
            sections_count: u16::try_from(int(entry.first(0x0d).expect("sections count")))
                .expect("count"),
            trajectories: entry.first(0x0e).is_some_and(|value| value == [0x01]),
            diving: entry.first(0x0f).is_some_and(|value| value == [0x01]),
        });
    }
    (reply, entries)
}

// Decoders written from `docs/data/workouts.md`.

fn summary_from_container(container: &[u8]) -> Summary {
    let container = tlv(container);
    let value = |tag: u8| container.first(tag);
    let mut summary = Summary {
        number: value(0x02).map(|v| int(v) as u16),
        status: value(0x03).map(|v| v[0]),
        start: value(0x04).map(int),
        end: value(0x05).map(int),
        calories: value(0x06).map(int),
        distance: value(0x07).map(int),
        steps: value(0x08).map(int),
        total_time: value(0x09).map(int),
        elevation_gain: value(0x0b).map(signed32),
        workout_load: value(0x0d).map(|v| int(v) as u16),
        aerobic_effect_tenths: value(0x0e).map(|v| int(v) as u16),
        max_met: value(0x10).map(int),
        recovery_time_minutes: value(0x11).map(|v| int(v) as u16),
        duration: value(0x12).map(int),
        activity_type: value(0x14).map(|v| v[0]),
        elevation_loss: value(0x1b).map(signed32),
        max_altitude: value(0x1c).map(signed32),
        min_altitude: value(0x1d).map(signed32),
        anaerobic_effect_tenths: value(0x20).map(|v| v[0]),
        ..Summary::default()
    };
    if let Some(hearts) = value(0x0c)
        && hearts.len() >= 2
    {
        summary.min_heart_rate = Some(hearts[0]);
        summary.max_heart_rate = Some(hearts[1]);
    }
    summary
}

fn summary_from_reply(payload: &[u8]) -> Summary {
    let outer = tlv(payload);
    let container = outer.first(0x81).expect("summary container");
    summary_from_container(container)
}

fn page_from_reply(payload: &[u8]) -> SamplePage {
    let outer = tlv(payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1);
    let container = &container[0];
    let workout = int(container.first(0x02).expect("workout")) as u16;
    let data_number = int(container.first(0x03).expect("data number")) as u16;
    let header = container.first(0x04).expect("header");
    assert_eq!(header.len(), 14, "14-byte header");
    let base = int(&header[4..8]);
    let interval = header[8];
    let count = int(&header[9..11]);
    let bitmap = u16::try_from(int(&header[12..14])).expect("bitmap");
    let raw = container.first(0x05).expect("samples");
    let inner_length = container.first(0x08).map(int).unwrap_or(0);
    let inner_bitmap = u16::try_from(container.first(0x09).map(int).unwrap_or(0)).expect("bitmap");
    let samples = decode_samples(
        raw,
        count,
        interval,
        base,
        bitmap,
        inner_bitmap,
        inner_length,
    );
    SamplePage {
        workout,
        data_number,
        base,
        interval,
        bitmap,
        samples,
    }
}

const OUTER_WIDTHS: [i32; 10] = [1, 2, 1, 2, 2, 4, -1, 2, 2, 2];
const INNER_WIDTHS: [usize; 23] = [
    2, 2, 2, 1, 2, 1, 1, 1, 1, 2, 2, 1, 2, 2, 2, 2, 1, 1, 1, 2, 2, 1, 2,
];
const INNER_NAMES: [&str; 20] = [
    "cadence",
    "stepLength",
    "groundContactTime",
    "impact",
    "swingAngle",
    "foreFootLanding",
    "midFootLanding",
    "backFootLanding",
    "eversionAngle",
    "hangTime",
    "impactHangRate",
    "rideCadence",
    "ap",
    "vo",
    "gtb",
    "vr",
    "ceiling",
    "temp",
    "spo2",
    "cns",
];
const INNER_SCALES: [(&str, f64); 4] = [("ap", 10.0), ("vo", 10.0), ("gtb", 100.0), ("vr", 10.0)];

fn decode_samples(
    raw: &[u8],
    count: u32,
    interval: u8,
    base: u32,
    bitmap: u16,
    inner_bitmap: u16,
    inner_length: u32,
) -> Vec<BTreeMap<&'static str, f64>> {
    if count == 0 {
        return Vec::new();
    }
    let mut offset = 0_usize;
    let mut samples = Vec::new();
    for index in 0..count {
        let mut sample: BTreeMap<&'static str, f64> = BTreeMap::new();
        sample.insert("t", f64::from(base + u32::from(interval) * index));
        let mut corrupted = false;
        for (bit, width) in OUTER_WIDTHS.iter().enumerate() {
            if bitmap & (1 << bit) == 0 {
                continue;
            }
            if bit == 6 {
                let size = usize::try_from(inner_length).expect("inner length");
                if offset + size > raw.len() {
                    corrupted = true;
                    break;
                }
                if inner_length > 0 {
                    decode_inner(
                        &raw[offset..offset + size],
                        u32::from(inner_bitmap),
                        &mut sample,
                    );
                }
                offset += size;
                continue;
            }
            let size = usize::try_from(*width).expect("width");
            if offset + size > raw.len() {
                corrupted = true;
                break;
            }
            let value = unsigned(raw, offset, size);
            offset += size;
            match bit {
                0 => {
                    sample.insert("heartRate", value);
                }
                1 => {
                    sample.insert("speedMetersPerSecond", value / 10.0);
                }
                5 => {
                    sample.insert("altitudeMeters", value / 10.0);
                }
                7 => {
                    sample.insert("calories", value);
                }
                8 => {
                    sample.insert("frequency", value);
                }
                9 => {
                    sample.insert("cyclingPower", value);
                }
                2 => {
                    sample.insert("stepRate", value);
                }
                3 => {
                    sample.insert("swolf", value);
                }
                4 => {
                    sample.insert("strokeRate", value);
                }
                _ => {}
            }
        }
        if corrupted {
            break;
        }
        samples.push(sample);
    }
    samples
}

fn decode_inner(bytes: &[u8], bitmap: u32, sample: &mut BTreeMap<&'static str, f64>) {
    let mut offset = 0_usize;
    for (bit, name) in INNER_NAMES.iter().enumerate() {
        if bitmap & (1 << bit) == 0 {
            continue;
        }
        let width = INNER_WIDTHS[bit];
        if offset + width > bytes.len() {
            return;
        }
        let value = unsigned(bytes, offset, width);
        offset += width;
        let scale = INNER_SCALES
            .iter()
            .find_map(|(scaled, factor)| (*scaled == *name).then_some(*factor));
        sample.insert(name, scale.map_or(value, |factor| value / factor));
    }
}

fn unsigned(bytes: &[u8], offset: usize, width: usize) -> f64 {
    let mut value = 0_u64;
    for &byte in &bytes[offset..offset + width] {
        value = (value << 8) | u64::from(byte);
    }
    value as f64
}

fn pace_from_reply(payload: &[u8]) -> Vec<PaceBlockTruth> {
    let outer = tlv(payload);
    let container = containers(&outer, 0x81);
    assert_eq!(container.len(), 1);
    containers(&container[0], 0x83)
        .into_iter()
        .map(|block| PaceBlockTruth {
            distance: u16::try_from(int(block.first(0x04).expect("distance"))).expect("distance"),
            unit: block.first(0x05).expect("unit")[0],
            pace_seconds: u16::try_from(int(block.first(0x06).expect("pace"))).expect("pace"),
            point_index: u16::try_from(int(block.first(0x07).expect("point"))).expect("point"),
            correction: u16::try_from(int(block.first(0x09).expect("correction")))
                .expect("correction"),
        })
        .collect()
}

fn spo2_from_reply(payload: &[u8]) -> Vec<Spo2PointTruth> {
    let outer = tlv(payload);
    let mut points = Vec::new();
    for container in containers(&outer, 0x83) {
        for block in containers(&container, 0x84) {
            points.push(Spo2PointTruth {
                interval: u16::try_from(int(block.first(0x05).expect("interval")))
                    .expect("interval"),
                value: block.first(0x06).expect("value")[0],
            });
        }
    }
    points
}

fn sections_from_reply(payload: &[u8]) -> Vec<BTreeMap<&'static str, u64>> {
    let outer = tlv(payload);
    let mut sections = Vec::new();
    for container in containers(&outer, 0x83) {
        for block in containers(&container, 0x84) {
            let mut section = BTreeMap::new();
            for field in block.fields() {
                if let Some(name) = section_name(field.tag) {
                    section.insert(name, u64::from(int(&field.value)));
                }
            }
            if !section.is_empty() {
                sections.push(section);
            }
        }
    }
    sections
}

fn section_name(tag: u8) -> Option<&'static str> {
    Some(match tag {
        0x05 => "number",
        0x06 => "time",
        0x07 => "distance",
        0x08 => "pace",
        0x09 => "heartRate",
        0x0a => "cadence",
        0x0b => "stepLength",
        0x0c => "totalRise",
        0x0d => "totalDescend",
        0x0e => "groundContactTime",
        0x0f => "groundImpact",
        0x10 => "swingAngle",
        0x11 => "eversion",
        0x22 => "avgCadence",
        0x23 => "intervalType",
        _ => return None,
    })
}

fn compare_summary(summary: &Summary, expected: &serde_json::Value) -> Result<(), String> {
    let numbers = [
        ("number", summary.number.map(u64::from)),
        ("start", summary.start.map(u64::from)),
        ("end", summary.end.map(u64::from)),
        ("calories", summary.calories.map(u64::from)),
        ("minHeartRate", summary.min_heart_rate.map(u64::from)),
        ("maxHeartRate", summary.max_heart_rate.map(u64::from)),
        ("maxMET", summary.max_met.map(u64::from)),
        ("type", summary.activity_type.map(u64::from)),
    ];
    for (key, actual) in numbers {
        let expected_value = expected.get(key).and_then(serde_json::Value::as_u64);
        check(actual == expected_value, key)?;
    }
    if let Some(expected_name) = expected.get("typeName").and_then(serde_json::Value::as_str) {
        let name = match summary.activity_type {
            Some(1) => "running".to_owned(),
            Some(189) => "gateball".to_owned(),
            Some(other) => format!("unknown({other})"),
            None => String::new(),
        };
        check(name == expected_name, "typeName")?;
    }
    for (key, actual) in [
        (
            "trainingEffectAerobic",
            summary
                .aerobic_effect_tenths
                .map(|value| f64::from(value) / 10.0),
        ),
        ("vo2MaxMlKgMin", Some(summary.vo2_max())),
    ] {
        if let Some(expected_value) = expected.get(key).and_then(serde_json::Value::as_f64) {
            let actual = actual.unwrap_or(f64::NAN);
            check((actual - expected_value).abs() < 1e-9, key)?;
        }
    }
    Ok(())
}

fn compare_sample_maps(
    samples: &[BTreeMap<&'static str, f64>],
    expected: &serde_json::Value,
) -> Result<(), String> {
    let expected = expected
        .as_array()
        .ok_or_else(|| "expected samples".to_owned())?;
    if samples.len() != expected.len() {
        return Err(format!(
            "sample count {} vs {}",
            samples.len(),
            expected.len()
        ));
    }
    for (sample, entry) in samples.iter().zip(expected) {
        let entry = entry
            .as_object()
            .ok_or_else(|| "sample object".to_owned())?;
        if entry.len() != sample.len() {
            return Err(format!(
                "sample keys {:?} vs {:?}",
                sample.keys().collect::<Vec<_>>(),
                entry.keys().collect::<Vec<_>>()
            ));
        }
        for (key, value) in entry {
            let expected_value = value
                .as_f64()
                .ok_or_else(|| format!("{key} is not a number"))?;
            match sample.get(key.as_str()) {
                Some(actual) if (*actual - expected_value).abs() < 1e-9 => {}
                Some(actual) => {
                    return Err(format!("{key}: {actual} vs {expected_value}"));
                }
                None => return Err(format!("missing {key}")),
            }
        }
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
