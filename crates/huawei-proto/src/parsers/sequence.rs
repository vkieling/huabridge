//! TruSleep `sequence_data` dictionary container parser. Lane C1.
//!
//! Port of the `sequence_data` parts of `HuaweiFileParsers`
//! (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
//! `devices/huawei/HuaweiSequenceDataFileParser.java`,
//! `devices/huawei/HuaweiSequenceDataParserBase.java` and
//! `devices/huawei/HuaweiTrueSleepSequenceDataParser.java`, with the layout in
//! `docs/data/sleep.md`.
//!
//! The container is big-endian; the sleep stage records inside `details` are little-endian.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Serialize, Serializer};
use thiserror::Error;

use crate::error::ProtoError;
use crate::tlv::Tlv;

/// Header length: `[dataSize u32][dictId u32][fileType u16][fileVersion u16][20 bytes]`.
pub const HEADER_LENGTH: usize = 32;

/// Per-record header length, before the summary and detail blocks.
pub const RECORD_HEADER_LENGTH: usize = 32;

/// Largest detail block accepted, mirroring the Swift 20 MiB guard.
pub const MAXIMUM_DETAIL_LENGTH: usize = 20 * 1024 * 1024;

/// The four bytes the watch uses for a missing float (`-1`), treated as absent.
const MISSING_FLOAT: [u8; 4] = [0xbf, 0x80, 0x00, 0x00];

/// Errors raised while parsing a `sequence_data` file.
///
/// Port of the throws from `HuaweiFileParsers.parseSequence`/`sleepSummary`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); the `malformed` wording is
/// `HuaweiDataError.malformed`'s (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SequenceError {
    /// The container is shorter than its header or otherwise violates the layout.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// A summary is not valid TLV.
    #[error(transparent)]
    Packet(#[from] ProtoError),
}

/// The `sequence_data` file header.
///
/// Port of `HuaweiFileParsers.SequenceHeader`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiSequenceDataFileParser.java` (`parseSequenceFileData`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceHeader {
    /// Declared payload size.
    pub data_size: u32,
    /// Dictionary id; `700013` for the sleep dictionary.
    pub dict_id: u32,
    /// File type; the sleep dictionary is `1`.
    pub file_type: u16,
    /// File format version.
    pub file_version: u16,
    /// The 20 reserved bytes, kept verbatim.
    pub extra: [u8; 20],
}

/// One summary/details record of a `sequence_data` file.
///
/// Port of `HuaweiFileParsers.SequenceRecord`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiSequenceDataFileParser.java` (`parseSequenceData`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceRecord {
    /// Start of the recorded window, epoch seconds.
    pub start: u32,
    /// End of the recorded window, epoch seconds.
    pub end: u32,
    /// Only version 1 summaries are TLV.
    pub data_version: u8,
    /// Only summary type 2 is TLV (and only when `file_type != 2`).
    pub summary_type: u8,
    /// The raw summary block; see [`sleep_summary`].
    pub summary: Vec<u8>,
    /// The raw little-endian stage block; see [`sleep_stages`].
    pub details: Vec<u8>,
}

/// A parsed `sequence_data` file.
///
/// Port of the tuple `HuaweiFileParsers.parseSequence` returns
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SequenceFile {
    /// The file header.
    pub header: SequenceHeader,
    /// Every complete record; a truncated trailing block is dropped, as in Swift.
    pub records: Vec<SequenceRecord>,
}

/// One `03`/`04`/`05` triple from a summary's nested containers.
///
/// Port of the tuples `HuaweiFileParsers.parseSequenceSummary` returns
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiSequenceDataParserBase.parseTLVData`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SummaryEntry {
    /// `03`: dictionary id.
    pub dict_id: i64,
    /// `04`: value type (1/2/4 int, 3 long, 5 string, 6 double bits).
    pub data_type: i64,
    /// `05`: the raw value bytes.
    pub value: Vec<u8>,
}

/// One named (or unmapped) summary value.
///
/// Port of the `Any` values `HuaweiFileParsers.sleepSummary` builds for JSON
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`). Integral floats serialize as
/// integers so the JSON matches Foundation's `JSONSerialization`.
#[derive(Debug, Clone, PartialEq)]
pub enum SequenceValue {
    /// Types 1, 2, 3 and 4.
    Integer(i64),
    /// Type 6, the IEEE-754 double bits.
    Double(f64),
    /// Type 5.
    Text(String),
    /// A nested object, used for `unmapped`.
    Object(BTreeMap<String, SequenceValue>),
}

