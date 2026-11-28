//! `rrisqi_data.bin` stress parser. Lane C1.
//!
//! Port of `HuaweiFileParsers.parseStress`
//! (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
//! `devices/huawei/HuaweiStressParser.java` (`parseRri`) and the layout in `docs/data/files.md`.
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

/// The version Gadgetbridge parses.
pub const SUPPORTED_VERSION: u16 = 3;

/// Note the Swift parser attaches to any other version.
pub const UNSUPPORTED_NOTE: &str = "only version 3 is parsed by Gadgetbridge";

/// Error the Swift parser reports for a file shorter than its header.
pub const SHORT_FILE_ERROR: &str = "stress file is shorter than its header";

/// The `fileSize`, `bitmap` and `version` fields every version carries.
///
/// Port of the header fields `HuaweiFileParsers.parseStress` reports
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiStressParser.java` (`parseRri`).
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
/// Port of the `StressData` dictionary built by `HuaweiFileParsers.parseStress`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiStressParser.java` (`StressData`). JSON keys match the Swift output.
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

/// The parsed contents of a version-3 file.
///
/// Port of the `fileData` dictionary `HuaweiFileParsers.parseStress` returns
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`).
#[derive(Debug, Clone, PartialEq)]
pub struct StressFile {
    /// The header the entries belong to.
    pub header: StressHeader,
    /// Every entry with a non-zero start and end, in file order.
    pub entries: Vec<StressEntry>,
}

/// The result of parsing `rrisqi_data.bin`.
///
/// Port of the three dictionaries `HuaweiFileParsers.parseStress` can return
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`). It serializes to those exact JSON
/// shapes, so the files area can pass it straight through: a short file becomes `{"error": …}`,
/// any other version becomes the header plus a `note`, and version 3 becomes its entries.
///
/// An unknown version is deliberately not an error: the Fit 4 sends version 3584 and the area
/// must still report what it read.
#[derive(Debug, Clone, PartialEq)]
pub enum StressParse {
    /// Version 3 entries.
    Parsed(StressFile),
    /// Any other version, with the note Gadgetbridge's parser documents.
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
}

/// Parses a `rrisqi_data.bin` file.
///
/// Port of `HuaweiFileParsers.parseStress`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiStressParser.java` (`parseRri`). Entries without both a start and an end
/// are skipped, and entries keep file order (Gadgetbridge additionally sorts them by end time).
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
    StressParse::Parsed(StressFile { header, entries })
}

/// Reads the three header fields, or `None` when the file is shorter than the header.
///
/// Port of the header reads in `HuaweiFileParsers.parseStress`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`).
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
/// Port of the entry reads in `HuaweiFileParsers.parseStress`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiStressParser.java` (`parseRri`).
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
/// Port of `HuaweiDataEncoding.iso` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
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
    }
}
