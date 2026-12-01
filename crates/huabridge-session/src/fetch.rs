//! The `fetch` orchestrator: one authenticated connection per area, typed results per area.
//!
//!
//! Every connection submits the account (`1a/05`) after capability discovery; that is what keeps
//! the Fit 4 from ending the connection about 26 s after it opens
//! (`docs/data/fit4-observed.md` quirk 8). A live run therefore opens one connection per area with
//! no host-imposed time budget. Activity, sleep, workouts and files keep a resume state anyway: a
//! genuine link drop — or a diagnostic budget passed through
//! [`FetchOptions::with_session_budget`] — reconnects and continues at the first item that was not
//! read. Files are heavier (one GPS file can take 2.5–6 s), so with a budget set that area stops
//! starting a file [`FILE_START_MARGIN`] before it ends. Progress is measured by the state's
//! `completed()` count; a connection that makes no progress is retried once before the area fails.
//!
//! Safety rules:
//!
//! - `fetch` never binds: every session must be opened with [`SessionIntent::Fetch`], and
//!   [`run_area`] rejects a session whose [`SessionIntent`] is not the read-only intent for that
//!   area.
//! - One area's failure never stops the run; [`AreaOutcome`] carries `error` and `skipped` per area.
//!   The one opt-in exception is [`FetchOptions::stop_when_unreachable`]: after
//!   [`UNREACHABLE_AREAS_BEFORE_STOP`] consecutive links that never open, the desktop stops and
//!   marks the rest not read. A single dead open does not stop the run, because the watch often
//!   answers the next area (the live 10:00 run lost sleep and still read workouts).
//! - `files` runs last.
//! - If an area still hits `0x000186A4`, a broken link or a spent budget, the fetcher closes the
//!   connection, opens a fresh one and resumes the area. Non-resumable areas are retried once.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use huabridge_proto::codec::workout::WorkoutNumbers;
use huabridge_proto::policy::Area;

use crate::areas::activity::ActivityResume;
use crate::areas::files::FilesResume;
use crate::areas::sleep::SleepResume;
use crate::areas::workouts::WorkoutsResume;
use crate::areas::{self, AreaError, ConnectionBudget, ReaderOptions};
use crate::connect::{AuthenticatedSession, ConnectError, SessionIntent};

/// Default cap on indexed records (`--max-records`), from `HuaweiFetchOptions.maxRecords`.
pub const DEFAULT_MAX_RECORDS: usize = 2_000;

/// Environment variable that turns on the opt-in sync timing summary.
///
/// Diagnostic only: read once per run and only the literal value `1` turns it on. It changes no
/// command, window, deadline, pause, retry or byte; it only records durations, counts and byte
/// sizes for the per-area and Files sub-read lines.
pub const SYNC_TIMING_ENV: &str = "HUABRIDGE_SYNC_TIMING";

/// Pre-rename sync timing switch, still accepted with one deprecation line.
pub const SYNC_TIMING_ENV_LEGACY: &str = "HUAWEI_FIT_SYNC_TIMING";

/// Dedicated tracing target for the sync timing summary.
///
/// Kept separate from `huabridge_proto::trace` so a timing-only run does not enable the per-frame
/// wire output whose cost it measures. A front end installs it with
/// `huabridge_sync_timing=debug` when [`sync_timing_enabled`] is true.
pub const SYNC_TIMING_TARGET: &str = "huabridge_sync_timing";

/// True when the timing environment value is the literal `1`.
#[must_use]
pub fn sync_timing_requested(raw: Option<&str>) -> bool {
    raw.is_some_and(|value| value.trim() == "1")
}

/// Reads [`SYNC_TIMING_ENV`] once for one run.
#[must_use]
pub fn sync_timing_enabled() -> bool {
    sync_timing_requested(
        huabridge_config::env::string(SYNC_TIMING_ENV, SYNC_TIMING_ENV_LEGACY).as_deref(),
    )
}

/// Per-connection time budget kept for diagnostics; live runs no longer set it.
///
/// It existed because the development Fit 4 ended every authenticated connection about 26 s after
/// it opened. That cut was the missing `1a/05` account submission (`docs/data/fit4-observed.md`
/// quirk 8), which every connection now sends, so a live run passes no budget and reads each area
/// in one connection. The constant stays as the diagnostic budget: a test or a bisect can pass
/// `Some(LIVE_SESSION_BUDGET)` through [`FetchOptions::with_session_budget`] to force the
/// reconnect-and-resume path.
pub const LIVE_SESSION_BUDGET: Duration = Duration::from_secs(22);

/// Time the files area keeps free at the end of a connection before starting another file.
///
/// Only applies when a budget is set ([`FetchOptions::with_session_budget`]). Live, one GPS file
/// took 2.5–6 s (2026-11-22), so starting a file in the last six seconds of a diagnostic budget
/// would only lose it. The files area therefore stops starting files this much before the budget
/// ends; with no budget it starts every file.
pub const FILE_START_MARGIN: Duration = Duration::from_secs(6);

/// Hard cap on attempts for one area, so a watch that always ends the connection cannot loop
/// forever.
const MAX_CONNECTIONS_PER_AREA: usize = 40;

/// Pause between two area connections.
///
/// The real watch needs a moment to accept a new link and refuses commands after a long session
/// (`0x000186A4`). 1.5 s is what the live Fit 4 runs waited between areas; keep it until a trace
/// shows a shorter pause is safe. Tests pass
/// [`Duration::ZERO`].
pub const DEFAULT_PAUSE_BETWEEN_AREAS: Duration = Duration::from_millis(1500);

/// Consecutive areas whose link never opens before an opt-in run stops.
///
/// One dead open is not proof that the watch is gone: in the live 10:00 run sleep failed with
/// `transport timed out` and workouts, the next area, still arrived (that is how the user's
/// workout was stored). The link is intermittent while the phone competes for it, so the desktop
/// gives the watch this many consecutive chances before it treats the link as gone. Any area that
/// answers — successfully or with an ordinary read failure — resets the count.
///
/// This is moving on to the next area, not retrying the same one: the one-attempt rule holds.
pub const UNREACHABLE_AREAS_BEFORE_STOP: usize = 2;

/// Why a run stopped before it reached every requested area.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "reason")]
pub enum FetchStop {
    /// [`UNREACHABLE_AREAS_BEFORE_STOP`] consecutive area links never opened and
    /// [`FetchOptions::stop_when_unreachable`] was on.
    Unreachable {
        /// The last of those areas (the one that reached the limit).
        area: String,
    },
}

/// The per-area outcome of a link that never opened.
///
/// Used for the areas a stopped run never started, instead of an error: nothing was read from
/// them, so a failure would claim more than the run knows.
pub const UNREACHABLE_AREA_SKIP: &str = "Not read: the watch did not accept a connection.";

/// Time window and record cap for one `fetch` run.
///
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchWindow {
    /// Inclusive start of the window.
    pub since: DateTime<Utc>,
    /// Exclusive end of the window.
    pub until: DateTime<Utc>,
    /// Maximum indexed records per area (the CLI's `--max-records`).
    pub max_records: usize,
}

