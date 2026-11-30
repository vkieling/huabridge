use super::super::*;
use super::support::*;

#[tokio::test(flavor = "multi_thread")]
async fn a_rejected_busy_request_does_not_switch_the_selected_watch() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    state.select_device("FF:FF:FF:00:00:01", "Another watch");
    let before = state.current_device();
    let _held = state.begin_sync().expect("first claim");
    let observer: Arc<dyn SyncObserver> = Arc::new(Recorder::new());

    let result = start_sync(
        Arc::clone(&state),
        observer,
        SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: vec!["activity".to_owned()],
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await;

    assert!(matches!(result, Err(CommandError::SyncAlreadyRunning)));
    assert_eq!(
        state.current_device(),
        before,
        "the rejected request must not change the watch the running sync reads"
    );
    state.finish_sync();
}

#[tokio::test(flavor = "multi_thread")]
async fn an_upload_claim_blocks_a_sync_before_it_touches_the_watch() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    state.select_device("FF:FF:FF:00:00:01", "Another watch");
    let before = state.current_device();
    let _upload = state.begin_upload().expect("upload claim");
    let observer: Arc<dyn SyncObserver> = Arc::new(Recorder::new());

    let result = start_sync(
        Arc::clone(&state),
        observer,
        SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: vec!["activity".to_owned()],
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await;

    assert!(matches!(result, Err(CommandError::UploadAlreadyRunning)));
    assert_eq!(
        state.current_device(),
        before,
        "the refused sync must not change the watch the upload is using"
    );
    drop(_upload);
    assert!(
        state.begin_sync().is_ok(),
        "the upload lease released the slot"
    );
    state.finish_sync();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_preflight_error_does_not_claim_the_sync_slot() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let observer: Arc<dyn SyncObserver> = Arc::new(Recorder::new());

    let result = start_sync(
        Arc::clone(&state),
        observer,
        SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: vec!["not-an-area".to_owned()],
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await;

    assert!(matches!(result, Err(CommandError::UnknownArea(_))));
    let _held = state
        .begin_sync()
        .expect("the rejected preflight kept no slot");
    state.finish_sync();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_demo_sync_still_finishes_every_area() {
    let recorder = Arc::new(Recorder::new());
    let observer: Arc<dyn SyncObserver> = recorder.clone();
    let state = Arc::new(AppState::demo().expect("demo state"));

    let run = seed_demo(Arc::clone(&state), observer)
        .await
        .expect("demo seed");

    assert!(run.ok, "every area must settle in the demo: {run:?}");
    assert_eq!(run.areas.len(), Area::ALL.len());
    for area in &run.areas {
        // The synthetic Fit 4 has no contacts service, so that area is skipped with a reason;
        // every other area must finish.
        if area.area == Area::Contacts.name() {
            assert_eq!(area.state, AreaState::Skipped, "area {area:?}");
            assert!(area.message.is_some(), "a skipped area explains itself");
        } else {
            assert_eq!(area.state, AreaState::Done, "area {area:?}");
        }
        assert!(area.records.is_some(), "area {area:?} has no record count");
    }
    assert!(
        run.areas
            .iter()
            .filter(|area| area.state == AreaState::Done)
            .count()
            > Area::ALL.len() - 2
    );
    assert!(run.records > 0);
    // The area list the dialog watched reached every area too.
    let last = recorder.last();
    assert!(last.fraction >= 1.0, "fraction {}", last.fraction);
    assert!(recorder.published() > Area::ALL.len());

    let connection = state.connection();
    let last_sync = connection.last_sync.expect("the finished run is kept");
    assert_eq!(last_sync.finished_at, run.finished_at);
    assert_eq!(last_sync.outcome, crate::dto::LastSyncOutcome::Ok);
    assert_eq!(connection.pairing, PairingStatus::Paired);
    let published = recorder.last_connection();
    assert_eq!(
        published.last_sync.as_ref().map(|last| &last.finished_at),
        Some(&run.finished_at),
        "the event carries the same last-sync evidence as the polled snapshot"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_desktop_sync_still_stores_sleep_and_routes_with_the_phase_two_flags_off() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let run = seed_demo(Arc::clone(&state), Arc::new(Recorder::new()))
        .await
        .expect("demo sync");
    assert!(run.ok);

    let cache = state
        .cache(huabridge_sim::transport::SIM_ADDRESS)
        .expect("cache");
    let files = cache
        .read("files")
        .expect("files cache")
        .expect("the files area was cached");
    assert!(
        files["sleep"]["sleeps"]
            .as_array()
            .is_some_and(|sleeps| !sleeps.is_empty()),
        "the dictionary sleep still populates the cache: {files}"
    );
    assert!(
        cache
            .read("sleep")
            .expect("sleep cache")
            .is_some_and(|sleep| sleep["records"]
                .as_array()
                .is_some_and(|records| !records.is_empty())),
        "the 07/0D sleep document still populates"
    );
    assert!(
        stored_rows(&state, "track_points") > 0,
        "the decoded GPS routes are still stored"
    );
    assert_eq!(
        stored_rows(
            &state,
            "raw_files WHERE name LIKE '%_pdr.bin' OR name = 'ecg_analysis_data.bin'"
        ),
        0,
        "the desktop does not store the PDR or ECG payload"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cancelled_sync_keeps_the_areas_stored_before_it_and_a_rerun_does_not_duplicate() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let observer: Arc<dyn SyncObserver> = Arc::new(CancelAfterAreas::new(Arc::clone(&state), 3));
    let request = |areas: Vec<&str>| SyncRequest {
        device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
        areas: areas.into_iter().map(str::to_owned).collect(),
        since_days: 7,
        full_resync: false,
    };

    let cancelled = start_sync(
        Arc::clone(&state),
        observer,
        request(vec!["device", "activity", "sleep", "workouts"]),
        SyncTrigger::Manual,
    )
    .await
    .expect("cancelled sync returns its partial run");

    assert!(!cancelled.ok, "a cancelled run is never ok");
    assert_eq!(
        cancelled.note.as_deref(),
        Some(crate::dto::CANCELLED_SYNC_NOTE)
    );
    // The first three areas finished before the cancel and their checkpoints stored them.
    assert!(
        stored_rows(&state, "activity_minutes") > 0,
        "activity was checkpointed before the cancel"
    );
    assert!(
        stored_rows(&state, "sleep_periods") > 0,
        "sleep was checkpointed before the cancel"
    );
    assert_eq!(
        stored_rows(
            &state,
            "sync_runs WHERE area = 'activity' AND finished_at IS NOT NULL"
        ),
        1,
        "the checkpoint wrote exactly one activity row"
    );
    let activity_rows = stored_rows(&state, "activity_minutes");
    let sleep_rows = stored_rows(&state, "sleep_periods");

    // A complete rerun upserts the same days instead of appending them.
    let _ = start_sync(
        Arc::clone(&state),
        Arc::new(Recorder::new()),
        request(vec!["device", "activity", "sleep", "workouts"]),
        SyncTrigger::Manual,
    )
    .await
    .expect("rerun");
    assert_eq!(
        stored_rows(&state, "activity_minutes"),
        activity_rows,
        "a rerun must not duplicate activity minutes"
    );
    assert_eq!(
        stored_rows(&state, "sleep_periods"),
        sleep_rows,
        "a rerun must not duplicate sleep periods"
    );
    assert_eq!(
        stored_rows(
            &state,
            "sync_runs WHERE area = 'activity' AND finished_at IS NOT NULL"
        ),
        2,
        "each run records its own history row once"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_sync_requests_narrower_windows_and_keeps_the_same_history() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    // A complete first read of every area populates the durable history.
    let _first = seed_demo(Arc::clone(&state), Arc::new(Recorder::new()))
        .await
        .expect("first sync");
    let activity_before = demo_commands(&state, "activity", 0x07, 0x0b);
    let sleep_before = demo_commands(&state, "sleep", 0x07, 0x0d);
    let workout_samples_before = demo_commands(&state, "workouts", 0x17, 0x0a);
    let file_inits_before = demo_commands(&state, "files", 0x2c, 0x01);
    assert!(activity_before > 0 && sleep_before > 0);
    assert!(
        workout_samples_before > 0,
        "the first sync reads workout samples"
    );
    {
        let database = state.database().expect("demo database");
        let guard = lock(&database);
        for source in [SOURCE_ACTIVITY, SOURCE_SLEEP_BASIC, SOURCE_TRAJECTORIES] {
            assert!(
                guard
                    .coverage(huabridge_sim::transport::SIM_ADDRESS, source)
                    .expect("coverage")
                    .is_some(),
                "the first sync must record {source} coverage"
            );
        }
        // The simulator's dictionary contains only stale nights and its stress file is an
        // unsupported version. Both are stored, but neither proves this window.
        for source in [SOURCE_FILES_SLEEP, SOURCE_STRESS] {
            assert!(
                guard
                    .coverage(huabridge_sim::transport::SIM_ADDRESS, source)
                    .expect("coverage")
                    .is_none(),
                "stale or unsupported {source} data is not durable coverage"
            );
        }
    }

    let history: Vec<(&str, i64)> = [
        "activity_minutes",
        "sleep_periods",
        "workouts",
        "workout_samples",
        "track_points",
        "truesleep_nights",
        "stress_intervals",
    ]
    .into_iter()
    .map(|table| (table, stored_rows(&state, table)))
    .collect();

    let second = start_sync(
        Arc::clone(&state),
        Arc::new(Recorder::new()),
        SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: ["activity", "sleep", "workouts", "files"]
                .into_iter()
                .map(str::to_owned)
                .collect(),
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("second sync");
    assert!(second.ok);

    assert!(
        demo_commands(&state, "activity", 0x07, 0x0b) < activity_before,
        "the second activity read must be narrower"
    );
    assert!(
        demo_commands(&state, "sleep", 0x07, 0x0d) < sleep_before,
        "the second sleep read must be narrower"
    );
    assert_eq!(
        demo_commands(&state, "workouts", 0x17, 0x0a),
        0,
        "stored-complete workouts must not fetch sample pages again"
    );
    assert!(
        demo_commands(&state, "files", 0x2c, 0x01) < file_inits_before,
        "stored trajectories must not be downloaded again"
    );
    for (table, rows) in history {
        assert_eq!(
            stored_rows(&state, table),
            rows,
            "the second, narrower sync changed {table}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_resync_ignores_the_incremental_starts_and_workout_markers() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let _first = seed_demo(Arc::clone(&state), Arc::new(Recorder::new()))
        .await
        .expect("first sync");
    let incremental = start_sync(
        Arc::clone(&state),
        Arc::new(Recorder::new()),
        SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: vec![
                "activity".to_owned(),
                "workouts".to_owned(),
                "files".to_owned(),
            ],
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("incremental sync");
    assert!(incremental.ok);
    let narrow_activity = demo_commands(&state, "activity", 0x07, 0x0b);
    let narrow_workout_samples = demo_commands(&state, "workouts", 0x17, 0x0a);
    assert_eq!(
        narrow_workout_samples, 0,
        "an incremental sync skips stored-complete workout details"
    );
    let narrow_file_inits = demo_commands(&state, "files", 0x2c, 0x01);

    let full = start_sync(
        Arc::clone(&state),
        Arc::new(Recorder::new()),
        SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: vec![
                "activity".to_owned(),
                "workouts".to_owned(),
                "files".to_owned(),
            ],
            since_days: 7,
            full_resync: true,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("full resync");
    assert!(full.ok);
    assert!(
        demo_commands(&state, "activity", 0x07, 0x0b) > narrow_activity,
        "a full resync reads the whole activity window"
    );
    assert!(
        demo_commands(&state, "workouts", 0x17, 0x0a) > 0,
        "a full resync re-reads workout samples"
    );
    assert!(
        demo_commands(&state, "files", 0x2c, 0x01) > narrow_file_inits,
        "a full resync re-downloads the stored trajectories"
    );
}
