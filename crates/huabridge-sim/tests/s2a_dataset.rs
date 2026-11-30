//! The synthetic dataset is deterministic, inside plausible ranges and covers its own counts.

#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

#[path = "s2a_common/mod.rs"]
mod common;

use std::collections::BTreeSet;

use huabridge_sim::dataset::{
    ACTIVITY_DAYS, ACTIVITY_RECORD_MINUTES, EXPANDED_CAPABILITIES, LONG_RUN_MAX_MET, SimDataset,
    TRU_SLEEP_DICT_ID, TRU_SLEEP_FILE_TYPE, TRU_SLEEP_RECORD_COUNT,
};

use common::{NOW_EPOCH, dataset, now};

const SEED: u64 = 11;
const SECONDS_PER_DAY: u32 = 24 * 60 * 60;

#[test]
fn same_seed_is_byte_for_byte_identical_and_other_seeds_differ() {
    let first = SimDataset::generate(SEED, now());
    let second = SimDataset::generate(SEED, now());
    assert_eq!(first, second);
    assert_eq!(first.seed, SEED);
    assert_eq!(first.generated_at, now());

    let other = SimDataset::generate(SEED + 1, now());
    assert_ne!(first.activity, other.activity);
    assert_ne!(first.sleep, other.sleep);
    assert_ne!(first.workouts, other.workouts);
}

#[test]
fn activity_covers_thirty_minutes_aligned_days_inside_the_plausible_ranges() {
    let dataset = dataset(SEED);
    let now_epoch = u32::try_from(NOW_EPOCH).expect("epoch fits");
    let aligned_now = now_epoch - now_epoch % 60;
    let expected_start = aligned_now - 30 * SECONDS_PER_DAY;
    let expected_minutes = 30 * 24 * 60_u32;
    let expected_records =
        usize::try_from(expected_minutes.div_ceil(ACTIVITY_RECORD_MINUTES as u32))
            .expect("record count");

    assert_eq!(dataset.activity.records.len(), expected_records);
    assert_eq!(dataset.activity.records[0].start(), expected_start);

    let samples = dataset
        .activity
        .records
        .iter()
        .flat_map(|record| record.samples.iter())
        .collect::<Vec<_>>();
    assert_eq!(
        samples.len(),
        usize::try_from(expected_minutes).expect("minutes")
    );
    assert_eq!(samples[0].timestamp, expected_start);
    assert_eq!(
        samples.last().expect("samples").timestamp,
        expected_start + (expected_minutes - 1) * 60
    );

    let mut minimum_hr = u8::MAX;
    let mut maximum_hr = 0_u8;
    let mut spo2_values = BTreeSet::new();
    let mut max_calories = 0_u16;
    for (position, sample) in samples.iter().enumerate() {
        assert_eq!(sample.timestamp, expected_start + position as u32 * 60);
        assert!(
            (46..=176).contains(&sample.heart_rate),
            "HR {}",
            sample.heart_rate
        );
        minimum_hr = minimum_hr.min(sample.heart_rate);
        maximum_hr = maximum_hr.max(sample.heart_rate);
        assert!((95..=99).contains(&sample.spo2), "SpO2 {}", sample.spo2);
        spo2_values.insert(sample.spo2);
        assert!(sample.steps < 200, "steps {}", sample.steps);
        assert_eq!(
            sample.distance_meters,
            sample.steps * 7 / 10,
            "distance follows steps"
        );
        assert!(sample.calories_millicalories <= 12_840);
        max_calories = max_calories.max(sample.calories_millicalories);
        assert!((52..=60).contains(&sample.resting_heart_rate));
    }
    assert!(minimum_hr <= 55, "night heart rate is low ({minimum_hr})");
    assert_eq!(
        maximum_hr, 176,
        "an evening interval reaches the synthetic peak"
    );
    assert!(spo2_values.len() > 2, "SpO2 varies");
    assert_eq!(
        max_calories, 12_840,
        "the brisk-minute ceiling is encoded in millicalories"
    );
}

