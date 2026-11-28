//! Workout area (`17`): summaries, sample pages, pace, SpO₂ and sections.
//!
//! Port of `HuaweiWorkoutReader.read`, `count`, `numberList`, `workouts`, `totals`, `data`, `pace`,
//! `spo2` and `sections` (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
//! `service/devices/huawei/HuaweiWorkoutSyncManager.java`,
//! `service/devices/huawei/HuaweiWorkoutGbParser.java`, `devices/huawei/packets/Workout.java` and
//! `docs/data/workouts.md`.
//!
//! Fit 4 quirk 3 (`docs/data/fit4-observed.md`): a wide `17/07` window is answered with
//! `0x0001E079`; the reader splits the window and retries, at most five levels deep. The Swift
//! `count` splits; `numberList` does not, but `docs/data/fit4-observed.md` says the list reader
//! splits too and the lane requires it, so both do here. Gadgetbridge does the same on a count
//! error (`HuaweiWorkoutSyncManager.syncSmallerTimeslot`), so the split is general behaviour, not a
//! gated quirk: an unverified model gets the same retry instead of a false empty result.
//!
//! Long reads resume across connections (lane RR): [`read_resuming`] keeps the `17/15` answer, the
//! count, the list and each completed workout in a [`WorkoutsResume`], plus the stage and page of
//! the workout under construction. A workout whose sample pages do not fit in one connection
//! continues on the next one. The workout sub-requests are keyed by workout number
//! (`HuaweiWorkoutSyncManager` sends `17/08`, `17/0A`, `17/0C`, `17/14`, `17/16` without a
//! per-connection preamble), so only a new range read re-sends `17/07`.

use std::collections::VecDeque;

use serde::Serialize;

use huabridge_proto::codec::encoding::WatchError;
use huabridge_proto::codec::workout::{
    self, CountReply, NumberListReply, PaceBlock, SamplePage, Section, SectionsReply, Spo2Block,
    WorkoutNumbers, WorkoutSummary, count_request, pace_request, page_limit, parse_count,
    parse_number_list, parse_pace, parse_sample_page, parse_sections, parse_spo2,
    parse_supports_new_steps, parse_totals, samples_request, sections_request, spo2_request,
    supports_new_steps_request, totals_request,
};
use huabridge_proto::tlv::Tlv;

use super::{AreaError, ConnectionBudget, epoch_seconds, ignoring_item_failure, iso};
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow};

/// Largest window-split depth, from the `depth <= 5` guard in `HuaweiWorkoutReader.count`.
const MAX_SPLIT_DEPTH: u8 = 5;

/// Turns a `7f = 0x000186A4` page reply into the resumable session-too-long error.
///
/// `parse_sections` folds every `7f` code other than the documented "no more sections" into
/// `SectionsReply::Skipped`, so the readers check the raw code before they decide to tolerate a
/// page. A session-too-long reply means the page was never answered; the resume state must retry
/// it on the next connection instead of dropping it.
fn session_too_long(payload: &[u8]) -> Option<AreaError> {
    let tlv = Tlv::parse(payload).ok()?;
    let bytes = tlv.first(0x7f)?;
    let code = u32::from_be_bytes(<[u8; 4]>::try_from(bytes).ok()?);
    (code == WatchError::SESSION_TOO_LONG.code()).then_some(AreaError::SessionTooLong(code))
}

/// Result of the workout area.
///
/// Port of the dictionary `HuaweiWorkoutReader.read` builds
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutsRead {
    /// Window start in ISO 8601.
    pub since: String,
    /// Window end in ISO 8601.
    pub until: String,
    /// `17/15` bit `0x02`: the sample requests carry `06 = 1`.
    pub supports_new_step: bool,
    /// The count the watch reported for the window.
    pub count: u32,
    /// One entry per workout, capped by `max_records`.
    pub workouts: Vec<WorkoutRead>,
    /// The raw `17/07` list, so the files area can fetch trajectories without a second connection.
    #[serde(skip)]
    pub numbers: Vec<WorkoutNumbers>,
}

