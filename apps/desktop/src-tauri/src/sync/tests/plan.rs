use super::super::*;
use super::support::*;

#[test]
fn a_gap_clamps_each_area_to_the_run_window() {
    let database = Database::open_in_memory().expect("database");
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let base = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("base window");
    database
        .record_coverage(
            DEVICE,
            SOURCE_ACTIVITY,
            base.since.timestamp(),
            base.until.timestamp(),
            0,
        )
        .expect("coverage");
    // Ten days old: older than the 7-day window, so every start clamps to `since`.
    database
        .connection()
        .execute(
            &format!(
                "INSERT INTO activity_minutes (device_address, ts, steps) \
                 VALUES ('{DEVICE}', {}, 1)",
                (now - chrono::Duration::days(10)).timestamp()
            ),
            [],
        )
        .expect("old activity row");
    let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
    assert!(
        plan.windows.iter().all(|(area, _)| *area != Area::Activity),
        "a 10-day gap must not narrow activity past the run window"
    );

    // A recent point narrows to the stored end minus the 3-hour overlap.
    let recent = now - chrono::Duration::hours(1);
    database
        .connection()
        .execute(
            &format!(
                "INSERT INTO activity_minutes (device_address, ts, steps) \
                 VALUES ('{DEVICE}', {}, 1)",
                recent.timestamp()
            ),
            [],
        )
        .expect("recent activity row");
    let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
    let (_, window) = plan
        .windows
        .iter()
        .find(|(area, _)| *area == Area::Activity)
        .expect("activity window");
    assert_eq!(
        window.since,
        recent - ACTIVITY_WINDOW_OVERLAP,
        "activity starts at the newest minute minus the overlap"
    );
}

#[test]
fn recent_rows_without_coverage_keep_the_full_window() {
    let database = Database::open_in_memory().expect("database");
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let base = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("base window");
    let recent = (now - chrono::Duration::hours(1)).timestamp();
    database
        .connection()
        .execute_batch(&format!(
            "INSERT INTO activity_minutes (device_address, ts, steps)
                 VALUES ('{DEVICE}', {recent}, 1);
             INSERT INTO sleep_periods
                 (device_address, start_ts, end_ts, minutes, type_code, type_name,
                  record_index)
                 VALUES ('{DEVICE}', {recent}, {recent}, 60, 6, 'light', 0);
             INSERT INTO truesleep_nights
                 (device_address, start_ts, end_ts, summary_json, captured_at)
                 VALUES ('{DEVICE}', {recent}, {recent}, '{{}}', 0);
             INSERT INTO stress_intervals
                 (device_address, start_ts, end_ts, score, level, algorithm, type_code,
                  payload_json, captured_at)
                 VALUES ('{DEVICE}', {recent}, {recent}, 40, 1, NULL, NULL, NULL, 0);
             INSERT INTO workouts
                 (device_address, workout_number, start_ts, detail_json,
                  has_trajectory_file, trajectory_complete)
                 VALUES ('{DEVICE}', 1, {recent}, '{{}}', 1, 0);"
        ))
        .expect("recent rows");
    let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
    assert!(
        plan.windows.is_empty(),
        "a first run, a migration or a wider lookback must not narrow just because recent \
         rows exist: {:?}",
        plan.windows
    );
}

