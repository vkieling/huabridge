use super::*;
use crate::records::test_support::*;

use huabridge_proto::codec::workout::WorkoutSummary;

#[test]
fn workout_completeness_markers_answer_the_incremental_queries() {
    let (_directory, database) = database();
    let summary = WorkoutSummary {
        number: Some(7),
        start: Some(1_700_000_000),
        ..WorkoutSummary::default()
    };
    database.upsert_workout(DEVICE, &summary).expect("workout");
    assert!(
        database
            .workout_numbers_with_detail(DEVICE)
            .expect("details")
            .is_empty()
    );
    assert_eq!(
        database
            .oldest_incomplete_trajectory_start(DEVICE)
            .expect("oldest"),
        None,
        "a workout without the trajectory flag is not pending"
    );

    database
        .set_workout_detail_complete(DEVICE, 7)
        .expect("detail");
    database
        .set_workout_trajectory_complete(DEVICE, 7)
        .expect("trajectory");
    assert_eq!(
        database
            .workout_numbers_with_detail(DEVICE)
            .expect("details"),
        vec![7]
    );
    assert_eq!(
        database
            .workout_numbers_with_trajectory(DEVICE)
            .expect("trajectories"),
        vec![7]
    );
    assert_eq!(
        database
            .oldest_incomplete_trajectory_start(DEVICE)
            .expect("oldest"),
        None
    );
}

#[test]
fn workouts_upsert_and_list_with_tracks_and_samples() {
    let (_directory, database) = database();
    let summary = workout_summary();
    assert_eq!(
        database.upsert_workout(DEVICE, &summary).expect("workout"),
        7
    );
    assert_eq!(database.upsert_workout(DEVICE, &summary).expect("again"), 7);
    let samples = vec![
        WorkoutSample {
            t: summary.start.expect("start"),
            heart_rate: Some(120),
            ..WorkoutSample::default()
        },
        WorkoutSample {
            t: summary.start.expect("start") + 10,
            heart_rate: Some(130),
            ..WorkoutSample::default()
        },
    ];
    assert_eq!(
        database
            .upsert_workout_samples(DEVICE, 7, &samples)
            .expect("samples"),
        2
    );
    assert_eq!(
        database
            .upsert_workout_samples(DEVICE, 7, &samples)
            .expect("samples again"),
        2
    );
    let gps = vec![
        GpsPoint {
            t: summary.start.expect("start"),
            latitude: 48.123_456_7,
            longitude: 11.123_456_7,
            pause: false,
            altitude: Some(512.5),
        },
        GpsPoint {
            t: summary.start.expect("start") + 10,
            latitude: 48.123_466_7,
            longitude: 11.123_476_7,
            pause: true,
            altitude: None,
        },
    ];
    assert_eq!(database.upsert_gps_points(DEVICE, 7, &gps).expect("gps"), 2);
    assert_eq!(
        database
            .upsert_gps_points(DEVICE, 7, &gps)
            .expect("gps again"),
        2
    );
    let pdr = vec![PdrPoint {
        t: summary.start.expect("start"),
        yaw_degrees: 90.0,
        distance_meters: 1.5,
        quality: 3,
    }];
    assert_eq!(database.upsert_pdr_points(DEVICE, 7, &pdr).expect("pdr"), 1);

    let list = database.workout_list(DEVICE, 10, 0).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].number, 7);
    assert_eq!(list[0].type_name.as_deref(), Some("running"));
    assert_eq!(list[0].distance_meters, Some(5_000));
    assert_eq!(list[0].start_iso.as_deref(), Some("2026-11-21T00:16:40Z"));

    let detail = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(detail.summary, summary);
    assert_eq!(detail.samples.len(), 2);
    assert_eq!(detail.samples[1].heart_rate, Some(130));
    assert_eq!(detail.gps, gps);
    assert_eq!(detail.pdr, pdr);
    assert!(
        database
            .workout_detail(DEVICE, 8)
            .expect("missing workout")
            .is_none()
    );
}

