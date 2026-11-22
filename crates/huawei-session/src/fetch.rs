//! The `fetch` orchestrator: one authenticated connection per area, typed results per area.
//!
//! Port of `HuaweiWatchDataFetcher.fetch` and `HuaweiWatchDataFetcher.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiWatchDataFetcher.swift`), with the Rust-side rule from
//! `docs/data/README.md`: "the watch starts rejecting commands after a long single session
//! (`0x000186A4`), so `fetch` opens one authenticated connection per area with a short pause
//! between them."
//!
//! The development Fit 4 also ends a connection on a wall-clock limit (26–30 s). Activity, sleep
//! and workouts keep a resume state across connections: a live run gives each connection a
//! [`LIVE_SESSION_BUDGET`] and, when the budget or the watch ends it, reconnects and continues at
//! the first item that was not read. Progress is measured by the state's `completed()` count; a
//! connection that makes no progress is retried once before the area fails.
//!
//! Safety rules carried over from the Swift CLI:
//!
//! - `fetch` never binds and never submits the account: every session must be opened with
//!   [`SessionIntent::Fetch`], and [`run_area`] rejects a session whose [`SessionIntent`] is not
//!   the read-only intent for that area.
//! - One area's failure never stops the run; [`AreaOutcome`] carries `error` and `skipped` per area.
//! - `files` runs last.
//! - If an area still hits `0x000186A4`, a broken link or a spent budget, the fetcher closes the
//!   connection, opens a fresh one and resumes the area. Non-resumable areas are retried once.

use std::collections::BTreeMap;
use std::future::Future;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use tokio::time::sleep;

use huawei_proto::codec::workout::WorkoutNumbers;
use huawei_proto::policy::Area;

use crate::areas::activity::ActivityResume;
use crate::areas::sleep::SleepResume;
use crate::areas::workouts::WorkoutsResume;
use crate::areas::{self, AreaError, ConnectionBudget, ReaderOptions};
use crate::connect::{AuthenticatedSession, ConnectError, SessionIntent};

/// Default cap on indexed records (`--max-records`), from `HuaweiFetchOptions.maxRecords`.
pub const DEFAULT_MAX_RECORDS: usize = 2_000;

/// Per-connection time budget for live runs.
///
/// The development Fit 4 was observed on 2026-11-22 to end every authenticated connection 26–30 s
/// after it opened. The budget is measured from before `open()` (authentication takes about 2–3 s),
/// so 22 s leaves time to finish the in-flight request and reconnect before the watch does it.
pub const LIVE_SESSION_BUDGET: Duration = Duration::from_secs(22);

/// Hard cap on attempts for one area, so a watch that always ends the connection cannot loop
/// forever.
const MAX_CONNECTIONS_PER_AREA: usize = 40;

/// Pause between two area connections.
///
/// The real watch needs a moment to accept a new link and refuses commands after a long session
/// (`0x000186A4`). 1.5 s is what the Swift CLI waited between areas against the real Fit 4
/// (`CommandLine.swift`); keep it until a live trace shows a shorter pause is safe. Tests pass
/// [`Duration::ZERO`].
pub const DEFAULT_PAUSE_BETWEEN_AREAS: Duration = Duration::from_millis(1500);

/// Time window and record cap for one `fetch` run.
///
/// Port of `HuaweiFetchOptions` (`macos/Sources/HuaweiWatchData/HuaweiWatchData.swift`); the raw
/// output directory and the sample switches stay in the caller.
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
/// Port of the per-area `error`/`skipped` entries in `HuaweiWatchDataFetcher`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchDataFetcher.swift`).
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
/// Port of the `progress: (String) -> Void` closure `HuaweiFetchOptions` carries, made explicit so
/// both front ends can forward the area boundaries and the Swift reader's per-record lines.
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