#[test]
fn basic_and_dictionary_sleep_coverage_are_independent() {
    let database = Database::open_in_memory().expect("database");
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let base = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("base window");
    let basic_end = (now - chrono::Duration::hours(2)).timestamp();
    let dictionary_end = (now - chrono::Duration::hours(3)).timestamp();
    database
        .connection()
        .execute_batch(&format!(
            "INSERT INTO sleep_periods
                 (device_address, start_ts, end_ts, minutes, type_code, type_name,
                  record_index)
                 VALUES ('{DEVICE}', {basic_end}, {basic_end}, 60, 6, 'light', 0);
             INSERT INTO truesleep_nights
                 (device_address, start_ts, end_ts, summary_json, captured_at)
                 VALUES ('{DEVICE}', {dictionary_end}, {dictionary_end}, '{{}}', 0);"
        ))
        .expect("sleep rows");

    // Only the basic stream has coverage: Sleep narrows, Files stays full.
    database
        .record_coverage(
            DEVICE,
            SOURCE_SLEEP_BASIC,
            base.since.timestamp(),
            base.until.timestamp(),
            0,
        )
        .expect("basic coverage");
    let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
    let (_, sleep_window) = plan
        .windows
        .iter()
        .find(|(area, _)| *area == Area::Sleep)
        .expect("sleep window");
    assert_eq!(
        sleep_window.since,
        chrono::DateTime::from_timestamp(basic_end, 0).expect("end") - SLEEP_WINDOW_OVERLAP
    );
    assert!(
        plan.windows.iter().all(|(area, _)| *area != Area::Files),
        "the Files sleep document has no coverage yet and must not narrow"
    );

    // Give the Files sources their own coverage: Files now narrows from the dictionary end,
    // independently of the basic stream's later point.
    for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES] {
        database
            .record_coverage(
                DEVICE,
                source,
                base.since.timestamp(),
                base.until.timestamp(),
                0,
            )
            .expect("files coverage");
    }
    let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
    let (_, sleep_window) = plan
        .windows
        .iter()
        .find(|(area, _)| *area == Area::Sleep)
        .expect("sleep window");
    let (_, files_window) = plan
        .windows
        .iter()
        .find(|(area, _)| *area == Area::Files)
        .expect("files window");
    assert_eq!(
        sleep_window.since,
        chrono::DateTime::from_timestamp(basic_end, 0).expect("end") - SLEEP_WINDOW_OVERLAP
    );
    assert_eq!(
        files_window.since,
        chrono::DateTime::from_timestamp(dictionary_end, 0).expect("end") - SLEEP_WINDOW_OVERLAP
    );
}

#[test]
fn a_truncated_or_malformed_report_is_stored_without_claiming_coverage() {
    let directory = tempfile::tempdir().expect("temp dir");
    let database = Database::open_in_memory().expect("database");
    let cache = crate::cache::AreaCache::new(directory.path(), DEVICE);
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let window = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("window");

    let activity = serde_json::json!({
        "records": [{
            "index": 0,
            "baseTimestamp": 1_700_000_000,
            "samples": [{ "t": 1_700_000_000, "steps": 10 }]
        }],
        "recordsTruncated": true
    });
    let activity_outcome = AreaOutcome::Ok(activity);
    persist_area(
        &database,
        &cache,
        DEVICE,
        1_700_000_100,
        Area::Activity,
        &activity_outcome,
        &[],
    )
    .expect("persist truncated activity");
    record_area_coverage(
        &database,
        DEVICE,
        Area::Activity,
        &activity_outcome,
        &window,
        1_700_000_100,
    )
    .expect("coverage");
    let minutes: i64 = database
        .connection()
        .query_row("SELECT COUNT(*) FROM activity_minutes", [], |row| {
            row.get(0)
        })
        .expect("minutes");
    assert_eq!(minutes, 1, "the read rows are still stored");
    assert!(
        database
            .coverage(DEVICE, SOURCE_ACTIVITY)
            .expect("coverage")
            .is_none(),
        "a capped activity read must not claim its window is covered"
    );

    let sleep = serde_json::json!({
        "records": [{
            "index": 0,
            "periods": [{
                "type": "light",
                "typeCode": 6,
                "start": 1_700_000_000,
                "startISO": "2023-11-14T22:13:20Z",
                "minutes": 60,
                "end": 1_700_003_600,
                "endISO": "2023-11-14T23:13:20Z"
            }]
        }],
        "recordsTruncated": true
    });
    let sleep_outcome = AreaOutcome::Ok(sleep);
    persist_area(
        &database,
        &cache,
        DEVICE,
        1_700_000_200,
        Area::Sleep,
        &sleep_outcome,
        &[],
    )
    .expect("persist truncated sleep");
    record_area_coverage(
        &database,
        DEVICE,
        Area::Sleep,
        &sleep_outcome,
        &window,
        1_700_000_200,
    )
    .expect("coverage");
    let periods: i64 = database
        .connection()
        .query_row("SELECT COUNT(*) FROM sleep_periods", [], |row| row.get(0))
        .expect("periods");
    assert_eq!(periods, 1, "the read periods are still stored");
    assert!(
        database
            .coverage(DEVICE, SOURCE_SLEEP_BASIC)
            .expect("coverage")
            .is_none(),
        "a capped sleep read must not claim its window is covered"
    );

    // A missing/odd truncation flag is not proof either; an explicit false one is.
    for value in [
        serde_json::json!({ "records": [] }),
        serde_json::json!({ "records": [], "recordsTruncated": true }),
    ] {
        let outcome = AreaOutcome::Ok(value);
        assert!(covered_sources(Area::Activity, &outcome, &window).is_empty());
        assert!(covered_sources(Area::Sleep, &outcome, &window).is_empty());
    }
    let complete = AreaOutcome::Ok(serde_json::json!({
        "records": [],
        "recordsTruncated": false
    }));
    assert_eq!(
        covered_sources(Area::Activity, &complete, &window),
        vec![SOURCE_ACTIVITY]
    );
    assert_eq!(
        covered_sources(Area::Sleep, &complete, &window),
        vec![SOURCE_SLEEP_BASIC]
    );
}

