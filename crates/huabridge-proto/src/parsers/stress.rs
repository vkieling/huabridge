//! `rrisqi_data.bin` stress parser.
//!
//! The header and the entry fields are big-endian; the twelve feature floats are little-endian,
//! as the Swift reference reads them. The Fit 4 sends an unparsed version (3584), so an unknown
//! version is a typed result rather than an error that aborts the files area.

use serde::ser::SerializeMap;
use serde::ser::SerializeSeq;
use serde::{Serialize, Serializer};

/// File header length before the first entry.
pub const HEADER_LENGTH: usize = 48;

/// Length of one version-3 entry.
pub const ENTRY_LENGTH: usize = 66;

/// The version this parser accepts.
pub const SUPPORTED_VERSION: u16 = 3;

/// Note the Swift parser attaches to any other version.
pub const UNSUPPORTED_NOTE: &str = "only version 3 is parsed";

/// Error the Swift parser reports for a file shorter than its header.
pub const SHORT_FILE_ERROR: &str = "stress file is shorter than its header";

/// The `fileSize`, `bitmap` and `version` fields every version carries.
///
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StressHeader {
    /// `version` at offset 12.
    pub version: u16,
    /// `fileSize` at offset 0.
    pub file_size: u64,
    /// `bitmap` at offset 8.
    pub bitmap: u16,
}

/// One version-3 stress entry.
///
/// JSON keys match the Swift output.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StressEntry {
    /// Start of the measurement, epoch seconds.
    pub start: u32,
    /// The same instant in ISO 8601; Swift spells the key `startISO`.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// End of the measurement, epoch seconds.
    pub end: u32,
    /// The same instant in ISO 8601; Swift spells the key `endISO`.
    #[serde(rename = "endISO")]
    pub end_iso: String,
    /// Algorithm id.
    pub algorithm: u32,
    /// Stress score.
    pub score: u8,
    /// Stress level.
    pub level: u8,
    /// The `cFlag` byte.
    pub c_flag: u8,
    /// The `type` byte.
    #[serde(rename = "type")]
    pub type_code: u8,
    /// The `accFlag` byte.
    pub acc_flag: u8,
    /// The `ppgFlag` byte.
    pub ppg_flag: u8,
    /// Twelve feature floats, expanded to doubles as the Swift parser does.
    #[serde(serialize_with = "serialize_features")]
    pub features: [f64; 12],
}

/// Whether the downloaded bytes prove a complete version-3 record series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StressCompleteness {
    /// The actual length and a credible declared size agree on whole 66-byte entries.
    Complete,
    /// A trailing fragment or a declared size that disagrees with the download.
    Incomplete,
    /// The header carries no usable declared size, so completeness cannot be proven.
    Unknown,
}

impl StressCompleteness {
    /// The JSON spelling used by the session's stress document.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
            Self::Unknown => "unknown",
        }
    }
}

/// The parsed contents of a version-3 file.
///
#[derive(Debug, Clone, PartialEq)]
pub struct StressFile {
    /// The header the entries belong to.
    pub header: StressHeader,
    /// Every entry with a non-zero start and end, in file order.
    pub entries: Vec<StressEntry>,
    /// Whether the actual download proved a complete record series.
    pub completeness: StressCompleteness,
}

/// The result of parsing `rrisqi_data.bin`.
///
/// It serializes to those exact JSON
/// shapes, so the files area can pass it straight through: a short file becomes `{"error": …}`,
/// any other version becomes the header plus a `note`, and version 3 becomes its entries.
///
/// An unknown version is deliberately not an error: the Fit 4 sends version 3584 and the area
/// must still report what it read.
#[derive(Debug, Clone, PartialEq)]
pub enum StressParse {
    /// Version 3 entries.
    Parsed(StressFile),
    /// Any other version, with the documented note.
    UnsupportedVersion {
        /// The file header.
        header: StressHeader,
        /// [`UNSUPPORTED_NOTE`].
        note: String,
    },
    /// The file is shorter than its 48-byte header.
    TooShort,
}

impl StressParse {
    /// Returns the header, when the file was long enough to carry one.
    #[must_use]
    pub fn header(&self) -> Option<&StressHeader> {
        match self {
            Self::Parsed(file) => Some(&file.header),
            Self::UnsupportedVersion { header, .. } => Some(header),
            Self::TooShort => None,
        }
    }

    /// Returns the version-3 entries, or an empty slice for any other result.
    #[must_use]
    pub fn entries(&self) -> &[StressEntry] {
        match self {
            Self::Parsed(file) => &file.entries,
            Self::UnsupportedVersion { .. } | Self::TooShort => &[],
        }
    }