/// The named values of a sleep summary, plus any unmapped dictionary ids.
///
/// Port of the dictionary `HuaweiFileParsers.sleepSummary` returns
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiTrueSleepSequenceDataParser` and the dictionary table in `docs/data/sleep.md`.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(transparent)]
pub struct SleepSummary(BTreeMap<String, SequenceValue>);

impl SleepSummary {
    /// Returns one named value.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&SequenceValue> {
        self.0.get(name)
    }

    /// Returns one named value as an integer, as Swift's `as? Int` casts do.
    #[must_use]
    pub fn integer(&self, name: &str) -> Option<i64> {
        match self.0.get(name) {
            Some(SequenceValue::Integer(value)) => Some(*value),
            _ => None,
        }
    }

    /// Returns one named value as a floating point number.
    #[must_use]
    pub fn number(&self, name: &str) -> Option<f64> {
        match self.0.get(name) {
            Some(SequenceValue::Integer(value)) => Some(*value as f64),
            Some(SequenceValue::Double(value)) => Some(*value),
            _ => None,
        }
    }

    /// Returns one named value as text.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.0.get(name) {
            Some(SequenceValue::Text(value)) => Some(value),
            _ => None,
        }
    }

    /// Returns the `unmapped` object, if the summary carried unknown dictionary ids.
    #[must_use]
    pub fn unmapped(&self) -> Option<&BTreeMap<String, SequenceValue>> {
        match self.0.get("unmapped") {
            Some(SequenceValue::Object(values)) => Some(values),
            _ => None,
        }
    }

    /// Iterates the named values in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &SequenceValue)> {
        self.0.iter()
    }

    /// True when the summary carried no values.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// One merged sleep stage from a `details` block.
///
/// Port of the stage dictionaries `HuaweiFileParsers.sleepStages` builds
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiTrueSleepSequenceDataParser.parseSleepDetails`, with the merge documented in
/// `docs/data/sleep.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepStage {
    /// Start of the merged stage, epoch seconds.
    pub start: i64,
    /// Length of the merged stage in minutes.
    pub minutes: u32,
    /// The raw stage code (1 light, 2 REM, 3 deep, 4 awake, 5 nap; `docs/data/sleep.md`).
    pub status: u8,
    /// The start instant in ISO 8601; Swift spells the key `startISO`.
    #[serde(rename = "startISO")]
    pub start_iso: String,
}

/// Parses a `sequence_data` container.
///
/// Port of `HuaweiFileParsers.parseSequence`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiSequenceDataFileParser.java` (`parseSequenceFileData`,
/// `parseSequenceData`).
///
/// A record is only emitted when its whole summary and detail blocks are present, so a truncated
/// trailing block stops the loop and keeps the earlier records, as in Swift.
pub fn parse_sequence(data: &[u8]) -> Result<SequenceFile, SequenceError> {
    if data.len() < HEADER_LENGTH {
        return Err(SequenceError::Malformed(
            "sequence file is shorter than its header".to_owned(),
        ));
    }
    let header = SequenceHeader {
        data_size: u32_at(data, 0)?,
        dict_id: u32_at(data, 4)?,
        file_type: u16_at(data, 8)?,
        file_version: u16_at(data, 10)?,
        extra: data[12..32].try_into().map_err(|_| truncated())?,
    };

    let mut offset = HEADER_LENGTH;
    let mut records = Vec::new();
    while data.len().saturating_sub(offset) >= RECORD_HEADER_LENGTH {
        let start = u32_at(data, offset)?;
        let end = u32_at(data, offset + 4)?;
        let data_version = data[offset + 8];
        let summary_type = data[offset + 9];
        let summary_length = usize::from(u16_at(data, offset + 10)?);
        let detail_length = usize::try_from(u32_at(data, offset + 12)?)
            .map_err(|_| SequenceError::Malformed("detail length is too large".to_owned()))?;
        offset += RECORD_HEADER_LENGTH;

        let mut summary = Vec::new();
        if data_version == 1 && summary_length > 0 {
            let Some(block) = data.get(offset..offset.saturating_add(summary_length)) else {
                break;
            };
            summary = block.to_vec();
            offset += summary_length;
        }

        let mut details = Vec::new();
        if detail_length > 0 && detail_length <= MAXIMUM_DETAIL_LENGTH {
            let Some(block) = data.get(offset..offset.saturating_add(detail_length)) else {
                break;
            };
            details = block.to_vec();
            offset += detail_length;
        }

        records.push(SequenceRecord {
            start,
            end,
            data_version,
            summary_type,
            summary,
            details,
        });
    }

    Ok(SequenceFile { header, records })
}

