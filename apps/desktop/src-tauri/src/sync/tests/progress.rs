use super::super::*;
use super::support::*;

#[test]
fn record_messages_land_on_the_running_area_and_are_throttled() {
    // An hour between publications: the second message cannot pass the throttle in this test.
    let (mut sink, recorder) = sink(Duration::from_secs(3_600));

    sink.event(FetchEvent::AreaStarted(Area::Activity));
    let after_start = recorder.published();
    assert_eq!(after_start, 1, "the area change is always published");
    assert_eq!(
        area(&recorder.last(), Area::Activity).state,
        AreaState::Running
    );
    assert_eq!(area(&recorder.last(), Area::Activity).message, None);

    sink.event(FetchEvent::Message("step record 1/321".to_owned()));
    assert_eq!(recorder.published(), after_start + 1);
    let first = recorder.last();
    assert_eq!(
        area(&first, Area::Activity).message.as_deref(),
        Some("step record 1/321")
    );
    assert_eq!(first.stage, "step record 1/321");

    sink.event(FetchEvent::Message("step record 2/321".to_owned()));
    assert_eq!(
        recorder.published(),
        after_start + 1,
        "the second record inside the window is not published"
    );
    assert_eq!(
        area(&recorder.last(), Area::Activity).message.as_deref(),
        Some("step record 1/321"),
        "the published snapshot still holds the last allowed line"
    );
    // The sink itself moved on, so the next allowed snapshot shows record 2.
    assert_eq!(
        sink.areas
            .lock()
            .expect("areas")
            .iter()
            .find(|entry| entry.area == Area::Activity.name())
            .and_then(|entry| entry.message.as_deref()),
        Some("step record 2/321")
    );
    assert_eq!(recorder.traces(), 3, "the trace ring still sees every line");
}

#[test]
fn a_reconnect_message_bypasses_the_throttle() {
    let (mut sink, recorder) = sink(Duration::from_secs(3_600));
    sink.event(FetchEvent::AreaStarted(Area::Activity));
    sink.event(FetchEvent::Message("step record 1/9".to_owned()));
    let before = recorder.published();

    sink.event(FetchEvent::Message(
        "connection ended after 12 items (budget); reconnecting to resume".to_owned(),
    ));

    assert_eq!(
        recorder.published(),
        before + 1,
        "a reconnect notice is published even inside the window"
    );
    assert_eq!(
        area(&recorder.last(), Area::Activity).message.as_deref(),
        Some("connection ended after 12 items (budget); reconnecting to resume")
    );
}

#[test]
fn a_finished_area_keeps_its_last_line_only_when_it_failed() {
    let (mut sink, recorder) = sink(Duration::from_secs(3_600));

    sink.event(FetchEvent::AreaStarted(Area::Files));
    sink.event(FetchEvent::Message("file GPS_2026_11_21.fit".to_owned()));
    let before = recorder.published();
    sink.event(FetchEvent::AreaFinished {
        area: Area::Files,
        status: AreaStatus::Error,
    });
    assert_eq!(
        recorder.published(),
        before + 1,
        "the area change is published despite the throttle"
    );
    let failed = recorder.last();
    assert_eq!(area(&failed, Area::Files).state, AreaState::Failed);
    assert_eq!(
        area(&failed, Area::Files).message.as_deref(),
        Some("file GPS_2026_11_21.fit"),
        "a failed area keeps its last line as the reason"
    );

    sink.event(FetchEvent::AreaStarted(Area::Sleep));
    sink.event(FetchEvent::Message("sleep record 1/2".to_owned()));
    sink.event(FetchEvent::AreaFinished {
        area: Area::Sleep,
        status: AreaStatus::Ok,
    });
    let done = recorder.last();
    assert_eq!(area(&done, Area::Sleep).state, AreaState::Done);
    assert_eq!(
        area(&done, Area::Sleep).message,
        None,
        "a finished area drops its progress line"
    );
}

#[test]
fn an_unsupported_music_area_is_skipped_without_failing_the_run() {
    let (state, records, message) =
        outcome_summary(&AreaOutcome::Skipped("service 0x25/0x10".to_owned()));
    assert_eq!(state, AreaState::Skipped);
    assert_eq!(records, 0);
    assert_eq!(message.as_deref(), Some("service 0x25/0x10"));

    let areas = vec![
        AreaProgress {
            area: Area::Device.name().to_owned(),
            label: "Device".to_owned(),
            state: AreaState::Done,
            records: Some(1),
            message: None,
        },
        AreaProgress {
            area: Area::Music.name().to_owned(),
            label: "Music".to_owned(),
            state,
            records: Some(records),
            message,
        },
    ];

    assert!(
        run_is_ok(false, false, &areas),
        "a skipped music area is not a failure"
    );
    assert!(
        !run_is_ok(false, true, &areas),
        "a rejected store still fails the run"
    );
    assert!(
        !run_is_ok(true, false, &areas),
        "a cancelled run never succeeds, even when every listed area settled"
    );
}

