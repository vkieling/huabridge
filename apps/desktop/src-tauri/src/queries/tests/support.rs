//! Shared fixtures for the query test modules.

use std::time::{Duration, SystemTime};

use huabridge_proto::codec::activity::{StepRecord, StepSample};
use huabridge_proto::codec::music::MusicRead;
use huabridge_proto::codec::sleep::{SleepPeriod, SleepRecord};
use huabridge_proto::codec::workout::{
    WorkoutSample as RawWorkoutSample, WorkoutSummary as RawWorkoutSummary,
};
use huabridge_proto::policy::Area;
use huabridge_session::fetch::{AreaOutcome, FetchReport};
use huabridge_store::records::{
    DeviceRecord, DurableBatch, DurableWorkoutDetail, StressInterval, TruSleepNight, TruSleepStage,
};
use huabridge_store::schema::Database;
use serde_json::{Value, json};

use crate::cache::AreaCache;
use crate::time;

pub(super) const DEVICE: &str = "AA:BB:CC:DD:EE:FF";

pub(super) fn period(start: i64, minutes: u16, type_code: i64) -> SleepPeriod {
    SleepPeriod {
        type_name: huabridge_proto::codec::sleep::sleep_type_name(type_code).to_owned(),
        type_code,
        is_sleep: Some(huabridge_proto::codec::sleep::is_sleep(type_code)),
        start,
        start_iso: String::new(),
        minutes,
        end: start + i64::from(minutes) * 60,
        end_iso: String::new(),
    }
}

/// A store whose only sleep rows are the Fit 4's short daytime watch states.
pub(super) fn database_with_daytime_states() -> (tempfile::TempDir, Database) {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("open database");
    database
        .upsert_device(&DeviceRecord::new(DEVICE))
        .expect("device");
    let day_start = chrono::NaiveDate::parse_from_str("2026-11-21", "%Y-%m-%d")
        .expect("day")
        .and_hms_opt(0, 0, 0)
        .expect("midnight")
        .and_utc()
        .timestamp();
    let records = vec![SleepRecord {
        index: 0,
        periods: vec![
            period(day_start + 12 * 3_600, 8, 1),
            period(day_start + 15 * 3_600, 5, 3),
        ],
    }];
    database.upsert_sleep(DEVICE, &records).expect("sleep");
    (directory, database)
}

pub(super) fn write_dictionary_night(cache: &AreaCache, night_date: &str) -> i64 {
    let start = chrono::NaiveDate::parse_from_str(night_date, "%Y-%m-%d")
        .expect("night")
        .and_hms_opt(23, 0, 0)
        .expect("bedtime")
        .and_utc()
        .timestamp();
    let end = start + 7 * 3_600;
    let files = json!({
        "sleep": {
            "sleeps": [{
                "start": start,
                "end": end,
                "summary": { "sleepScore": 80, "sleepEfficiency": 90 },
                "stages": [
                    { "start": start, "minutes": 120, "status": 1 },
                    { "start": start + 120 * 60, "minutes": 60, "status": 2 },
                    { "start": start + 180 * 60, "minutes": 90, "status": 3 },
                    { "start": start + 270 * 60, "minutes": 30, "status": 4 },
                    { "start": start + 300 * 60, "minutes": 20, "status": 5 }
                ]
            }]
        }
    });
    cache.write("files", &files).expect("files cache");
    start
}

/// One stored day: date, heart rate, resting heart rate, SpO₂ (each `None` when absent).
pub(super) type StoredDay = (&'static str, Option<u8>, Option<u8>, Option<u8>);

pub(super) fn store_with(days: &[StoredDay]) -> (tempfile::TempDir, Database, AreaCache) {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("open database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    for (day, heart_rate, resting, spo2) in days {
        let (start, _) = time::day_bounds(day).expect("day bounds");
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: start,
                    samples: vec![StepSample {
                        t: start,
                        steps: Some(10),
                        hr: *heart_rate,
                        rhr: *resting,
                        spo2: *spo2,
                        ..StepSample::default()
                    }],
                }],
            )
            .expect("store activity");
    }
    (directory, database, cache)
}

