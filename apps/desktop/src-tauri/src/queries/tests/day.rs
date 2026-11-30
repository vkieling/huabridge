use super::support::*;
use crate::queries::*;
use crate::time;

use huabridge_proto::codec::activity::{DailyTotals, Kcal, StepRecord, StepSample};

#[test]
fn a_recorded_zero_is_not_missing_activity() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-20";
    let (start, _) = time::day_bounds(day).expect("day bounds");
    database
        .upsert_activity(
            DEVICE,
            &[StepRecord {
                index: 0,
                base_timestamp: start,
                samples: vec![StepSample {
                    t: start,
                    steps: Some(0),
                    kcal: Some(Kcal::from_millicalories(0)),
                    metres: Some(0),
                    ..StepSample::default()
                }],
            }],
        )
        .expect("store zero activity");

    let summary = day_summary(&database, &cache, DEVICE, day).expect("zero day");
    assert_eq!(summary.steps, 0);
    assert!(summary.steps_recorded, "a zero step row is a measurement");
    assert!(summary.kcal_recorded);
    assert!(summary.distance_recorded);

    let metrics = daily_metrics(&database, &cache, DEVICE, day, day).expect("zero metrics");
    assert_eq!(metrics[0].steps, 0);
    assert!(metrics[0].steps_recorded);
    assert!(metrics[0].kcal_recorded);
    assert!(metrics[0].distance_recorded);
}

#[test]
fn a_missing_day_has_no_recorded_activity() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-21";
    let summary = day_summary(&database, &cache, DEVICE, day).expect("empty day");
    assert_eq!(summary.steps, 0);
    assert!(!summary.steps_recorded);
    assert!(!summary.kcal_recorded);
    assert!(!summary.distance_recorded);

    let metrics = daily_metrics(&database, &cache, DEVICE, day, day).expect("empty metrics");
    assert!(!metrics[0].steps_recorded);
    assert!(!metrics[0].kcal_recorded);
    assert!(!metrics[0].distance_recorded);
}

#[test]
fn a_metric_is_recorded_from_its_own_rows_only() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-22";
    let (start, _) = time::day_bounds(day).expect("day bounds");
    database
        .upsert_activity(
            DEVICE,
            &[StepRecord {
                index: 0,
                base_timestamp: start,
                samples: vec![StepSample {
                    t: start,
                    steps: Some(7),
                    ..StepSample::default()
                }],
            }],
        )
        .expect("store partial activity");

    let summary = day_summary(&database, &cache, DEVICE, day).expect("partial day");
    assert_eq!(summary.steps, 7);
    assert!(summary.steps_recorded);
    assert!(
        !summary.kcal_recorded,
        "steps must not imply that kilocalories were recorded"
    );
    assert!(!summary.distance_recorded);
}

#[test]
fn a_daily_totals_row_records_all_three_sums() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-23";
    database
        .upsert_daily_totals(
            DEVICE,
            day,
            &DailyTotals {
                steps: 1_234,
                calories: 210,
                distance_meters: 3_100,
            },
        )
        .expect("store totals");

    let summary = day_summary(&database, &cache, DEVICE, day).expect("totals day");
    assert_eq!(summary.steps, 1_234);
    assert_eq!(summary.kcal, 210);
    assert_eq!(summary.distance_meters, 3_100);
    assert!(summary.steps_recorded);
    assert!(summary.kcal_recorded);
    assert!(summary.distance_recorded);

    let metrics = daily_metrics(&database, &cache, DEVICE, day, day).expect("totals metrics");
    assert_eq!(metrics[0].steps, 1_234);
    assert_eq!(metrics[0].kcal, 210);
    assert_eq!(metrics[0].distance_meters, 3_100);
    assert!(metrics[0].steps_recorded);
    assert!(metrics[0].kcal_recorded);
    assert!(metrics[0].distance_recorded);
}

