//! Daily totals and per-minute activity records for fitness service `0x07`.
//!
//! Port of the codec parts of `HuaweiActivityReader`
//! (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); the read loop itself lives in
//! `huabridge-session`. Spec: `devices/huawei/packets/FitnessData.java` (`FitnessTotals`,
//! `MessageCount`, `MessageData`), `requests/GetFitnessTotalsRequest.java`,
//! `GetStepDataCountRequest.java` and `GetStepDataRequest.java`.
//!
//! Request builders return a [`Message`] so the caller frames it; parsers take the reply payload
//! only. Nothing here performs I/O or keeps a clock.

use serde::{Serialize, Serializer};
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

/// Service id of the fitness family (`FitnessData.id`).
pub const SERVICE: u8 = 0x07;

/// `07/03` daily totals (`FitnessData.FitnessTotals.id`).
pub const TOTALS_COMMAND: u8 = 0x03;

/// `07/0A` per-minute step record count (`FitnessData.MessageCount.stepId`).
pub const STEP_COUNT_COMMAND: u8 = 0x0A;

/// `07/0B` per-minute step record by index (`FitnessData.MessageData.stepId`).
pub const STEP_DATA_COMMAND: u8 = 0x0B;

/// `07/0C` basic sleep record count (`FitnessData.MessageCount.sleepId`).
pub const SLEEP_COUNT_COMMAND: u8 = 0x0C;

/// `07/0D` basic sleep record by index (`FitnessData.MessageData.sleepId`).
pub const SLEEP_DATA_COMMAND: u8 = 0x0D;

/// The `0x7F` result code the watch sends when a request succeeded.
pub const RESULT_OK: i64 = 0x0001_86A0;

/// Errors raised while encoding a `0x07` request or decoding a reply.
///
/// Port of `HuaweiDataError` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`) with its
/// `errorDescription` wording, so message text matches the Swift output.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ActivityError {
    /// A reply violates the documented layout.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// The watch answered with a `0x7F` code other than `0x000186A0`.
    #[error("The watch rejected {request} (0x{code:08x}).")]
    WatchError {
        /// The `0x7F` value.
        code: u32,
        /// The request label used by Swift, for example `07/03`.
        request: String,
    },
    /// The payload is not valid TLV.
    #[error(transparent)]
    Packet(#[from] ProtoError),
}

/// Builds the `07/03` daily-totals request (a single empty tag `01`).
///
/// Port of the `HuaweiActivityReader.totals` request
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`FitnessTotals.Request`).
#[must_use]
pub fn totals_request() -> Message {
    Message::new(SERVICE, TOTALS_COMMAND, Tlv::encode_empty_tags(&[0x01]))
}

/// Builds a record-count request: empty `81`, then `03` start and `04` end as siblings.
///
/// Port of `HuaweiActivityReader.recordCount` (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`);
/// spec: `devices/huawei/packets/FitnessData.java` (`MessageCount.Request`).
#[must_use]
pub fn record_count_request(command: u8, since: u32, until: u32) -> Message {
    let payload = Tlv::encode(&[
        TlvField::new(0x81, Vec::new()),
        TlvField::new(0x03, big_endian(u64::from(since), 4)),
        TlvField::new(0x04, big_endian(u64::from(until), 4)),
    ]);
    Message::new(SERVICE, command, payload)
}

/// Builds the `07/0A` per-minute step record count request.
///
/// Port of `HuaweiActivityReader.stepRecordCount`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
#[must_use]
pub fn step_count_request(since: u32, until: u32) -> Message {
    record_count_request(STEP_COUNT_COMMAND, since, until)
}

/// Builds the `07/0C` basic sleep record count request.
///
/// Port of `HuaweiActivityReader.sleepRecordCount`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
#[must_use]
pub fn sleep_count_request(since: u32, until: u32) -> Message {
    record_count_request(SLEEP_COUNT_COMMAND, since, until)
}

/// Builds an indexed record request: `81 { 02 index }`.
///
/// Port of the request loops in `HuaweiActivityReader.stepRecords`/`sleepRecords`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageData.Request`).
#[must_use]
pub fn index_request(command: u8, index: u16) -> Message {
    let container = Tlv::encode(&[TlvField::new(0x02, big_endian(u64::from(index), 2))]);
    let payload = Tlv::encode(&[TlvField::new(0x81, container)]);
    Message::new(SERVICE, command, payload)
}