/// One workout with its summary and optional series.
///
/// Port of one element of `HuaweiWorkoutReader.workouts`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). A failing summary is reported as
/// `summaryError`, a failing series page is dropped, exactly like the Swift `try?` calls.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutRead {
    /// `17/07` tag `06`: the workout number.
    pub number: i64,
    /// `17/08` summary, when it parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<WorkoutSummary>,
    /// `summaryError`: the `17/08` read failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary_error: Option<String>,
    /// `17/07` tag `0e`: a GPS and/or PDR file exists.
    pub has_trajectory_file: bool,
    /// `17/0C` pace blocks, when the list announced any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<Vec<PaceBlock>>,
    /// `17/14` SpO₂ points, when the list announced any.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[serde(rename = "spo2")]
    pub spo2: Option<Vec<Spo2Block>>,
    /// `17/16` sections, when the list announced any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<Vec<Section>>,
    /// `17/0A` sample pages, unless `--no-workout-samples`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Vec<SamplePage>>,
    /// Desktop-only proof that every requested detail page parsed.
    ///
    /// Absent unless `ReaderOptions::include_workout_completeness` is set, so the CLI JSON is
    /// byte-compatible. `Some(false)` means at least one summary/pace/SpO₂/sections/sample page
    /// was dropped by the reader's tolerated-failure path; the store must not skip that workout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail_complete: Option<bool>,
}

/// Where one workout is in its `17/08` → `17/0C` → `17/14` → `17/16` → `17/0A` sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Summary,
    Pace,
    Spo2,
    Sections,
    Data,
    Done,
}

/// One workout that is not finished yet.
#[derive(Debug)]
struct PartialWorkout {
    workout: WorkoutRead,
    stage: Stage,
    next: usize,
    /// True while every requested summary/series/sample page has parsed on every connection.
    complete: bool,
}

/// Everything one workout read has completed so far.
///
/// The preamble (`17/15`, the count and the list) is cached once; completed workouts live in
/// `done` and the workout under construction in `current`, with its stage and next page index.
#[derive(Debug, Default)]
pub struct WorkoutsResume {
    new_steps: Option<bool>,
    count: Option<u32>,
    numbers: Option<Vec<WorkoutNumbers>>,
    done: Vec<WorkoutRead>,
    current: Option<PartialWorkout>,
}

impl WorkoutsResume {
    /// Finished items, used by [`crate::fetch`] to detect progress between connections.
    ///
    /// Counts the cached preamble items, the finished workouts and the summary/pages already
    /// accumulated for the workout under construction. A workout keeps the same unit count when it
    /// moves from `current` to `done`, so the measure never decreases.
    #[must_use]
    pub fn completed(&self) -> usize {
        let mut completed = usize::from(self.new_steps.is_some())
            + usize::from(self.count.is_some())
            + usize::from(self.numbers.is_some());
        completed += self.done.iter().map(workout_units).sum::<usize>();
        if let Some(partial) = &self.current {
            completed += workout_units(&partial.workout);
        }
        completed
    }
}

/// Units one workout contributes to [`WorkoutsResume::completed`]: one summary plus one per page
/// or block that has been appended.
fn workout_units(workout: &WorkoutRead) -> usize {
    usize::from(workout.summary.is_some() || workout.summary_error.is_some())
        + workout.pace.as_ref().map_or(0, Vec::len)
        + workout.spo2.as_ref().map_or(0, Vec::len)
        + workout.sections.as_ref().map_or(0, Vec::len)
        + workout.data.as_ref().map_or(0, Vec::len)
}

/// Starts the result for one workout from its `17/07` entry.
fn new_partial(numbers: &WorkoutNumbers) -> PartialWorkout {
    PartialWorkout {
        workout: WorkoutRead {
            number: numbers.number,
            summary: None,
            summary_error: None,
            has_trajectory_file: numbers.has_trajectories,
            pace: None,
            spo2: None,
            sections: None,
            data: None,
            detail_complete: None,
        },
        stage: Stage::Summary,
        next: 0,
        complete: true,
    }
}

/// Reads the workouts inside the window.
///
/// Port of `HuaweiWorkoutReader.read(using:capabilities:options:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when service `0x17` is not advertised, a channel failure, or a
/// rejection of the count/list requests. Series failures are recorded or dropped per workout.
pub async fn read(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    options: super::ReaderOptions,
    progress: &mut dyn FetchProgressSink,
) -> Result<WorkoutsRead, AreaError> {
    let mut state = WorkoutsResume::default();
    let mut budget = ConnectionBudget::unlimited();
    read_resuming(
        session,
        window,
        options,
        &[],
        progress,
        &mut state,
        &mut budget,
    )
    .await
}