impl FetchWindow {
    /// Builds a window, rejecting an empty or reversed range.
    pub fn new(
        since: DateTime<Utc>,
        until: DateTime<Utc>,
        max_records: usize,
    ) -> Result<Self, FetchWindowError> {
        if since >= until {
            return Err(FetchWindowError::EmptyRange);
        }
        if max_records == 0 {
            return Err(FetchWindowError::ZeroRecords);
        }
        Ok(Self {
            since,
            until,
            max_records,
        })
    }
}

/// Why a [`FetchWindow`] could not be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FetchWindowError {
    /// `since` is not before `until`.
    #[error("--since must be before --until")]
    EmptyRange,
    /// `max_records` must be positive.
    #[error("--max-records must be positive")]
    ZeroRecords,
}

/// Result of one area read. One failing area never stops the rest of a run.
///
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", content = "detail", rename_all = "camelCase")]
pub enum AreaOutcome<T> {
    /// The area was read successfully.
    Ok(T),
    /// The area is unsupported on this watch or was not requested; the string names the gate.
    Skipped(String),
    /// The area failed; the string is the redacted error message.
    Error(String),
}

impl<T> AreaOutcome<T> {
    /// True for a successful read.
    pub fn is_ok(&self) -> bool {
        matches!(self, AreaOutcome::Ok(_))
    }

    /// The successful value, if any.
    pub fn ok(self) -> Option<T> {
        match self {
            AreaOutcome::Ok(value) => Some(value),
            _ => None,
        }
    }

    /// The status of this outcome, for progress reporting.
    #[must_use]
    pub const fn status(&self) -> AreaStatus {
        match self {
            Self::Ok(_) => AreaStatus::Ok,
            Self::Skipped(_) => AreaStatus::Skipped,
            Self::Error(_) => AreaStatus::Error,
        }
    }
}

/// Coarse status of one area, without the payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AreaStatus {
    /// The area was read.
    Ok,
    /// The capability gate is not set.
    Skipped,
    /// The area failed.
    Error,
}

/// One progress event for the CLI and the desktop app.
///
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchEvent {
    /// An area started; the CLI prints "reading <area>".
    AreaStarted(Area),
    /// One human-readable line from the fetcher or a reader ("step record 12/303").
    Message(String),
    /// An area finished.
    AreaFinished {
        /// The area that finished.
        area: Area,
        /// Whether it was read, skipped or failed.
        status: AreaStatus,
    },
}

/// Receives [`FetchEvent`]s.
pub trait FetchProgressSink: Send {
    /// Records one event.
    fn event(&mut self, event: FetchEvent);
}

impl FetchProgressSink for Vec<FetchEvent> {
    fn event(&mut self, event: FetchEvent) {
        self.push(event);
    }
}

/// A sink that discards every event.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullFetchProgress;

impl FetchProgressSink for NullFetchProgress {
    fn event(&mut self, _event: FetchEvent) {}
}

/// Receives one finished area before the run's [`FetchReport`] is returned.
///
/// This is the persistence seam the desktop uses: an area's complete document and raw files exist
/// as soon as its [`AreaRun`] returns, and a crash or cancel after that point must not lose it. The
/// hook observes the same payload the report will carry; it cannot change the read, the order, the
/// window, the pause or the retry rules. The public [`FetchReport`] keeps its shape.
///
/// A checkpoint may be called once per finished area, in run order. An implementation that persists
/// rows must tolerate the same area twice (a resumed run can report it again) by keying its writes
/// the way `huabridge-store` does.
pub trait AreaCheckpoint: Send {
    /// One area completed: its outcome (ok, skipped or error) and the raw files it downloaded.
    fn area_finished(
        &mut self,
        area: Area,
        outcome: &AreaOutcome<serde_json::Value>,
        raw_files: &[areas::files::RawFile],
    );
}

/// An [`AreaCheckpoint`] that ignores every area.
#[derive(Debug, Clone, Copy, Default)]
pub struct NullAreaCheckpoint;

impl AreaCheckpoint for NullAreaCheckpoint {
    fn area_finished(
        &mut self,
        _area: Area,
        _outcome: &AreaOutcome<serde_json::Value>,
        _raw_files: &[areas::files::RawFile],
    ) {
    }
}

/// Everything one `fetch` run needs.
///
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchOptions {
    /// Window and record cap.
    pub window: FetchWindow,
    /// `--no-workout-samples` and `--ecg-samples`.
    pub reader: ReaderOptions,
    /// Pause between two area connections.
    pub pause_between_areas: Duration,
    /// Per-connection time budget for resumable areas; `None` is unlimited.
    ///
    /// A live run leaves it `None` and reads each area in one connection. Tests and a diagnostic
    /// bisect may pass `Some(LIVE_SESSION_BUDGET)` to exercise the reconnect-and-resume path.
    pub session_budget: Option<Duration>,
    /// Copy the capability map out of the `device` area's own session.
    ///
    /// Every authenticated session already discovers the map (`01/02`, `01/03`, `01/37`), and
    /// [`Area::Capabilities`] only shapes that in-memory handshake data — it sends nothing. With
    /// this flag, a run that opens a `device` session but does not request `capabilities` records
    /// [`areas::capabilities::summarize`] as `results["capabilities"]` as soon as that session
    /// opens, so a caller that reads `device` (the desktop's standard sync) gets the map without a
    /// second connection and without one extra wire command. The capture also happens when the
    /// `device` read then fails, because the handshake data is already valid.
    ///
    /// A run that requests `capabilities` itself ignores the flag and uses that area's result. A
    /// run without a `device` area captures nothing. The CLI leaves it off, so its output is
    /// unchanged; the desktop sync turns it on. Progress events are unchanged: the capture has no
    /// [`FetchEvent`] and no area row of its own.
    pub capture_capabilities: bool,
    /// Stop the run after [`UNREACHABLE_AREAS_BEFORE_STOP`] consecutive areas whose link never
    /// opens, instead of trying every remaining area.
    ///
    /// A link the helper could not open (or that nobody answered before authentication;
    /// [`ConnectError::is_unreachable`]) is not always gone for good: the live 10:00 run lost
    /// sleep and still read workouts, the next area. The count therefore resets on any area that
    /// answers, and the run stops only when the dead open repeats. With this flag, the areas that
    /// never opened are reported as errors, the areas after the stop as [`AreaOutcome::Skipped`]
    /// with [`UNREACHABLE_AREA_SKIP`], and [`FetchReport::stopped`] names the last dead area. The
    /// areas whose link never opened are also listed in [`FetchReport::unreachable_areas`]. A
    /// timeout during an area's own reads never counts: the session was up, the watch answered,
    /// and the area's resume/retry path is the right response.
    ///
    /// This moves on to the next area; it never retries the same one, so the one-attempt rule
    /// holds. Off by default, so the CLI's behaviour and output are unchanged.
    pub stop_when_unreachable: bool,
    /// Per-area window overrides for the desktop's incremental sync.
    ///
    /// Empty by default, which is the CLI's one shared window. A desktop run narrows the areas it
    /// has durable history for ([`Self::window_for`]); every reader already takes its own
    /// [`FetchWindow`], so the weighted areas are activity, sleep, workouts and files.
    area_windows: Vec<(Area, FetchWindow)>,
    /// Workout numbers whose summary and series are already stored completely.
    ///
    /// The reader still lists every workout in its window (that request is cheap and gives the
    /// Files area its trajectory numbers) but only fetches the detail for a number not listed
    /// here. Empty by default, so the CLI re-reads every workout exactly as before.
    skip_workout_details: Vec<i64>,
    /// Workout numbers whose trajectory is already stored completely.
    ///
    /// Used by the Files area to skip a GPS/PDR transfer it already has. Empty by default.
    skip_workout_trajectories: Vec<i64>,
}

