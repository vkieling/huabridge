//! Workout `<n>_gps.bin` track parser. Lane C2.
//!
//! Port of `HuaweiFileParsers.parseGPS` (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`);
//! spec: `devices/huawei/HuaweiGpsParser.java` (`parseHuaweiGps`) and
//! `docs/data/files.md`. The file is little-endian throughout.

use serde::{Deserialize, Serialize};

/// Earth radius Gadgetbridge uses for the delta offsets (Krassovsky 1940 ellipsoid).
///
/// Port of the `6378245.0d` constant in `HuaweiGpsParser.parseHuaweiGps`
/// (`devices/huawei/HuaweiGpsParser.java`); the Java comment explains that the value is
/// deliberate even though the code once used `6383807.0`.
const EARTH_RADIUS: f64 = 6_378_245.0;

/// Degrees-to-radians constant from `HuaweiFileParsers.parseGPS`.
const DEGREES_TO_RADIANS: f64 = 0.017_453_292_519_943;

/// File type byte: altitude values are present when both low bits are set.
const ALTITUDE_MASK: u8 = 0x03;

/// One GPS point.
///
/// Port of the dictionary built by `HuaweiFileParsers.parseGPS`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`) and `HuaweiGpsParser.GpsPoint`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GpsPoint {
    /// Running timestamp in epoch seconds.
    pub t: i64,
    /// Degrees.
    pub latitude: f64,
    /// Degrees.
    pub longitude: f64,
    /// The pause byte is `1`.
    pub pause: bool,
    /// Present only when the file type advertises altitude.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude: Option<f64>,
}

/// A parsed GPS track, or the error string the Swift parser returns.
///
/// Swift returns `["error": …]` instead of throwing because a track file is optional per workout;
/// the same shape is kept so the CLI JSON matches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GpsTrack {
    /// Whether the file carries altitude deltas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_supported: Option<bool>,
    /// Decoded points; empty when no complete record is present.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<GpsPoint>>,
    /// Error text for a truncated or unusable file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Parses a `<workout>_gps.bin` file.
///
/// Port of `HuaweiFileParsers.parseGPS`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); spec:
/// `devices/huawei/HuaweiGpsParser.java` (`parseHuaweiGps`).
///
/// The header is `[0x20 bytes][fileType u8][timestamp i32][longitude f64][latitude f64]`,
/// optionally followed by `[altitude f64]`; records start at offset `62` (or `70` with altitude)
/// and are 15 bytes (19 with altitude):
/// `[dt i16][unknown i16][lonDelta f32][latDelta f32][unknown u8][unknown u8][pause u8]`,
/// with `[altitude i16][unknown i16]` appended when altitude is supported.
#[must_use]
pub fn parse(data: &[u8]) -> GpsTrack {
    if data.len() <= 0x20 {
        return error("GPS file is too short");
    }
    let file_type = data[0x20];
    let altitude_supported = file_type & ALTITUDE_MASK == ALTITUDE_MASK;
    if data.len() < 0x25 {
        return error("GPS header is truncated");
    }
    let mut timestamp = i64::from(read_i32(data, 0x21));
    // The base longitude and latitude doubles end at 0x35; Swift's checks stop at 0x25/0x2d and
    // would read past the end of a shorter file.
    if data.len() < 0x35 {
        return error("GPS header is truncated");
    }
    let lon_start = read_f64(data, 0x25) * DEGREES_TO_RADIANS;
    let lat_start = read_f64(data, 0x2d) * DEGREES_TO_RADIANS;

    // Swift also reads a base altitude from 0x35 when the file type advertises altitude, but it
    // is overwritten by the first record before being used; only the record offset matters here.
    let mut offset = if altitude_supported { 70 } else { 62 };
    let record_size = if altitude_supported { 19 } else { 15 };
    if data.len() <= offset {
        return error("GPS header is truncated");
    }

    let mut lat = lat_start;
    let mut lon = lon_start;
    let mut points = Vec::new();
    // Swift keeps a record when exactly `record_size` bytes remain; Gadgetbridge's
    // `while (remaining > data_size)` drops such a last record. The fixture follows Swift.
    while data.len().saturating_sub(offset) >= record_size {
        let time_delta = i64::from(read_i16(data, offset));
        offset += 2;
        offset += 2; // Unknown value, possible bearing.
        let lon_delta = f64::from(read_f32(data, offset));
        offset += 4;
        let lat_delta = f64::from(read_f32(data, offset));
        offset += 4;
        offset += 1; // Unknown value, possible accuracy.
        offset += 1; // Unknown value, possible velocity.
        let pause = data[offset] == 1;
        offset += 1;

        timestamp = timestamp.saturating_add(time_delta);
        lat += lat_delta;
        lon += lon_delta;

        let mut point = GpsPoint {
            t: timestamp,
            latitude: (lat / EARTH_RADIUS + lat_start) / DEGREES_TO_RADIANS,
            longitude: (lon / EARTH_RADIUS / lat_start.cos() + lon_start) / DEGREES_TO_RADIANS,
            pause,
            altitude: None,
        };
        if altitude_supported && data.len().saturating_sub(offset) >= 4 {
            let altitude = f64::from(read_i16(data, offset));
            offset += 2;
            offset += 2;
            point.altitude = Some(altitude);
        }
        points.push(point);
    }

    GpsTrack {
        altitude_supported: Some(altitude_supported),
        points: Some(points),
        error: None,
    }
}

