//! Basic sleep records for fitness service `0x07` (`07/0C`/`07/0D`). Lane C1.
//!
//! Port of `HuaweiActivityReader.readSleep`, `sleepRecordCount` and `sleepRecords`
//! (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
//! `devices/huawei/packets/FitnessData.java` (`MessageCount`, `MessageData.SleepResponse`) and
//! `docs/data/sleep.md`. TruSleep's `sequence_data` file lives in [`crate::parsers::sequence`].
//!
//! Stage codes stay raw in `typeCode`: Gadgetbridge names only `0x06` (light) and `0x07` (deep) as
//! sleep and maps every other code to `ActivityKind.UNKNOWN`
//! (`devices/huawei/HuaweiSampleProvider.java`, `RawTypes` and `normalizeType`). The Fit 4's 1/2/3
//! are therefore daytime watch states, not sleep; see [`is_sleep`] and
//! `docs/data/fit4-observed.md` quirk 5.

use chrono::{DateTime, Utc};
use serde::Serialize;
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::Tlv;

use super::activity::{self, SLEEP_COUNT_COMMAND, SLEEP_DATA_COMMAND};

/// The `0x7F` result code the watch sends when a request succeeded.
const RESULT_OK: i64 = 0x0001_86A0;

/// Names Gadgetbridge gives the two documented sleep stage codes.
///
/// Port of `HuaweiSampleProvider.RawTypes` and `normalizeType`
/// (`devices/huawei/HuaweiSampleProvider.java`): only `0x06` is `LIGHT_SLEEP` and only `0x07` is
/// `DEEP_SLEEP`. `normalizeType` maps every other raw kind to `ActivityKind.UNKNOWN`, so the Fit 4's
/// 1/2/3/5 codes are watch states rather than sleep stages.
pub const SLEEP_TYPES: [(i64, &str); 2] = [(0x06, "light"), (0x07, "deep")];

/// Errors raised while encoding a sleep request or decoding a reply.
///
/// Port of `HuaweiDataError` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`) with its
/// `errorDescription` wording.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SleepError {
    /// A reply violates the documented layout.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// The watch answered with a `0x7F` code other than `0x000186A0`.
    #[error("The watch rejected {request} (0x{code:08x}).")]
    WatchError {
        /// The `0x7F` value.
        code: u32,
        /// The request label used by Swift, for example `07/0D`.
        request: String,
    },
    /// The payload is not valid TLV.
    #[error(transparent)]
    Packet(#[from] ProtoError),
}

/// Builds the `07/0C` basic sleep record count request.
///
/// Port of `HuaweiActivityReader.sleepRecordCount`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageCount.Request`).
#[must_use]
pub fn count_request(since: u32, until: u32) -> Message {
    activity::record_count_request(SLEEP_COUNT_COMMAND, since, until)
}

/// Builds the `07/0D` request for the basic sleep record at `index`.
///
/// Port of the request in `HuaweiActivityReader.sleepRecords`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageData.Request`).
#[must_use]
pub fn record_request(index: u16) -> Message {
    activity::index_request(SLEEP_DATA_COMMAND, index)
}

/// One light/deep span of a `07/0D` reply.
///
/// Port of the period dictionary built by `HuaweiActivityReader.parseSleepContainer`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageData.SleepResponse.parseTlv`) and
/// `docs/data/sleep.md`. JSON keys match the Swift output.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepPeriod {
    /// `light`, `deep`, or `unknown` for every code Gadgetbridge does not name.
    #[serde(rename = "type")]
    pub type_name: String,
    /// The raw `04` code, kept because the Fit 4 uses undocumented values.
    pub type_code: i64,
    /// Whether [`is_sleep`] accepts the code.
    ///
    /// The codec leaves this unset so `fixtures/data/sleep.json`, which pins the period JSON shape,
    /// stays valid; `huabridge-session` fills it in before the document is serialized, and the key is
    /// omitted when unset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_sleep: Option<bool>,
    /// `05` bytes 0..4: start of the span, epoch seconds.
    pub start: i64,
    /// The same instant in ISO 8601; Swift spells the key `startISO`.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// `05` bytes 4..6: length in minutes.
    pub minutes: u16,
    /// Start plus the length.
    pub end: i64,
    /// The end instant in ISO 8601; Swift spells the key `endISO`.
    #[serde(rename = "endISO")]
    pub end_iso: String,
}

