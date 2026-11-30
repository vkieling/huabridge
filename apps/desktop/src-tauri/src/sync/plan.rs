//! Incremental windows and the per-source coverage rules.

use super::*;

pub(super) fn window_for(
    demo_now: Option<chrono::DateTime<Utc>>,
    started: chrono::DateTime<Utc>,
    since_days: u32,
) -> CommandResult<FetchWindow> {
    let days = i64::from(if since_days == 0 { 7 } else { since_days });
    let now = demo_now.unwrap_or(started);
    let since = now - chrono::Duration::days(days);
    let until = now + chrono::Duration::hours(1);
    FetchWindow::new(since, until, 2_000).map_err(|error| CommandError::Session(error.to_string()))
}

/// Safety overlap for the per-minute activity window.
///
/// The watch backfills the current hour while it is still being recorded, and a minute that was
/// read just before the previous sync finished can be completed afterwards. Three hours covers the
/// hourly flush plus the overlap of one `07/0B` container without asking for days again.
pub(super) const ACTIVITY_WINDOW_OVERLAP: chrono::Duration = chrono::Duration::hours(3);

/// Safety overlap for sleep (both `07/0D` and the Files dictionary), stress and the Files window.
///
/// A night spans midnight and is finalised in the morning after the last sleep sample; the
/// sleep/stress file read therefore starts at the newest sleep timestamp. 36 hours always covers
/// the last complete night plus the
/// night in progress, so a record read near midnight is not frozen in its partial form.
pub(super) const SLEEP_WINDOW_OVERLAP: chrono::Duration = chrono::Duration::hours(36);

/// The per-area starts and workout skip sets one desktop sync uses.
#[derive(Debug, Default)]
pub(super) struct IncrementalPlan {
    /// Areas whose start is later than the run's shared `since`.
    pub(super) windows: Vec<(Area, FetchWindow)>,
    /// Workouts whose detail this run need not read again.
    pub(super) skip_details: Vec<i64>,
    /// Workouts whose trajectory files this run need not read again.
    pub(super) skip_trajectories: Vec<i64>,
}

impl IncrementalPlan {
    /// Adds its windows and skip sets to a fresh [`FetchOptions`].
    pub(super) fn apply(self, mut options: FetchOptions) -> FetchOptions {
        for (area, window) in self.windows {
            options = options.with_area_window(area, window);
        }
        options
            .with_skip_workout_details(self.skip_details)
            .with_skip_workout_trajectories(self.skip_trajectories)
    }
}

/// Builds the desktop's per-area windows from durable history.
///
/// `full_resync` (the Sync menu's recovery action) returns an empty plan: every area reads the full
/// `base` window and every detail/trajectory is fetched again.
///
/// Narrowing needs durable proof that the requested window's older part was already stored: the
/// source's continuous coverage must start at or before `base.since`. Without that proof — a first
/// sync, a database migrated from an older build, a wider `since_days` than any previous run, or a
/// source whose last read failed or is still partial — the area reads the full window. A source
/// with a successful but empty/unsupported read has coverage, so it narrows from that run's end;
/// coverage is recorded per source, so basic sleep, the Files sleep document, stress and the
/// trajectories never advance one another's start.
///
/// Areas without a durable source (device, alarms, watchfaces, apps, music, contacts, capabilities)
/// keep the shared window; P2P does too because its dictionary query has no documented per-record
/// start other than this window, and the desktop does not offer it.
pub(super) fn incremental_plan(
    database: &Database,
    address: &str,
    base: &FetchWindow,
    full_resync: bool,
) -> CommandResult<IncrementalPlan> {
    if full_resync {
        return Ok(IncrementalPlan::default());
    }
    let mut plan = IncrementalPlan::default();

    let activity_start = covered_start(
        database,
        address,
        SOURCE_ACTIVITY,
        database.latest_activity_timestamp(address)?,
        ACTIVITY_WINDOW_OVERLAP,
        base,
    )?;
    plan.push_window(Area::Activity, activity_start, base)?;

    // The basic sleep stream is its own source; a Files dictionary night never narrows it.
    let sleep_start = covered_start(
        database,
        address,
        SOURCE_SLEEP_BASIC,
        database.latest_sleep_basic_timestamp(address)?,
        SLEEP_WINDOW_OVERLAP,
        base,
    )?;
    plan.push_window(Area::Sleep, sleep_start, base)?;

    // Files carries the sleep document, stress and the workout trajectories. One `2C/01` window
    // covers all of them, so it starts at the earliest source start. An uncovered source keeps the
    // whole Files window open, which protects a first/backfilled sleep or stress document.
    let files_sleep_start = covered_start(
        database,
        address,
        SOURCE_FILES_SLEEP,
        database.latest_truesleep_timestamp(address)?,
        SLEEP_WINDOW_OVERLAP,
        base,
    )?;
    let stress_start = covered_start(
        database,
        address,
        SOURCE_STRESS,
        database.latest_stress_timestamp(address)?,
        SLEEP_WINDOW_OVERLAP,
        base,
    )?;
    let trajectory_start = covered_trajectory_start(database, address, base)?;
    let files_start = files_sleep_start.min(stress_start).min(trajectory_start);
    plan.push_window(Area::Files, files_start, base)?;

    // The workout list stays on the full window: `17/07` is cheap and is the source of the numbers
    // the Files area needs. Only the per-workout detail is skipped, and only when a successful
    // detail read marked the workout complete.
    plan.skip_details = database.workout_numbers_with_detail(address)?;
    plan.skip_trajectories = database.workout_numbers_with_trajectory(address)?;
    Ok(plan)
}

