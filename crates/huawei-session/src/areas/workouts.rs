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
//! splits too and the lane requires it, so both do here.

use std::collections::VecDeque;

use serde::Serialize;

use huawei_proto::codec::workout::{
    self, CountReply, NumberListReply, PaceBlock, SamplePage, Section, SectionsReply, Spo2Block,
    WorkoutNumbers, WorkoutSummary, count_request, pace_request, page_limit, parse_count,
    parse_number_list, parse_pace, parse_sample_page, parse_sections, parse_spo2,
    parse_supports_new_steps, parse_totals, samples_request, sections_request, spo2_request,
    supports_new_steps_request, totals_request,
};

use super::{AreaError, epoch_seconds, ignoring_session_too_long, iso};
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow};

/// Largest window-split depth, from the `depth <= 5` guard in `HuaweiWorkoutReader.count`.
const MAX_SPLIT_DEPTH: u8 = 5;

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
    if !session
        .capabilities()
        .capabilities
        .supports_service(workout::SERVICE)
    {
        return Err(AreaError::Unsupported("service 0x17".to_owned()));
    }
    let supports_new_steps_capability = session
        .capabilities()
        .capabilities
        .supports_command(workout::SERVICE, workout::COMMAND_CAPABILITY);
    let new_steps = if supports_new_steps_capability {
        supports_new_steps(session).await?
    } else {
        false
    };

    let since = window.since;
    let until = window.until;
    let count = count_window(session, epoch_seconds(since), epoch_seconds(until), 0).await?;
    let numbers = number_list(session, window).await?;
    let mut result = WorkoutsRead {
        since: iso(since.timestamp()),
        until: iso(until.timestamp()),
        supports_new_step: new_steps,
        count,
        workouts: Vec::new(),
        numbers: numbers.clone(),
    };
    let total = numbers.len().min(window.max_records);
    for (position, numbers_for_workout) in numbers.into_iter().take(total).enumerate() {
        progress.event(FetchEvent::Message(format!(
            "workout {}/{}",
            position + 1,
            total
        )));
        result
            .workouts
            .push(read_workout(session, numbers_for_workout, new_steps, options).await?);
    }
    Ok(result)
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

/// Reads one workout's summary and every series the list announced.
async fn read_workout(
    session: &mut AuthenticatedSession,
    numbers: WorkoutNumbers,
    new_steps: bool,
    options: super::ReaderOptions,
) -> Result<WorkoutRead, AreaError> {
    let number = u16::try_from(numbers.number).unwrap_or(u16::MAX);
    let mut workout = WorkoutRead {
        number: numbers.number,
        summary: None,
        summary_error: None,
        has_trajectory_file: numbers.has_trajectories,
        pace: None,
        spo2: None,
        sections: None,
        data: None,
    };

    match totals(session, number).await {
        Ok(summary) => workout.summary = Some(summary),
        Err(error) if error.is_session_too_long() => return Err(error),
        Err(_) => workout.summary_error = Some("17/08 failed".to_owned()),
    }

    if numbers.pace_count > 0 {
        workout.pace = Some(pace(session, number, numbers.pace_count).await?);
    }
    if numbers.sp_o2_count > 0 {
        workout.spo2 = Some(spo2(session, number, numbers.sp_o2_count).await?);
    }
    if numbers.sections_count > 0 {
        workout.sections = Some(sections(session, number, numbers.sections_count).await?);
    }
    if options.include_workout_samples && numbers.data_count > 0 {
        let mut pages = Vec::new();
        for data_number in 0..numbers.data_count {
            let page_number = u16::try_from(data_number).unwrap_or(u16::MAX);
            let payload = samples_request(number, page_number, new_steps);
            let reply = match super::exchange(
                session,
                workout::SERVICE,
                workout::COMMAND_SAMPLES,
                &payload,
            )
            .await
            {
                Ok(reply) => reply,
                Err(error) if error.is_session_too_long() => return Err(error),
                // Swift's `try?` drops a failing page.
                Err(_) => continue,
            };
            if let Ok(page) = parse_sample_page(&reply, page_number) {
                pages.push(page);
            }
        }
        workout.data = Some(pages);
    }
    Ok(workout)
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

/// `17/0C`: every pace page the list announced, up to 500.
///
/// Port of `HuaweiWorkoutReader.pace(using:number:count:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
///
/// # Errors
///
/// A session-too-long rejection propagates; other page failures contribute no blocks, like the
/// Swift `continue`.
pub async fn pace(
    session: &mut AuthenticatedSession,
    number: u16,
    count: i64,
) -> Result<Vec<PaceBlock>, AreaError> {
    let mut blocks = Vec::new();
    for pace_number in 0..page_limit(count) {
        let payload = pace_request(number, u16::try_from(pace_number).unwrap_or(u16::MAX));
        let reply =
            super::exchange(session, workout::SERVICE, workout::COMMAND_PACE, &payload).await;
        let reply = match ignoring_session_too_long(reply)? {
            Some(reply) => reply,
            None => continue,
        };
        if let Ok(mut page) = parse_pace(&reply) {
            blocks.append(&mut page);
        }
    }
    Ok(blocks)
}

/// `17/14`: every SpO₂ page the list announced, up to 500.
///
/// Port of `HuaweiWorkoutReader.spo2(using:number:count:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
///
/// # Errors
///
/// A session-too-long rejection propagates; other page failures contribute no blocks.
pub async fn spo2(
    session: &mut AuthenticatedSession,
    number: u16,
    count: i64,
) -> Result<Vec<Spo2Block>, AreaError> {
    let mut blocks = Vec::new();
    for index in 0..page_limit(count) {
        let payload = spo2_request(number, u16::try_from(index).unwrap_or(u16::MAX));
        let reply =
            super::exchange(session, workout::SERVICE, workout::COMMAND_SPO2, &payload).await;
        let reply = match ignoring_session_too_long(reply)? {
            Some(reply) => reply,
            None => continue,
        };
        if let Ok(mut page) = parse_spo2(&reply) {
            blocks.append(&mut page);
        }
    }
    Ok(blocks)
}

/// `17/16`: every sections page the list announced, up to 500.
///
/// Port of `HuaweiWorkoutReader.sections(using:number:count:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). The documented "no more sections"
/// answer is a skipped page, not an error.
///
/// # Errors
///
/// A session-too-long rejection propagates; other page failures contribute no sections.
pub async fn sections(
    session: &mut AuthenticatedSession,
    number: u16,
    count: i64,
) -> Result<Vec<Section>, AreaError> {
    let mut sections = Vec::new();
    for index in 0..page_limit(count) {
        let payload = sections_request(number, u16::try_from(index).unwrap_or(u16::MAX));
        let reply = super::exchange(
            session,
            workout::SERVICE,
            workout::COMMAND_SECTIONS,
            &payload,
        )
        .await;
        let reply = match ignoring_session_too_long(reply)? {
            Some(reply) => reply,
            None => continue,
        };
        if let Ok(SectionsReply::Sections(mut page)) = parse_sections(&reply) {
            sections.append(&mut page);
        }
    }
    Ok(sections)
}