impl FetchOptions {
    /// The CLI defaults except for the window.
    #[must_use]
    pub fn new(window: FetchWindow) -> Self {
        Self {
            window,
            reader: ReaderOptions::default(),
            pause_between_areas: DEFAULT_PAUSE_BETWEEN_AREAS,
            session_budget: None,
            capture_capabilities: false,
            stop_when_unreachable: false,
            area_windows: Vec::new(),
            skip_workout_details: Vec::new(),
            skip_workout_trajectories: Vec::new(),
        }
    }

    /// `--no-workout-samples`.
    #[must_use]
    pub fn with_workout_samples(mut self, include: bool) -> Self {
        self.reader.include_workout_samples = include;
        self
    }

    /// `--ecg-samples`.
    #[must_use]
    pub fn with_ecg_samples(mut self, include: bool) -> Self {
        self.reader.include_ecg_samples = include;
        self
    }

    /// Fetches `ecg_analysis_data.bin` when the watch advertises bit 106 (default on).
    #[must_use]
    pub fn with_ecg_file(mut self, include: bool) -> Self {
        self.reader.include_ecg_file = include;
        self
    }

    /// Fetches each trajectory's `<n>_pdr.bin` after its GPS file (default on).
    #[must_use]
    pub fn with_pdr_files(mut self, include: bool) -> Self {
        self.reader.include_pdr_files = include;
        self
    }

    /// Adds the desktop-only per-workout `detailComplete` proof (default off).
    #[must_use]
    pub fn with_workout_completeness(mut self, include: bool) -> Self {
        self.reader.include_workout_completeness = include;
        self
    }

    /// Overrides the pause between area connections (tests pass `Duration::ZERO`).
    #[must_use]
    pub fn with_pause(mut self, pause: Duration) -> Self {
        self.pause_between_areas = pause;
        self
    }

    /// Sets the per-connection time budget (diagnostics pass `Some(LIVE_SESSION_BUDGET)`).
    #[must_use]
    pub fn with_session_budget(mut self, budget: Option<Duration>) -> Self {
        self.session_budget = budget;
        self
    }

    /// Copies the capability map out of the `device` area's session (see the field's docs).
    #[must_use]
    pub fn with_capture_capabilities(mut self, capture: bool) -> Self {
        self.capture_capabilities = capture;
        self
    }

    /// Stops the run after [`UNREACHABLE_AREAS_BEFORE_STOP`] consecutive dead opens (see the
    /// field's docs).
    #[must_use]
    pub fn with_stop_when_unreachable(mut self, stop: bool) -> Self {
        self.stop_when_unreachable = stop;
        self
    }

    /// Overrides the window one area reads (see the field's docs).
    #[must_use]
    pub fn with_area_window(mut self, area: Area, window: FetchWindow) -> Self {
        self.area_windows.retain(|(existing, _)| *existing != area);
        self.area_windows.push((area, window));
        self
    }

    /// The window `area` reads: its own override, or the run's shared window.
    #[must_use]
    pub fn window_for(&self, area: Area) -> &FetchWindow {
        self.area_windows
            .iter()
            .find(|(existing, _)| *existing == area)
            .map_or(&self.window, |(_, window)| window)
    }

    /// Workout numbers whose detail is already stored (see the field's docs).
    #[must_use]
    pub fn with_skip_workout_details(mut self, numbers: impl IntoIterator<Item = i64>) -> Self {
        self.skip_workout_details = numbers.into_iter().collect();
        self
    }

    /// Workout numbers whose trajectory is already stored (see the field's docs).
    #[must_use]
    pub fn with_skip_workout_trajectories(
        mut self,
        numbers: impl IntoIterator<Item = i64>,
    ) -> Self {
        self.skip_workout_trajectories = numbers.into_iter().collect();
        self
    }
}

/// Report of one `fetch` run.
///
/// Keys match the Swift output (area name to its dictionary), and the raw files travel separately
/// so the CLI can store them under `samples/<timestamp>/raw/`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchReport {
    /// Window start in ISO 8601.
    pub since: String,
    /// Window end in ISO 8601.
    pub until: String,
    /// One outcome per requested area, keyed by [`Area::name`].
    pub results: BTreeMap<String, AreaOutcome<serde_json::Value>>,
    /// Why the run stopped before every requested area, when it did.
    ///
    /// Absent from the serialized report when the run reached every area, so a caller that never
    /// turns [`FetchOptions::stop_when_unreachable`] on (the CLI) sees the same JSON as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped: Option<FetchStop>,
    /// Every area whose link never opened, in run order.
    ///
    /// Collected only for an opt-in run ([`FetchOptions::stop_when_unreachable`]), so the CLI's
    /// JSON keeps its old shape. A single entry is the intermittent case that the run rode out;
    /// the stop, if any, is the last entry.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub unreachable_areas: Vec<String>,
    /// Verbatim files the files area downloaded; never serialized.
    #[serde(skip)]
    pub raw_files: Vec<areas::files::RawFile>,
}

impl FetchReport {
    /// An empty report for the window.
    #[must_use]
    pub fn new(window: &FetchWindow) -> Self {
        Self {
            since: areas::iso(window.since.timestamp()),
            until: areas::iso(window.until.timestamp()),
            results: BTreeMap::new(),
            stopped: None,
            unreachable_areas: Vec::new(),
            raw_files: Vec::new(),
        }
    }

    /// The outcome of one area.
    #[must_use]
    pub fn area(&self, area: Area) -> Option<&AreaOutcome<serde_json::Value>> {
        self.results.get(area.name())
    }
}

/// How one timed area ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimingOutcome {
    /// The area was read.
    Ok,
    /// A capability gate or the caller left it unread.
    Skipped,
    /// The area failed after its link opened.
    Error,
    /// The area's link never opened.
    Unreachable,
}

impl TimingOutcome {
    /// The label the summary prints.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Skipped => "skipped",
            Self::Error => "error",
            Self::Unreachable => "unreachable",
        }
    }
}