/// Builds the Swift-shaped error result.
fn error(message: &str) -> GpsTrack {
    GpsTrack {
        altitude_supported: None,
        points: None,
        error: Some(message.to_owned()),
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

/// Little-endian 32-bit float at `offset`. The caller has checked the length.
fn read_f32(bytes: &[u8], offset: usize) -> f32 {
    let Some(slice) = bytes.get(offset..offset + 4) else {
        return 0.0;
    };
    f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
}

/// Little-endian 64-bit float at `offset`. The caller has checked the length.
fn read_f64(bytes: &[u8], offset: usize) -> f64 {
    let Some(slice) = bytes.get(offset..offset + 8) else {
        return 0.0;
    };
    f64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn le16(value: i16) -> [u8; 2] {
        value.to_le_bytes()
    }

    fn le32(value: i32) -> [u8; 4] {
        value.to_le_bytes()
    }

    fn le_f32(value: f32) -> [u8; 4] {
        value.to_le_bytes()
    }

    fn le_f64(value: f64) -> [u8; 8] {
        value.to_le_bytes()
    }

    fn header(file_type: u8, timestamp: i32, lon: f64, lat: f64) -> Vec<u8> {
        let mut file = vec![0u8; 0x20];
        file.push(file_type);
        file.extend_from_slice(&le32(timestamp));
        file.extend_from_slice(&le_f64(lon));
        file.extend_from_slice(&le_f64(lat));
        file
    }

    #[test]
    fn applies_deltas_to_the_base_coordinate() {
        let mut file = header(0x00, 1_000, 13.0, 52.0);
        while file.len() < 62 {
            file.push(0);
        }
        file.extend_from_slice(&le16(2));
        file.extend_from_slice(&[0, 0]);
        file.extend_from_slice(&le_f32(0.5));
        file.extend_from_slice(&le_f32(-0.5));
        file.extend_from_slice(&[0, 0, 0]);
        let track = parse(&file);
        assert_eq!(track.altitude_supported, Some(false));
        let points = track.points.expect("points");
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].t, 1_002);
        // The lat delta is -0.5 radians added to the base before the radius correction.
        let lat_start = 52.0 * DEGREES_TO_RADIANS;
        let expected =
            (lat_start - 0.5) / EARTH_RADIUS / DEGREES_TO_RADIANS + lat_start / DEGREES_TO_RADIANS;
        assert!((points[0].latitude - expected).abs() < 1e-12);
        assert_eq!(points[0].altitude, None);
    }

    #[test]
    fn ignores_a_partial_trailing_record() {
        let mut file = header(0x00, 1_000, 13.0, 52.0);
        while file.len() < 62 {
            file.push(0);
        }
        file.extend_from_slice(&le16(1));
        file.extend_from_slice(&[0, 0]);
        file.extend_from_slice(&le_f32(0.0));
        file.extend_from_slice(&le_f32(0.0));
        file.extend_from_slice(&[0, 0, 0]);
        let complete = file.clone();
        file.extend_from_slice(&[0xaa, 0xbb]);
        let points = parse(&file).points.expect("points");
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].t, 1_001);
        assert_eq!(parse(&complete).points.expect("points").len(), 1);
    }

    #[test]
    fn altitude_support_reads_the_extra_field() {
        let mut file = header(0x03, 2_000, 13.0, 52.0);
        file.extend_from_slice(&le_f64(100.0));
        while file.len() < 70 {
            file.push(0);
        }
        file.extend_from_slice(&le16(2));
        file.extend_from_slice(&[0, 0]);
        file.extend_from_slice(&le_f32(0.0));
        file.extend_from_slice(&le_f32(0.0));
        file.extend_from_slice(&[0, 0, 1]);
        file.extend_from_slice(&le16(105));
        file.extend_from_slice(&[0, 0]);
        let track = parse(&file);
        assert_eq!(track.altitude_supported, Some(true));
        let points = track.points.expect("points");
        assert_eq!(points.len(), 1);
        assert!(points[0].pause);
        assert_eq!(points[0].altitude, Some(105.0));
    }

    #[test]
    fn reports_each_truncated_header() {
        assert_eq!(
            parse(&[0u8; 0x20]).error.as_deref(),
            Some("GPS file is too short")
        );
        let mut file = header(0x00, 1_000, 13.0, 52.0);
        file.truncate(0x24);
        assert_eq!(
            parse(&file).error.as_deref(),
            Some("GPS header is truncated")
        );
        let mut file = header(0x00, 1_000, 13.0, 52.0);
        file.truncate(0x2c);
        assert_eq!(
            parse(&file).error.as_deref(),
            Some("GPS header is truncated")
        );
        let mut file = header(0x00, 1_000, 13.0, 52.0);
        while file.len() < 62 {
            file.push(0);
        }
        assert_eq!(
            parse(&file).error.as_deref(),
            Some("GPS header is truncated")
        );
    }
}
