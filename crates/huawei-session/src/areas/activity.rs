//! Activity area (`07`): daily totals and per-minute records.
//!
//! Port of `HuaweiActivityReader.read`, `totals`, `stepRecordCount` and `stepRecords`
//! (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
//! `devices/huawei/packets/FitnessData.java` and `docs/data/activity.md`.
//!
//! The codec in `huawei_proto::codec::activity` owns the request/reply byte layouts; this module
//! runs the loop the Swift reader runs: totals first (best effort), then the record count, then
//! one indexed `07/0B` request per record, capped by `max_records`.

use serde::Serialize;

use huawei_proto::codec::activity::{
    self, DailyTotals, StepRecord, parse_step_count, parse_step_record, parse_totals,
    step_count_request, step_record_request, totals_request,
};

use super::{AreaError, epoch_seconds, iso};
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
    if !session
        .capabilities()
        .capabilities
        .supports_service(activity::SERVICE)
    {
        return Err(AreaError::Unsupported("service 0x07".to_owned()));
    }
    let since = window.since;
    let until = window.until;
    let since_epoch = epoch_seconds(since);
    let until_epoch = epoch_seconds(until);

    let mut result = ActivityRead {
        since: iso(since.timestamp()),
        until: iso(until.timestamp()),
        totals: None,
        totals_error: None,
        record_count: 0,
        records_truncated: false,
        records: Vec::new(),
    };

    match totals(session).await {
        Ok(value) => result.totals = Some(value),
        Err(error) if error.is_session_too_long() => return Err(error),
        Err(error) => result.totals_error = Some(error.to_string()),
    }

    let count = step_record_count(session, since_epoch, until_epoch).await?;
    result.record_count = count;
    result.records_truncated = u64::from(count) > window.max_records as u64;
    let used = usize::try_from(count)
        .unwrap_or(usize::MAX)
        .min(window.max_records);
    result.records = step_records(session, count, used, progress).await?;
    Ok(result)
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
    let total = used.min(usize::try_from(count).unwrap_or(usize::MAX));
    let mut records = Vec::with_capacity(total);
    for index in 0..total {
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
        records.push(parse_step_record(&reply.payload, asked)?);
    }
    Ok(records)
}