/// One area's timing, collected only for the opt-in summary.
///
/// `open` is everything [`SessionOpener::open`] does: the link, authentication, capability
/// discovery and the account submission. `read` is the area reader itself. `pause` is the
/// intentional host pause before the area and before a reconnect, not watch time. The three
/// buckets are disjoint (`total = open + read + pause`). The Files area also carries its sub-read
/// and transfer ledger; those lines are a breakdown inside `read`, not another bucket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaTiming {
    /// The area this record belongs to.
    pub area: Area,
    /// How it ended.
    pub outcome: TimingOutcome,
    /// Connections opened for the area, including resumed attempts.
    pub connections: u32,
    /// Link open plus authentication and capability discovery.
    pub open: Duration,
    /// Area reader time across those connections.
    pub read: Duration,
    /// Host pause before the area and before each reconnect. Disjoint from `open` and `read`.
    pub pause: Duration,
    /// Files sub-reads and GPS/PDR transfers, for [`Area::Files`] only.
    pub files: Option<areas::files::FilesTiming>,
}

impl AreaTiming {
    /// A fresh record for `area` with the pause that preceded it.
    fn new(area: Area, pause: Duration) -> Self {
        Self {
            area,
            outcome: TimingOutcome::Error,
            connections: 0,
            open: Duration::ZERO,
            read: Duration::ZERO,
            pause,
            files: None,
        }
    }

    /// The one-line, privacy-safe summary for this area.
    ///
    /// Only the area label, outcome, counts and durations are printed. No address, account id,
    /// file name, workout number or health value can appear here.
    #[must_use]
    pub fn summary(&self) -> String {
        let total = self.open + self.read + self.pause;
        let files = self.files.as_ref().map_or_else(String::new, |files| {
            format!(
                " files={} files_bytes={} subreads={}",
                files.total_files(),
                files.total_bytes(),
                files.subreads.len()
            )
        });
        format!(
            "sync timing area={} outcome={} connections={} open_ms={:.1} read_ms={:.1} \
             pause_ms={:.1} total_ms={:.1}{files}",
            self.area.name(),
            self.outcome.as_str(),
            self.connections,
            self.open.as_secs_f64() * 1_000.0,
            self.read.as_secs_f64() * 1_000.0,
            self.pause.as_secs_f64() * 1_000.0,
            total.as_secs_f64() * 1_000.0,
        )
    }
}

/// The timing records of one fetch run, opt-in through [`SYNC_TIMING_ENV`].
///
/// A disabled recorder stores no area records and emits nothing; the area loop still takes a few
/// monotonic timestamps, but no line is formatted and no report is kept. The recorder is also the
/// test seam: [`fetch_areas_with_timing`] fills it even when no tracing subscriber is installed,
/// so the simulator tests can check the accounting without a front end.
#[derive(Debug)]
pub struct SyncTiming {
    enabled: bool,
    started: Instant,
    areas: Vec<AreaTiming>,
    logged: bool,
}

impl SyncTiming {
    /// A recorder; `enabled` mirrors [`sync_timing_enabled`] in production and is explicit in
    /// tests.
    #[must_use]
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            started: Instant::now(),
            areas: Vec::new(),
            logged: false,
        }
    }

    /// The area records collected so far, in run order.
    #[must_use]
    pub fn areas(&self) -> &[AreaTiming] {
        &self.areas
    }

    /// True when this recorder was built enabled.
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Records one finished area and logs it when enabled.
    fn record(&mut self, timing: AreaTiming) {
        if !self.enabled {
            return;
        }
        tracing::debug!(target: SYNC_TIMING_TARGET, "{}", timing.summary());
        if let Some(files) = &timing.files {
            for subread in &files.subreads {
                tracing::debug!(
                    target: SYNC_TIMING_TARGET,
                    "sync timing file area=files subread={} outcome={} elapsed_ms={:.1} \
                     wait_ms={:.1} files={} bytes={}",
                    subread.subread,
                    subread.outcome,
                    subread.elapsed.as_secs_f64() * 1_000.0,
                    subread.wait.as_secs_f64() * 1_000.0,
                    subread.files,
                    subread.bytes,
                );
            }
            for transfer in &files.transfers {
                tracing::debug!(
                    target: SYNC_TIMING_TARGET,
                    "sync timing transfer area=files kind={} outcome={} elapsed_ms={:.1} \
                     wait_ms={:.1} files={} bytes={}",
                    transfer.kind,
                    transfer.outcome,
                    transfer.elapsed.as_secs_f64() * 1_000.0,
                    transfer.wait.as_secs_f64() * 1_000.0,
                    transfer.files,
                    transfer.bytes,
                );
            }
        }
        self.areas.push(timing);
    }

    /// The run summary; callers see it once at the end of a timed run.
    #[must_use]
    pub fn summary(&self) -> String {
        self.summary_for(self.started.elapsed())
    }

    /// The run summary with an explicit wall time, pure for tests.
    fn summary_for(&self, wall: Duration) -> String {
        let mut ok = 0_usize;
        let mut skipped = 0_usize;
        let mut error = 0_usize;
        let mut unreachable = 0_usize;
        let mut connections = 0_u32;
        let mut open = Duration::ZERO;
        let mut read = Duration::ZERO;
        let mut pause = Duration::ZERO;
        let mut files = 0_u32;
        let mut files_bytes = 0_u64;
        for area in &self.areas {
            match area.outcome {
                TimingOutcome::Ok => ok += 1,
                TimingOutcome::Skipped => skipped += 1,
                TimingOutcome::Error => error += 1,
                TimingOutcome::Unreachable => unreachable += 1,
            }
            connections = connections.saturating_add(area.connections);
            open += area.open;
            read += area.read;
            pause += area.pause;
            if let Some(area_files) = &area.files {
                files = files.saturating_add(area_files.total_files());
                files_bytes = files_bytes.saturating_add(area_files.total_bytes());
            }
        }
        format!(
            "sync timing run wall_ms={:.1} areas={} ok={ok} skipped={skipped} error={error} \
             unreachable={unreachable} connections={connections} open_ms={:.1} read_ms={:.1} \
             pause_ms={:.1} files={files} files_bytes={files_bytes}",
            wall.as_secs_f64() * 1_000.0,
            self.areas.len(),
            open.as_secs_f64() * 1_000.0,
            read.as_secs_f64() * 1_000.0,
            pause.as_secs_f64() * 1_000.0,
        )
    }

    /// Logs the run summary once. A disabled recorder does nothing.
    fn finish(&mut self) {
        if !self.enabled || self.logged {
            return;
        }
        self.logged = true;
        tracing::debug!(target: SYNC_TIMING_TARGET, "{}", self.summary());
    }
}

impl Drop for SyncTiming {
    fn drop(&mut self) {
        // A cancelled run (the future is dropped) still gets its bounded summary.
        self.finish();
    }
}

/// Opens one authenticated, read-only session per area.
///
/// `fetch` never binds, so [`open`](Self::open) must use [`SessionIntent::Fetch`]; [`run_area`]
/// verifies it. The CLI implements this over [`crate::connect_device`] with the real transport, the
/// tests over [`huabridge_sim::SimTransport`].
pub trait SessionOpener {
    /// Opens a session for `area`.
    fn open(
        &mut self,
        area: Area,
    ) -> impl Future<Output = Result<AuthenticatedSession, ConnectError>> + Send;
}