/// Reads (or continues reading) the workouts, keeping every completed item in `state`.
///
/// The preamble is cached in `state` and re-read only when it is missing; each workout resumes at
/// its saved stage and page, so a workout can span several connections.
///
/// # Errors
///
/// The same errors as [`read`]. A resumable error leaves the current workout and its pages in
/// `state`.
pub async fn read_resuming(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    options: super::ReaderOptions,
    skip_details: &[i64],
    progress: &mut dyn FetchProgressSink,
    state: &mut WorkoutsResume,
    budget: &mut ConnectionBudget,
) -> Result<WorkoutsRead, AreaError> {
    if !session
        .capabilities()
        .capabilities
        .supports_service(workout::SERVICE)
    {
        return Err(AreaError::Unsupported("service 0x17".to_owned()));
    }
    if state.new_steps.is_none() {
        let supports_new_steps_capability = session
            .capabilities()
            .capabilities
            .supports_command(workout::SERVICE, workout::COMMAND_CAPABILITY);
        state.new_steps = Some(if supports_new_steps_capability {
            supports_new_steps(session).await?
        } else {
            false
        });
    }
    let new_steps = state.new_steps.unwrap_or(false);

    if state.count.is_none() {
        state.count = Some(
            count_window(
                session,
                epoch_seconds(window.since),
                epoch_seconds(window.until),
                0,
            )
            .await?,
        );
    }
    if state.numbers.is_none() {
        state.numbers = Some(number_list(session, window).await?);
    }
    let numbers = state.numbers.clone().unwrap_or_default();
    // The list is always read over the window (it is one cheap `17/07`); the caller may already
    // hold some workouts completely, and their summaries and series are not fetched again.
    let selected: Vec<&WorkoutNumbers> = numbers
        .iter()
        .filter(|workout| !skip_details.contains(&workout.number))
        .collect();
    let total = selected.len().min(window.max_records);

    while state.done.len() < total {
        let position = state.done.len();
        if state.current.is_none() {
            progress.event(FetchEvent::Message(format!(
                "workout {}/{}",
                position + 1,
                total
            )));
            state.current = Some(new_partial(selected[position]));
        }
        let finished = {
            let Some(partial) = state.current.as_mut() else {
                return Err(AreaError::Malformed(
                    "workout resume state disappeared".to_owned(),
                ));
            };
            read_partial(
                session,
                selected[position],
                new_steps,
                options,
                partial,
                budget,
            )
            .await?;
            partial.stage == Stage::Done
        };
        if finished && let Some(mut partial) = state.current.take() {
            // The desktop-only proof is present only when this caller asked for it; the CLI's
            // report keeps its old shape.
            partial.workout.detail_complete = options
                .include_workout_completeness
                .then_some(partial.complete && options.include_workout_samples);
            state.done.push(partial.workout);
        }
    }

    let count = state.count.unwrap_or(0);
    Ok(WorkoutsRead {
        since: iso(window.since.timestamp()),
        until: iso(window.until.timestamp()),
        supports_new_step: new_steps,
        count,
        workouts: state.done.clone(),
        numbers,
    })
}

