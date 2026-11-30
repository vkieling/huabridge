//! Privacy-safe structural summaries for a diagnostic evidence bundle.
//!
//! The evidence run (`docs/evidence.md`) answers three open questions without exporting health
//! data: what the unrecognized stress file version 3584 looks like, why recent TruSleep is absent,
//! and what the never-captured `1a/05` reply carries. This module only describes **shape**:
//! payload and file lengths, TLV tags and value lengths, value classes (empty/text/numeric/binary),
//! documented header fields, byte-class histograms and candidate record boundaries.
//!
//! It never returns a payload or file byte, an identifier, a timestamp or a health value. The one
//! exception is a documented protocol header word (the stress `version`/`bitmap`/`fileSize` and the
//! sequence `dictId`/`fileType`/`fileVersion`), which the data pages already define as protocol
//! metadata. The CLI writes raw bytes only behind its explicit `--keep-raw` switch.

use std::collections::BTreeMap;

use serde::Serialize;

use crate::parsers::sequence::parse_sequence;
use crate::parsers::stress::{self, StressParse};
use crate::tlv::Tlv;

/// Coarse class of one TLV value. The value itself is never kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ValueClass {
    /// Zero-length value.
    Empty,
    /// Every byte is `0x00`.
    Zero,
    /// Every byte is printable ASCII.
    Text,
    /// Every byte is an ASCII decimal digit.
    Digits,
    /// Anything else.
    Binary,
}

/// One TLV field's tag and length, without its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlvEntryShape {
    /// One-byte tag.
    pub tag: u8,
    /// Value length in bytes.
    pub length: usize,
    /// Coarse class of the value.
    pub class: ValueClass,
}

/// The TLV shape of one payload.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlvShape {
    /// Fields in wire order.
    pub entries: Vec<TlvEntryShape>,
}

/// A privacy-safe summary of one command payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PayloadShape {
    /// Total payload length.
    pub payload_len: usize,
    /// TLV fields, or `None` when the body is not TLV.
    pub tlv: Option<TlvShape>,
    /// The `7f` result code when the body carries one that is not `100000` (OK).
    pub status_code: Option<u32>,
    /// Byte-class histogram of the whole payload.
    pub byte_classes: ByteClasses,
}

/// Counts of bytes by class, never the bytes themselves.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ByteClasses {
    /// `0x00`.
    pub zero: usize,
    /// `0x01`–`0x1f`.
    pub control: usize,
    /// `0x20`–`0x7e`.
    pub ascii: usize,
    /// `0x7f`–`0xff`.
    pub high: usize,
}

/// Describes one command payload without copying a value.
#[must_use]
pub fn summarize_payload(payload: &[u8]) -> PayloadShape {
    PayloadShape {
        payload_len: payload.len(),
        tlv: Tlv::parse(payload).ok().map(|tlv| TlvShape {
            entries: tlv
                .fields()
                .iter()
                .map(|field| TlvEntryShape {
                    tag: field.tag,
                    length: field.value.len(),
                    class: classify(&field.value),
                })
                .collect(),
        }),
        status_code: status_code(payload),
        byte_classes: byte_classes(payload),
    }
}

/// The `7f` status of a reply, when it carries one that is not `100000` (OK).
#[must_use]
pub fn status_code(payload: &[u8]) -> Option<u32> {
    let tlv = Tlv::parse(payload).ok()?;
    let value = tlv.first(0x7f)?;
    let code = value.get(value.len().saturating_sub(4)..)?;
    let bytes: [u8; 4] = code.try_into().ok()?;
    let code = u32::from_be_bytes(bytes);
    (code != 0x0001_86a0).then_some(code)
}

fn classify(value: &[u8]) -> ValueClass {
    if value.is_empty() {
        return ValueClass::Empty;
    }
    if value.iter().all(|byte| *byte == 0) {
        return ValueClass::Zero;
    }
    if value.iter().all(u8::is_ascii_digit) {
        return ValueClass::Digits;
    }
    if value
        .iter()
        .all(|byte| byte.is_ascii_graphic() || *byte == b' ')
    {
        return ValueClass::Text;
    }
    ValueClass::Binary
}

