//! Workout `<n>_pdr.bin` track parser. Lane C2.
//!
//! Port of `HuaweiFileParsers.parsePDR` (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`);
//! spec: `devices/huawei/HuaweiPdrParser.java` (`parseHuaweiPdr`) and `docs/data/files.md`.

use serde::{Deserialize, Serialize};

/// One PDR point.
///
/// Port of the dictionary built by `HuaweiFileParsers.parsePDR`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`). Gadgetbridge also derives `x`, `y`
/// and `speed` from the yaw and distance; the Swift reader deliberately keeps the raw values
/// (`docs/data/files.md`), and this port matches Swift.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PdrPoint {
    /// Running timestamp in epoch seconds.
    pub t: i64,
    /// Yaw in degrees (the raw `u16` scaled by `0.01`), not radians.
    pub yaw_degrees: f64,
    /// Metres (the raw byte scaled by `0.1`).
    pub distance_meters: f64,
    /// Raw quality byte.
    pub quality: u8,
}

/// A parsed PDR track, or the error string the Swift parser returns.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PdrTrack {
    /// Decoded points; empty when no complete record is present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<PdrPoint>>,
    /// Error text for a truncated or unusable file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Parses a `<workout>_pdr.bin` file.
///
/// Port of `HuaweiFileParsers.parsePDR`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiPdrParser.java` (`parseHuaweiPdr`).
///
/// Layout: `[0x20 bytes][timestamp i32][unknown u8][unknown u8]`, then six-byte records
/// `[dt i16][yaw u16, 0.01°][distance u8, 0.1 m][quality u8]`, all little-endian. A trailing
/// partial record is ignored.
#[must_use]
pub fn parse(data: &[u8]) -> PdrTrack {
    if data.len() <= 0x26 {
        return PdrTrack {
            points: None,
            error: Some("PDR file is too short".to_owned()),
        };
    }
    let mut timestamp = i64::from(read_i32(data, 0x20));
    let mut offset = 0x26;
    let mut points = Vec::new();
    // Swift uses `>= 6`; Gadgetbridge's `while (remaining > 6)` drops a final exact record.
    // The fixture follows Swift.
    while data.len().saturating_sub(offset) >= 6 {
        let delta = i64::from(read_i16(data, offset));
        let yaw = read_u16(data, offset + 2);
        let distance = u16::from(data[offset + 4]);
        let quality = data[offset + 5];
        offset += 6;

        timestamp = timestamp.saturating_add(delta);
        points.push(PdrPoint {
            t: timestamp,
            yaw_degrees: f64::from(yaw) * 0.01,
            distance_meters: f64::from(distance) * 0.1,
            quality,
        });
    }
    PdrTrack {
        points: Some(points),
        error: None,
    }
}

/// Little-endian signed 16-bit value at `offset`. The caller has checked the length.
fn read_i16(bytes: &[u8], offset: usize) -> i16 {
    let Some(slice) = bytes.get(offset..offset + 2) else {
        return 0;
    };
    i16::from_le_bytes([slice[0], slice[1]])
}

/// Little-endian signed 32-bit value at `offset`. The caller has checked the length.
fn read_i32(bytes: &[u8], offset: usize) -> i32 {
    let Some(slice) = bytes.get(offset..offset + 4) else {
        return 0;
    };
    i32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
}

/// Little-endian unsigned 16-bit value at `offset`. The caller has checked the length.
fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    let Some(slice) = bytes.get(offset..offset + 2) else {
        return 0;
    };
    u16::from_le_bytes([slice[0], slice[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_with(records: &[(i16, u16, u8, u8)], timestamp: i32) -> Vec<u8> {
        let mut file = vec![0u8; 0x20];
        file.extend_from_slice(&timestamp.to_le_bytes());
        file.extend_from_slice(&[0xaa, 0xbb]);
        for &(delta, yaw, distance, quality) in records {
            file.extend_from_slice(&delta.to_le_bytes());
            file.extend_from_slice(&yaw.to_le_bytes());
            file.push(distance);
            file.push(quality);
        }
        file
    }

    #[test]
    fn applies_deltas_and_scales_yaw_and_distance() {
        let file = file_with(&[(1, 9_000, 10, 3), (2, 4_500, 5, 1)], 1_700_000_000);
        let track = parse(&file);
        assert_eq!(track.error, None);
        let points = track.points.expect("points");
        assert_eq!(points.len(), 2);
        assert_eq!(
            points[0],
            PdrPoint {
                t: 1_700_000_001,
                yaw_degrees: 90.0,
                distance_meters: 1.0,
                quality: 3,
            }
        );
        assert_eq!(
            points[1],
            PdrPoint {
                t: 1_700_000_003,
                yaw_degrees: 45.0,
                distance_meters: 0.5,
                quality: 1,
            }
        );
    }

    #[test]
    fn ignores_a_partial_trailing_record_and_reports_short_files() {
        let mut file = file_with(&[(1, 9_000, 10, 3)], 1_000);
        file.extend_from_slice(&[0x01, 0x00, 0x02]);
        let points = parse(&file).points.expect("points");
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].t, 1_001);

        assert_eq!(
            parse(&[0u8; 0x26]).error.as_deref(),
            Some("PDR file is too short")
        );
    }

    #[test]
    fn header_only_needs_one_byte_past_it_like_swift() {
        // HuaweiFileParsers.parsePDR guards `bytes.count > 0x26`, so exactly 0x26 fails.
        let header = file_with(&[], 1_000);
        assert_eq!(header.len(), 0x26);
        assert_eq!(
            parse(&header).error.as_deref(),
            Some("PDR file is too short")
        );

        let mut file = header;
        file.push(0);
        let track = parse(&file);
        assert_eq!(track.error, None);
        assert_eq!(track.points, Some(Vec::new()));
    }
}
