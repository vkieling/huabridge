//! `ecg_analysis_data.bin` parser. Lane C2.
//!
//! Port of `HuaweiFileParsers.parseECG` (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`);
//! spec: `devices/huawei/HuaweiEcgFileParser.java` (`parseEcgFile`) and `docs/data/files.md`.
//! The header and record integers are big-endian; waveform samples are little-endian float32.

use serde::{Deserialize, Serialize};

/// Longest waveform a record may announce, in bytes.
///
/// Port of the `2_400_000` guard in `HuaweiFileParsers.parseECG`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); `HuaweiEcgFileParser` uses the same
/// limit.
const MAXIMUM_RECORD_BYTES: u32 = 2_400_000;

/// Default cap on emitted waveform samples.
///
/// Port of the `maximumSamples = 50_000` default in `HuaweiFileParsers.parseECG`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`).
pub const DEFAULT_MAXIMUM_SAMPLES: usize = 50_000;

/// Fixed record header size: `[start u32][end u32][dataLen u32][appVersion 32B]
/// [arrhythmiaType u32][avgHR u16][u16][userSymptoms u32]`.
const RECORD_HEADER_BYTES: usize = 56;

/// Fixed file header size: `[unkn2 u32][unkn1 u16][version u16][packageLength u8][23 bytes]`.
const FILE_HEADER_BYTES: usize = 32;

/// One ECG record.
///
/// Port of the dictionary built by `HuaweiFileParsers.parseECG`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`) and
/// `HuaweiEcgFileParser.EcgData`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EcgRecord {
    /// Start, epoch seconds.
    pub start: i64,
    /// Start as an ISO-8601 UTC string.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// End, epoch seconds.
    pub end: i64,
    /// End as an ISO-8601 UTC string.
    #[serde(rename = "endISO")]
    pub end_iso: String,
    /// The 32-byte app version, trimmed of surrounding whitespace and newlines like Swift.
    /// Embedded NUL padding is kept because Swift's `whitespacesAndNewlines` does not remove it.
    pub app_version: String,
    /// Arrhythmia type code.
    pub arrhythmia_type: i64,
    /// Average heart rate from the record.
    pub average_heart_rate: i64,
    /// User-reported symptom bit field.
    pub user_symptoms: i64,
    /// `dataLen / 4`; reported whether or not samples are emitted.
    pub sample_count: i64,
    /// Waveform samples; present only when the caller asked for them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub samples: Option<Vec<f64>>,
    /// Set only when the sample cap truncated the waveform.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub samples_truncated: Option<bool>,
}

/// A parsed ECG file, or the error/note shape the Swift parser returns.
///
/// Swift returns `["error": …]` for a truncated file and `["version": …, "note": …]` for an
/// unsupported version, so the JSON keys are modelled explicitly.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EcgFile {
    /// File version; `0` is the only version Gadgetbridge and Swift parse.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u16>,
    /// Explanation for an unsupported version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Package name from the header (for example `com.huawei.ecg`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_name: Option<String>,
    /// Records in file order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub records: Option<Vec<EcgRecord>>,
    /// Error text for a truncated or unusable file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Parses an ECG file with the default 50 000-sample cap.
///
/// Port of `HuaweiFileParsers.parseECG(_:includeSamples:maximumSamples:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiEcgFileParser.java`.
#[must_use]
pub fn parse(data: &[u8], include_samples: bool) -> EcgFile {
    parse_with_limit(data, include_samples, DEFAULT_MAXIMUM_SAMPLES)
}

