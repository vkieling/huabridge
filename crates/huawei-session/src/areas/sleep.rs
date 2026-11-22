//! Sleep area (`07/0C`, `07/0D`): the basic sleep records and their periods.
//!
//! Port of `HuaweiActivityReader.readSleep`, `sleepRecordCount` and `sleepRecords`
//! (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
//! `devices/huawei/packets/FitnessData.java` (`MessageData.SleepResponse`) and
//! `docs/data/sleep.md`. TruSleep's `sequence_data` dictionary stays in the files area; the Fit 4
//! keeps recent nights in these records only (`docs/data/fit4-observed.md` quirk 4).
//!
//! Long reads resume across connections (lane RR): [`read_resuming`] keeps the completed records
//! in a [`SleepResume`] and continues at the first record that was not read. `07/0C` is re-sent on
//! every connection because the watch indexes `07/0D` inside its window.

use huawei_proto::codec::activity;
use huawei_proto::codec::sleep::{
    SleepRead, SleepRecord, assemble, count_request, parse_sleep_record, record_request,
};

use super::{AreaError, ConnectionBudget, epoch_seconds};
use crate::channel::EncryptedRequest;
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow};

/// Everything one sleep read has completed so far.
///
/// Records are pushed as soon as they are complete, so an error between two connections keeps
/// every finished item.
#[derive(Debug, Default)]
pub struct SleepResume {
    count: Option<u32>,
    records: Vec<SleepRecord>,
}

impl SleepResume {
    /// Finished items, used by [`crate::fetch`] to detect progress between connections.
    #[must_use]
    pub fn completed(&self) -> usize {
        self.records.len()
    }
}

/// Reads the basic sleep records inside the window.
///
/// Port of `HuaweiActivityReader.readSleep(using:options:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when service `0x07` is not advertised, a channel failure, or a
/// rejection of the count/record requests.
pub async fn read(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    progress: &mut dyn FetchProgressSink,
) -> Result<SleepRead, AreaError> {
    let mut state = SleepResume::default();
    let mut budget = ConnectionBudget::unlimited();
    read_resuming(session, window, progress, &mut state, &mut budget).await
}

/// Reads (or continues reading) the sleep area, keeping every completed record in `state`.
///
/// The count is re-sent on every connection; if it changed, the cached records are discarded
/// because the indices no longer refer to the same set.
///
/// # Errors
///
/// The same errors as [`read`]. A resumable error leaves the completed records in `state` and
/// returns before the next indexed request.
pub async fn read_resuming(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    progress: &mut dyn FetchProgressSink,
    state: &mut SleepResume,
    budget: &mut ConnectionBudget,
) -> Result<SleepRead, AreaError> {
    if !session
        .capabilities()
        .capabilities
        .supports_service(activity::SERVICE)
    {
        return Err(AreaError::Unsupported("service 0x07".to_owned()));
    }
    let since = window.since;
    let until = window.until;
    let count = sleep_record_count(session, epoch_seconds(since), epoch_seconds(until)).await?;
    if state.count != Some(count) {
        state.records.clear();
        state.count = Some(count);
    }
    let used = usize::try_from(count)
        .unwrap_or(usize::MAX)
        .min(window.max_records);
    read_sleep_records(session, count, used, progress, state, budget).await?;
    Ok(assemble(
        since.timestamp(),
        until.timestamp(),
        count,
        window.max_records,
        state.records.clone(),
    ))
}

/// `07/0C`: how many sleep records the watch holds in the window.
///
/// Port of `HuaweiActivityReader.sleepRecordCount(using:since:until:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
///
/// # Errors
///
/// Any channel failure or a rejection of `07/0C`.
pub async fn sleep_record_count(
    session: &mut AuthenticatedSession,
    since: u32,
    until: u32,
) -> Result<u32, AreaError> {
    let request = count_request(since, until);
    let reply = session
        .request(EncryptedRequest::new(
            request.service,
            request.command,
            &request.payload,
        ))
        .await?;
    Ok(activity::parse_sleep_count(&reply.payload)?)
}

/// `07/0D` for every index up to `count` and `max_records`.
///
/// Port of `HuaweiActivityReader.sleepRecords(using:count:maxRecords:progress:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
///
/// # Errors
///
/// Any channel failure or a rejection of one record request.
pub async fn sleep_records(
    session: &mut AuthenticatedSession,
    count: u32,
    used: usize,
    progress: &mut dyn FetchProgressSink,
) -> Result<Vec<SleepRecord>, AreaError> {
    let mut state = SleepResume {
        count: Some(count),
        ..SleepResume::default()
    };
    let mut budget = ConnectionBudget::unlimited();
    read_sleep_records(session, count, used, progress, &mut state, &mut budget).await?;
    Ok(state.records)
}

/// Appends `07/0D` records from `state.records.len()` up to `used`, checking the budget before each.
async fn read_sleep_records(
    session: &mut AuthenticatedSession,
    count: u32,
    used: usize,
    progress: &mut dyn FetchProgressSink,
    state: &mut SleepResume,
    budget: &mut ConnectionBudget,
) -> Result<(), AreaError> {
    let total = used.min(usize::try_from(count).unwrap_or(usize::MAX));
    while state.records.len() < total {
        budget.check()?;
        let index = state.records.len();
        progress.event(FetchEvent::Message(format!(
            "sleep record {}/{}",
            index + 1,
            total
        )));
        let asked = u16::try_from(index).unwrap_or(u16::MAX);
        let request = record_request(asked);
        let reply = session
            .request(EncryptedRequest::new(
                request.service,
                request.command,
                &request.payload,
            ))
            .await?;
        state
            .records
            .push(parse_sleep_record(&reply.payload, i64::from(asked))?);
        budget.completed_one();
    }
    Ok(())
}