#[test]
fn a_partial_or_failed_read_does_not_cover_the_failed_source() {
    let window = FetchWindow::new(
        chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
        chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
        2_000,
    )
    .expect("window");
    let partial = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "error": "2C/01 failed" },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(partial), &window),
        vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
        "a failed stress sub-read must not advance stress coverage"
    );

    // A workout trajectory that failed is not a consumed payload: a later incremental run must
    // still list its workout, so the trajectory window may not advance.
    let partial_trajectory = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "skipped": "20/09 auto stress is not advertised" },
        "workoutFiles": [
            { "workoutNumber": 7, "gpsError": "2C/04 timed out" },
            { "workoutNumber": 8, "gps": { "points": [] }, "pdrError": "2C/01 no data" }
        ]
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(partial_trajectory), &window),
        vec![SOURCE_FILES_SLEEP],
        "a partial trajectory must not advance the trajectory coverage"
    );

    let gated = serde_json::json!({
        "sleep": { "skipped": "07/16 TruSleep is not advertised" },
        "stress": { "skipped": "20/09 auto stress is not advertised" },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(gated), &window),
        vec![SOURCE_TRAJECTORIES],
        "a capability skip is not coverage: a later supported read must backfill"
    );

    let legacy = serde_json::json!({
        "sleep": { "error": "empty dictionary" },
        "sleepLegacy": { "periods": [], "files": ["sleep_state.bin"] },
        "stress": { "version": 1, "note": "only version 3 is parsed", "entries": null },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(legacy), &window),
        vec![SOURCE_TRAJECTORIES],
        "the legacy sleep file and an unsupported stress version are not durable coverage"
    );

    let empty = serde_json::json!({
        "sleep": {},
        "stress": {},
        "workoutFiles": {}
    });
    assert!(
        covered_sources(Area::Files, &AreaOutcome::Ok(empty), &window).is_empty(),
        "an empty object is not proof that a source was read"
    );

    // A parsed payload whose records all fall outside the requested window is not coverage of
    // that window. This is the Fit 4's stale TruSleep dictionary shape.
    let stale = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [
            { "start": 1_600_000_000, "end": 1_600_028_800 }
        ] },
        "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
            { "start": 1_600_000_000, "end": 1_600_003_600 }
        ] },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(stale), &window),
        vec![SOURCE_TRAJECTORIES],
        "stale sleep and stress records must not cover the requested window"
    );

    // The same records covering the window are coverage. Empty lists are a proven-empty window.
    let current = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [
            { "start": 1_700_010_000, "end": 1_700_030_000 }
        ] },
        "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(current), &window),
        vec![SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES]
    );

    // A partial stress series is stored raw but not proof of a complete stress window; the
    // in-window sleep document in the same area still covers its own source.
    let incomplete = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [
            { "start": 1_700_010_000, "end": 1_700_030_000 }
        ] },
        "stress": { "version": 3, "fileSize": 124, "bitmap": 0, "completeness": "incomplete", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(incomplete), &window),
        vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
        "a partially parsed stress series must not advance stress coverage"
    );

    // Unknown completeness (a zero declared size) is not proof either, even when the actual
    // length happens to be aligned.
    let unknown = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "version": 3, "fileSize": 0, "bitmap": 0, "completeness": "unknown", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(unknown), &window),
        vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
        "unknown stress completeness must not advance stress coverage"
    );

    // Legacy evidence is conservative too: readable entries do not hide one invalid file or
    // one unsupported file.
    let legacy_incomplete = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "completeness": "incomplete", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(legacy_incomplete), &window),
        vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
        "a legacy merge with an invalid file must not advance stress coverage"
    );
    let legacy_unrecognized = serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "completeness": "complete", "unrecognized": true, "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    });
    assert_eq!(
        covered_sources(Area::Files, &AreaOutcome::Ok(legacy_unrecognized), &window),
        vec![SOURCE_FILES_SLEEP, SOURCE_TRAJECTORIES],
        "a legacy merge with an unsupported file must not advance stress coverage"
    );

    assert!(
        covered_sources(
            Area::Sleep,
            &AreaOutcome::Error("the watch closed the connection".to_owned()),
            &window,
        )
        .is_empty(),
        "a failed area never advances coverage"
    );
    assert!(
        covered_sources(
            Area::Files,
            &AreaOutcome::Error("the connection was cut during the stress file".to_owned()),
            &window,
        )
        .is_empty(),
        "an interrupted Files area never advances either source"
    );
}

