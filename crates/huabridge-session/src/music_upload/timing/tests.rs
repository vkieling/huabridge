use super::super::UploadOptions;
use super::*;

#[test]
fn the_metadata_wait_is_bounded_and_tests_can_shorten_it() {
    let short = Duration::from_millis(150);
    let options = UploadOptions::new().with_metadata_wait(Some(short));
    assert_eq!(effective_metadata_wait(options.metadata_wait), short);
    // Zero disables the wait, which is how a test proves only the recorded events.
    assert_eq!(
        effective_metadata_wait(Some(Duration::ZERO)),
        Duration::ZERO
    );
    // A mistyped value cannot hold the link open for minutes.
    assert_eq!(
        effective_metadata_wait(Some(Duration::from_secs(600))),
        MAX_UPLOAD_METADATA_WAIT
    );
    assert_eq!(MAX_UPLOAD_METADATA_WAIT, Duration::from_secs(30));
}

#[test]
fn the_metadata_wait_is_skipped_when_the_watch_already_asked_during_transfer() {
    let configured = Duration::from_secs(3);
    assert_eq!(
        metadata_wait_after_completion(true, configured),
        Duration::ZERO,
        "nothing is left to wait for"
    );
    assert_eq!(
        metadata_wait_after_completion(false, configured),
        configured
    );
    assert_eq!(
        metadata_wait_after_completion(false, Duration::ZERO),
        Duration::ZERO
    );
}

#[test]
fn the_metadata_wait_switch_reads_milliseconds_and_keeps_the_default_on_bad_values() {
    assert_eq!(parse_wait_ms(None), None);
    assert_eq!(parse_wait_ms(Some("")), None);
    assert_eq!(parse_wait_ms(Some("0")), None);
    assert_eq!(parse_wait_ms(Some("abc")), None);
    assert_eq!(parse_wait_ms(Some("-5")), None);
    assert_eq!(
        parse_wait_ms(Some("10000")),
        Some(Duration::from_secs(10)),
        "the old ten-second wait is still reachable for an A/B"
    );
    assert_eq!(
        effective_metadata_wait(Some(Duration::from_millis(600_000))),
        MAX_UPLOAD_METADATA_WAIT
    );
}

#[test]
fn batching_is_on_by_default_and_only_a_literal_zero_turns_it_off() {
    assert!(effective_batch(None));
    assert!(effective_batch(Some(true)));
    assert!(!effective_batch(Some(false)));
}

#[test]
fn the_overall_deadline_scales_with_the_file_and_covers_the_live_measurement() {
    let base = overall_upload_timeout(0);
    assert_eq!(base, UPLOAD_TIMEOUT_BASE);

    // Monotonic: a larger file never gets a shorter deadline.
    let mut previous = Duration::ZERO;
    for size in [0_u64, 1, 1_000, 880_266, 3 * 1024 * 1024, 128 * 1024 * 1024] {
        let timeout = overall_upload_timeout(size);
        assert!(
            timeout >= previous,
            "{size} bytes must not shrink the deadline"
        );
        previous = timeout;
    }

    // The 2026-11-23 live run uploaded 880,266 bytes in 48.2 s, well inside the scaled budget.
    let live = overall_upload_timeout(880_266);
    assert!(live > Duration::from_secs(48));
    // 20 KiB/s is the assumed floor: one second per 20 KiB above the base.
    assert_eq!(
        overall_upload_timeout(20 * 1024),
        UPLOAD_TIMEOUT_BASE + Duration::from_secs(1)
    );
    // A size that needs a fractional second rounds up rather than truncating.
    assert_eq!(
        overall_upload_timeout(20 * 1024 + 1),
        UPLOAD_TIMEOUT_BASE + Duration::from_secs(2)
    );
    // A file the desktop could hand over without its old cap keeps a generous bound.
    assert!(overall_upload_timeout(128 * 1024 * 1024) > Duration::from_secs(6_000));
}