/// Parses an ECG file, keeping at most `maximum_samples` waveform values per record.
///
/// Port of `HuaweiFileParsers.parseECG(_:includeSamples:maximumSamples:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`). Samples are omitted from the
/// result unless `include_samples` is set (the CLI's `--ecg-samples`).
#[must_use]
pub fn parse_with_limit(data: &[u8], include_samples: bool, maximum_samples: usize) -> EcgFile {
    if data.len() < FILE_HEADER_BYTES {
        return error("ECG file is shorter than its header");
    }
    let version = read_u16(data, 6);
    let package_length = usize::from(data[8]);
    if version != 0 {
        return EcgFile {
            version: Some(version),
            note: Some("unsupported ECG version".to_owned()),
            package_name: None,
            records: None,
            error: None,
        };
    }

    let mut offset = 9 + 23;
    if data.len().saturating_sub(offset) < package_length {
        return error("ECG package name is truncated");
    }
    let package_name = String::from_utf8_lossy(&data[offset..offset + package_length]).into_owned();
    offset += package_length;

    let mut records = Vec::new();
    while data.len().saturating_sub(offset) >= RECORD_HEADER_BYTES {
        let start = i64::from(read_u32(data, offset));
        let end = i64::from(read_u32(data, offset + 4));
        let length = read_u32(data, offset + 8);
        let app_version = trim_app_version(&data[offset + 12..offset + 44]);
        let arrhythmia_type = i64::from(read_u32(data, offset + 44));
        let average_heart_rate = i64::from(read_u16(data, offset + 48));
        let user_symptoms = i64::from(read_u32(data, offset + 52));
        offset += RECORD_HEADER_BYTES;

        if length == 0
            || length > MAXIMUM_RECORD_BYTES
            || data.len().saturating_sub(offset) < length as usize
            || !length.is_multiple_of(4)
        {
            break;
        }
        let sample_count = length as usize / 4;
        let mut record = EcgRecord {
            start,
            start_iso: iso(start),
            end,
            end_iso: iso(end),
            app_version,
            arrhythmia_type,
            average_heart_rate,
            user_symptoms,
            sample_count: i64::try_from(sample_count).unwrap_or(i64::MAX),
            samples: None,
            samples_truncated: None,
        };
        if include_samples {
            let emitted = sample_count.min(maximum_samples);
            let mut samples = Vec::with_capacity(emitted);
            for index in 0..emitted {
                let value = f64::from(read_f32(data, offset + index * 4));
                samples.push(if value.is_nan() { 0.0 } else { value });
            }
            record.samples = Some(samples);
            if sample_count > maximum_samples {
                record.samples_truncated = Some(true);
            }
        }
        records.push(record);
        offset += length as usize;
    }

    EcgFile {
        version: Some(version),
        note: None,
        package_name: Some(package_name),
        records: Some(records),
        error: None,
    }
}

/// Builds the Swift-shaped error result.
fn error(message: &str) -> EcgFile {
    EcgFile {
        version: None,
        note: None,
        package_name: None,
        records: None,
        error: Some(message.to_owned()),
    }
}

/// Decodes the 32-byte app version and trims whitespace/newlines, as Swift does.
///
/// Port of the `trimmingCharacters(in: .whitespacesAndNewlines)` call in
/// `HuaweiFileParsers.parseECG` (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`).
/// Unlike Java's `String.trim()`, NUL padding is retained.
fn trim_app_version(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_matches(char::is_whitespace)
        .to_owned()
}

/// Big-endian unsigned 16-bit value at `offset`. The caller has checked the length.
fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    let Some(slice) = bytes.get(offset..offset + 2) else {
        return 0;
    };
    u16::from_be_bytes([slice[0], slice[1]])
}

/// Big-endian unsigned 32-bit value at `offset`. The caller has checked the length.
fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    let Some(slice) = bytes.get(offset..offset + 4) else {
        return 0;
    };
    u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]])
}

/// Little-endian 32-bit float at `offset`. The caller has checked the length.
///
/// Swift reads waveform samples little-endian (`HuaweiFileParsers.littleFloat`), as the ECG
/// fixture shows; `HuaweiEcgFileParser` keeps its big-endian `ByteBuffer` order and would decode
/// different values. The frozen Swift reference wins here because the fixture was exported from it.
fn read_f32(bytes: &[u8], offset: usize) -> f32 {
    let Some(slice) = bytes.get(offset..offset + 4) else {
        return 0.0;
    };
    f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
}

