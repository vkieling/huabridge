use super::support::*;
use crate::persist::{ensure_durable_documents, persist_report};
use crate::queries::workouts::{baselines, summary_from};
use crate::queries::*;
use crate::time;

use serde_json::json;

#[test]
fn durable_views_survive_a_reopen_and_removed_cache_documents() {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("store.sqlite3");
    let database = Database::open(&path).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    let report = durable_report(
        durable_workout_document(7, true),
        durable_files_document(80, 42),
    );
    persist_report(&database, &cache, DEVICE, 1_700_000_100, &report).expect("persist");

    let day = time::local_date(DURABLE_START);
    let before = day_summary(&database, &cache, DEVICE, &day).expect("day before");
    assert_eq!(before.stress.map(|stress| stress.avg), Some(42));
    let before_nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(before_nights.len(), 1);
    assert_eq!(before_nights[0].score, Some(80));
    let before_detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
    assert_eq!(before_detail.sections.len(), 2);
    assert!(before_detail.summary.has_route);

    drop(database);
    // The cache writes are not durable rows: deleting them must not change the views.
    std::fs::remove_file(cache.document_path("workouts")).expect("remove workouts cache");
    std::fs::remove_file(cache.document_path("files")).expect("remove files cache");
    let reopened = Database::open(&path).expect("reopen");
    let cache = AreaCache::new(directory.path(), DEVICE);

    let day_after = day_summary(&reopened, &cache, DEVICE, &day).expect("day after");
    assert_eq!(day_after.stress.map(|stress| stress.avg), Some(42));
    let nights = sleep_nights(&reopened, &cache, DEVICE, 30).expect("nights after");
    assert_eq!(nights.len(), 1);
    assert_eq!(nights[0].score, Some(80));
    assert_eq!(nights[0].stages.len(), 2);
    let detail = workout_detail(&reopened, &cache, DEVICE, "7").expect("detail after");
    assert_eq!(detail.summary.number, 7);
    assert_eq!(detail.samples.len(), 2, "samples survive the cache loss");
    assert_eq!(detail.sections.len(), 2);
    assert!(
        detail.summary.has_route,
        "the announced trajectory survives"
    );
    assert_eq!(
        detail.vo2_max_baseline,
        Some(45.0),
        "baselines come from the stored summaries"
    );
    assert_eq!(
        detail, before_detail,
        "the view is identical before and after losing the snapshot"
    );
    let stored = reopened
        .workout_detail(DEVICE, 7)
        .expect("stored detail")
        .expect("workout");
    assert_eq!(stored.pace.len(), 1);
    assert_eq!(stored.spo2.len(), 1);
    assert_eq!(stored.has_trajectory_file, Some(true));
    let workouts = workouts_durable(&reopened, &cache, DEVICE).expect("list");
    assert_eq!(workouts.len(), 1);
    assert_eq!(workouts[0].number, 7);
    assert_eq!(workouts[0].avg_heart_rate, Some(125));
    assert!(workouts[0].has_route);
}

#[test]
fn narrow_and_out_of_order_reads_keep_the_newer_useful_detail() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);

    persist_report(
        &database,
        &cache,
        DEVICE,
        1_700_000_100,
        &durable_report(
            durable_workout_document(7, true),
            durable_files_document(80, 42),
        ),
    )
    .expect("full report");

    // A later, narrower read carries the summary but no extras and an empty dictionary.
    persist_report(
        &database,
        &cache,
        DEVICE,
        1_700_000_200,
        &durable_report(
            durable_workout_document(7, false),
            durable_files_document(-1, -1),
        ),
    )
    .expect("narrow report");
    let detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
    assert_eq!(detail.samples.len(), 2, "a narrower read keeps the samples");
    assert_eq!(
        detail.sections.len(),
        2,
        "empty sections never erase detail"
    );
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(nights[0].score, Some(80));
    let day = time::local_date(DURABLE_START);
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("day")
            .stress
            .map(|stress| stress.avg),
        Some(42),
        "an empty stress list keeps the intervals"
    );

    // A revised read is newer and wins.
    persist_report(
        &database,
        &cache,
        DEVICE,
        1_700_000_300,
        &durable_report(
            durable_workout_document(7, false),
            durable_files_document(90, 55),
        ),
    )
    .expect("revised report");
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(nights[0].score, Some(90));
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("day")
            .stress
            .map(|stress| stress.avg),
        Some(55)
    );

    // An out-of-order cache document cannot replace the newer rows.
    persist_report(
        &database,
        &cache,
        DEVICE,
        1_700_000_050,
        &durable_report(
            durable_workout_document(7, false),
            durable_files_document(10, 5),
        ),
    )
    .expect("older report");
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(nights[0].score, Some(90));
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("day")
            .stress
            .map(|stress| stress.avg),
        Some(55)
    );
    assert_eq!(
        workout_detail(&database, &cache, DEVICE, "7")
            .expect("detail")
            .sections
            .len(),
        2
    );
}