    /// True when the file carried a version this parser does not decode.
    #[must_use]
    pub fn is_unsupported_version(&self) -> bool {
        matches!(self, Self::UnsupportedVersion { .. })
    }

    /// Whether the actual downloaded bytes prove a complete record series.
    #[must_use]
    pub const fn completeness(&self) -> StressCompleteness {
        match self {
            Self::Parsed(file) => file.completeness,
            Self::UnsupportedVersion { .. } | Self::TooShort => StressCompleteness::Unknown,
        }
    }
}

/// Judge a version-3 download from its actual length and a credible declared length.
///
/// A trailing fragment is always incomplete, even when the header says the file is aligned. A
/// declared size of `0` is not proof of anything (the reference fixture carries it), so an
/// otherwise aligned file stays `Unknown` until the format establishes that a real size is present.
fn completeness(actual_length: usize, declared_length: u64) -> StressCompleteness {
    let body_length = actual_length.saturating_sub(HEADER_LENGTH);
    if !body_length.is_multiple_of(ENTRY_LENGTH) {
        return StressCompleteness::Incomplete;
    }
    if declared_length == 0 {
        return StressCompleteness::Unknown;
    }
    if declared_length == actual_length as u64 {
        StressCompleteness::Complete
    } else {
        StressCompleteness::Incomplete
    }
}

/// Parses a `rrisqi_data.bin` file.
///
#[must_use]
pub fn parse(data: &[u8]) -> StressParse {
    let Some(header) = parse_header(data) else {
        return StressParse::TooShort;
    };
    if header.version != SUPPORTED_VERSION {
        return StressParse::UnsupportedVersion {
            header,
            note: UNSUPPORTED_NOTE.to_owned(),
        };
    }

    let mut entries = Vec::new();
    let mut offset = HEADER_LENGTH;
    while data.len().saturating_sub(offset) >= ENTRY_LENGTH {
        if let Some(entry) = parse_entry(data, offset) {
            entries.push(entry);
        }
        offset += ENTRY_LENGTH;
    }
    StressParse::Parsed(StressFile {
        header,
        entries,
        completeness: completeness(data.len(), header.file_size),
    })
}

/// Reads the three header fields, or `None` when the file is shorter than the header.
///
fn parse_header(data: &[u8]) -> Option<StressHeader> {
    if data.len() < HEADER_LENGTH {
        return None;
    }
    Some(StressHeader {
        version: u16::from_be_bytes([data[12], data[13]]),
        file_size: u64::from_be_bytes(data[0..8].try_into().ok()?),
        bitmap: u16::from_be_bytes([data[8], data[9]]),
    })
}

/// Reads one 66-byte entry, or `None` when the watch recorded no interval.
///
fn parse_entry(data: &[u8], offset: usize) -> Option<StressEntry> {
    let start = u32::from_be_bytes(data.get(offset..offset + 4)?.try_into().ok()?);
    let end = u32::from_be_bytes(data.get(offset + 4..offset + 8)?.try_into().ok()?);
    if start == 0 || end == 0 {
        return None;
    }
    let algorithm = u32::from_be_bytes(data.get(offset + 8..offset + 12)?.try_into().ok()?);
    let score = *data.get(offset + 12)?;
    let level = *data.get(offset + 13)?;
    let c_flag = *data.get(offset + 14)?;
    let type_code = *data.get(offset + 15)?;
    let acc_flag = *data.get(offset + 16)?;
    let ppg_flag = *data.get(offset + 17)?;

    let mut features = [0f64; 12];
    for (index, feature) in features.iter_mut().enumerate() {
        let base = offset + 18 + index * 4;
        let bytes: [u8; 4] = data.get(base..base + 4)?.try_into().ok()?;
        *feature = f64::from(f32::from_le_bytes(bytes));
    }

    Some(StressEntry {
        start,
        start_iso: iso_timestamp(i64::from(start)).unwrap_or_default(),
        end,
        end_iso: iso_timestamp(i64::from(end)).unwrap_or_default(),
        algorithm,
        score,
        level,
        c_flag,
        type_code,
        acc_flag,
        ppg_flag,
        features,
    })
}