/// Parses the `03`/`04`/`05` triples of a summary block.
///
/// Port of `HuaweiFileParsers.parseSequenceSummary`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiSequenceDataParserBase.parseTLVData`. Containers are identified by the high bit of
/// their tag; unparseable inner containers and triples without `03`, `04` and `05` are skipped.
pub fn parse_summary(summary: &[u8]) -> Result<Vec<SummaryEntry>, SequenceError> {
    let outer = Tlv::parse(summary)?;
    let mut entries = Vec::new();
    for container in outer.fields().iter().filter(|field| field.tag & 0x80 != 0) {
        let Ok(inner) = Tlv::parse(&container.value) else {
            continue;
        };
        for item in inner.fields().iter().filter(|field| field.tag & 0x80 != 0) {
            let Ok(fields) = Tlv::parse(&item.value) else {
                continue;
            };
            let (Some(dict_id), Some(data_type), Some(value)) = (
                fields.first(0x03).and_then(int),
                fields.first(0x04).and_then(int),
                fields.first(0x05),
            ) else {
                continue;
            };
            entries.push(SummaryEntry {
                dict_id,
                data_type,
                value: value.to_vec(),
            });
        }
    }
    Ok(entries)
}

/// Decodes one summary value.
///
/// Port of `HuaweiFileParsers.sequenceValue`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiSequenceDataParserBase.getValueAsLong` (`readAsInteger` rejects the float `-1`).
/// Returns `None` for unknown types, malformed lengths and the `0xBF800000` missing marker.
#[must_use]
pub fn sequence_value(data_type: i64, value: &[u8]) -> Option<SequenceValue> {
    if value == MISSING_FLOAT {
        return None;
    }
    match data_type {
        // 1/2/4 are int, byte and short; 3 is a long, which Swift also reads through `int`.
        1..=4 => int(value).map(SequenceValue::Integer),
        5 => String::from_utf8(value.to_vec())
            .ok()
            .map(SequenceValue::Text),
        6 => {
            let bytes: [u8; 8] = value.try_into().ok()?;
            Some(SequenceValue::Double(f64::from_bits(u64::from_be_bytes(
                bytes,
            ))))
        }
        _ => None,
    }
}

/// Decodes a sleep summary block into named values.
///
/// Port of `HuaweiFileParsers.sleepSummary`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiTrueSleepSequenceDataParser.fillData`/`correctSummary` and the dictionary table in
/// `docs/data/sleep.md`. Unknown dictionary ids go to `unmapped`; the five time fields gain an
/// `…ISO` companion when positive.
pub fn sleep_summary(summary: &[u8]) -> Result<SleepSummary, SequenceError> {
    let mut values = BTreeMap::new();
    let mut unmapped = BTreeMap::new();
    for entry in parse_summary(summary)? {
        let Some(value) = sequence_value(entry.data_type, &entry.value) else {
            continue;
        };
        match sleep_dictionary_name(entry.dict_id) {
            Some(name) => {
                values.insert(name.to_owned(), value);
            }
            None => {
                unmapped.insert(entry.dict_id.to_string(), value);
            }
        }
    }

    // Gadgetbridge's `correctSummary`: a negative `validData` means the times and scores are
    // placeholders. `sequence_value` rejects the `0xBF800000` float -1 and never yields a negative
    // integer, so this branch is unreachable with the current decoders; it is kept because the
    // Swift reference applies it and a future decoder change must not silently drop it.
    if let Some(SequenceValue::Integer(valid)) = values.get("validData")
        && *valid < 0
    {
        values.insert("bedTime".to_owned(), SequenceValue::Integer(0));
        values.insert("risingTime".to_owned(), SequenceValue::Integer(0));
        for key in [
            "sleepScore",
            "sleepDataQuality",
            "deepPart",
            "snoreFreq",
            "sleepEfficiency",
            "sleepLatency",
            "prepareSleepTime",
        ] {
            values.insert(key.to_owned(), SequenceValue::Integer(-1));
        }
    }

    for (source, target) in [
        ("fallAsleepTime", "fallAsleepTimeISO"),
        ("bedTime", "bedTimeISO"),
        ("risingTime", "risingTimeISO"),
        ("wakeupTime", "wakeupTimeISO"),
        ("prepareSleepTime", "prepareSleepTimeISO"),
    ] {
        let Some(seconds) = integer_value(&values, source) else {
            continue;
        };
        if seconds <= 0 {
            continue;
        }
        if let Some(text) = iso_timestamp(seconds) {
            values.insert(target.to_owned(), SequenceValue::Text(text));
        }
    }

    if !unmapped.is_empty() {
        values.insert("unmapped".to_owned(), SequenceValue::Object(unmapped));
    }
    Ok(SleepSummary(values))
}