/// Advances one workout through its stages until it is done or the connection must end.
///
/// A resumable error returns before the next indexed request and leaves `partial` at the failed
/// stage/page, so the next connection retries exactly that request.
async fn read_partial(
    session: &mut AuthenticatedSession,
    numbers: &WorkoutNumbers,
    new_steps: bool,
    options: super::ReaderOptions,
    partial: &mut PartialWorkout,
    budget: &mut ConnectionBudget,
) -> Result<(), AreaError> {
    let PartialWorkout {
        workout,
        stage,
        next,
        complete,
    } = partial;
    let number = u16::try_from(numbers.number).unwrap_or(u16::MAX);
    loop {
        match *stage {
            Stage::Summary => {
                budget.check()?;
                match totals(session, number).await {
                    Ok(summary) => workout.summary = Some(summary),
                    Err(error) if error.is_resumable() => return Err(error),
                    Err(_) => {
                        workout.summary_error = Some("17/08 failed".to_owned());
                        *complete = false;
                    }
                }
                budget.completed_one();
                *stage = Stage::Pace;
                *next = 0;
            }
            Stage::Pace => {
                if numbers.pace_count <= 0 {
                    *stage = Stage::Spo2;
                    *next = 0;
                    continue;
                }
                let blocks = workout.pace.get_or_insert_with(Vec::new);
                *complete &=
                    pace(session, number, numbers.pace_count, next, blocks, budget).await?;
                *stage = Stage::Spo2;
                *next = 0;
            }
            Stage::Spo2 => {
                if numbers.sp_o2_count <= 0 {
                    *stage = Stage::Sections;
                    *next = 0;
                    continue;
                }
                let blocks = workout.spo2.get_or_insert_with(Vec::new);
                *complete &=
                    spo2(session, number, numbers.sp_o2_count, next, blocks, budget).await?;
                *stage = Stage::Sections;
                *next = 0;
            }
            Stage::Sections => {
                if numbers.sections_count <= 0 {
                    *stage = Stage::Data;
                    *next = 0;
                    continue;
                }
                let blocks = workout.sections.get_or_insert_with(Vec::new);
                *complete &= sections(
                    session,
                    number,
                    numbers.sections_count,
                    next,
                    blocks,
                    budget,
                )
                .await?;
                *stage = Stage::Data;
                *next = 0;
            }
            Stage::Data => {
                if !options.include_workout_samples || numbers.data_count <= 0 {
                    *stage = Stage::Done;
                    *next = 0;
                    continue;
                }
                let pages = workout.data.get_or_insert_with(Vec::new);
                *complete &= sample_pages(
                    session,
                    number,
                    numbers.data_count,
                    new_steps,
                    next,
                    pages,
                    budget,
                )
                .await?;
                *stage = Stage::Done;
                *next = 0;
            }
            Stage::Done => return Ok(()),
        }
    }
}

/// `17/15`: bit `0x02` of tag `01` means the sample requests carry `06 = 1`.
///
/// Port of `HuaweiWorkoutReader.supportsNewSteps(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
///
/// # Errors
///
/// Any channel failure or a rejection of `17/15`.
pub async fn supports_new_steps(session: &mut AuthenticatedSession) -> Result<bool, AreaError> {
    let payload = supports_new_steps_request();
    let reply = super::exchange(
        session,
        workout::SERVICE,
        workout::COMMAND_CAPABILITY,
        &payload,
    )
    .await?;
    Ok(parse_supports_new_steps(&reply)?)
}

/// The workout numbers in `window`, splitting on [`CountReply::WindowTooWide`].
///
/// Port of `HuaweiWorkoutReader.numberList` (`HuaweiWorkoutReader.swift`) plus the window split of
/// `count`; see the module note about the Swift list reader.
///
/// # Errors
///
/// Any channel failure or a rejection other than the documented too-wide code.
pub async fn number_list(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
) -> Result<Vec<WorkoutNumbers>, AreaError> {
    let mut numbers = Vec::new();
    let mut pending: VecDeque<(u32, u32, u8)> = VecDeque::new();
    pending.push_back((epoch_seconds(window.since), epoch_seconds(window.until), 0));
    while let Some((start, end, depth)) = pending.pop_front() {
        if end <= start {
            continue;
        }
        let payload = count_request(start, end);
        let reply =
            super::exchange(session, workout::SERVICE, workout::COMMAND_COUNT, &payload).await?;
        match parse_number_list(&reply)? {
            NumberListReply::Workouts(entries) => numbers.extend(entries),
            NumberListReply::WindowTooWide => {
                push_split(&mut pending, start, end, depth);
            }
        }
    }
    Ok(numbers)
}