#[test]
fn the_diagnostic_stall_is_off_by_default_and_capped() {
    assert_eq!(parse_stall_ms(None), None);
    assert_eq!(parse_stall_ms(Some("")), None);
    assert_eq!(parse_stall_ms(Some("0")), None);
    assert_eq!(parse_stall_ms(Some("abc")), None);
    assert_eq!(parse_stall_ms(Some("-5")), None);
    assert_eq!(parse_stall_ms(Some("10000")), Some(Duration::from_secs(10)));
    // A typo, or a deliberate huge value, never idles for minutes.
    assert_eq!(parse_stall_ms(Some("600000")), Some(MAX_UPLOAD_STALL));
    assert_eq!(
        effective_stall(Some(Duration::from_secs(600))),
        MAX_UPLOAD_STALL
    );
    assert_eq!(effective_stall(Some(Duration::ZERO)), Duration::ZERO);
}

#[test]
fn the_upload_timing_switch_is_the_literal_one_only() {
    use huabridge_transport::swift_helper::protocol::timing_requested;
    assert!(timing_requested(Some("1")));
    assert!(timing_requested(Some(" 1 ")));
    assert!(!timing_requested(None));
    assert!(!timing_requested(Some("")));
    assert!(!timing_requested(Some("0")));
    assert!(!timing_requested(Some("true")));
    assert!(!timing_requested(Some("2")));
}

/// The summary's buckets add up to the measured phase, and the residual is explicit.
#[test]
fn the_upload_timing_summary_accounts_for_sends_gaps_and_the_final_wait() {
    let base = Instant::now();
    let ms = |value: u64| Duration::from_millis(value);
    let mut timing = UploadTiming::new(1, true);
    // Round 1: request at 0 ms, eight 10 ms sends, last completion at 80 ms.
    timing.observe_request(Some(base), 7_480, Some(935));
    let mut cursor = base;
    for _ in 0..8 {
        cursor += ms(10);
        timing.record_send(ms(10), cursor, 935);
    }
    // Round 2: request 100 ms after the last frame, ten ms of local prep, eight 20 ms sends.
    timing.observe_request(Some(base + ms(180)), 7_480, Some(935));
    cursor = base + ms(190);
    for _ in 0..8 {
        cursor += ms(20);
        timing.record_send(ms(20), cursor, 935);
    }
    // Round 3: one final partial chunk, then the watch's 28/07 150 ms later.
    timing.observe_request(Some(base + ms(450)), 5_000, Some(935));
    cursor = base + ms(460);
    timing.record_send(ms(5), cursor, 4_070);
    timing.complete(base + ms(610));

    let summary = timing.summary();
    assert!(
        summary.starts_with("upload timing conn=1 outcome=complete"),
        "{summary}"
    );
    assert!(summary.contains("rounds=3 frames=17"), "{summary}");
    assert!(summary.contains("bytes=19030"), "{summary}");
    assert!(summary.contains("chunk_send_total_ms=245.0"), "{summary}");
    assert!(summary.contains("chunk_send_max_ms=20.0"), "{summary}");
    assert!(summary.contains("gap_total_ms=200.0"), "{summary}");
    assert!(summary.contains("gap_max_ms=100.0"), "{summary}");
    assert!(summary.contains("gaps=2"), "{summary}");
    assert!(summary.contains("final_wait_ms=150.0"), "{summary}");
    assert!(summary.contains("local_residual_ms=15.0"), "{summary}");
    assert!(summary.contains("unit_size=935"), "{summary}");
    assert!(summary.contains("req_bytes_min=5000"), "{summary}");
    assert!(summary.contains("req_bytes_max=7480"), "{summary}");
    assert!(summary.contains("writes=17"), "{summary}");
    assert!(
        summary.contains(
            "metadata_ms=absent metadata_wait_budget_ms=absent metadata_waited_ms=absent"
        ),
        "{summary}"
    );
    // Privacy: the summary has only durations, counts and sizes.
    assert!(!summary.contains("glass_harbour"));
    assert!(!summary.contains("AA:BB"));
}