/// Every area in the order `fetch all` runs them; `files` last.
pub const FETCH_ORDER: [Area; 12] = [
    Area::Capabilities,
    Area::Device,
    Area::Activity,
    Area::Sleep,
    Area::Workouts,
    Area::Alarms,
    Area::Watchfaces,
    Area::Apps,
    Area::Music,
    Area::Contacts,
    Area::P2p,
    Area::Files,
];

/// Runs every area, `files` last.
///
///
/// # Errors
///
/// Never fails: each area is reported in the returned [`FetchReport`].
pub async fn fetch_all<O: SessionOpener>(
    opener: &mut O,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
) -> FetchReport {
    fetch_areas(opener, &FETCH_ORDER, options, progress).await
}

/// Runs the requested areas, in the order given but with `files` last.
///
/// With [`FetchOptions::capture_capabilities`] on and `capabilities` absent from `areas`, the
/// `device` session's already-discovered map is added to the report under `capabilities` without
/// a request or an extra connection. The returned map has no [`FetchEvent`] of its own.
///
/// With [`FetchOptions::stop_when_unreachable`] on, a run that loses
/// [`UNREACHABLE_AREAS_BEFORE_STOP`] consecutive area links stops there: the dead areas are
/// reported as errors, every later area as skipped, and [`FetchReport::stopped`] names the last
/// dead area. A single dead open does not stop the run, because the next area often still answers
/// (the live 10:00 run lost sleep and then read workouts). The skipped areas get no
/// [`FetchEvent`]: they were never started, and the report is what the caller reads for them.
pub async fn fetch_areas<O: SessionOpener>(
    opener: &mut O,
    areas: &[Area],
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
) -> FetchReport {
    let mut timing = SyncTiming::new(sync_timing_enabled());
    fetch_areas_with_timing(opener, areas, options, progress, &mut timing).await
}

/// [`fetch_areas`] with an explicit timing recorder.
///
/// The recorder is the opt-in diagnostic seam: production callers use [`fetch_areas`], which
/// turns it on only through [`SYNC_TIMING_ENV`], while tests can pass an enabled recorder and
/// read the accounting back without a tracing subscriber. Nothing else changes: the requested
/// areas, their order (Files last), the windows, pauses, budgets and resume behaviour are the
/// same.
pub async fn fetch_areas_with_timing<O: SessionOpener>(
    opener: &mut O,
    areas: &[Area],
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    timing: &mut SyncTiming,
) -> FetchReport {
    let mut checkpoint = NullAreaCheckpoint;
    fetch_areas_with_checkpoint(opener, areas, options, progress, timing, &mut checkpoint).await
}

/// [`fetch_areas_with_timing`] plus a per-area persistence checkpoint.
///
/// The checkpoint is called as soon as an area's [`AreaRun`] returns, with the same document and raw
/// files that are then inserted into the report. Everything else — order, windows, pauses, budgets,
/// retries, progress events and the report shape — is unchanged; a no-op checkpoint produces
/// exactly the [`fetch_areas_with_timing`] result.
pub async fn fetch_areas_with_checkpoint<O: SessionOpener>(
    opener: &mut O,
    areas: &[Area],
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    timing: &mut SyncTiming,
    checkpoint: &mut dyn AreaCheckpoint,
) -> FetchReport {
    let mut report = FetchReport::new(&options.window);
    let mut workout_numbers: Option<Vec<WorkoutNumbers>> = None;
    // A requested `capabilities` area is a real read; only an unrequested one is captured from
    // the `device` session (see `FetchOptions::capture_capabilities`).
    let capture = options.capture_capabilities && !areas.contains(&Area::Capabilities);
    let mut captured_capabilities = None;
    let ordered = order_areas(areas);
    let timing_enabled = timing.is_enabled();
    // Consecutive areas whose link never opened. Any area that answered resets it.
    let mut unreachable_run = 0_usize;
    for (position, area) in ordered.iter().copied().enumerate() {
        let mut pause = Duration::ZERO;
        // A cancel raised while the previous area finished must win before the next area starts,
        // even when no area I/O yields (the in-process simulator).
        tokio::task::yield_now().await;
        if position > 0 && !options.pause_between_areas.is_zero() {
            let pause_started = Instant::now();
            sleep(options.pause_between_areas).await;
            pause = pause_started.elapsed();
        }
        progress.event(FetchEvent::AreaStarted(area));
        let run = run_area(
            opener,
            area,
            options,
            progress,
            &mut workout_numbers,
            capture,
            &mut captured_capabilities,
            pause,
            timing_enabled,
        )
        .await;
        progress.event(FetchEvent::AreaFinished {
            area,
            status: run.outcome.status(),
        });
        // The area's whole document exists here, before it is folded into the report: the desktop
        // persists it now so a later failure or cancel cannot lose it.
        checkpoint.area_finished(area, &run.outcome, &run.raw_files);
        report.raw_files.extend(run.raw_files);
        report.results.insert(area.name().to_owned(), run.outcome);
        timing.record(run.timing);
        if run.unreachable {
            unreachable_run += 1;
            if options.stop_when_unreachable {
                report.unreachable_areas.push(area.name().to_owned());
            }
            if options.stop_when_unreachable && unreachable_run >= UNREACHABLE_AREAS_BEFORE_STOP {
                // The watch did not accept this many links in a row. Every later open would wait
                // out the same timeout, so report the remaining areas as not read instead of
                // failing them one by one. Areas already read above stay in the report and are
                // persisted by the caller.
                for remaining in &ordered[position + 1..] {
                    report.results.insert(
                        remaining.name().to_owned(),
                        AreaOutcome::Skipped(UNREACHABLE_AREA_SKIP.to_owned()),
                    );
                }
                report.stopped = Some(FetchStop::Unreachable {
                    area: area.name().to_owned(),
                });
                break;
            }
        } else {
            // The watch answered this area: the link is intermittent, not gone.
            unreachable_run = 0;
        }
    }
    if let Some(value) = captured_capabilities {
        report
            .results
            .insert(Area::Capabilities.name().to_owned(), AreaOutcome::Ok(value));
    }
    timing.finish();
    report
}

/// Copies the requested areas, moving `files` to the end.
fn order_areas(areas: &[Area]) -> Vec<Area> {
    let mut ordered: Vec<Area> = areas
        .iter()
        .copied()
        .filter(|area| *area != Area::Files)
        .collect();
    if areas.contains(&Area::Files) {
        ordered.push(Area::Files);
    }
    ordered
}

/// What one attempt at an area produced.
enum Attempt {
    /// The area was read.
    Done(serde_json::Value, Option<Vec<WorkoutNumbers>>),
    /// The gate is not set.
    Skipped(String),
    /// A resumable failure; `message` is the error's short text and carries no wire bytes.
    ///
    /// `session_refused` distinguishes the watch's `0x000186A4` refusal from a link that stopped
    /// answering: both reconnect, but only the refusal is the watch saying "no more commands".
    Retry {
        /// The error's short text (no payload bytes).
        message: String,
        /// True when the reason is the watch's own session-limit refusal.
        session_refused: bool,
    },
    /// The area failed.
    Failed(String),
    /// The area's link never opened; `fetch_areas` decides whether that ends the run.
    Unreachable(String),
}