/// Expands a `details` block into merged sleep stages.
///
/// Port of `HuaweiFileParsers.sleepStages`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiTrueSleepSequenceDataParser.parseSleepDetails`, with the per-minute expansion and the
/// merge of consecutive equal stages documented in `docs/data/sleep.md`.
///
/// Records are eight bytes: `[durationSeconds u32 little-endian][stage u8][3 reserved]`.
/// Durations of zero, durations not whole minutes, zero stages and spans over a day are skipped.
#[must_use]
pub fn sleep_stages(details: &[u8], start: i64) -> Vec<SleepStage> {
    if details.is_empty() || !details.len().is_multiple_of(4) {
        return Vec::new();
    }
    let mut stages: Vec<SleepStage> = Vec::new();
    let mut time = start;
    let mut offset = 0usize;
    while details.len().saturating_sub(offset) >= 8 {
        let duration = i64::from(u32::from_le_bytes([
            details[offset],
            details[offset + 1],
            details[offset + 2],
            details[offset + 3],
        ]));
        let status = details[offset + 4];
        offset += 8;
        if duration == 0 || duration % 60 != 0 || status == 0 || duration / 60 > 1_440 {
            continue;
        }
        let minutes = u32::try_from(duration / 60).unwrap_or(u32::MAX);
        let mut merged = false;
        if let Some(last) = stages.last_mut()
            && last.status == status
            && last.start.saturating_add(i64::from(last.minutes) * 60) == time
        {
            last.minutes = last.minutes.saturating_add(minutes);
            merged = true;
        }
        if !merged {
            stages.push(SleepStage {
                start: time,
                minutes,
                status,
                start_iso: iso_timestamp(time).unwrap_or_default(),
            });
        }
        time = time.saturating_add(duration);
    }
    stages
}

/// Looks up a dictionary id in `HuaweiFileParsers.sleepDictionaryNames`.
///
/// Port of the table in `HuaweiFileParsers.sleepDictionaryNames`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `HuaweiTrueSleepSequenceDataParser.fillData`.
#[must_use]
pub fn sleep_dictionary_name(dict_id: i64) -> Option<&'static str> {
    Some(match dict_id {
        700_013_686 => "fallAsleepTime",
        700_013_298 => "bedTime",
        700_013_973 => "risingTime",
        700_013_156 => "wakeupTime",
        700_013_786 => "validData",
        700_013_254 => "sleepDataQuality",
        700_013_679 => "deepPart",
        700_013_721 => "snoreFreq",
        700_013_245 => "sleepScore",
        700_013_713 => "sleepLatency",
        700_013_232 => "sleepEfficiency",
        700_013_436 => "minHeartRate",
        700_013_502 => "maxHeartRate",
        700_013_340 => "minOxygenSaturation",
        700_013_026 => "maxOxygenSaturation",
        700_013_646 => "minBreathRate",
        700_013_492 => "maxBreathRate",
        700_013_824 => "hrvDayToBaseline",
        700_013_355 => "maxHrvBaseline",
        700_013_305 => "minHrvBaseline",
        700_013_878 => "avgHrv",
        700_013_236 => "breathRateDayToBaseline",
        700_013_225 => "maxBreathRateBaseline",
        700_013_839 => "minBreathRateBaseline",
        700_013_886 => "avgBreathRate",
        700_013_718 => "oxygenSaturationDayToBaseline",
        700_013_227 => "maxOxygenSaturationBaseline",
        700_013_633 => "minOxygenSaturationBaseline",
        700_013_468 => "avgOxygenSaturation",
        700_013_810 => "heartRateDayToBaseline",
        700_013_841 => "maxHeartRateBaseline",
        700_013_722 => "minHeartRateBaseline",
        700_013_580 => "avgHeartRate",
        700_013_759 => "rdi",
        700_013_635 => "wakeCount",
        700_013_670 => "turnOverCount",
        700_013_821 => "prepareSleepTime",
        700_013_925 => "wakeUpFeeling",
        700_013_697 => "sleepVersion",
        _ => return None,
    })
}