#[test]
fn durable_rows_are_strictly_per_watch() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let first = AreaCache::new(directory.path(), DEVICE);
    let second = AreaCache::new(directory.path(), OTHER_DEVICE);
    persist_report(
        &database,
        &first,
        DEVICE,
        1_700_000_100,
        &durable_report(
            durable_workout_document(7, true),
            durable_files_document(80, 42),
        ),
    )
    .expect("first watch");
    persist_report(
        &database,
        &second,
        OTHER_DEVICE,
        1_700_000_100,
        &durable_report(
            durable_workout_document(8, true),
            durable_files_document(70, 20),
        ),
    )
    .expect("second watch");

    let first_nights = sleep_nights(&database, &first, DEVICE, 30).expect("first nights");
    let second_nights = sleep_nights(&database, &second, OTHER_DEVICE, 30).expect("second nights");
    assert_eq!(first_nights[0].score, Some(80));
    assert_eq!(second_nights[0].score, Some(70));
    assert!(
        workout_detail(&database, &second, OTHER_DEVICE, "7")
            .expect("missing")
            .summary
            .number
            == 0,
        "the first watch's workout is not borrowed"
    );
    let first_list = workouts_durable(&database, &first, DEVICE).expect("first list");
    let second_list = workouts_durable(&database, &second, OTHER_DEVICE).expect("second list");
    assert_eq!(first_list[0].number, 7);
    assert_eq!(second_list[0].number, 8);
}

#[test]
fn an_offline_upgrade_migrates_the_cache_without_deleting_it() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    let workouts = durable_workout_document(7, true);
    let files = durable_files_document(80, 42);
    cache.write("workouts", &workouts).expect("workouts cache");
    cache.write("files", &files).expect("files cache");

    let list = workouts_durable(&database, &cache, DEVICE).expect("migrated list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].number, 7);
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("migrated nights");
    assert_eq!(nights[0].score, Some(80));
    let day = time::local_date(DURABLE_START);
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("migrated day")
            .stress
            .map(|stress| stress.avg),
        Some(42)
    );
    assert_eq!(
        cache.read("workouts").expect("original workouts"),
        Some(workouts),
        "migration keeps the original cache document"
    );
    assert_eq!(cache.read("files").expect("original files"), Some(files));

    // Number of rows before and after a second query: migration is idempotent.
    let count = |table: &str| -> i64 {
        database
            .connection()
            .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .expect("count")
    };
    let before = (
        count("workout_sections"),
        count("truesleep_nights"),
        count("stress_intervals"),
    );
    let _ = sleep_nights(&database, &cache, DEVICE, 30).expect("nights again");
    let _ = workouts_durable(&database, &cache, DEVICE).expect("list again");
    assert_eq!(
        before,
        (
            count("workout_sections"),
            count("truesleep_nights"),
            count("stress_intervals"),
        )
    );

    // A malformed legacy document is skipped; the stored rows stay readable.
    cache
        .write("workouts", &json!({ "workouts": "not a list" }))
        .expect("malformed cache");
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("survives malformed");
    assert_eq!(nights[0].score, Some(80));
    let list = workouts_durable(&database, &cache, DEVICE).expect("survives malformed");
    assert_eq!(list.len(), 1);
    let detail = workout_detail(&database, &cache, DEVICE, "7").expect("survives malformed");
    assert_eq!(detail.sections.len(), 2);
}