/// What one area's whole read produced.
struct AreaRun {
    /// The per-area outcome the report carries.
    outcome: AreaOutcome<serde_json::Value>,
    /// Files that were stored before a later failure, if any.
    raw_files: Vec<areas::files::RawFile>,
    /// True when the area's link never opened.
    unreachable: bool,
    /// The opt-in timing record for this area.
    timing: AreaTiming,
}

/// Resume state kept across connections for the long areas.
enum ResumeState {
    /// Areas that are read in one connection (everything else).
    None,
    Activity(ActivityResume),
    Sleep(SleepResume),
    Workouts(Box<WorkoutsResume>),
    Files(Box<FilesResume>),
}

impl ResumeState {
    /// A fresh state for `area`; activity, sleep, workouts and files resume.
    fn for_area(area: Area) -> Self {
        match area {
            Area::Activity => Self::Activity(ActivityResume::default()),
            Area::Sleep => Self::Sleep(SleepResume::default()),
            Area::Workouts => Self::Workouts(Box::default()),
            Area::Files => Self::Files(Box::default()),
            _ => Self::None,
        }
    }

    /// Finished items; zero for areas without a resume state.
    fn completed(&self) -> usize {
        match self {
            Self::None => 0,
            Self::Activity(state) => state.completed(),
            Self::Sleep(state) => state.completed(),
            Self::Workouts(state) => state.completed(),
            Self::Files(state) => state.completed(),
        }
    }
}

/// Reads one area with its own connection, resuming long areas across connections.
///
/// A resumable failure reconnects while the area's resume state grows. A connection that makes no
/// progress is retried once; a second stall fails the area with the text the Swift fetcher used. At
/// most [`MAX_CONNECTIONS_PER_AREA`] connections are opened per area.
#[expect(
    clippy::too_many_arguments,
    reason = "the runner carries the connection, window and progress state"
)]
async fn run_area<O: SessionOpener>(
    opener: &mut O,
    area: Area,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    workout_numbers: &mut Option<Vec<WorkoutNumbers>>,
    capture_capabilities: bool,
    captured_capabilities: &mut Option<serde_json::Value>,
    initial_pause: Duration,
    timing_enabled: bool,
) -> AreaRun {
    // `fetch all` hands the files area the workout list it already read; a standalone
    // `fetch files` lists the workouts on its own connection inside the files reader.
    let numbers = workout_numbers.as_deref();
    let mut resume = ResumeState::for_area(area);
    // Raw files accumulate across attempts: a resumed files run must keep what it already stored.
    let mut raw_files = Vec::new();
    let mut timing = AreaTiming::new(area, initial_pause);
    // Files timing also accumulates across reconnects, so a resumed transfer stays visible. When
    // the summary is off, no enabled ledger is allocated; `read_area` falls back to a disabled one.
    let mut files_timing =
        (timing_enabled && area == Area::Files).then(areas::files::FilesTiming::enabled);
    let mut attempts = 0_usize;
    let mut stalled = false;
    let mut last_completed = resume.completed();
    loop {
        if attempts >= MAX_CONNECTIONS_PER_AREA {
            timing.outcome = TimingOutcome::Error;
            timing.files = files_timing;
            return AreaRun {
                outcome: AreaOutcome::Error(format!(
                    "the area needed more than {MAX_CONNECTIONS_PER_AREA} connections"
                )),
                raw_files,
                unreachable: false,
                timing,
            };
        }
        attempts += 1;
        let deadline = area_deadline(options, area);
        let attempt = attempt_area(
            opener,
            area,
            options,
            progress,
            numbers,
            &mut resume,
            deadline,
            &mut raw_files,
            capture_capabilities,
            captured_capabilities,
            &mut timing,
            &mut files_timing,
        )
        .await;
        match attempt {
            Attempt::Done(value, numbers) => {
                if area == Area::Workouts
                    && let Some(numbers) = numbers
                {
                    *workout_numbers = Some(numbers);
                }
                timing.outcome = TimingOutcome::Ok;
                timing.files = files_timing;
                return AreaRun {
                    outcome: AreaOutcome::Ok(value),
                    raw_files,
                    unreachable: false,
                    timing,
                };
            }
            Attempt::Skipped(reason) => {
                timing.outcome = TimingOutcome::Skipped;
                timing.files = files_timing;
                return AreaRun {
                    outcome: AreaOutcome::Skipped(reason),
                    raw_files,
                    unreachable: false,
                    timing,
                };
            }
            Attempt::Failed(message) => {
                timing.outcome = TimingOutcome::Error;
                timing.files = files_timing;
                return AreaRun {
                    outcome: AreaOutcome::Error(message),
                    raw_files,
                    unreachable: false,
                    timing,
                };
            }
            Attempt::Unreachable(message) => {
                timing.outcome = TimingOutcome::Unreachable;
                timing.files = files_timing;
                return AreaRun {
                    outcome: AreaOutcome::Error(message),
                    raw_files,
                    unreachable: true,
                    timing,
                };
            }
            Attempt::Retry {
                message,
                session_refused,
            } => {
                let completed = resume.completed();
                if completed > last_completed {
                    progress.event(FetchEvent::Message(format!(
                        "connection ended after {completed} items ({message}); reconnecting to resume"
                    )));
                    if !options.pause_between_areas.is_zero() {
                        let pause_started = Instant::now();
                        sleep(options.pause_between_areas).await;
                        timing.pause += pause_started.elapsed();
                    }
                    last_completed = completed;
                    stalled = false;
                } else if stalled {
                    timing.outcome = TimingOutcome::Error;
                    timing.files = files_timing;
                    // Name the cause the caller can act on: a refusal means the watch ended the
                    // session, while a silent drop/timeout means the link itself went away. Both
                    // stop here after one retry, but "refused" would be false for the second.
                    let reason = if session_refused {
                        "the watch refused further commands on a fresh session".to_owned()
                    } else {
                        format!("the watch stopped answering after a reconnect: {message}")
                    };
                    return AreaRun {
                        outcome: AreaOutcome::Error(reason),
                        raw_files,
                        unreachable: false,
                        timing,
                    };
                } else {
                    progress.event(FetchEvent::Message(if session_refused {
                        "the watch refused further commands; reconnecting for this area".to_owned()
                    } else {
                        format!(
                            "the connection ended again ({message}); reconnecting for this area"
                        )
                    }));
                    stalled = true;
                }
            }
        }
    }
}

/// The deadline for one attempt, captured before `open()`.
///
/// The files area keeps [`FILE_START_MARGIN`] free at the end: starting a file that cannot finish
/// would only waste the connection.
fn area_deadline(options: &FetchOptions, area: Area) -> Option<tokio::time::Instant> {
    options.session_budget.map(|budget| {
        let budget = if area == Area::Files {
            budget.saturating_sub(FILE_START_MARGIN)
        } else {
            budget
        };
        tokio::time::Instant::now() + budget
    })
}