/// Formats epoch seconds as `ISO8601DateFormatter` does with its default options.
///
#[must_use]
pub fn iso_timestamp(seconds: i64) -> Option<String> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(seconds, 0)
        .map(|instant| instant.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

impl Serialize for StressParse {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(None)?;
        match self {
            Self::TooShort => map.serialize_entry("error", SHORT_FILE_ERROR)?,
            Self::UnsupportedVersion { header, note } => {
                map.serialize_entry("version", &header.version)?;
                map.serialize_entry("fileSize", &header.file_size)?;
                map.serialize_entry("bitmap", &header.bitmap)?;
                map.serialize_entry("note", note)?;
            }
            Self::Parsed(file) => {
                map.serialize_entry("version", &file.header.version)?;
                map.serialize_entry("fileSize", &file.header.file_size)?;
                map.serialize_entry("bitmap", &file.header.bitmap)?;
                map.serialize_entry("entries", &file.entries)?;
            }
        }
        map.end()
    }
}

/// Serializes the feature array with `JSONSerialization`'s number formatting.
fn serialize_features<S: Serializer>(
    features: &[f64; 12],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut seq = serializer.serialize_seq(Some(features.len()))?;
    for value in features {
        seq.serialize_element(&JsonFloat(*value))?;
    }
    seq.end()
}

/// A float that prints without a decimal point when it is integral, like Foundation's JSON.
struct JsonFloat(f64);

impl Serialize for JsonFloat {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if self.0.is_finite() && self.0.fract() == 0.0 && self.0.abs() <= 9_007_199_254_740_992.0 {
            return serializer.serialize_i64(self.0 as i64);
        }
        serializer.serialize_f64(self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_file_is_a_typed_result_not_an_error() {
        assert_eq!(parse(&[0x00; 20]), StressParse::TooShort);
        assert_eq!(parse(&[0x00; 20]).header(), None);
    }

    #[test]
    fn an_unsupported_version_keeps_the_header() {
        let mut file = vec![0u8; HEADER_LENGTH];
        // The Fit 4's version 3584 (0x0E00) is not parsed.
        file[12] = 0x0e;
        let parsed = parse(&file);
        assert!(parsed.is_unsupported_version());
        assert_eq!(parsed.header().map(|header| header.version), Some(0x0e00));
        assert!(parsed.entries().is_empty());
        assert_eq!(parsed.completeness(), StressCompleteness::Unknown);
    }

    /// A synthetic version-3 download with real entry bodies.
    fn file(declared: u64, entries: usize, trailing: usize) -> Vec<u8> {
        let mut file = vec![0u8; HEADER_LENGTH + entries * ENTRY_LENGTH + trailing];
        file[0..8].copy_from_slice(&declared.to_be_bytes());
        file[12..14].copy_from_slice(&SUPPORTED_VERSION.to_be_bytes());
        for index in 0..entries {
            let offset = HEADER_LENGTH + index * ENTRY_LENGTH;
            file[offset..offset + 4].copy_from_slice(&1_u32.to_be_bytes());
            file[offset + 4..offset + 8].copy_from_slice(&2_u32.to_be_bytes());
        }
        file
    }

    #[test]
    fn a_complete_download_is_complete_only_when_the_lengths_agree() {
        let complete = file(HEADER_LENGTH as u64 + ENTRY_LENGTH as u64, 1, 0);
        assert_eq!(
            parse(&complete).completeness(),
            StressCompleteness::Complete
        );
    }

    #[test]
    fn an_aligned_declared_size_cannot_hide_a_truncated_actual_download() {
        // The header advertises two entries but only one entry arrived. Both lengths are aligned,
        // so the actual/declared comparison is the only evidence of the missing entry.
        let truncated = file(HEADER_LENGTH as u64 + 2 * ENTRY_LENGTH as u64, 1, 0);
        assert_eq!(
            parse(&truncated).completeness(),
            StressCompleteness::Incomplete
        );
        assert_eq!(parse(&truncated).entries().len(), 1);
    }

    #[test]
    fn a_declared_size_that_expects_a_missing_whole_entry_is_incomplete() {
        let missing = file(HEADER_LENGTH as u64 + ENTRY_LENGTH as u64, 0, 0);
        assert_eq!(
            parse(&missing).completeness(),
            StressCompleteness::Incomplete
        );
    }

    #[test]
    fn a_zero_header_size_never_proves_completeness_and_a_fragment_is_incomplete() {
        let aligned = file(0, 1, 0);
        assert_eq!(parse(&aligned).completeness(), StressCompleteness::Unknown);

        let fragment = file(0, 1, 10);
        assert_eq!(
            parse(&fragment).completeness(),
            StressCompleteness::Incomplete
        );
    }
}