/// One indexed `07/0D` record with its periods.
///
/// Port of the record dictionary built by `HuaweiActivityReader.sleepRecords`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`). The `index` is the requested
/// index, exactly as the Swift loop reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepRecord {
    /// The requested record index.
    pub index: i64,
    /// Every decodable `83` sub-container.
    pub periods: Vec<SleepPeriod>,
}

/// The `sleep` area document assembled from a count reply and its records.
///
/// Port of the dictionary `HuaweiActivityReader.readSleep` returns
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`), without the read loop: the
/// caller fetches the replies, this type keeps the JSON shape the CLI and fixtures expect.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepRead {
    /// The requested window start in ISO 8601.
    pub since: String,
    /// The requested window end in ISO 8601.
    pub until: String,
    /// The count the watch reported.
    pub record_count: u32,
    /// True when the watch holds more records than the caller allowed.
    pub records_truncated: bool,
    /// The records that were read.
    pub records: Vec<SleepRecord>,
    /// All periods flattened, as the Swift `periods` key repeats them.
    pub periods: Vec<SleepPeriod>,
}

/// Assembles the `sleep` document from the replies the caller fetched.
///
/// Port of the record-count and flattening parts of `HuaweiActivityReader.readSleep`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`): `recordsTruncated` compares the
/// watch's count with `max_records`, and `periods` repeats every period in record order.
#[must_use]
pub fn assemble(
    since: i64,
    until: i64,
    count: u32,
    max_records: usize,
    records: Vec<SleepRecord>,
) -> SleepRead {
    let records_truncated = u64::from(count) > max_records as u64;
    let periods = records
        .iter()
        .flat_map(|record| record.periods.iter().cloned())
        .collect();
    SleepRead {
        since: iso_timestamp(since).unwrap_or_default(),
        until: iso_timestamp(until).unwrap_or_default(),
        record_count: count,
        records_truncated,
        records,
        periods,
    }
}

/// Parses one `07/0D` reply.
///
/// Port of the body of the `HuaweiActivityReader.sleepRecords` loop
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageData.SleepResponse.parseTlv`).
pub fn parse_sleep_record(payload: &[u8], index: i64) -> Result<SleepRecord, SleepError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "07/0D")?;
    let container = nested(&tlv, 0x81)?
        .into_iter()
        .next()
        .ok_or_else(|| SleepError::Malformed("07/0D response has no 0x81 container".to_owned()))?;
    Ok(SleepRecord {
        index,
        periods: parse_sleep_periods(&container),
    })
}

/// Decodes the `83` sub-containers of a `07/0D` reply.
///
/// Port of `HuaweiActivityReader.parseSleepContainer`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageData.SleepResponse.parseTlv`).
///
/// A sub-container needs `04` (type) and a six-byte `05` (`[start u32][minutes u16]`); anything
/// else is skipped, and a malformed `83` value ends the decode with whatever was already read,
/// exactly like the Swift `do`/`catch`.
#[must_use]
pub fn parse_sleep_periods(container: &Tlv) -> Vec<SleepPeriod> {
    let Ok(sub_containers) = nested(container, 0x83) else {
        return Vec::new();
    };
    let mut periods = Vec::new();
    for sub in sub_containers {
        let Some(type_code) = sub.first(0x04).and_then(int) else {
            continue;
        };
        let Some(raw) = sub.first(0x05) else {
            continue;
        };
        if raw.len() != 6 {
            continue;
        }
        let (Some(start), Some(minutes)) = (int(&raw[..4]), int(&raw[4..6])) else {
            continue;
        };
        let Ok(minutes) = u16::try_from(minutes) else {
            continue;
        };
        let end = start.saturating_add(60 * i64::from(minutes));
        periods.push(SleepPeriod {
            type_name: sleep_type_name(type_code).to_owned(),
            type_code,
            is_sleep: None,
            start,
            start_iso: iso_timestamp(start).unwrap_or_default(),
            minutes,
            end,
            end_iso: iso_timestamp(end).unwrap_or_default(),
        });
    }
    periods
}