/// Opens a session, verifies it is read-only and runs the area reader.
#[expect(
    clippy::too_many_arguments,
    reason = "the runner carries the connection, window and progress state"
)]
async fn attempt_area<O: SessionOpener>(
    opener: &mut O,
    area: Area,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    numbers: Option<&[WorkoutNumbers]>,
    resume: &mut ResumeState,
    deadline: Option<tokio::time::Instant>,
    raw_files: &mut Vec<areas::files::RawFile>,
    capture_capabilities: bool,
    captured_capabilities: &mut Option<serde_json::Value>,
    timing: &mut AreaTiming,
    files_timing: &mut Option<areas::files::FilesTiming>,
) -> Attempt {
    // The budget starts before `open()` so authentication is inside it.
    let mut budget = match deadline {
        Some(deadline) => ConnectionBudget::until(deadline),
        None => ConnectionBudget::unlimited(),
    };
    timing.connections = timing.connections.saturating_add(1);
    let open_started = Instant::now();
    let opened = opener.open(area).await;
    timing.open += open_started.elapsed();
    let mut session = match opened {
        Ok(session) => session,
        Err(error) => {
            // The classification is typed, never parsed from the error's prose: an open that
            // never reached an authenticated session is a dead link, not an area problem. Whether
            // that ends the whole run is the caller's decision (`stop_when_unreachable` and the
            // consecutive count live in `fetch_areas`).
            return if error.is_unreachable() {
                Attempt::Unreachable(error.to_string())
            } else {
                Attempt::Failed(error.to_string())
            };
        }
    };
    if session.request_intent() != SessionIntent::Fetch(area) {
        session.close().await;
        return Attempt::Failed("fetch requires a read-only session (it never binds)".to_owned());
    }
    // The device session already discovered the map during authentication. Shaping that
    // in-memory data sends nothing and opens no connection; the first successful device session
    // wins, so a reconnect never replaces a document the caller already has.
    if capture_capabilities && area == Area::Device && captured_capabilities.is_none() {
        *captured_capabilities =
            serialize(areas::capabilities::summarize(session.capabilities())).ok();
    }
    // Data sessions repeat `07/0B`, `2C/04`, …; the framing channel refuses a repeated key unless
    // the session allows it (`HuaweiCommandSession.allowsRepeatedRequests`).
    session
        .channel_mut()
        .wire_mut()
        .set_allows_repeated_requests(true);

    let read_started = Instant::now();
    let result = read_area(
        &mut session,
        area,
        options,
        progress,
        numbers,
        raw_files,
        resume,
        &mut budget,
        files_timing,
    )
    .await;
    timing.read += read_started.elapsed();
    session.close().await;
    match result {
        Ok((value, numbers)) => Attempt::Done(value, numbers),
        Err(AreaError::Unsupported(reason)) => Attempt::Skipped(reason),
        Err(error) if error.is_resumable() => Attempt::Retry {
            message: error.to_string(),
            session_refused: error.is_session_too_long(),
        },
        Err(error) => Attempt::Failed(error.to_string()),
    }
}

/// Reads one area over an authenticated session and serialises its typed result.
///
/// `raw_files` collects the files area's completed transfers even when the read fails later, so a
/// later sub-read error never loses bytes the CLI could have stored.
#[expect(
    clippy::too_many_arguments,
    reason = "the runner carries the connection, window and progress state"
)]
async fn read_area(
    session: &mut AuthenticatedSession,
    area: Area,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    numbers: Option<&[WorkoutNumbers]>,
    raw_files: &mut Vec<areas::files::RawFile>,
    resume: &mut ResumeState,
    budget: &mut ConnectionBudget,
    files_timing: &mut Option<areas::files::FilesTiming>,
) -> Result<(serde_json::Value, Option<Vec<WorkoutNumbers>>), AreaError> {
    let window = options.window_for(area);
    let reader = options.reader;
    let mut workout_numbers = None;
    let value = match area {
        Area::Capabilities => serialize(areas::capabilities::summarize(session.capabilities()))?,
        Area::Device => serialize(areas::device::read(session).await?)?,
        Area::Activity => {
            let ResumeState::Activity(state) = resume else {
                return Err(AreaError::Malformed(
                    "activity read has no resume state".to_owned(),
                ));
            };
            serialize(
                areas::activity::read_resuming(session, window, progress, state, budget).await?,
            )?
        }
        Area::Sleep => {
            let ResumeState::Sleep(state) = resume else {
                return Err(AreaError::Malformed(
                    "sleep read has no resume state".to_owned(),
                ));
            };
            serialize(areas::sleep::read_resuming(session, window, progress, state, budget).await?)?
        }
        Area::Workouts => {
            let ResumeState::Workouts(state) = resume else {
                return Err(AreaError::Malformed(
                    "workouts read has no resume state".to_owned(),
                ));
            };
            let workouts = areas::workouts::read_resuming(
                session,
                window,
                reader,
                &options.skip_workout_details,
                progress,
                state.as_mut(),
                budget,
            )
            .await?;
            workout_numbers = Some(workouts.numbers.clone());
            serialize(workouts)?
        }
        Area::Alarms => serialize(areas::alarms::read(session).await?)?,
        Area::Watchfaces => serialize(areas::watchface::read(session).await?)?,
        Area::Apps => serialize(areas::apps::read(session).await?)?,
        Area::Music => serialize(areas::music::read(session).await?)?,
        Area::Contacts => serialize(areas::contacts::read(session).await?)?,
        Area::P2p => serialize(areas::p2p::read(session, window, progress).await?)?,
        Area::Files => {
            let ResumeState::Files(state) = resume else {
                return Err(AreaError::Malformed(
                    "files read has no resume state".to_owned(),
                ));
            };
            let timing = files_timing.get_or_insert_with(areas::files::FilesTiming::disabled);
            let files = areas::files::read_resuming_timed(
                session,
                window,
                reader,
                numbers,
                &options.skip_workout_trajectories,
                progress,
                raw_files,
                state.as_mut(),
                budget,
                timing,
            )
            .await?;
            serialize(files)?
        }
    };
    Ok((value, workout_numbers))
}