/// The number of workouts in `window`, splitting on [`CountReply::WindowTooWide`].
///
/// Port of `HuaweiWorkoutReader.count(using:since:until:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`), including the `depth <= 5` guard
/// and the `end > start` check.
///
/// # Errors
///
/// Any channel failure or a rejection other than the documented too-wide code.
async fn count_window(
    session: &mut AuthenticatedSession,
    start: u32,
    end: u32,
    depth: u8,
) -> Result<u32, AreaError> {
    if depth > MAX_SPLIT_DEPTH || end <= start {
        return Ok(0);
    }
    let payload = count_request(start, end);
    let reply =
        super::exchange(session, workout::SERVICE, workout::COMMAND_COUNT, &payload).await?;
    match parse_count(&reply)? {
        CountReply::Count(count) => Ok(u32::from(count)),
        CountReply::WindowTooWide => {
            let middle = start + (end - start) / 2;
            let first = Box::pin(count_window(session, start, middle, depth + 1)).await?;
            let second = Box::pin(count_window(session, middle, end, depth + 1)).await?;
            Ok(first.saturating_add(second))
        }
    }
}

/// Queues the two halves of a too-wide window, first half first.
fn push_split(pending: &mut VecDeque<(u32, u32, u8)>, start: u32, end: u32, depth: u8) {
    if depth >= MAX_SPLIT_DEPTH {
        return;
    }
    let middle = start + (end - start) / 2;
    pending.push_front((middle, end, depth + 1));
    pending.push_front((start, middle, depth + 1));
}

/// `17/08`: the summary container for one workout.
///
/// Port of `HuaweiWorkoutReader.totals(using:number:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
///
/// # Errors
///
/// Any channel failure or a rejection of `17/08`.
pub async fn totals(
    session: &mut AuthenticatedSession,
    number: u16,
) -> Result<WorkoutSummary, AreaError> {
    let payload = totals_request(number);
    let reply =
        super::exchange(session, workout::SERVICE, workout::COMMAND_TOTALS, &payload).await?;
    Ok(parse_totals(&reply)?)
}

/// `17/0C`: every pace page from `next`, appending into `blocks` up to 500.
///
/// Port of `HuaweiWorkoutReader.pace(using:number:count:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). `next` is advanced as pages
/// complete, so a resumable error leaves it at the failed page.
///
/// # Errors
///
/// A resumable rejection propagates; other page failures contribute no blocks, like the Swift
/// `continue`. The return value is false when such a tolerated failure dropped a page, so the
/// caller can prove that the workout detail is complete.
pub async fn pace(
    session: &mut AuthenticatedSession,
    number: u16,
    count: i64,
    next: &mut usize,
    blocks: &mut Vec<PaceBlock>,
    budget: &mut ConnectionBudget,
) -> Result<bool, AreaError> {
    let total = page_limit(count);
    let mut complete = true;
    while *next < total {
        budget.check()?;
        let payload = pace_request(number, u16::try_from(*next).unwrap_or(u16::MAX));
        let reply =
            super::exchange(session, workout::SERVICE, workout::COMMAND_PACE, &payload).await;
        let reply = ignoring_item_failure(reply)?;
        if let Some(reply) = reply {
            if let Some(error) = session_too_long(&reply) {
                return Err(error);
            }
            match parse_pace(&reply) {
                Ok(mut page) => blocks.append(&mut page),
                Err(error) => {
                    let error = AreaError::from(error);
                    if error.is_resumable() {
                        return Err(error);
                    }
                    complete = false;
                }
            }
        } else {
            complete = false;
        }
        *next += 1;
        budget.completed_one();
    }
    Ok(complete)
}

/// `17/14`: every SpO₂ page from `next`, appending into `blocks` up to 500.
///
/// Port of `HuaweiWorkoutReader.spo2(using:number:count:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). `next` is advanced as pages
/// complete, so a resumable error leaves it at the failed page.
///
/// # Errors
///
/// A resumable rejection propagates; other page failures contribute no blocks. The return value
/// is false when a tolerated failure dropped a page.
pub async fn spo2(
    session: &mut AuthenticatedSession,
    number: u16,
    count: i64,
    next: &mut usize,
    blocks: &mut Vec<Spo2Block>,
    budget: &mut ConnectionBudget,
) -> Result<bool, AreaError> {
    let total = page_limit(count);
    let mut complete = true;
    while *next < total {
        budget.check()?;
        let payload = spo2_request(number, u16::try_from(*next).unwrap_or(u16::MAX));
        let reply =
            super::exchange(session, workout::SERVICE, workout::COMMAND_SPO2, &payload).await;
        let reply = ignoring_item_failure(reply)?;
        if let Some(reply) = reply {
            if let Some(error) = session_too_long(&reply) {
                return Err(error);
            }
            match parse_spo2(&reply) {
                Ok(mut page) => blocks.append(&mut page),
                Err(error) => {
                    let error = AreaError::from(error);
                    if error.is_resumable() {
                        return Err(error);
                    }
                    complete = false;
                }
            }
        } else {
            complete = false;
        }
        *next += 1;
        budget.completed_one();
    }
    Ok(complete)
}