/// Names a raw stage code the way `HuaweiActivityReader.sleepTypes` does.
///
/// Port of the `sleepTypes[UInt8(type)] ?? "unknown"` lookup
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`). Codes that do not fit a byte are
/// reported as `unknown` instead of trapping like Swift's `UInt8(_:)` initialiser.
#[must_use]
pub fn sleep_type_name(type_code: i64) -> &'static str {
    let Ok(code) = u8::try_from(type_code) else {
        return "unknown";
    };
    SLEEP_TYPES
        .iter()
        .find_map(|&(value, name)| (value == i64::from(code)).then_some(name))
        .unwrap_or("unknown")
}

/// True only for the two stage codes Gadgetbridge treats as sleep.
///
/// Source: `HuaweiSampleProvider.RawTypes` and `normalizeType`
/// (`devices/huawei/HuaweiSampleProvider.java`): `0x06` is light sleep and `0x07` deep sleep;
/// every other raw kind normalises to `ActivityKind.UNKNOWN`. The Fit 4 sends 1/2/3 for short
/// daytime spans (`docs/data/fit4-observed.md` quirk 5), and those are not sleep.
#[must_use]
pub fn is_sleep(type_code: i64) -> bool {
    type_code == 0x06 || type_code == 0x07
}

/// Formats epoch seconds as `ISO8601DateFormatter` does with its default options.
///
/// Port of `HuaweiDataEncoding.iso` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
/// Returns `None` for instants chrono cannot represent; callers skip the ISO key in that case.
#[must_use]
pub fn iso_timestamp(seconds: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|instant| instant.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Checks the `0x7F` result tag.
///
/// Port of `HuaweiDataEncoding.checkError` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn check_error(tlv: &Tlv, request: &str) -> Result<(), SleepError> {
    let Some(raw) = tlv.first(0x7f) else {
        return Ok(());
    };
    let Some(code) = int(raw) else {
        return Ok(());
    };
    if code == RESULT_OK {
        return Ok(());
    }
    let code = u32::try_from(code).map_err(|_| {
        SleepError::Malformed(format!("{request} result code does not fit 32 bits"))
    })?;
    Err(SleepError::WatchError {
        code,
        request: request.to_owned(),
    })
}

/// Parses every TLV value carried by `tag` as a nested container.
///
/// Port of `HuaweiDataEncoding.nested` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, SleepError> {
    tlv.all(tag)
        .map(|value| Tlv::parse(value).map_err(SleepError::from))
        .collect()
}

/// Reads a big-endian unsigned integer of up to eight bytes.
///
/// Port of `HuaweiDataEncoding.int` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
/// Values above `i64::MAX` are reported as missing instead of trapping as Swift's `Int(_:)` would.
fn int(value: &[u8]) -> Option<i64> {
    if value.is_empty() || value.len() > 8 {
        return None;
    }
    let mut raw = 0u64;
    for &byte in value {
        raw = (raw << 8) | u64::from(byte);
    }
    i64::try_from(raw).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tlv::TlvField;

    #[test]
    fn request_builders_use_the_documented_layout() {
        let count = count_request(1_700_000_000, 1_700_003_600);
        assert_eq!(count.service, activity::SERVICE);
        assert_eq!(count.command, SLEEP_COUNT_COMMAND);
        assert_eq!(
            count.payload,
            vec![
                0x81, 0x00, 0x03, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x04, 0x04, 0x65, 0x53, 0xff, 0x10,
            ]
        );

        let record = record_request(0);
        assert_eq!(record.command, SLEEP_DATA_COMMAND);
        assert_eq!(record.payload, vec![0x81, 0x04, 0x02, 0x02, 0x00, 0x00]);
    }

    #[test]
    fn iso_timestamp_matches_the_swift_formatter() {
        assert_eq!(
            iso_timestamp(1_700_000_000).as_deref(),
            Some("2023-11-14T22:13:20Z")
        );
    }

    #[test]
    fn every_documented_stage_code_keeps_its_number() {
        let payload = Tlv::encode(&[TlvField::new(
            0x83,
            Tlv::encode(&[
                TlvField::new(0x04, vec![0x01]),
                TlvField::new(0x05, vec![0x65, 0x53, 0xf1, 0x00, 0x00, 0x5a]),
            ]),
        )]);
        let container = Tlv::parse(&payload).expect("valid TLV");
        let periods = parse_sleep_periods(&container);
        assert_eq!(periods.len(), 1);
        assert_eq!(periods[0].type_name, "unknown");
        assert_eq!(periods[0].type_code, 1);
        assert_eq!(periods[0].is_sleep, None, "the codec leaves the flag unset");
    }

    #[test]
    fn only_the_gadgetbridge_sleep_codes_count_as_sleep() {
        assert!(is_sleep(0x06), "0x06 is light sleep");
        assert!(is_sleep(0x07), "0x07 is deep sleep");
        for code in [0, 1, 2, 3, 4, 5, 8, -1, 0x5656, 0x5658, 0x5659] {
            assert!(!is_sleep(code), "code {code} must not count as sleep");
        }
    }
}