#[test]
fn stale_or_partial_files_documents_do_not_record_coverage() {
    let database = Database::open_in_memory().expect("database");
    let window = FetchWindow::new(
        chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
        chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
        2_000,
    )
    .expect("window");
    let stale = AreaOutcome::Ok(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [
            { "start": 1_600_000_000, "end": 1_600_028_800 }
        ] },
        "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
            { "start": 1_600_000_000, "end": 1_600_003_600 }
        ] },
        "workoutFiles": []
    }));
    record_area_coverage(&database, DEVICE, Area::Files, &stale, &window, 1)
        .expect("stale coverage");
    assert!(
        database
            .coverage(DEVICE, SOURCE_FILES_SLEEP)
            .expect("sleep")
            .is_none(),
        "a stale dictionary must not cover the requested window"
    );
    assert!(
        database
            .coverage(DEVICE, SOURCE_STRESS)
            .expect("stress")
            .is_none(),
        "stale stress intervals must not cover the requested window"
    );
    assert!(
        database
            .coverage(DEVICE, SOURCE_TRAJECTORIES)
            .expect("trajectories")
            .is_some(),
        "the same document still proves the workout listing it carried"
    );

    let partial = AreaOutcome::Ok(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "version": 3, "fileSize": 124, "bitmap": 0, "completeness": "incomplete", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    }));
    record_area_coverage(&database, DEVICE, Area::Files, &partial, &window, 2)
        .expect("partial coverage");
    assert!(
        database
            .coverage(DEVICE, SOURCE_FILES_SLEEP)
            .expect("sleep")
            .is_some(),
        "the empty dictionary is still a proven-empty sleep window"
    );
    assert!(
        database
            .coverage(DEVICE, SOURCE_STRESS)
            .expect("stress")
            .is_none(),
        "a partial stress series must not cover the requested window"
    );

    let unknown = AreaOutcome::Ok(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "version": 3, "fileSize": 0, "bitmap": 0, "completeness": "unknown", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    }));
    record_area_coverage(&database, DEVICE, Area::Files, &unknown, &window, 3)
        .expect("unknown coverage");
    assert!(
        database
            .coverage(DEVICE, SOURCE_STRESS)
            .expect("stress")
            .is_none(),
        "unknown stress completeness must not cover the requested window"
    );
}

#[test]
fn basic_sleep_status_separates_empty_success_from_unsupported_and_failed_reads() {
    let window = FetchWindow::new(
        chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
        chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
        2_000,
    )
    .expect("window");
    let update = |value: serde_json::Value| {
        basic_sleep_status(&AreaOutcome::Ok(value), &window, 1_700_200_000)
    };

    let no_periods = update(serde_json::json!({
        "records": [],
        "periods": [],
        "recordsTruncated": false
    }));
    assert_eq!(no_periods.state, SourceState::Empty);
    assert!(no_periods.state.is_success());
    assert_eq!(no_periods.origin.as_deref(), Some("07/0D"));
    assert_eq!(no_periods.window_since, Some(1_700_000_000));

    // The Fit 4's daytime codes are not sleep; a successful read of them is still empty.
    let daytime = update(serde_json::json!({
        "records": [],
        "periods": [{ "typeCode": 1, "isSleep": false }],
        "recordsTruncated": false
    }));
    assert_eq!(daytime.state, SourceState::Empty);

    let sleep = update(serde_json::json!({
        "records": [],
        "periods": [{ "typeCode": 6, "isSleep": true }],
        "recordsTruncated": false
    }));
    assert_eq!(sleep.state, SourceState::Ok);
    assert_eq!(sleep.origin.as_deref(), Some("07/0D"));

    let truncated = update(serde_json::json!({
        "records": [],
        "periods": [],
        "recordsTruncated": true
    }));
    assert_eq!(truncated.state, SourceState::Failed);
    assert!(!truncated.state.is_success());

    let unreachable = basic_sleep_status(
        &AreaOutcome::Skipped(huabridge_session::fetch::UNREACHABLE_AREA_SKIP.to_owned()),
        &window,
        1,
    );
    assert_eq!(unreachable.state, SourceState::NotSynced);
    let unsupported = basic_sleep_status(
        &AreaOutcome::Skipped("This watch does not advertise service 0x07.".to_owned()),
        &window,
        1,
    );
    assert_eq!(unsupported.state, SourceState::Unsupported);
    let failed = basic_sleep_status(
        &AreaOutcome::Error("the watch closed the connection".to_owned()),
        &window,
        1,
    );
    assert_eq!(failed.state, SourceState::Failed);
}