#[test]
fn a_first_narrow_sync_imports_legacy_before_replacing_the_cache() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    cache
        .write("workouts", &durable_workout_document(7, true))
        .expect("legacy workouts");
    cache
        .write("files", &durable_files_document(80, 42))
        .expect("legacy files");

    // The first action after an upgrade is a narrow sync, before any history view ran.
    let narrow_workouts = durable_workout_document(7, false);
    persist_report(
        &database,
        &cache,
        DEVICE,
        1_700_001_000,
        &durable_report(narrow_workouts.clone(), durable_files_document(-1, -1)),
    )
    .expect("narrow sync");
    assert_eq!(
        cache.read("workouts").expect("cache"),
        Some(narrow_workouts),
        "the sync did replace the snapshot"
    );

    let detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
    assert_eq!(
        detail.samples.len(),
        2,
        "legacy samples were recovered first"
    );
    assert_eq!(
        detail.sections.len(),
        2,
        "legacy sections were recovered first"
    );
    let stored = database
        .workout_detail(DEVICE, 7)
        .expect("stored")
        .expect("workout");
    assert_eq!(stored.pace.len(), 1);
    assert_eq!(stored.spo2.len(), 1);
    assert_eq!(stored.has_trajectory_file, Some(true));
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(nights[0].score, Some(80));
    let day = time::local_date(DURABLE_START);
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("day")
            .stress
            .map(|stress| stress.avg),
        Some(42)
    );
}

#[test]
fn a_stale_files_document_cannot_borrow_a_newer_workouts_mtime() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    store_revised_durable(&database, 1_700_002_000);

    cache
        .write("files", &durable_files_document(80, 42))
        .expect("stale files");
    cache
        .write("workouts", &durable_workout_document(7, true))
        .expect("newer workouts");
    set_document_modified(&cache, "files", 1_700_000_000);
    set_document_modified(&cache, "workouts", 1_700_003_000);

    ensure_durable_documents(&database, &cache, DEVICE).expect("import");
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(
        nights[0].score,
        Some(90),
        "the stale files document kept its own older time"
    );
    let day = time::local_date(DURABLE_START);
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("day")
            .stress
            .map(|stress| stress.avg),
        Some(55)
    );
}

#[test]
fn an_unrelated_sync_does_not_recapture_a_stale_files_document() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    store_revised_durable(&database, 1_700_002_000);

    let stale = durable_files_document(80, 42);
    cache.write("files", &stale).expect("stale files");
    cache
        .write("workouts", &durable_workout_document(7, true))
        .expect("workouts");
    set_document_modified(&cache, "files", 1_700_000_000);
    set_document_modified(&cache, "workouts", 1_700_000_000);

    // Only the activity area is part of this run. Its later finish time must not re-date the
    // untouched files snapshot.
    persist_report(&database, &cache, DEVICE, 1_700_004_000, &activity_report())
        .expect("unrelated sync");
    assert_eq!(
        cache.read("files").expect("files cache"),
        Some(stale),
        "the untouched snapshot is not rewritten"
    );
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
    assert_eq!(nights[0].score, Some(90));
    let day = time::local_date(DURABLE_START);
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("day")
            .stress
            .map(|stress| stress.avg),
        Some(55)
    );
}

#[test]
fn a_malformed_workouts_document_does_not_block_the_files_migration() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    let malformed = json!({ "workouts": "not a list" });
    cache
        .write("files", &durable_files_document(80, 42))
        .expect("files");
    cache
        .write("workouts", &malformed)
        .expect("malformed workouts");
    set_document_modified(&cache, "workouts", 1_700_006_000);

    persist_report(&database, &cache, DEVICE, 1_700_004_000, &activity_report())
        .expect("sync survives a malformed legacy document");
    assert_eq!(
        cache.read("workouts").expect("workouts cache"),
        Some(malformed),
        "the unreadable document is left for a later retry"
    );
    let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("migrated nights");
    assert_eq!(nights[0].score, Some(80));
    let day = time::local_date(DURABLE_START);
    assert_eq!(
        day_summary(&database, &cache, DEVICE, &day)
            .expect("day")
            .stress
            .map(|stress| stress.avg),
        Some(42)
    );
    assert!(
        workouts_durable(&database, &cache, DEVICE)
            .expect("list survives malformed workouts")
            .is_empty()
    );
}