#[test]
fn a_day_without_heart_rate_has_no_mean() {
    let (_directory, database, cache) = store_with(&[
        ("2026-11-20", Some(60), None, None),
        ("2026-11-21", None, None, None),
        ("2026-11-22", Some(80), None, None),
    ]);
    let metrics = daily_metrics(&database, &cache, DEVICE, "2026-11-20", "2026-11-22")
        .expect("daily metrics");
    assert_eq!(metrics.len(), 3);
    assert_eq!(metrics[0].heart_rate_avg, Some(60.0));
    assert_eq!(metrics[1].heart_rate_avg, None, "never a fabricated zero");
    assert_eq!(metrics[2].heart_rate_avg, Some(80.0));

    // The multi-day mean divides by the two days with a reading, not by three.
    let present: Vec<f64> = metrics
        .iter()
        .filter_map(|metric| metric.heart_rate_avg)
        .collect();
    assert_eq!(present.len(), 2);
    assert_eq!(
        present.iter().sum::<f64>() / present.len() as f64,
        70.0,
        "an empty day must not reach the denominator"
    );
}

#[test]
fn resting_heart_rate_is_the_watch_value_or_absent() {
    let (_directory, database, cache) = store_with(&[
        ("2026-11-20", Some(60), Some(58), None),
        // The watch's `0` sentinel is stored as NULL, so this day has no resting value.
        ("2026-11-21", Some(70), Some(0), None),
    ]);
    let metrics =
        daily_metrics(&database, &cache, DEVICE, "2026-11-20", "2026-11-21").expect("metrics");
    assert_eq!(metrics[0].resting_heart_rate, Some(58.0));
    assert_eq!(metrics[1].resting_heart_rate, None);
}

#[test]
fn a_day_without_spo2_has_no_mean() {
    let (_directory, database, cache) = store_with(&[
        ("2026-11-20", Some(60), None, Some(97)),
        ("2026-11-21", Some(70), None, None),
        ("2026-11-22", Some(80), None, Some(95)),
    ]);
    let metrics = daily_metrics(&database, &cache, DEVICE, "2026-11-20", "2026-11-22")
        .expect("daily metrics");
    assert_eq!(metrics[0].spo2_avg, Some(97.0));
    assert_eq!(metrics[1].spo2_avg, None, "never a fabricated zero");
    assert_eq!(metrics[2].spo2_avg, Some(95.0));

    // The multi-day mean divides by the two days with a reading, not by three.
    let present: Vec<f64> = metrics
        .iter()
        .filter_map(|metric| metric.spo2_avg)
        .collect();
    assert_eq!(present.len(), 2);
    assert_eq!(present.iter().sum::<f64>() / present.len() as f64, 96.0);

    let empty = day_summary(&database, &cache, DEVICE, "2026-11-21").expect("empty day");
    assert_eq!(empty.spo2.avg, None);
    assert_eq!(empty.spo2.min, None);
    assert_eq!(empty.spo2.latest, None);

    let measured = day_summary(&database, &cache, DEVICE, "2026-11-20").expect("measured day");
    assert_eq!(measured.spo2.avg, Some(97));
    assert_eq!(measured.spo2.min, Some(97));
    assert_eq!(measured.spo2.latest, Some(97));
}

#[test]
fn day_detail_keeps_gaps_and_missing_measures_apart() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-20";
    let (start, _) = time::day_bounds(day).expect("day bounds");
    database
        .upsert_activity(
            DEVICE,
            &[StepRecord {
                index: 0,
                base_timestamp: start,
                samples: vec![
                    // Steps only: the other measures stay absent for this minute.
                    StepSample {
                        t: start,
                        steps: Some(10),
                        kcal: Some(Kcal::from_millicalories(1_000)),
                        metres: Some(7),
                        ..StepSample::default()
                    },
                    // Three minutes later, only a heart rate and a resting value exist.
                    StepSample {
                        t: start + 3 * 60,
                        hr: Some(70),
                        rhr: Some(56),
                        ..StepSample::default()
                    },
                ],
            }],
        )
        .expect("store activity");

    let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
    assert_eq!(detail.minutes.len(), 2, "minutes 1 and 2 stay gaps");
    let first = &detail.minutes[0];
    assert_eq!(first.ts, time::local_iso(start));
    assert_eq!(first.steps, Some(10));
    assert_eq!(first.kcal, Some(1));
    assert_eq!(first.distance_meters, Some(7));
    assert_eq!(first.heart_rate, None, "a missing measure is null, never 0");
    assert_eq!(first.spo2, None);
    assert_eq!(first.resting_heart_rate, None);

    let second = &detail.minutes[1];
    assert_eq!(second.ts, time::local_iso(start + 3 * 60));
    assert_eq!(
        second.steps, None,
        "another column's row is not a step reading"
    );
    assert_eq!(second.heart_rate, Some(70));
    assert_eq!(second.resting_heart_rate, Some(56));
    assert_eq!(second.spo2, None);
    assert_eq!(detail.stress, Vec::new());
    assert!(detail.workouts.is_empty());
}