#[test]
fn files_source_status_keeps_empty_unrecognized_and_failed_apart() {
    let window = FetchWindow::new(
        chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("since"),
        chrono::DateTime::from_timestamp(1_700_100_000, 0).expect("until"),
        2_000,
    )
    .expect("window");
    let files = |value: serde_json::Value| {
        source_status_updates(Area::Files, &AreaOutcome::Ok(value), &window, 1_700_200_000)
    };

    // A parsed dictionary with no records and a recognised-but-empty stress entry list are
    // successful reads, not failures and not zero values.
    let empty = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "version": 3, "fileSize": 48, "bitmap": 0, "completeness": "complete", "entries": [] },
        "workoutFiles": []
    }));
    assert_eq!(empty[0].0, SOURCE_FILES_SLEEP);
    assert_eq!(empty[0].1.state, SourceState::Empty);
    assert_eq!(empty[0].1.origin.as_deref(), Some("TruSleep dictionary"));
    assert_eq!(empty[1].0, SOURCE_STRESS);
    assert_eq!(empty[1].1.state, SourceState::Empty);
    assert_eq!(empty[1].1.origin.as_deref(), Some("rrisqi_data.bin"));

    // Records that overlap the requested window are the only nonempty success.
    let in_window = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [
            { "start": 1_700_010_000, "end": 1_700_030_000 }
        ] },
        "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    }));
    assert_eq!(in_window[0].1.state, SourceState::Ok);
    assert_eq!(in_window[1].1.state, SourceState::Ok);

    // The Fit 4 dictionary can hold only older nights. That is not a read of this window and
    // must stay distinct from an empty answer.
    let stale = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [
            { "start": 1_600_000_000, "end": 1_600_028_800 }
        ] },
        "stress": { "version": 3, "fileSize": 114, "bitmap": 0, "completeness": "complete", "entries": [
            { "start": 1_600_000_000, "end": 1_600_003_600 }
        ] },
        "workoutFiles": []
    }));
    assert_eq!(stale[0].1.state, SourceState::Stale);
    assert!(!stale[0].1.state.is_success());
    assert_eq!(
        stale[0].1.detail.as_deref(),
        Some("The watch returned only detailed sleep records older than this window.")
    );
    assert_eq!(stale[1].1.state, SourceState::Stale);
    assert!(!stale[1].1.state.is_success());

    // The reference fixture's `fileSize: 0` means the header did not carry a usable size.
    // It is unknown, not complete; the entries stay in the store but the source earns no
    // successful status or coverage from it.
    let fixture_shape = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "version": 3, "fileSize": 0, "bitmap": 0, "completeness": "unknown", "entries": [
            { "start": 1_600_000_000, "end": 1_600_003_600 }
        ] },
        "workoutFiles": []
    }));
    assert_eq!(fixture_shape[1].1.state, SourceState::Failed);
    assert!(
        fixture_shape[1]
            .1
            .detail
            .as_deref()
            .is_some_and(|detail| detail.contains("prove it is complete"))
    );

    // A version-3 file whose header announces a trailing fragment is a partial series, even
    // when one complete entry parsed. It must not be reported as a complete stress read.
    let partial_stress = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "version": 3, "fileSize": 124, "bitmap": 0, "completeness": "incomplete", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    }));
    assert_eq!(partial_stress[1].1.state, SourceState::Failed);
    assert!(!partial_stress[1].1.state.is_success());

    // The Fit 4's version 3584 is a file-format gap, not an empty stress window.
    let unrecognized = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "version": 3584, "fileSize": 48, "bitmap": 0, "note": "only version 3 is parsed" },
        "workoutFiles": []
    }));
    assert_eq!(unrecognized[1].1.state, SourceState::Unrecognized);
    assert!(!unrecognized[1].1.state.is_success());
    assert_eq!(
        unrecognized[1].1.detail.as_deref(),
        Some("only version 3 is parsed")
    );

    // An explicit NoData dictionary answer followed by a successful but empty legacy read is a
    // proven-empty window, named by the legacy origin.
    let legacy = files(serde_json::json!({
        "sleep": { "error": "The watch reported an empty file." },
        "sleepLegacy": { "source": "sleep_state.bin", "periods": [], "files": ["sleep_state.bin"] },
        "stress": { "completeness": "complete", "entries": [] },
        "workoutFiles": []
    }));
    assert_eq!(legacy[0].1.state, SourceState::Empty);
    assert_eq!(legacy[0].1.origin.as_deref(), Some("sleep_state.bin"));
    assert_eq!(legacy[1].1.origin.as_deref(), Some("RRI files"));

    // A legacy merge with readable entries but a truncated/invalid file is not complete, and
    // one unsupported file keeps the source unrecognized despite the readable entries.
    let legacy_incomplete = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "completeness": "incomplete", "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    }));
    assert_eq!(legacy_incomplete[1].1.state, SourceState::Failed);
    assert!(!legacy_incomplete[1].1.state.is_success());
    let legacy_unrecognized = files(serde_json::json!({
        "sleep": { "source": "sequence_data", "sleeps": [] },
        "stress": { "completeness": "complete", "unrecognized": true, "entries": [
            { "start": 1_700_010_000, "end": 1_700_012_000 }
        ] },
        "workoutFiles": []
    }));
    assert_eq!(legacy_unrecognized[1].1.state, SourceState::Unrecognized);
    assert!(!legacy_unrecognized[1].1.state.is_success());

    // A dictionary rejection followed by an unreadable legacy fallback is a failure, not empty:
    // the primary source said no data, but the fallback could not complete the answer.
    let failed_legacy = files(serde_json::json!({
        "sleep": { "error": "The watch rejected 2C/01 (0x00023281)." },
        "sleepLegacy": { "error": "0A/05 packet number mismatch" },
        "stress": { "error": "2C/01 failed" },
        "workoutFiles": []
    }));
    assert_eq!(failed_legacy[0].1.state, SourceState::Failed);
    assert_eq!(failed_legacy[1].1.state, SourceState::Failed);

    // A malformed sequence document is a format gap; a capability skip is unsupported.
    let malformed = files(serde_json::json!({
        "sleep": { "error": "Malformed Huawei data: sequence file is shorter than its header" },
        "stress": { "skipped": "20/09 auto stress is not advertised" },
        "workoutFiles": []
    }));
    assert_eq!(malformed[0].1.state, SourceState::Unrecognized);
    assert_eq!(malformed[1].1.state, SourceState::Unsupported);

    // The whole Files area was not read: both sources are not synced, not failures.
    let skipped = source_status_updates(
        Area::Files,
        &AreaOutcome::Skipped(huabridge_session::fetch::UNREACHABLE_AREA_SKIP.to_owned()),
        &window,
        1,
    );
    assert!(
        skipped
            .iter()
            .all(|(_, update)| update.state == SourceState::NotSynced)
    );

    // A later failed area never claims success for either source.
    let interrupted = source_status_updates(
        Area::Files,
        &AreaOutcome::Error("the connection was cut during the stress file".to_owned()),
        &window,
        1,
    );
    assert!(
        interrupted
            .iter()
            .all(|(_, update)| update.state == SourceState::Failed && !update.state.is_success())
    );
}

