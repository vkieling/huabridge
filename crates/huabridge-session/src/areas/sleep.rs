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

use huabridge_proto::codec::activity;
use huabridge_proto::codec::sleep::{
    SleepRead, SleepRecord, assemble, count_request, is_sleep, parse_sleep_record, record_request,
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
    let mut read = assemble(
        since.timestamp(),
        until.timestamp(),
        count,
        window.max_records,
        state.records.clone(),
    );
    classify_periods(&mut read);
    Ok(read)
}

/// Adds `isSleep` to every period of a finished read.
///
/// The raw `typeCode` stays on every period, so the document keeps whatever the watch reported.
/// Only codes 6 and 7 are sleep; Gadgetbridge normalises every other code to
/// `ActivityKind.UNKNOWN` (`devices/huawei/HuaweiSampleProvider.java`, `normalizeType`), and the
/// Fit 4's 1/2/3 are short daytime spans (`docs/data/fit4-observed.md` quirk 5).
fn classify_periods(read: &mut SleepRead) {
    for period in read
        .records
        .iter_mut()
        .flat_map(|record| record.periods.iter_mut())
        .chain(read.periods.iter_mut())
    {
        period.is_sleep = Some(is_sleep(period.type_code));
    }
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

#[cfg(test)]
mod tests {
    use huabridge_proto::codec::sleep::{SleepPeriod, SleepRecord};

    use super::*;

    fn period(type_code: i64) -> SleepPeriod {
        SleepPeriod {
            type_name: huabridge_proto::codec::sleep::sleep_type_name(type_code).to_owned(),
            type_code,
            is_sleep: None,
            start: 1_700_000_000,
            start_iso: "2023-11-14T22:13:20Z".to_owned(),
            minutes: 30,
            end: 1_700_001_800,
            end_iso: "2023-11-14T22:43:20Z".to_owned(),
        }
    }

    #[test]
    fn a_mixed_read_flags_only_codes_six_and_seven_as_sleep() {
        let records = vec![SleepRecord {
            index: 0,
            periods: vec![period(6), period(7), period(1), period(5), period(2)],
        }];
        let mut read = assemble(1_700_000_000, 1_700_003_600, 1, 1, records);

        classify_periods(&mut read);

        let flags: Vec<Option<bool>> = read.records[0]
            .periods
            .iter()
            .map(|period| period.is_sleep)
            .collect();
        assert_eq!(
            flags,
            vec![
                Some(true),
                Some(true),
                Some(false),
                Some(false),
                Some(false)
            ]
        );
        assert_eq!(read.periods.len(), 5);
        assert!(
            read.periods
                .iter()
                .zip(&read.records[0].periods)
                .all(|(flattened, record)| flattened.is_sleep == record.is_sleep
                    && flattened.type_code == record.type_code)
        );
        // Every raw code stays in the document.
        assert_eq!(
            read.periods
                .iter()
                .map(|period| period.type_code)
                .collect::<Vec<_>>(),
            vec![6, 7, 1, 5, 2]
        );
    }
}