impl IncrementalPlan {
    /// Adds `area`'s narrowed window, or nothing when it equals the shared one.
    fn push_window(
        &mut self,
        area: Area,
        start: chrono::DateTime<Utc>,
        base: &FetchWindow,
    ) -> CommandResult<()> {
        let start = start.clamp(base.since, base.until - chrono::Duration::milliseconds(1));
        if start <= base.since {
            return Ok(());
        }
        let window = FetchWindow::new(start, base.until, base.max_records)
            .map_err(|error| CommandError::Session(error.to_string()))?;
        self.windows.push((area, window));
        Ok(())
    }
}

/// A source's narrow start: its newest stored point minus `overlap`, when coverage proves the
/// requested older part was already read.
///
/// `None` (or missing/incomplete coverage) keeps the full `base` window. `latest` is the newest
/// stored point of this source only; a source proven successfully empty has `latest = None` and
/// anchors on the last covered window end instead.
pub(super) fn covered_start(
    database: &Database,
    address: &str,
    source: &str,
    latest: Option<i64>,
    overlap: chrono::Duration,
    base: &FetchWindow,
) -> CommandResult<chrono::DateTime<Utc>> {
    let Some(coverage) = database.coverage(address, source)? else {
        return Ok(base.since);
    };
    if coverage.continuous_from > base.since.timestamp() {
        return Ok(base.since);
    }
    if latest.is_some_and(|latest| coverage.covered_to < latest) {
        // Data beyond the last proven window (a partial read or an imported document) is not
        // covered: read the full window rather than skipping the gap in front of it.
        return Ok(base.since);
    }
    let anchor = latest.unwrap_or(coverage.covered_to);
    let stored = chrono::DateTime::from_timestamp(anchor, 0).unwrap_or(base.since);
    Ok((stored - overlap).max(base.since))
}

/// The Files trajectory start: recent once the listing has durable coverage, widened to the oldest
/// stored route that is still incomplete.
pub(super) fn covered_trajectory_start(
    database: &Database,
    address: &str,
    base: &FetchWindow,
) -> CommandResult<chrono::DateTime<Utc>> {
    let Some(coverage) = database.coverage(address, SOURCE_TRAJECTORIES)? else {
        return Ok(base.since);
    };
    if coverage.continuous_from > base.since.timestamp() {
        return Ok(base.since);
    }
    let covered_to = chrono::DateTime::from_timestamp(coverage.covered_to, 0).unwrap_or(base.since);
    let mut start = (covered_to - SLEEP_WINDOW_OVERLAP).max(base.since);
    if let Some(seconds) = database.oldest_incomplete_trajectory_start(address)?
        && let Some(stored) = chrono::DateTime::from_timestamp(seconds, 0)
    {
        start = start.min(stored.max(base.since));
    }
    Ok(start)
}

/// Sources one successful area outcome proves was stored over the window it read.
///
/// Only an `Ok` area document counts. Within Files, each sub-read counts only when it parsed or was
/// skipped by a capability gate; an `error` sub-read (a failed transfer or parse) must not advance
/// coverage, so a later run reads that source again. A parsed payload whose records all fall
/// outside the requested window is not proof of that window either: the raw bytes are kept, but the
/// source's coverage does not move.
pub(super) fn covered_sources(
    area: Area,
    outcome: &AreaOutcome<serde_json::Value>,
    window: &FetchWindow,
) -> Vec<&'static str> {
    let AreaOutcome::Ok(value) = outcome else {
        return Vec::new();
    };
    match area {
        // A capped report stored the first `max_records` items only; its window is not covered.
        Area::Activity if untruncated_records(value) => vec![SOURCE_ACTIVITY],
        Area::Sleep if untruncated_records(value) => vec![SOURCE_SLEEP_BASIC],
        Area::Files => files_covered_sources(value, window),
        _ => Vec::new(),
    }
}