#[test]
fn a_completed_read_ends_idle_but_a_dead_session_ends_failed() {
    assert_eq!(
        finished_phase(true, 4, 0, false, false, false),
        (
            ConnectionPhase::Disconnected,
            "Sync finished; the link is closed"
        )
    );
    // Some areas answered: a partial read, not a dead link.
    assert_eq!(
        finished_phase(false, 3, 1, false, false, false),
        (
            ConnectionPhase::Disconnected,
            "Sync finished with failed areas; the link is closed"
        )
    );
    // No area answered: the session or transport failed.
    assert_eq!(
        finished_phase(false, 0, 2, false, false, false),
        (ConnectionPhase::Failed, "Sync failed; no area answered")
    );
    // The typed stop says what the shell can tell the user.
    assert_eq!(
        finished_phase(false, 0, 1, false, false, true),
        (
            ConnectionPhase::Failed,
            "The watch did not accept a connection; the link is closed"
        )
    );
    assert_eq!(
        finished_phase(false, 0, 1, true, false, false),
        (
            ConnectionPhase::Disconnected,
            "Sync cancelled; the link is closed"
        )
    );
    assert_eq!(
        finished_phase(false, 2, 0, false, true, false),
        (
            ConnectionPhase::Disconnected,
            "Sync finished; the store rejected the read"
        )
    );
}

#[test]
fn a_cancelled_run_skips_the_areas_it_never_started() {
    let mut areas = vec![
        progress_for(AreaState::Done, None),
        progress_for(AreaState::Running, Some("step record 4/20")),
        progress_for(AreaState::Pending, None),
        progress_for(AreaState::Failed, None),
        progress_for(AreaState::Skipped, Some("service 0x03")),
    ];
    mark_cancelled_areas(&mut areas);

    assert_eq!(
        areas[0].state,
        AreaState::Done,
        "a read area is not a failure"
    );
    assert_eq!(areas[1].state, AreaState::Skipped);
    assert_eq!(areas[1].message.as_deref(), Some(CANCELLED_READING_AREA));
    assert_eq!(areas[2].state, AreaState::Skipped);
    assert_eq!(areas[2].message.as_deref(), Some(CANCELLED_AREA_SKIP));
    // The 10:05 live bug: a failed area kept an empty message.
    assert_eq!(areas[3].state, AreaState::Failed);
    assert_eq!(
        areas[3].message.as_deref(),
        Some("Cancelled before this area reported a reason.")
    );
    assert_eq!(
        areas[4].state,
        AreaState::Skipped,
        "a gate skip stays a skip"
    );
    assert_eq!(areas[4].message.as_deref(), Some("service 0x03"));
    assert!(
        areas
            .iter()
            .all(|area| area.state != AreaState::Running && area.state != AreaState::Pending),
        "no area is still marked as running after the cancel"
    );
}

#[test]
fn the_persist_timing_line_keeps_addresses_and_health_values_out() {
    let line = persist_timing_line(
        true,
        7,
        5,
        Duration::from_millis(12),
        Duration::from_millis(3),
        Duration::from_millis(4_200),
    );
    assert_eq!(
        line,
        "sync timing persist outcome=ok records=7 areas=5 store_ms=12.0 rows_ms=3.0 fetch_ms=4200.0"
    );
    // The line is built from counts and durations only: no address and no message text.
    assert!(!line.contains("AA:BB"));
    assert!(!line.contains("timed out"));
    assert!(
        persist_timing_line(false, 0, 0, Duration::ZERO, Duration::ZERO, Duration::ZERO)
            .contains("outcome=error")
    );
}

#[test]
fn the_throttle_allows_one_event_per_window() {
    let start = Instant::now();
    let mut throttle = ProgressThrottle::new(PROGRESS_THROTTLE);

    assert!(throttle.allow(start), "the first message always goes out");
    assert!(!throttle.allow(start + Duration::from_millis(99)));
    assert!(throttle.allow(start + Duration::from_millis(100)));
    assert!(!throttle.allow(start + Duration::from_millis(150)));
    assert!(throttle.allow(start + Duration::from_millis(200)));
}