#[test]
fn a_wider_since_days_keeps_the_full_window_until_it_is_covered() {
    let database = Database::open_in_memory().expect("database");
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let narrow = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("narrow window");
    let wide = FetchWindow::new(
        now - chrono::Duration::days(30),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("wide window");
    database
        .record_coverage(
            DEVICE,
            SOURCE_ACTIVITY,
            narrow.since.timestamp(),
            narrow.until.timestamp(),
            0,
        )
        .expect("7-day coverage");
    database
        .connection()
        .execute(
            &format!(
                "INSERT INTO activity_minutes (device_address, ts, steps) \
                 VALUES ('{DEVICE}', {}, 1)",
                (now - chrono::Duration::hours(1)).timestamp()
            ),
            [],
        )
        .expect("recent activity");
    let plan = incremental_plan(&database, DEVICE, &wide, false).expect("plan");
    assert!(
        plan.windows.iter().all(|(area, _)| *area != Area::Activity),
        "a 30-day request must backfill even though recent rows exist"
    );

    database
        .record_coverage(
            DEVICE,
            SOURCE_ACTIVITY,
            wide.since.timestamp(),
            wide.until.timestamp(),
            0,
        )
        .expect("30-day backfill");
    let plan = incremental_plan(&database, DEVICE, &wide, false).expect("plan");
    assert!(
        plan.windows.iter().any(|(area, _)| *area == Area::Activity),
        "once the wide window is covered, activity narrows again"
    );
}

#[test]
fn a_proven_empty_files_source_still_narrows() {
    let database = Database::open_in_memory().expect("database");
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let base = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("base window");
    for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES] {
        database
            .record_coverage(
                DEVICE,
                source,
                base.since.timestamp(),
                base.until.timestamp(),
                0,
            )
            .expect("coverage");
    }
    let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
    let (_, window) = plan
        .windows
        .iter()
        .find(|(area, _)| *area == Area::Files)
        .expect("files window");
    assert_eq!(
        window.since,
        base.until - SLEEP_WINDOW_OVERLAP,
        "a successful empty Files read still narrows from its covered end"
    );
}