#[test]
fn day_detail_clips_cross_midnight_stress_and_names_its_band() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-21";
    let (start, end) = time::day_bounds(day).expect("day bounds");
    store_stress(&database, DEVICE, start - 1_800, start + 1_800, 70);
    store_stress(&database, DEVICE, start + 3_600, start + 5_400, 25);

    let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
    assert_eq!(detail.stress.len(), 2);
    assert_eq!(detail.stress[0].start_ts, time::local_iso(start));
    assert_eq!(detail.stress[0].end_ts, time::local_iso(start + 1_800));
    assert_eq!(detail.stress[0].score, 70);
    assert_eq!(detail.stress[0].level, StressLevel::High);
    assert!(
        detail.stress[0].clipped,
        "the interval began before midnight"
    );
    assert_eq!(detail.stress[1].start_ts, time::local_iso(start + 3_600));
    assert_eq!(detail.stress[1].end_ts, time::local_iso(start + 5_400));
    assert_eq!(detail.stress[1].level, StressLevel::Low);
    assert!(!detail.stress[1].clipped);
    assert!(
        detail
            .stress
            .iter()
            .all(|entry| entry.end_ts <= time::local_iso(end))
    );

    // The other side of midnight is clipped too, and an interval wholly after the day is not
    // part of it.
    store_stress(&database, DEVICE, end - 1_800, end + 1_800, 45);
    store_stress(&database, DEVICE, end, end + 3_600, 90);
    let again = day_detail(&database, &cache, DEVICE, day).expect("detail again");
    let crossing = again
        .stress
        .iter()
        .find(|entry| entry.end_ts == time::local_iso(end))
        .expect("the interval crossing the end boundary");
    assert_eq!(crossing.start_ts, time::local_iso(end - 1_800));
    assert!(crossing.clipped);
    assert_eq!(crossing.level, StressLevel::Normal);
    assert_eq!(again.stress.len(), 3, "the next day's interval stays out");
}

#[test]
fn day_detail_workout_samples_fill_by_minute_without_touching_daily_rows() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-20";
    let (start, end) = time::day_bounds(day).expect("day bounds");
    // The stored daily minute is the one the fill must never replace.
    database
        .upsert_activity(
            DEVICE,
            &[StepRecord {
                index: 0,
                base_timestamp: start + 5 * 60,
                samples: vec![StepSample {
                    t: start + 5 * 60,
                    steps: Some(4),
                    kcal: Some(Kcal::from_millicalories(1_000)),
                    hr: Some(70),
                    ..StepSample::default()
                }],
            }],
        )
        .expect("store activity");

    let minute = start + 5 * 60;
    store_workout(
        &database,
        7,
        minute,
        vec![
            // Two valid heart rates and one zero in the same minute: the zero is ignored.
            RawWorkoutSample {
                t: minute + 10,
                heart_rate: Some(120),
                step_rate: Some(30),
                calories: Some(2),
                ..RawWorkoutSample::default()
            },
            RawWorkoutSample {
                t: minute + 20,
                heart_rate: Some(140),
                step_rate: Some(40),
                calories: Some(3),
                ..RawWorkoutSample::default()
            },
            RawWorkoutSample {
                t: minute + 30,
                heart_rate: Some(0),
                ..RawWorkoutSample::default()
            },
            // A later minute carries only a heart rate and a calorie count.
            RawWorkoutSample {
                t: start + 7 * 60 + 15,
                heart_rate: Some(100),
                calories: Some(1),
                ..RawWorkoutSample::default()
            },
            // Outside the day on either side, so clipped away.
            RawWorkoutSample {
                t: start - 10,
                heart_rate: Some(99),
                ..RawWorkoutSample::default()
            },
            RawWorkoutSample {
                t: end,
                heart_rate: Some(98),
                ..RawWorkoutSample::default()
            },
        ],
    );

    let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
    assert_eq!(detail.workout_minutes.len(), 2);
    let first = &detail.workout_minutes[0];
    assert_eq!(first.ts, time::local_iso(minute));
    assert_eq!(first.heart_rate, Some(130), "mean of 120 and 140");
    assert_eq!(first.steps, Some(35), "mean step rate, steps per minute");
    assert_eq!(first.kcal, Some(5), "sum of the samples' kcal increments");
    let second = &detail.workout_minutes[1];
    assert_eq!(second.ts, time::local_iso(start + 7 * 60));
    assert_eq!(second.heart_rate, Some(100));
    assert_eq!(second.steps, None, "no step rate in this minute");
    assert_eq!(second.kcal, Some(1));

    // The fill is additive: the stored daily row keeps its own values untouched.
    assert_eq!(detail.minutes.len(), 1);
    assert_eq!(detail.minutes[0].heart_rate, Some(70));
    assert_eq!(detail.minutes[0].steps, Some(4));
    assert_eq!(detail.minutes[0].kcal, Some(1));
    assert!(
        detail
            .workout_minutes
            .iter()
            .all(|row| row.ts >= time::local_iso(start) && row.ts < time::local_iso(end))
    );
}