#[test]
fn every_record_has_sequential_indexes_and_a_minute_base() {
    let dataset = dataset(SEED);
    for (position, record) in dataset.activity.records.iter().enumerate() {
        assert_eq!(usize::from(record.index), position);
        assert_eq!(record.base_timestamp, record.samples[0].timestamp);
        assert_eq!(record.base_timestamp % 60, 0);
        assert!(record.samples.len() <= ACTIVITY_RECORD_MINUTES);
        assert!(!record.samples.is_empty());
        for (offset, sample) in record.samples.iter().enumerate() {
            assert_eq!(sample.timestamp, record.base_timestamp + offset as u32 * 60);
            assert!(
                sample.timestamp - record.base_timestamp < 60 * 256,
                "offset fits u8"
            );
        }
    }
}

#[test]
fn daily_totals_sum_the_last_day_of_samples() {
    let dataset = dataset(SEED);
    let now_epoch = u32::try_from(NOW_EPOCH).expect("epoch fits");
    let day_start = now_epoch - now_epoch % 60 - SECONDS_PER_DAY;
    let mut steps = 0_u32;
    let mut distance = 0_u32;
    let mut millicalories = 0_u64;
    for sample in dataset
        .activity
        .records
        .iter()
        .flat_map(|record| record.samples.iter())
        .filter(|sample| sample.timestamp >= day_start)
    {
        steps += u32::from(sample.steps);
        distance += u32::from(sample.distance_meters);
        millicalories += u64::from(sample.calories_millicalories);
    }
    assert_eq!(dataset.activity.totals.steps, steps);
    assert_eq!(dataset.activity.totals.distance_meters, distance);
    assert_eq!(
        u64::from(dataset.activity.totals.calories),
        millicalories / 1000
    );
    assert!(steps > 1_000, "a day of activity has steps ({steps})");
}

#[test]
fn sleep_has_night_time_light_and_deep_periods_plus_daytime_noise() {
    let dataset = dataset(SEED);
    assert_eq!(dataset.sleep.records.len(), 126);

    let mut night_periods = 0_usize;
    let mut noise_periods = 0_usize;
    let mut night_codes = BTreeSet::new();
    let mut noise_codes = BTreeSet::new();
    let mut previous_start = 0_u32;
    for (position, record) in dataset.sleep.records.iter().enumerate() {
        assert_eq!(usize::from(record.index), position);
        assert!(record.periods.len() >= 2 && record.periods.len() <= 3);
        let noise = record
            .periods
            .iter()
            .all(|period| (1..=3).contains(&period.type_code));
        for period in &record.periods {
            assert!(period.start > previous_start, "periods are chronological");
            previous_start = period.start;
            if noise {
                noise_periods += 1;
                noise_codes.insert(period.type_code);
                assert!(period.minutes < 30, "daytime noise is short");
                let hour = (period.start % SECONDS_PER_DAY) / 3_600;
                assert!((12..24).contains(&hour), "daytime noise starts at {hour}");
            } else {
                night_periods += 1;
                night_codes.insert(period.type_code);
                assert!(
                    (15..=75).contains(&period.minutes),
                    "minutes {}",
                    period.minutes
                );
            }
        }
    }
    assert!(night_periods > 200, "night period count {night_periods}");
    assert_eq!(night_codes, BTreeSet::from([0x06, 0x07]));
    assert_eq!(noise_codes, BTreeSet::from([1, 2, 3]));
    assert_eq!(noise_periods, 3 * ACTIVITY_DAYS as usize);
    assert_eq!(dataset.sleep.since, dataset.sleep.records[0].start());
    assert_eq!(
        dataset.sleep.until,
        dataset.sleep.records.last().expect("records").end()
    );
    assert!(dataset.sleep.since > u32::try_from(NOW_EPOCH).expect("epoch") - 32 * SECONDS_PER_DAY);
}

#[test]
fn tru_sleep_records_are_stale_and_carry_status_five() {
    let dataset = dataset(SEED);
    assert_eq!(dataset.tru_sleep.dict_id, TRU_SLEEP_DICT_ID);
    assert_eq!(dataset.tru_sleep.file_type, TRU_SLEEP_FILE_TYPE);
    assert_eq!(dataset.tru_sleep.records.len(), TRU_SLEEP_RECORD_COUNT);
    let now_epoch = u32::try_from(NOW_EPOCH).expect("epoch fits");
    for record in &dataset.tru_sleep.records {
        assert!(
            record.start < now_epoch - 100 * SECONDS_PER_DAY,
            "stale record"
        );
        assert!(record.end > record.start);
        assert_eq!(
            record.end,
            record.start
                + record
                    .stages
                    .iter()
                    .map(|s| s.duration_seconds)
                    .sum::<u32>()
        );
        assert!(!record.stages.is_empty());
        assert!(
            record.stages.iter().any(|stage| stage.status == 5),
            "TruSleep status 5"
        );
        assert!(
            record
                .stages
                .iter()
                .all(|stage| (1..=5).contains(&stage.status))
        );
        assert!(
            record
                .summary
                .iter()
                .any(|value| value.dict_id == 700_013_245)
        );
    }
}