/// Everything one `fetch` run needs.
///
/// Port of `HuaweiFetchOptions` without the raw-output directory (the CLI owns the sample store)
/// and with the per-area pause the live watch needs.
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
    /// Live runs pass [`LIVE_SESSION_BUDGET`]; tests and the simulator leave it `None`.
    pub session_budget: Option<Duration>,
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

    /// Overrides the pause between area connections (tests pass `Duration::ZERO`).
    #[must_use]
    pub fn with_pause(mut self, pause: Duration) -> Self {
        self.pause_between_areas = pause;
        self
    }

    /// Sets the per-connection time budget (live runs pass `Some(LIVE_SESSION_BUDGET)`).
    #[must_use]
    pub fn with_session_budget(mut self, budget: Option<Duration>) -> Self {
        self.session_budget = budget;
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
            raw_files: Vec::new(),
        }
    }

    /// The outcome of one area.
    #[must_use]
    pub fn area(&self, area: Area) -> Option<&AreaOutcome<serde_json::Value>> {
        self.results.get(area.name())
    }
}

/// Opens one authenticated, read-only session per area.
///
/// `fetch` never binds and never submits the account, so [`open`](Self::open) must use
/// [`SessionIntent::Fetch`]; [`run_area`] verifies it. The CLI implements this over
/// [`crate::connect_device`] with the real transport, the tests over
/// [`huawei_sim::SimTransport`].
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
/// Port of `HuaweiWatchDataFetcher.fetch` for `HuaweiDataArea.all`.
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
/// Port of `HuaweiWatchDataFetcher.fetch` (`HuaweiWatchDataFetcher.swift`). The workout list is
/// cached for the files area, so `fetch all` does not ask for it twice; a `fetch files` run opens
/// one extra read-only workouts connection to list the trajectories, because the files intent may
/// not send `17/07` (`huawei_proto::policy`).
pub async fn fetch_areas<O: SessionOpener>(
    opener: &mut O,
    areas: &[Area],
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
) -> FetchReport {
    let mut report = FetchReport::new(&options.window);
    let mut workout_numbers: Option<Vec<WorkoutNumbers>> = None;
    for (position, area) in order_areas(areas).into_iter().enumerate() {
        if position > 0 && !options.pause_between_areas.is_zero() {
            sleep(options.pause_between_areas).await;
        }
        progress.event(FetchEvent::AreaStarted(area));
        let (outcome, raw_files) =
            run_area(opener, area, options, progress, &mut workout_numbers).await;
        progress.event(FetchEvent::AreaFinished {
            area,
            status: outcome.status(),
        });
        report.raw_files.extend(raw_files);
        report.results.insert(area.name().to_owned(), outcome);
    }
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
    Done(
        serde_json::Value,
        Vec<areas::files::RawFile>,
        Option<Vec<WorkoutNumbers>>,
    ),
    /// The gate is not set.
    Skipped(String),
    /// A resumable failure; the string is the error's short text and carries no wire bytes.
    Retry(String),
    /// The area failed, with the raw files it completed before the failure.
    Failed(String, Vec<areas::files::RawFile>),
}

/// Resume state kept across connections for the three long areas.
enum ResumeState {
    /// Areas that are read in one connection (everything else).
    None,
    Activity(ActivityResume),
    Sleep(SleepResume),
    Workouts(Box<WorkoutsResume>),
}

impl ResumeState {
    /// A fresh state for `area`; only activity, sleep and workouts resume.
    fn for_area(area: Area) -> Self {
        match area {
            Area::Activity => Self::Activity(ActivityResume::default()),
            Area::Sleep => Self::Sleep(SleepResume::default()),
            Area::Workouts => Self::Workouts(Box::default()),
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
        }
    }
}