#[test]
fn day_detail_workout_without_samples_contributes_no_fill_minutes() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-20";
    let (start, _) = time::day_bounds(day).expect("day bounds");
    store_workout(&database, 8, start + 10 * 60, Vec::new());

    let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
    assert_eq!(
        detail.workouts.len(),
        1,
        "the summary still names the workout"
    );
    assert!(detail.workout_minutes.is_empty());
}

#[test]
fn day_detail_isolates_the_watch_it_reads() {
    let (_directory, database, cache) = empty_store();
    let day = "2026-11-22";
    let (start, _) = time::day_bounds(day).expect("day bounds");
    let other = "FF:FF:FF:00:11:22";
    database
        .upsert_activity(
            other,
            &[StepRecord {
                index: 0,
                base_timestamp: start,
                samples: vec![StepSample {
                    t: start,
                    steps: Some(99),
                    hr: Some(88),
                    ..StepSample::default()
                }],
            }],
        )
        .expect("other activity");
    store_stress(&database, other, start + 60, start + 120, 75);

    let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
    assert!(detail.minutes.is_empty(), "another watch's minutes");
    assert!(detail.stress.is_empty(), "another watch's stress");
    assert!(detail.workouts.is_empty());
    assert!(detail.sleep.is_none());
}

#[test]
fn day_detail_of_an_empty_day_has_no_invented_marks() {
    let (_directory, database, cache) = empty_store();
    let detail = day_detail(&database, &cache, DEVICE, "2026-11-24").expect("detail");
    assert_eq!(detail.date, "2026-11-24");
    assert!(detail.minutes.is_empty());
    assert!(detail.stress.is_empty());
    assert!(detail.workouts.is_empty());
    assert!(detail.sleep.is_none());
}

#[test]
fn day_detail_uses_local_midnight_bounds_on_a_dst_day() {
    let (_directory, database, cache) = empty_store();
    for day in ["2026-03-29", "2026-10-25"] {
        let (start, end) = time::day_bounds(day).expect("day bounds");
        let hours = (end - start) / 3_600;
        assert!(
            hours == 23 || hours == 24 || hours == 25,
            "{day} must be a local calendar day, got {hours} h"
        );
        // First and last minute of the day are inside it whatever its length.
        let first = StepSample {
            t: start,
            steps: Some(1),
            ..StepSample::default()
        };
        let last = StepSample {
            t: end - 60,
            steps: Some(2),
            ..StepSample::default()
        };
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: start,
                    samples: vec![first, last],
                }],
            )
            .expect("store activity");

        let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
        assert_eq!(
            detail.minutes.first().expect("first").ts,
            time::local_iso(start)
        );
        assert_eq!(
            detail.minutes.last().expect("last").ts,
            time::local_iso(end - 60)
        );
        assert_eq!(
            time::local_date(start),
            day,
            "the day starts at local midnight"
        );
        assert_eq!(
            time::local_date(end - 1),
            day,
            "the day ends at the next local midnight"
        );
    }
}
