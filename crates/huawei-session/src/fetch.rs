//! The `fetch` orchestrator: one authenticated connection per area, typed results per area.
//!
//! Port of `HuaweiWatchDataFetcher.fetch` and `HuaweiWatchDataFetcher.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiWatchDataFetcher.swift`), with the Rust-side rule from
//! `docs/data/README.md`: `fetch` opens one authenticated connection per area.
//!
//! Every connection submits the account (`1a/05`) after capability discovery, as Gadgetbridge
//! does; that is what keeps the Fit 4 from ending the connection about 26 s after it opens
//! (`docs/data/fit4-observed.md` quirk 8). A live run therefore opens one connection per area with
//! no host-imposed time budget. Activity, sleep, workouts and files keep a resume state anyway: a
//! genuine link drop — or a diagnostic budget passed through
//! [`FetchOptions::with_session_budget`] — reconnects and continues at the first item that was not
//! read. Files are heavier (one GPS file can take 2.5–6 s), so with a budget set that area stops
//! starting a file [`FILE_START_MARGIN`] before it ends. Progress is measured by the state's
//! `completed()` count; a connection that makes no progress is retried once before the area fails.
//!
//! Safety rules carried over from the Swift CLI:
//!
//! - `fetch` never binds: every session must be opened with [`SessionIntent::Fetch`], and
//!   [`run_area`] rejects a session whose [`SessionIntent`] is not the read-only intent for that
//!   area.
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
use crate::areas::files::FilesResume;
use crate::areas::sleep::SleepResume;
use crate::areas::workouts::WorkoutsResume;
use crate::areas::{self, AreaError, ConnectionBudget, ReaderOptions};
use crate::connect::{AuthenticatedSession, ConnectError, SessionIntent};

/// Default cap on indexed records (`--max-records`), from `HuaweiFetchOptions.maxRecords`.
pub const DEFAULT_MAX_RECORDS: usize = 2_000;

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
/// `fetch` never binds, so [`open`](Self::open) must use [`SessionIntent::Fetch`]; [`run_area`]
/// verifies it. The CLI implements this over [`crate::connect_device`] with the real transport, the
/// tests over [`huawei_sim::SimTransport`].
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
///
/// With [`FetchOptions::capture_capabilities`] on and `capabilities` absent from `areas`, the
/// `device` session's already-discovered map is added to the report under `capabilities` without
/// a request or an extra connection. The returned map has no [`FetchEvent`] of its own.
pub async fn fetch_areas<O: SessionOpener>(
    opener: &mut O,
    areas: &[Area],
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
) -> FetchReport {
    let mut report = FetchReport::new(&options.window);
    let mut workout_numbers: Option<Vec<WorkoutNumbers>> = None;
    // A requested `capabilities` area is a real read; only an unrequested one is captured from
    // the `device` session (see `FetchOptions::capture_capabilities`).
    let capture = options.capture_capabilities && !areas.contains(&Area::Capabilities);
    let mut captured_capabilities = None;
    for (position, area) in order_areas(areas).into_iter().enumerate() {
        if position > 0 && !options.pause_between_areas.is_zero() {
            sleep(options.pause_between_areas).await;
        }
        progress.event(FetchEvent::AreaStarted(area));
        let (outcome, raw_files) = run_area(
            opener,
            area,
            options,
            progress,
            &mut workout_numbers,
            capture,
            &mut captured_capabilities,
        )
        .await;
        progress.event(FetchEvent::AreaFinished {
            area,
            status: outcome.status(),
        });
        report.raw_files.extend(raw_files);
        report.results.insert(area.name().to_owned(), outcome);
    }
    if let Some(value) = captured_capabilities {
        report
            .results
            .insert(Area::Capabilities.name().to_owned(), AreaOutcome::Ok(value));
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
    Done(serde_json::Value, Option<Vec<WorkoutNumbers>>),
    /// The gate is not set.
    Skipped(String),
    /// A resumable failure; the string is the error's short text and carries no wire bytes.
    Retry(String),
    /// The area failed.
    Failed(String),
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
async fn run_area<O: SessionOpener>(
    opener: &mut O,
    area: Area,
    options: &FetchOptions,
    progress: &mut dyn FetchProgressSink,
    workout_numbers: &mut Option<Vec<WorkoutNumbers>>,
    capture_capabilities: bool,
    captured_capabilities: &mut Option<serde_json::Value>,
) -> (AreaOutcome<serde_json::Value>, Vec<areas::files::RawFile>) {
    // `fetch all` hands the files area the workout list it already read; a standalone
    // `fetch files` lists the workouts on its own connection inside the files reader.
    let numbers = workout_numbers.as_deref();
    let mut resume = ResumeState::for_area(area);
    // Raw files accumulate across attempts: a resumed files run must keep what it already stored.
    let mut raw_files = Vec::new();
    let mut attempts = 0_usize;
    let mut stalled = false;
    let mut last_completed = resume.completed();
    loop {
        if attempts >= MAX_CONNECTIONS_PER_AREA {
            return (
                AreaOutcome::Error(format!(
                    "the area needed more than {MAX_CONNECTIONS_PER_AREA} connections"
                )),
                raw_files,
            );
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
        )
        .await;
        match attempt {
            Attempt::Done(value, numbers) => {
                if area == Area::Workouts
                    && let Some(numbers) = numbers
                {
                    *workout_numbers = Some(numbers);
                }
                return (AreaOutcome::Ok(value), raw_files);
            }
            Attempt::Skipped(reason) => return (AreaOutcome::Skipped(reason), raw_files),
            Attempt::Failed(message) => return (AreaOutcome::Error(message), raw_files),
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
                        raw_files,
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
#[allow(clippy::too_many_arguments)]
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
) -> Attempt {
    // The budget starts before `open()` so authentication is inside it.
    let mut budget = match deadline {
        Some(deadline) => ConnectionBudget::until(deadline),
        None => ConnectionBudget::unlimited(),
    };
    let mut session = match opener.open(area).await {
        Ok(session) => session,
        Err(error) => return Attempt::Failed(error.to_string()),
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

    let result = read_area(
        &mut session,
        area,
        options,
        progress,
        numbers,
        raw_files,
        resume,
        &mut budget,
    )
    .await;
    session.close().await;
    match result {
        Ok((value, numbers)) => Attempt::Done(value, numbers),
        Err(AreaError::Unsupported(reason)) => Attempt::Skipped(reason),
        Err(error) if error.is_resumable() => Attempt::Retry(error.to_string()),
        Err(error) => Attempt::Failed(error.to_string()),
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
            let ResumeState::Files(state) = resume else {
                return Err(AreaError::Malformed(
                    "files read has no resume state".to_owned(),
                ));
            };
            let files = areas::files::read_resuming(
                session,
                window,
                reader,
                numbers,
                progress,
                raw_files,
                state.as_mut(),
                budget,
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