/// Formats epoch seconds as the ISO-8601 UTC string `ISO8601DateFormatter` produces.
///
/// Port of `HuaweiDataEncoding.iso` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn iso(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|time| time.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(start: u32, end: u32, samples: &[f32], arrhythmia: u32, average: u16) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&start.to_be_bytes());
        bytes.extend_from_slice(&end.to_be_bytes());
        bytes.extend_from_slice(&(samples.len() as u32 * 4).to_be_bytes());
        let mut version = [0u8; 32];
        version[..4].copy_from_slice(b"Test");
        bytes.extend_from_slice(&version);
        bytes.extend_from_slice(&arrhythmia.to_be_bytes());
        bytes.extend_from_slice(&average.to_be_bytes());
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&1u32.to_be_bytes());
        for sample in samples {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        bytes
    }

    fn file(version: u16, package: &str, body: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(&0u16.to_be_bytes());
        bytes.extend_from_slice(&version.to_be_bytes());
        bytes.push(package.len() as u8);
        bytes.extend_from_slice(&[0u8; 23]);
        bytes.extend_from_slice(package.as_bytes());
        bytes.extend_from_slice(body);
        bytes
    }

    #[test]
    fn parses_header_records_and_samples() {
        let body = record(1_700_000_000, 1_700_000_060, &[0.25, -0.5, f32::NAN], 2, 72);
        let parsed = parse(&file(0, "com.huawei.ecg", &body), true);
        assert_eq!(parsed.version, Some(0));
        assert_eq!(parsed.package_name.as_deref(), Some("com.huawei.ecg"));
        let records = parsed.records.expect("records");
        assert_eq!(records.len(), 1);
        let record = &records[0];
        assert_eq!(record.start, 1_700_000_000);
        assert_eq!(record.start_iso, "2023-11-14T22:13:20Z");
        assert_eq!(record.average_heart_rate, 72);
        assert_eq!(record.arrhythmia_type, 2);
        assert_eq!(record.sample_count, 3);
        assert_eq!(record.samples, Some(vec![0.25, -0.5, 0.0]));
        assert_eq!(record.samples_truncated, None);
        // "Test" plus 28 NUL bytes; Swift does not trim NULs.
        assert_eq!(record.app_version, format!("Test{}", "\0".repeat(28)));
    }

    #[test]
    fn omits_samples_unless_asked_and_marks_truncation() {
        let body = record(10, 20, &[1.0, 2.0, 3.0], 0, 60);
        let without = parse(&file(0, "pkg", &body), false);
        let record = &without.records.expect("records")[0];
        assert_eq!(record.samples, None);
        assert_eq!(record.samples_truncated, None);

        let limited = parse_with_limit(&file(0, "pkg", &body), true, 2);
        let record = &limited.records.expect("records")[0];
        assert_eq!(record.samples, Some(vec![1.0, 2.0]));
        assert_eq!(record.samples_truncated, Some(true));
    }

    #[test]
    fn rejects_unsupported_versions_and_truncated_headers() {
        let unsupported = parse(&file(1, "pkg", &[]), true);
        assert_eq!(unsupported.version, Some(1));
        assert_eq!(unsupported.note.as_deref(), Some("unsupported ECG version"));
        assert_eq!(unsupported.package_name, None);

        assert_eq!(
            parse(&[0u8; 31], true).error.as_deref(),
            Some("ECG file is shorter than its header")
        );

        let mut short_package = file(0, "abc", &[]);
        short_package[8] = 9;
        assert_eq!(
            parse(&short_package, true).error.as_deref(),
            Some("ECG package name is truncated")
        );
    }

    #[test]
    fn stops_at_a_record_with_a_bad_length() {
        let mut body = record(10, 20, &[1.0], 0, 60);
        // Declare five bytes, which is not a multiple of four.
        body[8..12].copy_from_slice(&5u32.to_be_bytes());
        let records = parse(&file(0, "pkg", &body), true)
            .records
            .expect("records");
        assert!(records.is_empty());
    }
}