/// `17/16`: every sections page from `next`, appending into `sections` up to 500.
///
/// Port of `HuaweiWorkoutReader.sections(using:number:count:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). The documented "no more sections"
/// answer is a skipped page, not an error. `next` is advanced as pages complete, so a resumable
/// error leaves it at the failed page.
///
/// # Errors
///
/// A resumable rejection propagates; other page failures contribute no sections. The return value
/// is false when a tolerated failure (including an unexpected `7f`) dropped a page; the documented
/// "no more sections" answer does not.
pub async fn sections(
    session: &mut AuthenticatedSession,
    number: u16,
    count: i64,
    next: &mut usize,
    sections: &mut Vec<Section>,
    budget: &mut ConnectionBudget,
) -> Result<bool, AreaError> {
    let total = page_limit(count);
    let mut complete = true;
    while *next < total {
        budget.check()?;
        let payload = sections_request(number, u16::try_from(*next).unwrap_or(u16::MAX));
        let reply = super::exchange(
            session,
            workout::SERVICE,
            workout::COMMAND_SECTIONS,
            &payload,
        )
        .await;
        let reply = ignoring_item_failure(reply)?;
        if let Some(reply) = reply {
            if let Some(error) = session_too_long(&reply) {
                return Err(error);
            }
            match parse_sections(&reply) {
                Ok(SectionsReply::Sections(mut page)) => sections.append(&mut page),
                // The documented "no more sections" answer is a settled page, not a failure.
                Ok(SectionsReply::NoMore) => {}
                // Some other rejection is tolerated by the reader but the page's sections are
                // missing; never call the workout complete.
                Ok(SectionsReply::Skipped) => complete = false,
                Err(error) => {
                    let error = AreaError::from(error);
                    if error.is_resumable() {
                        return Err(error);
                    }
                    complete = false;
                }
            }
        } else {
            complete = false;
        }
        *next += 1;
        budget.completed_one();
    }
    Ok(complete)
}

/// `17/0A`: every sample page from `next`, appending into `pages`.
///
/// The Swift reader's `try?` drops a failing page; here a non-resumable failure is dropped too,
/// while a resumable one propagates so the next connection retries the same page. `next` is
/// advanced only after a reply (or a tolerated failure), never before a resumable error.
async fn sample_pages(
    session: &mut AuthenticatedSession,
    number: u16,
    page_count: i64,
    new_steps: bool,
    next: &mut usize,
    pages: &mut Vec<SamplePage>,
    budget: &mut ConnectionBudget,
) -> Result<bool, AreaError> {
    let total = usize::try_from(page_count).unwrap_or(0);
    let mut complete = true;
    while *next < total {
        budget.check()?;
        let page_number = u16::try_from(*next).unwrap_or(u16::MAX);
        let payload = samples_request(number, page_number, new_steps);
        let reply = match super::exchange(
            session,
            workout::SERVICE,
            workout::COMMAND_SAMPLES,
            &payload,
        )
        .await
        {
            Ok(reply) => Some(reply),
            Err(error) if error.is_resumable() => return Err(error),
            // Swift's `try?` drops a failing page.
            Err(_) => None,
        };
        if let Some(reply) = reply {
            if let Some(error) = session_too_long(&reply) {
                return Err(error);
            }
            match parse_sample_page(&reply, page_number) {
                Ok(page) => pages.push(page),
                Err(error) => {
                    let error = AreaError::from(error);
                    if error.is_resumable() {
                        return Err(error);
                    }
                    complete = false;
                }
            }
        } else {
            complete = false;
        }
        *next += 1;
        budget.completed_one();
    }
    Ok(complete)
}