#[test]
fn export_availability_keeps_a_recorded_zero_and_flags_a_missing_measurement() {
    use huabridge_store::records::DeviceRecord;

    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), DEVICE);
    database
        .upsert_device(&DeviceRecord::new(DEVICE))
        .expect("device");
    database
        .upsert_workout(
            DEVICE,
            &RawWorkoutSummary {
                number: Some(7),
                start: Some(1_763_684_200),
                duration_seconds: Some(120),
                distance_meters: Some(0),
                calories: Some(80),
                ..RawWorkoutSummary::default()
            },
        )
        .expect("workout");
    let detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
    assert!(detail.export.tcx);
    assert_eq!(detail.export.tcx_reason, None);

    database
        .upsert_workout(
            DEVICE,
            &RawWorkoutSummary {
                number: Some(8),
                start: Some(1_763_684_200),
                duration_seconds: Some(120),
                calories: Some(80),
                ..RawWorkoutSummary::default()
            },
        )
        .expect("workout without distance");
    let missing = workout_detail(&database, &cache, DEVICE, "8").expect("detail");
    assert!(!missing.export.tcx);
    assert_eq!(
        missing.export.tcx_reason.as_deref(),
        Some("the workout has no recorded distance")
    );
}

#[test]
fn a_summary_elevation_gain_reaches_the_workout_row() {
    let recorded = summary_from(
        &RawWorkoutSummary {
            number: Some(7),
            start: Some(1_700_000_000),
            elevation_gain_meters: Some(123.4),
            ..RawWorkoutSummary::default()
        },
        &[],
        false,
    );
    assert_eq!(recorded.elevation_gain_meters, Some(123.4));

    let missing = summary_from(&RawWorkoutSummary::default(), &[], false);
    assert_eq!(missing.elevation_gain_meters, None);
}

#[test]
fn hr_max_baseline_is_the_robust_max_of_the_thirty_days_before_a_workout() {
    const DAY: i64 = 24 * 60 * 60;
    const VIEWED_START: i64 = 1_700_000_000;

    fn workout(start: i64, max_heart_rate: Option<i64>) -> RawWorkoutSummary {
        RawWorkoutSummary {
            number: Some(1),
            start: Some(start),
            max_heart_rate,
            ..RawWorkoutSummary::default()
        }
    }

    // Each row: what it proves, its workouts as (start, max heart rate), and the expected baseline.
    type Case = (&'static str, Vec<(i64, i64)>, Option<i64>);
    let cases: Vec<Case> = vec![
        (
            "a single spike is dropped",
            vec![
                (VIEWED_START, 150),
                (VIEWED_START - DAY, 200),
                (VIEWED_START - 2 * DAY, 160),
            ],
            Some(160),
        ),
        (
            "a workout older than 30 days is ignored",
            vec![
                (VIEWED_START, 170),
                (VIEWED_START - 31 * DAY, 200),
                (VIEWED_START - 20 * DAY, 180),
            ],
            Some(170),
        ),
        (
            "a later workout is ignored",
            vec![
                (VIEWED_START, 150),
                (VIEWED_START - DAY, 140),
                (VIEWED_START + DAY, 200),
            ],
            Some(140),
        ),
        (
            "one workout uses its own value",
            vec![(VIEWED_START, 150)],
            Some(150),
        ),
        ("no workout gives no baseline", vec![], None),
    ];
    for (name, values, expected) in &cases {
        let summaries: Vec<RawWorkoutSummary> = values
            .iter()
            .map(|(start, max_heart_rate)| workout(*start, Some(*max_heart_rate)))
            .collect();
        let (_, hr) = baselines(&summaries, &workout(VIEWED_START, None));
        assert_eq!(hr, *expected, "{name}");
    }
}