/// Builds the `07/0B` request for the per-minute step record at `index`.
///
/// Port of the request in `HuaweiActivityReader.stepRecords`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
#[must_use]
pub fn step_record_request(index: u16) -> Message {
    index_request(STEP_DATA_COMMAND, index)
}

/// Daily totals summed over every `83` container of a `07/03` reply.
///
/// Port of `HuaweiActivityReader.totals` (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`);
/// spec: `devices/huawei/packets/FitnessData.java` (`FitnessTotals.Response`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DailyTotals {
    /// Tag `05`: steps.
    pub steps: i64,
    /// Tag `06`: calories, reported unchanged (the unit is not documented upstream).
    pub calories: i64,
    /// Tag `07`: distance in metres.
    pub distance_meters: i64,
}

/// Parses a `07/03` reply.
///
/// Port of `HuaweiActivityReader.totals` (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`);
/// spec: `devices/huawei/packets/FitnessData.java` (`FitnessTotals.Response.parseTlv`).
pub fn parse_totals(payload: &[u8]) -> Result<DailyTotals, ActivityError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "07/03")?;
    let mut totals = DailyTotals::default();
    for container in nested(&tlv, 0x81)? {
        for item in nested(&container, 0x83)? {
            if let Some(value) = item.first(0x05).and_then(int) {
                totals.steps = totals.steps.saturating_add(value);
            }
            if let Some(value) = item.first(0x06).and_then(int) {
                totals.calories = totals.calories.saturating_add(value);
            }
            if let Some(value) = item.first(0x07).and_then(int) {
                totals.distance_meters = totals.distance_meters.saturating_add(value);
            }
        }
    }
    Ok(totals)
}

/// Parses a `07/0A` or `07/0C` reply into the record count.
///
/// Port of `HuaweiActivityReader.recordCount`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageCount.Response.parseTlv`).
pub fn parse_record_count(payload: &[u8], command: u8) -> Result<u32, ActivityError> {
    let request = format!("07/{command:02X}");
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, &request)?;
    let container = nested(&tlv, 0x81)?.into_iter().next().ok_or_else(|| {
        ActivityError::Malformed(format!("{request} response has no record count"))
    })?;
    let value = container.first(0x02).and_then(int).ok_or_else(|| {
        ActivityError::Malformed(format!("{request} response has no record count"))
    })?;
    Ok(u32::try_from(value).unwrap_or(u32::MAX))
}

/// Parses a `07/0A` reply.
///
/// Port of `HuaweiActivityReader.stepRecordCount`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
pub fn parse_step_count(payload: &[u8]) -> Result<u32, ActivityError> {
    parse_record_count(payload, STEP_COUNT_COMMAND)
}

/// Parses a `07/0C` reply.
///
/// Port of `HuaweiActivityReader.sleepRecordCount`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`).
pub fn parse_sleep_count(payload: &[u8]) -> Result<u32, ActivityError> {
    parse_record_count(payload, SLEEP_COUNT_COMMAND)
}

/// One per-minute activity record from a `07/0B` reply.
///
/// Port of the record dictionary built by `HuaweiActivityReader.stepRecords`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`). JSON keys match the Swift output.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRecord {
    /// Tag `02`: the index the watch reports, falling back to the requested index.
    pub index: i64,
    /// Tag `03`: the base timestamp of the minute offsets.
    pub base_timestamp: i64,
    /// Every `84` sub-container with an offset and a data block.
    pub samples: Vec<StepSample>,
}