/// True when an area document carries a complete, untruncated record list.
pub(super) fn untruncated_records(value: &serde_json::Value) -> bool {
    value
        .get("records")
        .is_some_and(serde_json::Value::is_array)
        && value
            .get("recordsTruncated")
            .and_then(serde_json::Value::as_bool)
            == Some(false)
}

/// What a parsed record list says about the requested window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WindowEvidence {
    /// The watch answered with no records at all: a proven-empty window.
    Empty,
    /// At least one record overlaps the requested window.
    InWindow,
    /// Records exist, but every one with bounds ends before or starts after the window.
    Stale,
    /// The records carried no usable bounds, so the window cannot be proven.
    Unknown,
}

/// Judge a parsed record list against the requested window.
pub(super) fn window_evidence(
    records: &[serde_json::Value],
    window: &FetchWindow,
) -> WindowEvidence {
    if records.is_empty() {
        return WindowEvidence::Empty;
    }
    let since = window.since.timestamp();
    let until = window.until.timestamp();
    let mut saw_bounds = false;
    for record in records {
        let Some(start) = record.get("start").and_then(serde_json::Value::as_i64) else {
            continue;
        };
        let Some(end) = record.get("end").and_then(serde_json::Value::as_i64) else {
            continue;
        };
        saw_bounds = true;
        if end > since && start < until {
            return WindowEvidence::InWindow;
        }
    }
    if saw_bounds {
        WindowEvidence::Stale
    } else {
        WindowEvidence::Unknown
    }
}

/// Read the parser's completeness metadata from a Files stress document.
///
/// The parser owns the actual-length comparison; this only maps its explicit string into the enum.
/// A document without the key (an older cache) is `Unknown`, never assumed complete.
pub(super) fn stress_completeness(document: &serde_json::Value) -> StressCompleteness {
    match document
        .get("completeness")
        .and_then(serde_json::Value::as_str)
    {
        Some("complete") => StressCompleteness::Complete,
        Some("incomplete") => StressCompleteness::Incomplete,
        _ => StressCompleteness::Unknown,
    }
}

/// The Files sources a parsed document covers.
///
/// Only a consumed payload counts. A capability skip is not coverage: it would mask a later
/// supported first backfill, and there is no durable proof that the current capability map still
/// matches the one that skipped the read. The legacy sleep file is also not coverage: its periods
/// are cached but not in the durable store, so it cannot prove the dictionary source's history.
/// A stale-only payload and a partial stress series are not coverage of the requested window.
pub(super) fn files_covered_sources(
    value: &serde_json::Value,
    window: &FetchWindow,
) -> Vec<&'static str> {
    let mut sources = Vec::new();
    if let Some(sleeps) = value
        .get("sleep")
        .and_then(|sleep| sleep.get("sleeps"))
        .and_then(serde_json::Value::as_array)
        && !matches!(
            window_evidence(sleeps, window),
            WindowEvidence::Stale | WindowEvidence::Unknown
        )
    {
        sources.push(SOURCE_FILES_SLEEP);
    }
    // Only parsed version-3 entries are consumed and stored. An unsupported version carries a
    // `note`, and a partial series keeps a trailing fragment; neither is proof of a covered stress
    // window.
    if let Some(stress) = value.get("stress")
        && let Some(entries) = stress.get("entries").and_then(serde_json::Value::as_array)
        && stress
            .get("unrecognized")
            .and_then(serde_json::Value::as_bool)
            != Some(true)
        && stress_completeness(stress) == StressCompleteness::Complete
        && !matches!(
            window_evidence(entries, window),
            WindowEvidence::Stale | WindowEvidence::Unknown
        )
    {
        sources.push(SOURCE_STRESS);
    }
    if value
        .get("workoutFiles")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|files| files.iter().all(trajectory_file_complete))
    {
        sources.push(SOURCE_TRAJECTORIES);
    }
    sources
}

/// True when one `workoutFiles` entry stored its whole trajectory.
///
/// A `gpsError` or `pdrError` means the file was not consumed: the workout is still retried by the
/// per-workout marker, but claiming window coverage here would narrow the listing past it on the
/// next run (a failed GPS file is not proof that the requested window was read).
pub(super) fn trajectory_file_complete(file: &serde_json::Value) -> bool {
    file.get("gpsError").is_none() && file.get("pdrError").is_none()
}
