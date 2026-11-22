//! Sleep area (`07/0C`, `07/0D`): the basic sleep records and their periods.
//!
//! Port of `HuaweiActivityReader.readSleep`, `sleepRecordCount` and `sleepRecords`
//! (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
//! `devices/huawei/packets/FitnessData.java` (`MessageData.SleepResponse`) and
//! `docs/data/sleep.md`. TruSleep's `sequence_data` dictionary stays in the files area; the Fit 4
//! keeps recent nights in these records only (`docs/data/fit4-observed.md` quirk 4).

use huawei_proto::codec::activity;
use huawei_proto::codec::sleep::{
    SleepRead, assemble, count_request, parse_sleep_record, record_request,
};

use super::{AreaError, epoch_seconds};
use crate::channel::EncryptedRequest;
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow};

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
    let used = usize::try_from(count)
        .unwrap_or(usize::MAX)
        .min(window.max_records);
    let records = sleep_records(session, count, used, progress).await?;
    Ok(assemble(
        since.timestamp(),
        until.timestamp(),
        count,
        window.max_records,
        records,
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
) -> Result<Vec<huawei_proto::codec::sleep::SleepRecord>, AreaError> {
    let total = used.min(usize::try_from(count).unwrap_or(usize::MAX));
    let mut records = Vec::with_capacity(total);
    for index in 0..total {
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
        records.push(parse_sleep_record(&reply.payload, i64::from(asked))?);
    }
    Ok(records)
}