#[test]
fn a_full_resync_plan_has_no_overrides_and_no_skip_sets() {
    let database = Database::open_in_memory().expect("database");
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let base = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("base window");
    let plan = incremental_plan(&database, "AA:BB:CC:DD:EE:FF", &base, true).expect("full plan");
    assert!(plan.windows.is_empty());
    assert!(plan.skip_details.is_empty());
    assert!(plan.skip_trajectories.is_empty());
}

#[test]
fn a_missing_trajectory_widens_the_files_window_to_its_workout() {
    let database = Database::open_in_memory().expect("database");
    let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("now");
    let base = FetchWindow::new(
        now - chrono::Duration::days(7),
        now + chrono::Duration::hours(1),
        2_000,
    )
    .expect("base window");
    let workout_start = (now - chrono::Duration::days(4)).timestamp();
    let night_end = (now - chrono::Duration::hours(1)).timestamp();
    database
        .connection()
        .execute(
            &format!(
                "INSERT INTO truesleep_nights
                     (device_address, start_ts, end_ts, summary_json, captured_at)
                 VALUES ('AA:BB:CC:DD:EE:FF', {}, {night_end}, '{{}}', 0)",
                night_end - 8 * 3_600
            ),
            [],
        )
        .expect("recent sleep");
    database
        .connection()
        .execute(
            &format!(
                "INSERT INTO workouts
                     (device_address, workout_number, start_ts, detail_json,
                      has_trajectory_file, trajectory_complete)
                 VALUES ('AA:BB:CC:DD:EE:FF', 1, {workout_start}, '{{}}', 1, 0)"
            ),
            [],
        )
        .expect("pending trajectory");
    for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS, SOURCE_TRAJECTORIES] {
        database
            .record_coverage(
                DEVICE,
                source,
                base.since.timestamp(),
                base.until.timestamp(),
                0,
            )
            .expect("coverage");
    }
    let plan = incremental_plan(&database, DEVICE, &base, false).expect("plan");
    let (_, window) = plan
        .windows
        .iter()
        .find(|(area, _)| *area == Area::Files)
        .expect("files window");
    assert_eq!(
        window.since,
        chrono::DateTime::from_timestamp(workout_start, 0).expect("start"),
        "a missing route must keep the files window open to its workout"
    );
    assert!(
        plan.skip_details.is_empty(),
        "a workout without the detail marker is read again"
    );
}

#[test]
fn the_checkpoint_timing_line_keeps_values_and_addresses_out() {
    let line = checkpoint_timing_line(Area::Sleep, Duration::from_millis(12));
    assert_eq!(line, "sync timing checkpoint area=sleep persist_ms=12.0");
    assert!(!line.contains("AA:BB"));
}
