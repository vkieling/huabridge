//! Activity area (`07`): daily totals and per-minute records.
//!
//! Port of `HuaweiActivityReader.read`, `totals`, `stepRecordCount` and `stepRecords`
//! (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
//! `devices/huawei/packets/FitnessData.java` and `docs/data/activity.md`.
//!
//! The codec in `huabridge_proto::codec::activity` owns the request/reply byte layouts; this module
//! runs the loop the Swift reader runs: totals first (best effort), then the record count, then
//! one indexed `07/0B` request per record, capped by `max_records`.
//!
//! Long reads resume across connections (lane RR): [`read_resuming`] keeps the completed totals and
//! records in an [`ActivityResume`] and continues at the first record that was not read. The watch
//! indexes `07/0B` inside the window of the last `07/0A` on the same connection, so every
//! connection re-sends the count.

use serde::Serialize;

use huabridge_proto::codec::activity::{
    self, DailyTotals, StepRecord, parse_step_count, parse_step_record, parse_totals,
    step_count_request, step_record_request, totals_request,
};

use super::{AreaError, ConnectionBudget, epoch_seconds, iso};
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow};

/// Result of the activity area.
///
/// Port of the dictionary `HuaweiActivityReader.read` builds
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`): the totals failure is carried as
/// `totalsError` instead of aborting the read.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityRead {
    /// Window start in ISO 8601.
    pub since: String,
    /// Window end in ISO 8601.
    pub until: String,
    /// `07/03` daily totals, when they parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub totals: Option<DailyTotals>,
    /// `07/03` failure text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub totals_error: Option<String>,
    /// Records the watch holds in the window (`07/0A`).
    pub record_count: u32,
    /// True when `record_count` exceeds `max_records`.
    pub records_truncated: bool,
    /// The records that were read.
    pub records: Vec<StepRecord>,
}

/// Everything one activity read has completed so far.
///
/// The outer [`Option`] on `totals` means the `07/03` read was attempted; the inner one means it
/// parsed. Records are pushed as soon as they are complete, so an error between two connections
/// keeps every finished item.
#[derive(Debug, Default)]
pub struct ActivityResume {
    totals: Option<Option<DailyTotals>>,
    totals_error: Option<String>,
    count: Option<u32>,
    records: Vec<StepRecord>,
}

impl ActivityResume {
    /// Finished items, used by [`crate::fetch`] to detect progress between connections.
    #[must_use]
    pub fn completed(&self) -> usize {
        self.records.len() + usize::from(self.totals.is_some())
    }
}

/// Reads daily totals and the per-minute records inside the window.
///
/// Port of `HuaweiActivityReader.read(using:options:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when service `0x07` is not advertised, a channel failure, or a
/// rejection of the count/record requests. A failing totals read is recorded in `totals_error`.
pub async fn read(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    progress: &mut dyn FetchProgressSink,
) -> Result<ActivityRead, AreaError> {
    let mut state = ActivityResume::default();
    let mut budget = ConnectionBudget::unlimited();
    read_resuming(session, window, progress, &mut state, &mut budget).await
}

/// Reads (or continues reading) the activity area, keeping every completed item in `state`.
///
/// A connection that stops between two records leaves `state` with the totals attempt and the
/// records read so far, so the next connection can continue at `records.len()`. The count is
/// re-sent on every connection because the watch indexes `07/0B` inside the last `07/0A` window;
/// if the watch reports a different count, the cached records are discarded because the indices
/// no longer refer to the same set.
///
/// # Errors
///
/// The same errors as [`read`]. A resumable error (a spent budget, a refused session or a broken
/// link) leaves the completed items in `state` and returns before the next indexed request.
pub async fn read_resuming(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    progress: &mut dyn FetchProgressSink,
    state: &mut ActivityResume,
    budget: &mut ConnectionBudget,
) -> Result<ActivityRead, AreaError> {
    if !session
        .capabilities()
        .capabilities
        .supports_service(activity::SERVICE)
    {
        return Err(AreaError::Unsupported("service 0x07".to_owned()));
    }
    let since_epoch = epoch_seconds(window.since);
    let until_epoch = epoch_seconds(window.until);

    if state.totals.is_none() {
        match totals(session).await {
            Ok(value) => {
                state.totals = Some(Some(value));
                state.totals_error = None;
            }
            Err(error) if error.is_resumable() => return Err(error),
            Err(error) => {
                state.totals = Some(None);
                state.totals_error = Some(error.to_string());
            }
        }
    }

    let count = step_record_count(session, since_epoch, until_epoch).await?;
    if state.count != Some(count) {
        state.records.clear();
        state.count = Some(count);
    }
    let used = usize::try_from(count)
        .unwrap_or(usize::MAX)
        .min(window.max_records);
    read_step_records(session, count, used, progress, state, budget).await?;

    Ok(ActivityRead {
        since: iso(window.since.timestamp()),
        until: iso(window.until.timestamp()),
        totals: state.totals.flatten(),
        totals_error: state.totals_error.clone(),
        record_count: count,
        records_truncated: u64::from(count) > window.max_records as u64,
        records: state.records.clone(),
    })
}

/// `07/03`: total steps, calories and distance for the current day.
///
/// Port of `HuaweiActivityReader.totals(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
///
/// # Errors
///
/// Any channel failure or a `0x7f` rejection.
pub async fn totals(session: &mut AuthenticatedSession) -> Result<DailyTotals, AreaError> {
    let request = totals_request();
    let reply = session
        .request(crate::channel::EncryptedRequest::new(
            request.service,
            request.command,
            &request.payload,
        ))
        .await?;
    Ok(parse_totals(&reply.payload)?)
}

/// `07/0A`: how many per-minute records the watch holds in the window.
///
/// Port of `HuaweiActivityReader.stepRecordCount(using:since:until:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
///
/// # Errors
///
/// Any channel failure or a rejection of `07/0A`.
pub async fn step_record_count(
    session: &mut AuthenticatedSession,
    since: u32,
    until: u32,
) -> Result<u32, AreaError> {
    let request = step_count_request(since, until);
    let reply = session
        .request(crate::channel::EncryptedRequest::new(
            request.service,
            request.command,
            &request.payload,
        ))
        .await?;
    Ok(parse_step_count(&reply.payload)?)
}

/// `07/0B` for every index up to `count` and `max_records`.
///
/// Port of `HuaweiActivityReader.stepRecords(using:count:maxRecords:progress:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`). The simulator (like the watch)
/// indexes records inside the window of the last `07/0A`, so the count request must precede this.
///
/// # Errors
///
/// Any channel failure or a rejection of one record request.
pub async fn step_records(
    session: &mut AuthenticatedSession,
    count: u32,
    used: usize,
    progress: &mut dyn FetchProgressSink,
) -> Result<Vec<StepRecord>, AreaError> {
    let mut state = ActivityResume {
        count: Some(count),
        ..ActivityResume::default()
    };
    let mut budget = ConnectionBudget::unlimited();
    read_step_records(session, count, used, progress, &mut state, &mut budget).await?;
    Ok(state.records)
}

/// Appends `07/0B` records from `state.records.len()` up to `used`, checking the budget before each.
async fn read_step_records(
    session: &mut AuthenticatedSession,
    count: u32,
    used: usize,
    progress: &mut dyn FetchProgressSink,
    state: &mut ActivityResume,
    budget: &mut ConnectionBudget,
) -> Result<(), AreaError> {
    let total = used.min(usize::try_from(count).unwrap_or(usize::MAX));
    while state.records.len() < total {
        budget.check()?;
        let index = state.records.len();
        progress.event(FetchEvent::Message(format!(
            "step record {}/{}",
            index + 1,
            total
        )));
        let asked = u16::try_from(index).unwrap_or(u16::MAX);
        let request = step_record_request(asked);
        let reply = session
            .request(crate::channel::EncryptedRequest::new(
                request.service,
                request.command,
                &request.payload,
            ))
            .await?;
        state
            .records
            .push(parse_step_record(&reply.payload, asked)?);
        budget.completed_one();
    }
    Ok(())
}