#[test]
fn workouts_cover_thirty_days_and_include_the_documented_long_run() {
    let dataset = dataset(SEED);
    assert!(dataset.workouts.supports_new_steps);
    assert_eq!(dataset.workouts.workouts.len(), 31);

    let now_epoch = u32::try_from(NOW_EPOCH).expect("epoch fits");
    let earliest = now_epoch - 31 * SECONDS_PER_DAY;
    let mut previous_start = 0_u32;
    for (position, workout) in dataset.workouts.workouts.iter().enumerate() {
        assert_eq!(
            usize::from(workout.number),
            position + 1,
            "numbers are sequential"
        );
        assert!(workout.start > previous_start, "workouts are chronological");
        previous_start = workout.start;
        assert!(workout.start >= earliest && workout.end <= now_epoch);
        assert_eq!(workout.end, workout.start + workout.duration_seconds);
        assert!(workout.duration_seconds >= 20 * 60);
        assert!(!workout.data_pages.is_empty());
        assert!(workout.calories > 0);
        for page in &workout.data_pages {
            assert_eq!(page.interval_seconds, 60);
            assert!(!page.samples.is_empty());
            assert!(page.samples.len() <= 30, "dataLength fits a byte");
            assert_eq!(page.samples[0].timestamp, page.base_timestamp);
            for (index, sample) in page.samples.iter().enumerate() {
                assert_eq!(sample.timestamp, page.base_timestamp + index as u32 * 60);
                assert!((56..=190).contains(&sample.heart_rate));
            }
        }
    }

    let long_run = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| workout.max_met == LONG_RUN_MAX_MET)
        .expect("the synthetic long run");
    assert_eq!(long_run.activity_type, 1);
    assert_eq!(long_run.distance_meters, 18_400);
    assert!((long_run.vo2_max_ml_kg_min() - 43.75).abs() < 0.01);
    assert_eq!(long_run.gps_track.len(), 6_600);
    assert_eq!(long_run.pdr_track.len(), 6_607);
    assert!(
        long_run.gps_track.last().expect("track").timestamp - long_run.gps_track[0].timestamp
            <= long_run.duration_seconds,
        "the track fits inside the workout"
    );
    assert!(
        long_run.pdr_track.last().expect("track").timestamp - long_run.pdr_track[0].timestamp
            <= long_run.duration_seconds
    );
    assert!(!long_run.sections_pages.is_empty());
    assert!(!long_run.pace_pages.is_empty());
    assert!(!long_run.spo2_pages.is_empty());

    let with_trajectories = dataset
        .workouts
        .workouts
        .iter()
        .filter(|workout| workout.has_trajectory())
        .count();
    assert!(
        with_trajectories > 5,
        "several workouts carry GPS/PDR files"
    );
    let missing_pdr = dataset
        .workouts
        .workouts
        .iter()
        .filter(|workout| workout.pdr_file_missing)
        .count();
    assert_eq!(missing_pdr, 1, "one old PDR file is missing its id");
}

#[test]
fn capabilities_are_the_observed_fit4_map() {
    let dataset = dataset(SEED);
    assert_eq!(dataset.capabilities.services.len(), 27);
    assert!(dataset.capabilities.services.contains(&0x01));
    assert!(!dataset.capabilities.services.contains(&0x03));
    assert!(!dataset.capabilities.services.contains(&0x23));
    assert_eq!(
        dataset.capabilities.expanded,
        BTreeSet::from(EXPANDED_CAPABILITIES)
    );
    assert!(!dataset.capabilities.expanded.contains(&29));
    assert!(!dataset.capabilities.expanded.contains(&106));
    assert_eq!(dataset.device.battery_level, 76);
    assert!(dataset.device.serial_number.starts_with("SIM"));
}