fn byte_classes(data: &[u8]) -> ByteClasses {
    let mut classes = ByteClasses::default();
    for byte in data {
        match byte {
            0x00 => classes.zero += 1,
            0x01..=0x1f => classes.control += 1,
            0x20..=0x7e => classes.ascii += 1,
            _ => classes.high += 1,
        }
    }
    classes
}

/// The TruSleep container (`sequence_data`) described by shape only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceShape {
    /// File length.
    pub length: usize,
    /// Declared payload size (header offset 0).
    pub data_size: u32,
    /// Dictionary id (header offset 4).
    pub dict_id: u32,
    /// File type (header offset 8).
    pub file_type: u16,
    /// File format version (header offset 10).
    pub file_version: u16,
    /// True when the declared payload size equals the downloaded length.
    pub declared_size_matches_download: bool,
    /// Complete records parsed.
    pub record_count: usize,
    /// Smallest and largest summary block, when any record parsed.
    pub summary_lengths: Option<LengthRange>,
    /// Smallest and largest detail block, when any record parsed.
    pub detail_lengths: Option<LengthRange>,
    /// True when every detail block is a whole number of 8-byte stage records.
    pub details_multiple_of_8: bool,
    /// Distinct `03` dictionary ids seen in the summaries, with their counts.
    pub summary_dictionary_ids: BTreeMap<i64, usize>,
    /// Distinct summary value types (`04`), with their counts.
    pub summary_value_types: BTreeMap<i64, usize>,
    /// Bytes after the last complete record.
    pub trailing_bytes: usize,
    /// Byte-class histogram of the whole file.
    pub byte_classes: ByteClasses,
}

/// A smallest/largest pair.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LengthRange {
    /// Smallest length in bytes.
    pub min: usize,
    /// Largest length in bytes.
    pub max: usize,
}