/// Formats epoch seconds as `ISO8601DateFormatter` does with its default options.
///
/// Port of `HuaweiDataEncoding.iso` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
#[must_use]
pub fn iso_timestamp(seconds: i64) -> Option<String> {
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|instant| instant.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Returns the integer named `name`, if present (Swift's `as? Int` cast).
fn integer_value(values: &BTreeMap<String, SequenceValue>, name: &str) -> Option<i64> {
    match values.get(name) {
        Some(SequenceValue::Integer(value)) => Some(*value),
        _ => None,
    }
}

/// Reads a big-endian unsigned integer of up to eight bytes.
///
/// Port of `HuaweiFileParsers.int` (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`),
/// which reads up to 8 bytes. Values above `i64::MAX` are reported as missing instead of trapping
/// as Swift's `Int(_:)` would.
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

/// Reads a big-endian `u32` at `offset`.
fn u32_at(data: &[u8], offset: usize) -> Result<u32, SequenceError> {
    let bytes = data
        .get(offset..offset.saturating_add(4))
        .ok_or_else(truncated)?;
    Ok(u32::from_be_bytes(
        bytes.try_into().map_err(|_| truncated())?,
    ))
}

/// Reads a big-endian `u16` at `offset`.
fn u16_at(data: &[u8], offset: usize) -> Result<u16, SequenceError> {
    let bytes = data
        .get(offset..offset.saturating_add(2))
        .ok_or_else(truncated)?;
    Ok(u16::from_be_bytes(
        bytes.try_into().map_err(|_| truncated())?,
    ))
}

/// The error used for header fields that the length guards should have covered.
fn truncated() -> SequenceError {
    SequenceError::Malformed("sequence file is truncated".to_owned())
}

impl Serialize for SequenceValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Integer(value) => serializer.serialize_i64(*value),
            Self::Double(value) => serialize_json_number(*value, serializer),
            Self::Text(value) => serializer.serialize_str(value),
            Self::Object(values) => values.serialize(serializer),
        }
    }
}

/// Serializes a float the way Foundation's `JSONSerialization` does: integral values lose the
/// decimal point (`1.0` prints as `1`), so Rust JSON matches the Swift output byte for byte.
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
    fn missing_float_and_unknown_types_are_absent() {
        assert_eq!(sequence_value(1, &MISSING_FLOAT), None);
        assert_eq!(sequence_value(9, &[0x01]), None);
        assert_eq!(
            sequence_value(1, &[0x00, 0x58]),
            Some(SequenceValue::Integer(88))
        );
        assert_eq!(sequence_value(6, &[0x01]), None);
    }

    #[test]
    fn every_documented_dictionary_id_is_named() {
        for id in [
            700_013_686,
            700_013_298,
            700_013_973,
            700_013_156,
            700_013_786,
            700_013_254,
            700_013_679,
            700_013_721,
            700_013_245,
            700_013_713,
            700_013_232,
            700_013_436,
            700_013_502,
            700_013_340,
            700_013_026,
            700_013_646,
            700_013_492,
            700_013_824,
            700_013_355,
            700_013_305,
            700_013_878,
            700_013_236,
            700_013_225,
            700_013_839,
            700_013_886,
            700_013_718,
            700_013_227,
            700_013_633,
            700_013_468,
            700_013_810,
            700_013_841,
            700_013_722,
            700_013_580,
            700_013_759,
            700_013_635,
            700_013_670,
            700_013_821,
            700_013_925,
            700_013_697,
        ] {
            assert!(sleep_dictionary_name(id).is_some(), "id {id} is unnamed");
        }
        assert_eq!(sleep_dictionary_name(700_013_999), None);
    }
}