/// Reads one area with its own connection, resuming long areas across connections.
///
/// A resumable failure reconnects while the area's resume state grows. A connection that makes no
/// progress is retried once; a second stall fails the area with the text the Swift fetcher used. At
/// most [`MAX_CONNECTIONS_PER_AREA`] connections are opened per area.
async fn run_area<O: SessionOpener>(
    opener: &mut O,
    area: Area,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    workout_numbers: &mut Option<Vec<WorkoutNumbers>>,
) -> (AreaOutcome<serde_json::Value>, Vec<areas::files::RawFile>) {
    // `fetch all` hands the files area the workout list it already read; a standalone
    // `fetch files` lists the workouts on its own connection inside the files reader.
    let numbers = workout_numbers.as_deref();
    let mut resume = ResumeState::for_area(area);
    let mut attempts = 0_usize;
    let mut stalled = false;
    let mut last_completed = resume.completed();
    loop {
        if attempts >= MAX_CONNECTIONS_PER_AREA {
            return (
                AreaOutcome::Error(format!(
                    "the area needed more than {MAX_CONNECTIONS_PER_AREA} connections"
                )),
                Vec::new(),
            );
        }
        attempts += 1;
        let deadline = options
            .session_budget
            .map(|budget| tokio::time::Instant::now() + budget);
        let attempt = attempt_area(
            opener,
            area,
            options,
            progress,
            numbers,
            &mut resume,
            deadline,
        )
        .await;
        match attempt {
            Attempt::Done(value, raw_files, numbers) => {
                if area == Area::Workouts
                    && let Some(numbers) = numbers
                {
                    *workout_numbers = Some(numbers);
                }
                return (AreaOutcome::Ok(value), raw_files);
            }
            Attempt::Skipped(reason) => return (AreaOutcome::Skipped(reason), Vec::new()),
            Attempt::Failed(message, raw_files) => {
                return (AreaOutcome::Error(message), raw_files);
            }
            Attempt::Retry(reason) => {
                let completed = resume.completed();
                if completed > last_completed {
                    progress.event(FetchEvent::Message(format!(
                        "connection ended after {completed} items ({reason}); reconnecting to resume"
                    )));
                    if !options.pause_between_areas.is_zero() {
                        sleep(options.pause_between_areas).await;
                    }
                    last_completed = completed;
                    stalled = false;
                } else if stalled {
                    return (
                        AreaOutcome::Error(
                            "the watch refused further commands on a fresh session".to_owned(),
                        ),
                        Vec::new(),
                    );
                } else {
                    progress.event(FetchEvent::Message(
                        "the watch refused further commands; reconnecting for this area".to_owned(),
                    ));
                    stalled = true;
                }
            }
        }
    }
}

/// Opens a session, verifies it is read-only and runs the area reader.
async fn attempt_area<O: SessionOpener>(
    opener: &mut O,
    area: Area,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    numbers: Option<&[WorkoutNumbers]>,
    resume: &mut ResumeState,
    deadline: Option<tokio::time::Instant>,
) -> Attempt {
    // The budget starts before `open()` so authentication is inside it.
    let mut budget = match deadline {
        Some(deadline) => ConnectionBudget::until(deadline),
        None => ConnectionBudget::unlimited(),
    };
    let mut session = match opener.open(area).await {
        Ok(session) => session,
        Err(error) => return Attempt::Failed(error.to_string(), Vec::new()),
    };
    if session.request_intent() != SessionIntent::Fetch(area) {
        session.close().await;
        return Attempt::Failed(
            "fetch requires a read-only session (it never binds or submits the account)".to_owned(),
            Vec::new(),
        );
    }
    // Data sessions repeat `07/0B`, `2C/04`, …; the framing channel refuses a repeated key unless
    // the session allows it (`HuaweiCommandSession.allowsRepeatedRequests`).
    session
        .channel_mut()
        .wire_mut()
        .set_allows_repeated_requests(true);

    let mut raw_files = Vec::new();
    let result = read_area(
        &mut session,
        area,
        options,
        progress,
        numbers,
        &mut raw_files,
        resume,
        &mut budget,
    )
    .await;
    session.close().await;
    match result {
        Ok((value, numbers)) => Attempt::Done(value, raw_files, numbers),
        Err(AreaError::Unsupported(reason)) => Attempt::Skipped(reason),
        Err(error) if error.is_resumable() => Attempt::Retry(error.to_string()),
        Err(error) => Attempt::Failed(error.to_string(), raw_files),
    }
}

/// Reads one area over an authenticated session and serialises its typed result.
///
/// `raw_files` collects the files area's completed transfers even when the read fails later, so a
/// later sub-read error never loses bytes the CLI could have stored.
#[allow(clippy::too_many_arguments)]
async fn read_area(
    session: &mut AuthenticatedSession,
    area: Area,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    numbers: Option<&[WorkoutNumbers]>,
    raw_files: &mut Vec<areas::files::RawFile>,
    resume: &mut ResumeState,
    budget: &mut ConnectionBudget,
) -> Result<(serde_json::Value, Option<Vec<WorkoutNumbers>>), AreaError> {
    let window = &options.window;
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
            let files =
                areas::files::read(session, window, reader, numbers, progress, raw_files).await?;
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