/// Serialises one typed area result, reporting a failure as a malformed area.
fn serialize<T: Serialize>(value: T) -> Result<serde_json::Value, AreaError> {
    serde_json::to_value(value).map_err(|error| {
        AreaError::Malformed(format!("the area result did not serialize: {error}"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(seconds: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0)
            .single()
            .expect("valid timestamp")
    }

    #[test]
    fn fetch_window_requires_an_ordered_positive_range() {
        assert!(FetchWindow::new(at(100), at(200), 10).is_ok());
        assert_eq!(
            FetchWindow::new(at(200), at(100), 10),
            Err(FetchWindowError::EmptyRange)
        );
        assert_eq!(
            FetchWindow::new(at(100), at(100), 10),
            Err(FetchWindowError::EmptyRange)
        );
        assert_eq!(
            FetchWindow::new(at(100), at(200), 0),
            Err(FetchWindowError::ZeroRecords)
        );
    }

    #[test]
    fn area_outcome_serializes_without_losing_its_state() {
        let value: AreaOutcome<u32> = AreaOutcome::Ok(7);
        assert!(value.is_ok());
        assert_eq!(value.clone().ok(), Some(7));
        let json = serde_json::to_string(&value).expect("serializes");
        assert_eq!(json, "{\"status\":\"ok\",\"detail\":7}");

        let skipped: AreaOutcome<u32> = AreaOutcome::Skipped("service 0x07".to_owned());
        assert!(!skipped.is_ok());
        let json = serde_json::to_string(&skipped).expect("serializes");
        assert!(json.contains("\"status\":\"skipped\""));
        assert_eq!(skipped.status(), AreaStatus::Skipped);
        assert_eq!(skipped.ok(), None);
    }

    #[test]
    fn a_reached_report_serializes_without_a_stop_key() {
        // The CLI never turns `stop_when_unreachable` on, so its JSON must not grow a field that
        // only a stopped run can explain.
        let window = FetchWindow::new(at(1_700_000_000), at(1_700_100_000), 10).expect("window");
        let report = FetchReport::new(&window);
        let json = serde_json::to_value(&report).expect("serializes");
        assert!(
            json.get("stopped").is_none(),
            "no stop key on a full run: {json}"
        );
        assert!(
            json.get("unreachableAreas").is_none(),
            "no unreachable list on a run that did not collect one: {json}"
        );
        assert!(json["since"].as_str().is_some());
        assert!(json["rawFiles"].is_null(), "raw files stay out of the JSON");
    }

    #[test]
    fn a_stopped_report_names_the_last_dead_area_and_keeps_the_skip_message() {
        let window = FetchWindow::new(at(1_700_000_000), at(1_700_100_000), 10).expect("window");
        let mut report = FetchReport::new(&window);
        // The stop names the last area of the consecutive run, and every dead open is listed.
        report.unreachable_areas = vec![
            Area::Activity.name().to_owned(),
            Area::Sleep.name().to_owned(),
        ];
        report.stopped = Some(FetchStop::Unreachable {
            area: Area::Sleep.name().to_owned(),
        });
        report.results.insert(
            Area::Workouts.name().to_owned(),
            AreaOutcome::Skipped(UNREACHABLE_AREA_SKIP.to_owned()),
        );
        let json = serde_json::to_value(&report).expect("serializes");
        assert_eq!(json["stopped"]["reason"], "unreachable");
        assert_eq!(json["stopped"]["area"], "sleep");
        assert_eq!(
            json["unreachableAreas"],
            serde_json::json!(["activity", "sleep"])
        );
        assert_eq!(json["results"]["workouts"]["status"], "skipped");
        assert_eq!(json["results"]["workouts"]["detail"], UNREACHABLE_AREA_SKIP);
    }

    #[test]
    fn the_sync_timing_switch_is_the_literal_one_only() {
        assert!(sync_timing_requested(Some("1")));
        assert!(sync_timing_requested(Some(" 1 ")));
        assert!(!sync_timing_requested(None));
        assert!(!sync_timing_requested(Some("")));
        assert!(!sync_timing_requested(Some("0")));
        assert!(!sync_timing_requested(Some("true")));
        assert!(!sync_timing_requested(Some("2")));
        assert_eq!(SYNC_TIMING_ENV, "HUABRIDGE_SYNC_TIMING");
        assert_eq!(SYNC_TIMING_TARGET, "huabridge_sync_timing");
    }

    fn timed_files(files: areas::files::FilesTiming) -> AreaTiming {
        AreaTiming {
            area: Area::Files,
            outcome: TimingOutcome::Ok,
            connections: 2,
            open: Duration::from_millis(1_500),
            read: Duration::from_millis(2_500),
            pause: Duration::from_millis(150),
            files: Some(files),
        }
    }

    #[test]
    fn an_area_summary_names_only_the_area_counts_and_durations() {
        let mut files = areas::files::FilesTiming::default();
        files.subreads.push(areas::files::FilesSubreadTiming {
            subread: "sleep",
            outcome: "ok",
            elapsed: Duration::from_millis(900),
            wait: Duration::from_millis(100),
            files: 1,
            bytes: 42,
        });
        files.transfers.push(areas::files::FileTransferTiming {
            kind: "gps",
            outcome: "ok",
            elapsed: Duration::from_millis(300),
            wait: Duration::from_millis(50),
            files: 1,
            bytes: 84,
        });
        let line = timed_files(files).summary();

        assert!(
            line.starts_with("sync timing area=files outcome=ok connections=2 "),
            "{line}"
        );
        assert!(line.contains("open_ms=1500.0"), "{line}");
        assert!(line.contains("read_ms=2500.0"), "{line}");
        assert!(line.contains("pause_ms=150.0"), "{line}");
        assert!(line.contains("total_ms=4150.0"), "{line}");
        assert!(line.contains("files=1 files_bytes=42 subreads=1"), "{line}");
        // The helper's labels are the only names that can appear: no file name, workout number,
        // Bluetooth address or health value.
        assert!(!line.contains(".bin"), "{line}");
        assert!(!line.contains("AA:BB"), "{line}");
        assert!(!line.contains("workout"), "{line}");
    }

    #[test]
    fn the_run_summary_totals_every_area_and_stays_empty_when_disabled() {
        let mut timing = SyncTiming::new(true);
        let mut files = areas::files::FilesTiming::default();
        files.subreads.push(areas::files::FilesSubreadTiming {
            subread: "stress",
            outcome: "ok",
            elapsed: Duration::from_millis(10),
            wait: Duration::ZERO,
            files: 1,
            bytes: 7,
        });
        timing.record(timed_files(files));
        timing.record(AreaTiming {
            area: Area::Activity,
            outcome: TimingOutcome::Skipped,
            connections: 0,
            open: Duration::ZERO,
            read: Duration::ZERO,
            pause: Duration::from_millis(5),
            files: None,
        });
        let line = timing.summary_for(Duration::from_millis(5_000));
        assert!(line.contains("wall_ms=5000.0"), "{line}");
        assert!(
            line.contains("areas=2 ok=1 skipped=1 error=0 unreachable=0"),
            "{line}"
        );
        assert!(line.contains("connections=2"), "{line}");
        assert!(line.contains("files=1 files_bytes=7"), "{line}");

        let mut disabled = SyncTiming::new(false);
        disabled.record(timed_files(areas::files::FilesTiming::default()));
        assert!(disabled.areas().is_empty());
        assert!(disabled.summary_for(Duration::ZERO).contains("areas=0"));
    }

    #[test]
    fn files_runs_last_and_every_area_can_be_requested() {
        let order = order_areas(&Area::ALL);
        assert_eq!(order.len(), Area::ALL.len());
        assert_eq!(order.last(), Some(&Area::Files));
        assert_eq!(order.first(), Some(&Area::Capabilities));
        assert_eq!(FETCH_ORDER.len(), Area::ALL.len());
        // A files-only run still puts files last (it is the only area).
        assert_eq!(order_areas(&[Area::Files]), vec![Area::Files]);
        // A subset keeps its order except for the files move.
        assert_eq!(
            order_areas(&[Area::Files, Area::Activity, Area::Sleep]),
            vec![Area::Activity, Area::Sleep, Area::Files]
        );
    }
}
