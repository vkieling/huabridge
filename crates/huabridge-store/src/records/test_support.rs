//! Shared fixtures for the `records` test modules.

use huabridge_proto::codec::activity::{Kcal, StepRecord, StepSample};
use huabridge_proto::codec::sleep::SleepPeriod;
use huabridge_proto::codec::workout::WorkoutSummary;

use super::{Database, day_bounds, iso};

pub(super) const DEVICE: &str = "AA:BB:CC:DD:EE:FF";

pub(super) const OTHER_DEVICE: &str = "FF:FF:FF:00:00:01";

pub(super) const DAY: &str = "2026-11-21";

pub(super) fn day_start(day: &str) -> i64 {
    day_bounds(day).expect("valid day").0
}

pub(super) fn database() -> (tempfile::TempDir, Database) {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("open database");
    (directory, database)
}

pub(super) fn sample_record(base: i64) -> StepRecord {
    StepRecord {
        index: 0,
        base_timestamp: base,
        samples: vec![
            StepSample {
                t: base,
                steps: Some(100),
                kcal: Some(Kcal::from_millicalories(1_000)),
                kcal_raw: Some(1_000),
                metres: Some(10),
                hr: Some(60),
                ..StepSample::default()
            },
            StepSample {
                t: base + 60,
                steps: Some(100),
                kcal: Some(Kcal::from_millicalories(1_000)),
                metres: Some(10),
                hr: Some(80),
                ..StepSample::default()
            },
            StepSample {
                t: base + 120,
                steps: Some(100),
                kcal: Some(Kcal::from_millicalories(1_000)),
                metres: Some(10),
                hr: Some(70),
                spo2: Some(98),
                rhr: Some(55),
                ..StepSample::default()
            },
            StepSample {
                t: base + 180,
                steps: Some(100),
                kcal: Some(Kcal::from_millicalories(1_000)),
                metres: Some(10),
                hr: Some(70),
                ..StepSample::default()
            },
        ],
    }
}

pub(super) fn sleep_period(start: i64, minutes: u16, type_code: i64, name: &str) -> SleepPeriod {
    SleepPeriod {
        type_name: name.to_owned(),
        type_code,
        is_sleep: Some(huabridge_proto::codec::sleep::is_sleep(type_code)),
        start,
        start_iso: iso(start).expect("iso"),
        minutes,
        end: start + i64::from(minutes) * 60,
        end_iso: iso(start + i64::from(minutes) * 60).expect("iso"),
    }
}

pub(super) fn workout_summary() -> WorkoutSummary {
    WorkoutSummary {
        number: Some(7),
        status: Some(1),
        start: Some(day_start(DAY) + 1_000),
        start_iso: iso(day_start(DAY) + 1_000).ok(),
        end: Some(day_start(DAY) + 2_500),
        end_iso: iso(day_start(DAY) + 2_500).ok(),
        calories: Some(300),
        distance_meters: Some(5_000),
        duration_seconds: Some(1_500),
        activity_type: Some(1),
        type_name: Some("running".to_owned()),
        ..WorkoutSummary::default()
    }
}