/// One per-minute sample decoded from the `06` bitmap block.
///
/// Port of `HuaweiActivityReader.decodeStepSample` building the `sample` dictionary
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`). Fields are emitted only when
/// their bitmap bit is set, so the JSON stays sparse like the Swift output.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StepSample {
    /// Sample time: the record's base timestamp plus 60 × the minute offset.
    pub t: i64,
    /// Bitmap 1 bit `0x02`: steps in the minute.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<u16>,
    /// Bitmap 1 bit `0x04`: calories scaled from millicalories to kcal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kcal: Option<Kcal>,
    /// Bitmap 1 bit `0x04`: the raw millicalorie value, as Gadgetbridge stores it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kcal_raw: Option<u16>,
    /// Bitmap 1 bit `0x08`: distance in metres.
    #[serde(rename = "m", skip_serializing_if = "Option::is_none")]
    pub metres: Option<u16>,
    /// Bitmap 1 bit `0x40`: heart rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hr: Option<u8>,
    /// Bitmap 2 bit `0x01`: blood oxygen saturation in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spo2: Option<u8>,
    /// Bitmap 2 bit `0x02`: resting heart rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rhr: Option<u8>,
}

impl StepSample {
    /// Creates an empty sample at `t`, ready for [`decode_step_sample`].
    #[must_use]
    pub fn new(t: i64) -> Self {
        Self {
            t,
            ..Self::default()
        }
    }
}

/// Calories in kcal derived from the wire's millicalories.
///
/// `HuaweiActivityReader.decodeStepSample` stores `Double(value) / 1_000`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`), matching `docs/data/activity.md`
/// and the Fit 4 observation that a brisk-walking minute carries a four-digit millicalorie value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kcal(f64);

impl Kcal {
    /// Scales the raw millicalorie value to kcal.
    #[must_use]
    pub fn from_millicalories(raw: u16) -> Self {
        Self(f64::from(raw) / 1_000.0)
    }

    /// The value in kcal.
    #[must_use]
    pub fn value(self) -> f64 {
        self.0
    }
}

impl Serialize for Kcal {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serialize_json_number(self.0, serializer)
    }
}

/// Parses one `07/0B` reply into a single record.
///
/// Port of the body of the `HuaweiActivityReader.stepRecords` loop
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageData.StepResponse.parseTlv`).
pub fn parse_step_record(
    payload: &[u8],
    requested_index: u16,
) -> Result<StepRecord, ActivityError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "07/0B")?;
    let container = nested(&tlv, 0x81)?.into_iter().next().ok_or_else(|| {
        ActivityError::Malformed("07/0B response has no 0x81 container".to_owned())
    })?;
    let index = container
        .first(0x02)
        .and_then(int)
        .unwrap_or(i64::from(requested_index));
    let base = container.first(0x03).and_then(int).unwrap_or(0);

    let mut samples = Vec::new();
    for sub in nested(&container, 0x84)? {
        let Some(offset) = sub.first(0x05).and_then(int) else {
            continue;
        };
        let Some(data) = sub.first(0x06) else {
            continue;
        };
        let mut sample = StepSample::new(base.saturating_add(60_i64.saturating_mul(offset)));
        decode_step_sample(data, &mut sample);
        samples.push(sample);
    }

    Ok(StepRecord {
        index,
        base_timestamp: base,
        samples,
    })
}

/// Decodes the per-minute bitmap documented in `FitnessData.StepResponse.parseData`.
///
/// Port of `HuaweiActivityReader.decodeStepSample`
/// (`macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift`); spec:
/// `devices/huawei/packets/FitnessData.java` (`MessageData.StepResponse.parseData`).
///
/// Both bitmaps are honoured: bitmap 2 is present when bitmap 1 has bit `0x80` set. Truncated
/// blocks stop the decode after the last complete field, exactly like the Swift guard.
pub fn decode_step_sample(data: &[u8], sample: &mut StepSample) {
    let mut offset = 0usize;
    let Some(&bitmap1) = data.first() else {
        return;
    };
    offset += 1;

    let mut bitmap2 = 0u8;
    if bitmap1 & 0x80 != 0
        && let Some(&value) = data.get(offset)
    {
        bitmap2 = value;
        offset += 1;
    }

    // `bit != 0x80` mirrors the Swift loop: only the low seven bits of bitmap 1 are iterated.
    let mut bit = 0x01u8;
    while bit != 0x80 {
        if bitmap1 & bit != 0 {
            let width = if bit == 0x20 || bit == 0x40 { 1 } else { 2 };
            let Some(value) = take(data, &mut offset, width) else {
                return;
            };
            match bit {
                0x02 => sample.steps = Some(value),
                0x04 => {
                    sample.kcal = Some(Kcal::from_millicalories(value));
                    sample.kcal_raw = Some(value);
                }
                0x08 => sample.metres = Some(value),
                // Bit `0x40` reads a single byte, so the value always fits.
                0x40 => sample.hr = Some(value as u8),
                _ => {}
            }
        }
        bit <<= 1;
    }

    if bitmap2 != 0 {
        let mut second = 0x01u8;
        while second != 0x80 {
            if bitmap2 & second != 0 {
                let Some(value) = take(data, &mut offset, 1) else {
                    return;
                };
                match second {
                    // Bitmap 2 entries are single bytes, so both values always fit.
                    0x01 => sample.spo2 = Some(value as u8),
                    0x02 => sample.rhr = Some(value as u8),
                    _ => {}
                }
            }
            second <<= 1;
        }
    }
}

/// Reads one big-endian field of `width` bytes (one or two) and advances `offset`.
fn take(data: &[u8], offset: &mut usize, width: usize) -> Option<u16> {
    let end = offset.checked_add(width)?;
    let bytes = data.get(*offset..end)?;
    let mut value = 0u16;
    for &byte in bytes {
        value = (value << 8) | u16::from(byte);
    }
    *offset = end;
    Some(value)
}

/// Checks the `0x7F` result tag the way `HuaweiDataEncoding.checkError` does.
fn check_error(tlv: &Tlv, request: &str) -> Result<(), ActivityError> {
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
        ActivityError::Malformed(format!("{request} result code does not fit 32 bits"))
    })?;
    Err(ActivityError::WatchError {
        code,
        request: request.to_owned(),
    })
}

/// Parses every TLV value carried by `tag` as a nested container.
///
/// Port of `HuaweiDataEncoding.nested` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`),
/// which propagates a malformed container instead of skipping it.
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, ActivityError> {
    tlv.all(tag)
        .map(|value| Tlv::parse(value).map_err(ActivityError::from))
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

/// Encodes the low `width` bytes of a big-endian integer.
///
/// Port of `HuaweiDataEncoding.bigEndian(_:width:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn big_endian(value: u64, width: usize) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    if width >= bytes.len() {
        return bytes.to_vec();
    }
    bytes[bytes.len() - width..].to_vec()
}