#[test]
fn partial_workout_reads_keep_older_summary_samples_and_tracks() {
    let (_directory, database) = database();
    let start = day_start(DAY) + 1_000;
    let full = WorkoutSummary {
        number: Some(7),
        status: Some(1),
        start: Some(start),
        end: Some(start + 1_500),
        calories: Some(300),
        distance_meters: Some(5_000),
        duration_seconds: Some(1_500),
        activity_type: Some(1),
        type_name: Some("running".to_owned()),
        max_heart_rate: Some(180),
        vo2_max_ml_kg_min: Some(45.0),
        elevation_gain_meters: Some(12.5),
        ..WorkoutSummary::default()
    };
    database
        .upsert_workout(DEVICE, &full)
        .expect("full summary");
    database
        .upsert_workout_samples(
            DEVICE,
            7,
            &[WorkoutSample {
                t: start,
                heart_rate: Some(120),
                speed_meters_per_second: Some(2.5),
                altitude_meters: Some(10.0),
                ..WorkoutSample::default()
            }],
        )
        .expect("sample");
    let gps = vec![
        GpsPoint {
            t: start,
            latitude: 48.0,
            longitude: 11.0,
            pause: false,
            altitude: Some(500.0),
        },
        GpsPoint {
            t: start + 10,
            latitude: 48.1,
            longitude: 11.1,
            pause: false,
            altitude: Some(501.0),
        },
    ];
    database.upsert_gps_points(DEVICE, 7, &gps).expect("gps");

    // A later, narrow read carries only the calories: every other value must survive.
    database
        .upsert_workout(
            DEVICE,
            &WorkoutSummary {
                number: Some(7),
                calories: Some(999),
                ..WorkoutSummary::default()
            },
        )
        .expect("partial summary");
    let detail = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(detail.summary.calories, Some(999));
    assert_eq!(detail.summary.distance_meters, Some(5_000));
    assert_eq!(detail.summary.type_name.as_deref(), Some("running"));
    assert_eq!(detail.summary.max_heart_rate, Some(180));
    assert_eq!(detail.summary.vo2_max_ml_kg_min, Some(45.0));
    assert_eq!(detail.summary.elevation_gain_meters, Some(12.5));
    assert_eq!(detail.samples[0].heart_rate, Some(120));
    assert_eq!(detail.samples[0].speed_meters_per_second, Some(2.5));

    // A partial sample keeps the fields it did not repeat.
    database
        .upsert_workout_samples(
            DEVICE,
            7,
            &[WorkoutSample {
                t: start,
                heart_rate: Some(130),
                ..WorkoutSample::default()
            }],
        )
        .expect("partial sample");
    let detail = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(detail.samples[0].heart_rate, Some(130));
    assert_eq!(detail.samples[0].speed_meters_per_second, Some(2.5));
    assert_eq!(detail.samples[0].altitude_meters, Some(10.0));

    // An empty track read never deletes a stored track.
    assert_eq!(
        database
            .upsert_gps_points(DEVICE, 7, &[])
            .expect("empty gps"),
        0
    );
    assert_eq!(
        database
            .upsert_pdr_points(DEVICE, 7, &[])
            .expect("empty pdr"),
        0
    );
    let detail = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(detail.gps, gps);
}

#[test]
fn workout_extras_round_trip_and_partial_reads_keep_older_detail() {
    let (_directory, database) = database();
    let summary = workout_summary();
    let samples = vec![WorkoutSample {
        t: summary.start.expect("start"),
        heart_rate: Some(120),
        ..WorkoutSample::default()
    }];
    let pace = vec![PaceBlock {
        distance: Some(1_000),
        unit: Some("km".to_owned()),
        pace_seconds: Some(300),
        point_index: Some(0),
        correction: Some(1),
    }];
    let spo2 = vec![Spo2Block {
        interval: Some(60),
        value: Some(97),
    }];
    let sections = vec![Section {
        number: Some(1),
        time: Some(300),
        distance: Some(1_000),
        heart_rate: Some(140),
        ..Section::default()
    }];
    let detail = DurableWorkoutDetail {
        workout_number: 7,
        summary: Some(summary.clone()),
        samples: samples.clone(),
        pace: pace.clone(),
        spo2: spo2.clone(),
        sections: sections.clone(),
        has_trajectory_file: Some(true),
    };
    let batch = DurableBatch {
        workouts: vec![detail.clone()],
        ..DurableBatch::default()
    };
    let first = database
        .import_durable_batch(DEVICE, &batch, 100, None)
        .expect("first import");
    assert_eq!(
        first.workout_rows, 6,
        "summary, sample, flag, pace, spo2, section"
    );

    let stored = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(stored.summary, summary);
    assert_eq!(stored.samples, samples);
    assert_eq!(stored.pace, pace);
    assert_eq!(stored.spo2, spo2);
    assert_eq!(stored.sections, sections);
    assert_eq!(stored.has_trajectory_file, Some(true));

    // A later read that carried no extras must not erase them.
    let without_extras = DurableWorkoutDetail {
        workout_number: 7,
        summary: Some(summary.clone()),
        samples: Vec::new(),
        pace: Vec::new(),
        spo2: Vec::new(),
        sections: Vec::new(),
        has_trajectory_file: None,
    };
    database
        .import_durable_batch(
            DEVICE,
            &DurableBatch {
                workouts: vec![without_extras],
                ..DurableBatch::default()
            },
            200,
            None,
        )
        .expect("partial import");
    let stored = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(stored.pace, pace);
    assert_eq!(stored.sections, sections);

    // A revised, newer section list replaces the old one.
    let revised = vec![Section {
        number: Some(2),
        time: Some(120),
        ..Section::default()
    }];
    let revised_batch = DurableBatch {
        workouts: vec![DurableWorkoutDetail {
            workout_number: 7,
            summary: Some(summary.clone()),
            samples: Vec::new(),
            pace: Vec::new(),
            spo2: Vec::new(),
            sections: revised.clone(),
            has_trajectory_file: Some(true),
        }],
        ..DurableBatch::default()
    };
    database
        .import_durable_batch(DEVICE, &revised_batch, 300, None)
        .expect("revised import");
    let stored = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(stored.sections, revised);

    // An older cache document cannot replace the newer rows.
    let older = vec![Section {
        number: Some(9),
        ..Section::default()
    }];
    database
        .import_durable_batch(
            DEVICE,
            &DurableBatch {
                workouts: vec![DurableWorkoutDetail {
                    workout_number: 7,
                    summary: Some(summary),
                    samples: Vec::new(),
                    pace: Vec::new(),
                    spo2: Vec::new(),
                    sections: older,
                    has_trajectory_file: Some(false),
                }],
                ..DurableBatch::default()
            },
            50,
            None,
        )
        .expect("older import");
    let stored = database
        .workout_detail(DEVICE, 7)
        .expect("detail")
        .expect("workout");
    assert_eq!(stored.sections, revised);
    assert_eq!(stored.has_trajectory_file, Some(true));
}