/// Describes a `sequence_data` download without exposing a sleep value or timestamp.
#[must_use]
pub fn describe_sequence(data: &[u8]) -> SequenceShape {
    let parsed = parse_sequence(data).ok();
    let records = parsed
        .as_ref()
        .map(|file| file.records.as_slice())
        .unwrap_or_default();
    let body = 32_usize;
    let consumed: usize = records
        .iter()
        .map(|record| 32 + record.summary.len() + record.details.len())
        .sum();
    let mut summary_dictionary_ids = BTreeMap::new();
    let mut summary_value_types = BTreeMap::new();
    for record in records {
        if let Ok(tlv) = Tlv::parse(&record.summary) {
            for field in tlv.fields() {
                if let Ok(inner) = Tlv::parse(&field.value) {
                    for entry in inner.fields() {
                        if let Ok(nested) = Tlv::parse(&entry.value) {
                            for value in nested.fields() {
                                match value.tag {
                                    0x03 => {
                                        let id = be_i64(&value.value).unwrap_or(-1);
                                        *summary_dictionary_ids.entry(id).or_insert(0) += 1;
                                    }
                                    0x04 => {
                                        let kind = be_i64(&value.value).unwrap_or(-1);
                                        *summary_value_types.entry(kind).or_insert(0) += 1;
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let header = parsed.as_ref().map(|file| file.header.clone());
    SequenceShape {
        length: data.len(),
        data_size: header.as_ref().map_or(0, |header| header.data_size),
        dict_id: header.as_ref().map_or(0, |header| header.dict_id),
        file_type: header.as_ref().map_or(0, |header| header.file_type),
        file_version: header.as_ref().map_or(0, |header| header.file_version),
        declared_size_matches_download: header
            .as_ref()
            .is_some_and(|header| usize::try_from(header.data_size) == Ok(data.len())),
        record_count: records.len(),
        summary_lengths: range(records.iter().map(|record| record.summary.len())),
        detail_lengths: range(records.iter().map(|record| record.details.len())),
        details_multiple_of_8: records.iter().all(|record| record.details.len() % 8 == 0),
        summary_dictionary_ids,
        summary_value_types,
        trailing_bytes: data.len().saturating_sub(body + consumed),
        byte_classes: byte_classes(data),
    }
}

fn range(mut lengths: impl Iterator<Item = usize>) -> Option<LengthRange> {
    let first = lengths.next()?;
    let mut range = LengthRange {
        min: first,
        max: first,
    };
    for length in lengths {
        range.min = range.min.min(length);
        range.max = range.max.max(length);
    }
    Some(range)
}

fn be_i64(bytes: &[u8]) -> Option<i64> {
    match bytes.len() {
        1 => Some(i64::from(bytes[0])),
        2 => Some(i64::from(u16::from_be_bytes(bytes.try_into().ok()?))),
        4 => Some(i64::from(u32::from_be_bytes(bytes.try_into().ok()?))),
        8 => Some(i64::from_be_bytes(bytes.try_into().ok()?)),
        _ => None,
    }
}

/// One candidate record stride suggested by repeated plausible epoch words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateStride {
    /// Distance in bytes between the repeated words.
    pub stride: usize,
    /// How many words were found at that stride.
    pub count: usize,
}

/// The `rrisqi_data.bin` stress file described by shape only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StressShape {
    /// File length.
    pub length: usize,
    /// Declared size (header offset 0).
    pub file_size: u64,
    /// Bitmap (header offset 8).
    pub bitmap: u16,
    /// Version (header offset 12); the Fit 4 reports 3584.
    pub version: u16,
    /// Bytes after the 48-byte header.
    pub body_length: usize,
    /// True when the declared size equals the downloaded length.
    pub declared_size_matches_download: bool,
    /// Body lengths that divide into whole records, for plausible strides.
    pub dividing_strides: Vec<usize>,
    /// Record start candidates from repeated big-endian epoch words (stride and count only).
    pub big_endian_strides: Vec<CandidateStride>,
    /// Record start candidates from repeated little-endian epoch words.
    pub little_endian_strides: Vec<CandidateStride>,
    /// Header byte offsets that carry any non-zero byte, so a reader can see where fields start.
    pub header_nonzero_offsets: Vec<usize>,
    /// Byte-class histogram of the whole file.
    pub byte_classes: ByteClasses,
}

/// Plausible epoch-second window used to find field boundaries. The bounds themselves are never
/// reported: a match only contributes a stride, so no timestamp reaches the bundle.
const EPOCH_MIN: u32 = 1_400_000_000;
const EPOCH_MAX: u32 = 2_200_000_000;

/// Describes a stress download without exposing a score, feature or interval.
#[must_use]
pub fn describe_stress(data: &[u8]) -> StressShape {
    let header = match stress::parse(data) {
        StressParse::Parsed(file) => Some(file.header),
        StressParse::UnsupportedVersion { header, .. } => Some(header),
        StressParse::TooShort => None,
    };
    let header_length = stress::HEADER_LENGTH.min(data.len());
    let body_start = stress::HEADER_LENGTH.min(data.len());
    let body = &data[body_start..];
    let mut dividing_strides = Vec::new();
    for stride in 4..=160_usize {
        if body.len() >= stride && body.len().is_multiple_of(stride) {
            dividing_strides.push(stride);
        }
    }
    StressShape {
        length: data.len(),
        file_size: header.map_or(0, |header| header.file_size),
        bitmap: header.map_or(0, |header| header.bitmap),
        version: header.map_or(0, |header| header.version),
        body_length: body.len(),
        declared_size_matches_download: header.is_some_and(|header| {
            header.file_size == u64::try_from(data.len()).unwrap_or(u64::MAX)
        }),
        dividing_strides,
        big_endian_strides: epoch_strides(body, true),
        little_endian_strides: epoch_strides(body, false),
        header_nonzero_offsets: (0..header_length)
            .filter(|offset| data[*offset] != 0)
            .collect(),
        byte_classes: byte_classes(data),
    }
}

/// Finds the most common distances between plausible epoch words at 4-byte alignment.
fn epoch_strides(body: &[u8], big_endian: bool) -> Vec<CandidateStride> {
    let mut positions = Vec::new();
    let mut offset = 0_usize;
    while offset + 4 <= body.len() {
        let word: [u8; 4] = match body[offset..offset + 4].try_into() {
            Ok(word) => word,
            Err(_) => break,
        };
        let value = if big_endian {
            u32::from_be_bytes(word)
        } else {
            u32::from_le_bytes(word)
        };
        if (EPOCH_MIN..=EPOCH_MAX).contains(&value) {
            positions.push(offset);
        }
        offset += 4;
    }
    let mut strides: BTreeMap<usize, usize> = BTreeMap::new();
    for pair in positions.windows(2) {
        *strides.entry(pair[1] - pair[0]).or_insert(0) += 1;
    }
    let mut candidates: Vec<CandidateStride> = strides
        .into_iter()
        .map(|(stride, count)| CandidateStride { stride, count })
        .collect();
    candidates.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.stride.cmp(&right.stride))
    });
    candidates.truncate(5);
    candidates
}

/// A legacy `sleep_state.bin` download described by shape only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacySleepShape {
    /// File length.
    pub length: usize,
    /// Whole 16-byte records.
    pub record_count: usize,
    /// Bytes after the last whole record.
    pub trailing_bytes: usize,
    /// Byte-class histogram of the whole file.
    pub byte_classes: ByteClasses,
}

/// Describes a legacy `sleep_state.bin` download without exposing a window.
#[must_use]
pub fn describe_legacy_sleep(data: &[u8]) -> LegacySleepShape {
    LegacySleepShape {
        length: data.len(),
        record_count: data.len() / 16,
        trailing_bytes: data.len() % 16,
        byte_classes: byte_classes(data),
    }
}

/// Any other downloaded file, described by length and byte classes only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpaqueShape {
    /// File length.
    pub length: usize,
    /// Byte-class histogram of the whole file.
    pub byte_classes: ByteClasses,
}

/// Describes a file this build does not parse.
#[must_use]
pub fn describe_opaque(data: &[u8]) -> OpaqueShape {
    OpaqueShape {
        length: data.len(),
        byte_classes: byte_classes(data),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parsers::sequence::HEADER_LENGTH as SEQUENCE_HEADER;
    use crate::parsers::sequence::RECORD_HEADER_LENGTH as SEQUENCE_RECORD_HEADER;

    #[test]
    fn a_payload_summary_reports_tags_lengths_and_classes_but_never_a_value() {
        let payload = crate::tlv::Tlv::encode(&[
            crate::tlv::TlvField::new(0x01, b"account-id".to_vec()),
            crate::tlv::TlvField::new(0x02, vec![0_u8; 4]),
            crate::tlv::TlvField::new(0x7f, 0x0001_86a4_u32.to_be_bytes().to_vec()),
        ]);
        let shape = summarize_payload(&payload);
        assert_eq!(shape.payload_len, payload.len());
        let tlv = shape.tlv.expect("a TLV body");
        assert_eq!(tlv.entries.len(), 3);
        assert_eq!(tlv.entries[0].tag, 0x01);
        assert_eq!(tlv.entries[0].length, "account-id".len());
        assert_eq!(tlv.entries[0].class, ValueClass::Text);
        assert_eq!(tlv.entries[1].class, ValueClass::Zero);
        // The `7f` code is protocol metadata, so it is reported.
        assert_eq!(shape.status_code, Some(0x0001_86a4));
        for entry in tlv.entries {
            let _ = entry.length;
        }
    }

    #[test]
    fn a_non_tlv_body_still_gets_a_byte_class_histogram() {
        let shape = summarize_payload(&[0x00, 0x01, 0x41, 0xff]);
        assert!(shape.tlv.is_none());
        assert_eq!(
            shape.byte_classes,
            ByteClasses {
                zero: 1,
                control: 1,
                ascii: 1,
                high: 1
            }
        );
    }

    #[test]
    fn a_version_3584_stress_file_gets_header_fields_and_stride_hints() {
        // 48-byte header, then two fake 32-byte records whose first word is a plausible epoch.
        let mut file = vec![0_u8; 48];
        file[0..8].copy_from_slice(&112_u64.to_be_bytes());
        file[8..10].copy_from_slice(&0x0001_u16.to_be_bytes());
        file[12..14].copy_from_slice(&3584_u16.to_be_bytes());
        for index in 0..2_u32 {
            let start = 1_700_000_000_u32 + index * 3_600;
            file.extend_from_slice(&start.to_be_bytes());
            file.extend_from_slice(&[0x00; 28]);
        }
        let shape = describe_stress(&file);
        assert_eq!(shape.version, 3584);
        assert_eq!(shape.body_length, 64);
        assert_eq!(shape.file_size, 112);
        assert!(shape.dividing_strides.contains(&32));
        assert_eq!(
            shape.big_endian_strides.first().copied(),
            Some(CandidateStride {
                stride: 32,
                count: 1
            })
        );
        assert!(shape.header_nonzero_offsets.contains(&12));
    }

    #[test]
    fn a_sequence_file_reports_counts_and_lengths_not_values() {
        // One record with a tiny nested summary and an 8-byte detail block.
        let summary = crate::tlv::Tlv::encode(&[crate::tlv::TlvField::new(
            0x81,
            crate::tlv::Tlv::encode(&[crate::tlv::TlvField::new(
                0x82,
                crate::tlv::Tlv::encode(&[
                    crate::tlv::TlvField::new(0x03, 700_013_u32.to_be_bytes().to_vec()),
                    crate::tlv::TlvField::new(0x04, vec![1]),
                    crate::tlv::TlvField::new(0x05, 7_u32.to_be_bytes().to_vec()),
                ]),
            )]),
        )]);
        let details = vec![0_u8; 8];
        let mut file = vec![0_u8; SEQUENCE_HEADER];
        file[4..8].copy_from_slice(&700_013_u32.to_be_bytes());
        file[8..10].copy_from_slice(&1_u16.to_be_bytes());
        let mut record = vec![0_u8; SEQUENCE_RECORD_HEADER];
        record[0..4].copy_from_slice(&1_700_000_000_u32.to_be_bytes());
        record[4..8].copy_from_slice(&1_700_003_600_u32.to_be_bytes());
        record[8] = 1;
        record[9] = 2;
        record[10..12].copy_from_slice(
            &u16::try_from(summary.len())
                .unwrap_or(u16::MAX)
                .to_be_bytes(),
        );
        record[12..16].copy_from_slice(&8_u32.to_be_bytes());
        record.extend_from_slice(&summary);
        record.extend_from_slice(&details);
        file.extend_from_slice(&record);

        let shape = describe_sequence(&file);
        assert_eq!(shape.dict_id, 700_013);
        assert_eq!(shape.record_count, 1);
        assert_eq!(
            shape.summary_lengths.map(|range| range.max),
            Some(summary.len())
        );
        assert_eq!(shape.detail_lengths.map(|range| range.max), Some(8));
        assert!(shape.details_multiple_of_8);
        assert_eq!(shape.summary_dictionary_ids.get(&700_013), Some(&1));
        assert_eq!(shape.trailing_bytes, 0);
    }

    #[test]
    fn a_legacy_sleep_file_counts_whole_16_byte_records() {
        let shape = describe_legacy_sleep(&[0_u8; 40]);
        assert_eq!(shape.record_count, 2);
        assert_eq!(shape.trailing_bytes, 8);
        assert_eq!(shape.length, 40);
    }
}