pub(super) fn empty_store() -> (tempfile::TempDir, Database, AreaCache) {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("open database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    (directory, database, cache)
}

/// Stores one workout's samples; the summary's start is informational for the fill.
pub(super) fn store_workout(
    database: &Database,
    number: i64,
    start: i64,
    samples: Vec<RawWorkoutSample>,
) {
    database
        .upsert_device(&DeviceRecord::new(DEVICE))
        .expect("device");
    database
        .import_durable_batch(
            DEVICE,
            &DurableBatch {
                workouts: vec![DurableWorkoutDetail {
                    workout_number: number,
                    summary: Some(RawWorkoutSummary {
                        number: Some(number),
                        start: Some(start),
                        ..RawWorkoutSummary::default()
                    }),
                    samples,
                    ..DurableWorkoutDetail::default()
                }],
                ..DurableBatch::default()
            },
            1_700_000_000,
            None,
        )
        .expect("store workout");
}

pub(super) fn store_stress(database: &Database, device: &str, start: i64, end: i64, score: i64) {
    database
        .import_durable_batch(
            device,
            &DurableBatch {
                stress: vec![StressInterval {
                    start,
                    end,
                    score,
                    level: None,
                    algorithm: None,
                    type_code: None,
                    payload: None,
                }],
                ..DurableBatch::default()
            },
            1_700_000_000,
            None,
        )
        .expect("store stress");
}

/// Writes a music document and gives it a known modification time.
pub(super) fn write_music_snapshot(cache: &AreaCache, read: &MusicRead, modified: SystemTime) {
    cache.write("music", read).expect("music cache");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(cache.document_path("music"))
        .expect("open music document");
    file.set_modified(modified).expect("set mtime");
}

pub(super) fn music_snapshot() -> MusicRead {
    use huabridge_proto::codec::music::{MusicCapabilities, Playlist, Track};
    MusicRead {
        capabilities: MusicCapabilities {
            available_space: Some(4_198),
            format_bits: Some(vec![0x0f]),
            formats: Some(vec!["mp3".to_owned(), "wav".to_owned()]),
            max_music_count: Some(100),
            current_music_count: Some(1),
        },
        frame_count: 1,
        tracks: vec![Track {
            index: Some(0),
            title: Some("Glass Harbour".to_owned()),
            artist: Some("Neon Ferry".to_owned()),
            file: Some("glass_harbour.mp3".to_owned()),
        }],
        playlists: vec![Playlist {
            id: Some(1),
            name: Some("Morning".to_owned()),
            frame_count: Some(2),
        }],
        pages_truncated: false,
    }
}

pub(super) const OTHER_DEVICE: &str = "FF:FF:FF:00:00:01";

pub(super) const DURABLE_START: i64 = 1_700_000_000;

pub(super) fn durable_workout_document(number: i64, extras: bool) -> Value {
    let start = DURABLE_START;
    let mut workout = json!({
        "number": number,
        "summary": {
            "number": number,
            "start": start,
            "startISO": time::local_iso(start),
            "end": start + 1_500,
            "endISO": time::local_iso(start + 1_500),
            "calories": 300,
            "distanceMeters": 5_000,
            "durationSeconds": 1_500,
            "activityType": 1,
            "typeName": "running",
            "maxHeartRate": 180,
            "vo2MaxMlKgMin": 45.0
        },
        "hasTrajectoryFile": true,
        "data": if extras {
            json!([{
                "dataNumber": 0,
                "baseTimestamp": start,
                "intervalSeconds": 10,
                "sampleCount": 2,
                "samples": [
                    { "t": start, "heartRate": 120 },
                    { "t": start + 10, "heartRate": 130 }
                ]
            }])
        } else {
            Value::Null
        }
    });
    if extras {
        workout["pace"] = json!([{
            "distance": 1_000,
            "unit": "km",
            "paceSeconds": 300,
            "pointIndex": 0,
            "correction": 1
        }]);
        workout["spo2"] = json!([{ "interval": 60, "value": 97 }]);
        workout["sections"] = json!([
            { "number": 1, "time": 300, "distance": 1_000, "heartRate": 140 },
            { "number": 2, "time": 320, "distance": 1_000, "heartRate": 150 }
        ]);
    } else {
        workout["pace"] = json!([]);
        workout["spo2"] = json!([]);
        workout["sections"] = json!([]);
    }
    json!({ "workouts": [workout] })
}

pub(super) fn durable_files_document(score: i64, stress_score: i64) -> Value {
    let start = DURABLE_START;
    let sleeps = if score >= 0 {
        json!([{
            "start": start,
            "startISO": time::local_iso(start),
            "end": start + 8 * 3_600,
            "endISO": time::local_iso(start + 8 * 3_600),
            "summary": {
                "sleepScore": score,
                "sleepEfficiency": 90,
                "deepPart": 90,
                "lightPart": 240
            },
            "stages": [
                { "start": start, "minutes": 120, "status": 1 },
                { "start": start + 7_200, "minutes": 60, "status": 3 }
            ]
        }])
    } else {
        json!([])
    };
    let entries = if stress_score >= 0 {
        json!([{
            "start": start,
            "end": start + 600,
            "score": stress_score,
            "level": 2,
            "algorithm": 1,
            "type": 3
        }])
    } else {
        json!([])
    };
    json!({
        "sleep": { "sleeps": sleeps },
        "stress": { "entries": entries }
    })
}

pub(super) fn durable_report(workouts: Value, files: Value) -> FetchReport {
    let window = huabridge_session::fetch::FetchWindow::new(
        chrono::Utc::now() - chrono::Duration::days(30),
        chrono::Utc::now(),
        2_000,
    )
    .expect("window");
    let mut report = FetchReport::new(&window);
    report
        .results
        .insert(Area::Workouts.name().to_owned(), AreaOutcome::Ok(workouts));
    report
        .results
        .insert(Area::Files.name().to_owned(), AreaOutcome::Ok(files));
    report
}

/// Gives an area document a deterministic write time.
pub(super) fn set_document_modified(cache: &AreaCache, area: &str, seconds: i64) {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(cache.document_path(area))
        .expect("open document");
    file.set_modified(
        SystemTime::UNIX_EPOCH
            + Duration::from_secs(u64::try_from(seconds).expect("positive time")),
    )
    .expect("set mtime");
}

pub(super) fn activity_report() -> FetchReport {
    let window = huabridge_session::fetch::FetchWindow::new(
        chrono::Utc::now() - chrono::Duration::days(1),
        chrono::Utc::now(),
        2_000,
    )
    .expect("window");
    let mut report = FetchReport::new(&window);
    report.results.insert(
        Area::Activity.name().to_owned(),
        AreaOutcome::Ok(json!({ "records": [] })),
    );
    report
}

/// Stores a newer night and stress interval than a deliberately stale cache document.
pub(super) fn store_revised_durable(database: &Database, captured_at: i64) {
    database
        .import_durable_batch(
            DEVICE,
            &DurableBatch {
                truesleep: vec![TruSleepNight {
                    start: DURABLE_START,
                    end: DURABLE_START + 8 * 3_600,
                    summary: json!({ "sleepScore": 90, "sleepEfficiency": 95 }),
                    stages: vec![TruSleepStage {
                        start: DURABLE_START,
                        minutes: 120,
                        status: 1,
                    }],
                }],
                stress: vec![StressInterval {
                    start: DURABLE_START,
                    end: DURABLE_START + 600,
                    score: 55,
                    level: Some(3),
                    algorithm: Some(1),
                    type_code: Some(3),
                    payload: None,
                }],
                ..DurableBatch::default()
            },
            captured_at,
            None,
        )
        .expect("newer durable rows");
}