/// The new fields distinguish a `25/09` after the completion from one answered during the
/// transfer, and record the wait budget that was armed and the wait actually taken.
#[test]
fn the_upload_timing_summary_reports_the_metadata_latency_and_the_wait() {
    let base = Instant::now();
    let ms = |value: u64| Duration::from_millis(value);

    let mut after = UploadTiming::new(1, true);
    after.observe_request(Some(base), 7_480, Some(935));
    after.record_batch(ms(10), base + ms(10), 8, 7_480);
    after.complete(base + ms(20));
    after.metadata_wait_budget(ms(3_000));
    after.metadata_waited(ms(120));
    after.metadata_request(base + ms(140));
    let summary = after.summary();
    assert!(summary.contains("frames=8"), "{summary}");
    assert!(summary.contains("writes=1"), "{summary}");
    assert!(summary.contains("metadata_ms=120.0"), "{summary}");
    assert!(
        summary.contains("metadata_wait_budget_ms=3000.0"),
        "{summary}"
    );
    assert!(summary.contains("metadata_waited_ms=120.0"), "{summary}");

    let mut before = UploadTiming::new(1, true);
    before.observe_request(Some(base), 7_480, Some(935));
    before.complete(base + ms(20));
    before.metadata_before_completion();
    before.metadata_wait_budget(Duration::ZERO);
    before.metadata_waited(Duration::ZERO);
    let summary = before.summary();
    assert!(summary.contains("metadata_ms=before"), "{summary}");
    assert!(
        summary.contains("metadata_wait_budget_ms=0.0 metadata_waited_ms=0.0"),
        "{summary}"
    );

    let mut absent = UploadTiming::new(1, true);
    absent.complete(base);
    absent.metadata_wait_budget(ms(3_000));
    absent.metadata_waited(ms(3_000));
    let summary = absent.summary();
    assert!(summary.contains("metadata_ms=absent"), "{summary}");
    assert!(
        summary.contains("metadata_wait_budget_ms=3000.0 metadata_waited_ms=3000.0"),
        "{summary}"
    );
}

#[test]
fn a_stopped_upload_still_gets_a_short_timing_summary() {
    let base = Instant::now();
    let ms = |value: u64| Duration::from_millis(value);
    let mut timing = UploadTiming::new(2, true);
    timing.observe_request(Some(base), 7_480, Some(935));
    timing.record_send(ms(10), base + ms(10), 935);
    // The drop fallback supplies the failure time, and the final wait stays `none`.
    timing.ended = Some(base + ms(120));
    let summary = timing.summary();
    assert!(summary.contains("outcome=stopped"), "{summary}");
    assert!(summary.contains("data_ms=120.0"), "{summary}");
    assert!(summary.contains("rounds=1 frames=1 bytes=935"), "{summary}");
    assert!(summary.contains("final_wait_ms=none"), "{summary}");
    assert!(summary.contains("local_residual_ms=110.0"), "{summary}");
}

#[test]
fn a_deliberately_delayed_bucket_dominates_its_summary() {
    let base = Instant::now();
    let ms = |value: u64| Duration::from_millis(value);
    let mut slow_sends = UploadTiming::new(1, true);
    slow_sends.observe_request(Some(base), 7_480, Some(935));
    let mut cursor = base;
    for _ in 0..8 {
        cursor += ms(30);
        slow_sends.record_send(ms(30), cursor, 935);
    }
    slow_sends.observe_request(Some(base + ms(245)), 7_480, Some(935));
    cursor = base + ms(245);
    for _ in 0..8 {
        cursor += ms(30);
        slow_sends.record_send(ms(30), cursor, 935);
    }
    slow_sends.complete(base + ms(490));
    let send_summary = slow_sends.summary();
    assert!(
        send_summary.contains("chunk_send_total_ms=480.0"),
        "{send_summary}"
    );
    assert!(send_summary.contains("gap_total_ms=5.0"), "{send_summary}");
    assert!(send_summary.contains("final_wait_ms=5.0"), "{send_summary}");

    let mut slow_requests = UploadTiming::new(1, true);
    slow_requests.observe_request(Some(base), 7_480, Some(935));
    cursor = base;
    for _ in 0..8 {
        cursor += ms(2);
        slow_requests.record_send(ms(2), cursor, 935);
    }
    slow_requests.observe_request(Some(base + ms(814)), 7_480, Some(935));
    cursor = base + ms(814);
    for _ in 0..8 {
        cursor += ms(2);
        slow_requests.record_send(ms(2), cursor, 935);
    }
    slow_requests.complete(base + ms(1_728));
    let request_summary = slow_requests.summary();
    assert!(
        request_summary.contains("chunk_send_total_ms=32.0"),
        "{request_summary}"
    );
    assert!(
        request_summary.contains("gap_total_ms=798.0"),
        "{request_summary}"
    );
    assert!(
        request_summary.contains("final_wait_ms=898.0"),
        "{request_summary}"
    );
}