/// Serializes a float the way Foundation's `JSONSerialization` does: integral values lose the
/// decimal point (`5.0` prints as `5`), so Rust JSON matches the Swift output byte for byte.
fn serialize_json_number<S: Serializer>(value: f64, serializer: S) -> Result<S::Ok, S::Error> {
    if value.is_finite() && value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_992.0 {
        return serializer.serialize_i64(value as i64);
    }
    serializer.serialize_f64(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_builders_match_the_documented_layout() {
        // docs/data/activity.md: 81 (empty) 03 start 04 end, and 81 { 02 index }.
        assert_eq!(totals_request().service, SERVICE);
        assert_eq!(totals_request().command, TOTALS_COMMAND);
        assert_eq!(totals_request().payload, vec![0x01, 0x00]);

        let count = step_count_request(1_700_000_000, 1_700_003_600);
        assert_eq!(count.command, STEP_COUNT_COMMAND);
        assert_eq!(
            count.payload,
            vec![
                0x81, 0x00, 0x03, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x04, 0x04, 0x65, 0x53, 0xff, 0x10,
            ]
        );
        assert_eq!(
            sleep_count_request(1_700_000_000, 1_700_003_600).command,
            SLEEP_COUNT_COMMAND
        );

        let record = step_record_request(0);
        assert_eq!(record.command, STEP_DATA_COMMAND);
        assert_eq!(record.payload, vec![0x81, 0x04, 0x02, 0x02, 0x00, 0x00]);
    }

    #[test]
    fn bitmap2_reports_the_resting_heart_rate_byte_verbatim() {
        // docs/data/activity.md: bitmap 2 bit `0x02` is one byte, and the Fit 4 sends `0` for a
        // minute without a resting value. The decoder keeps the wire value (the data fixtures pin
        // `rhr: 0`); `huabridge-store` maps the sentinel to NULL so means skip it.
        let mut sentinel = StepSample::new(0);
        decode_step_sample(&[0x80, 0x02, 0x00], &mut sentinel);
        assert_eq!(sentinel.rhr, Some(0));

        let mut measured = StepSample::new(0);
        decode_step_sample(&[0x80, 0x02, 0x37], &mut measured);
        assert_eq!(measured.rhr, Some(0x37));
    }

    #[test]
    fn watch_errors_keep_the_swift_wording() {
        let error = parse_totals(&[0x7f, 0x04, 0x00, 0x01, 0x86, 0xaa]).expect_err("refused");
        assert_eq!(error.to_string(), "The watch rejected 07/03 (0x000186aa).");
    }
}
