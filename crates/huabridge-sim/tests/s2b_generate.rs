//! Generated files against `fixtures/files/*.json` and the dataset ground truth.
//!
//! Every decoder here is written from `docs/data/files.md` and `docs/data/sleep.md` (plus the
//! reader behaviour they describe) and is first proven against the Swift-generated fixture cases.
//! Only then is it applied to the bytes [`huabridge_sim::generate::files`] produces, which must match
//! the dataset the rest of the simulator serves.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "s2b_common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use huabridge_sim::dataset::{
    LONG_RUN_MAX_MET, SimDataset, TRU_SLEEP_DICT_ID, TRU_SLEEP_RECORD_COUNT, TruSleepValue,
};
use huabridge_sim::generate::files;
use serde_json::Value;

use common::{iso, json_f64, json_path, json_text, json_u64, now};

// ---------------------------------------------------------------------------------------------
// sequence_data

/// Decoded `sequence_data` header.
#[derive(Debug)]
struct SequenceHeader {
    data_size: u32,
    dict_id: u32,
    file_type: u16,
    file_version: u16,
    extra: Vec<u8>,
}

/// One decoded `sequence_data` record.
#[derive(Debug)]
struct SequenceRecord {
    start: u32,
    end: u32,
    data_version: u8,
    summary_type: u8,
    summary: Vec<u8>,
    details: Vec<u8>,
}

/// A decoded dictionary value (`HuaweiSequenceDataParserBase.getValueAsLong`).
#[derive(Debug, Clone, PartialEq)]
enum DictionaryValue {
    Int(i64),
    Double(f64),
    Text(String),
}

/// Decoded summary, split into known and unknown dictionary ids.
#[derive(Debug, Default)]
struct DecodedSummary {
    named: BTreeMap<&'static str, DictionaryValue>,
    unmapped: BTreeMap<u32, DictionaryValue>,
}

/// One decoded stage span.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stage {
    start: u32,
    minutes: u32,
    status: u8,
}

/// Reads big-endian bytes at `offset`.
fn big(bytes: &[u8], offset: usize, width: usize) -> u32 {
    let mut value = 0_u32;
    for &byte in &bytes[offset..offset + width] {
        value = (value << 8) | u32::from(byte);
    }
    value
}

/// Reads little-endian bytes at `offset`.
fn little(bytes: &[u8], offset: usize, width: usize) -> u32 {
    let mut value = 0_u32;
    for index in 0..width {
        value |= u32::from(bytes[offset + index]) << (8 * index);
    }
    value
}

/// Reads a little-endian signed integer.
fn little_signed(bytes: &[u8], offset: usize, width: usize) -> i64 {
    let raw = little(bytes, offset, width) as i64;
    let sign = 1_i64 << (width * 8 - 1);
    if raw & sign == 0 {
        raw
    } else {
        raw - (sign << 1)
    }
}

/// Reads a little-endian `f32`.
fn little_float(bytes: &[u8], offset: usize) -> f32 {
    f32::from_bits(little(bytes, offset, 4))
}

/// Reads a little-endian `f64`.
fn little_double(bytes: &[u8], offset: usize) -> f64 {
    let mut bits = 0_u64;
    for index in 0..8 {
        bits |= u64::from(bytes[offset + index]) << (8 * index);
    }
    f64::from_bits(bits)
}

/// Port of `HuaweiFileParsers.parseSequence`.
fn decode_sequence(bytes: &[u8]) -> Result<(SequenceHeader, Vec<SequenceRecord>), String> {
    if bytes.len() < 32 {
        return Err("sequence file is shorter than its header".to_owned());
    }
    let header = SequenceHeader {
        data_size: big(bytes, 0, 4),
        dict_id: big(bytes, 4, 4),
        file_type: u16::try_from(big(bytes, 8, 2)).unwrap_or(0),
        file_version: u16::try_from(big(bytes, 10, 2)).unwrap_or(0),
        extra: bytes[12..32].to_vec(),
    };
    let mut offset = 32;
    let mut records = Vec::new();
    while bytes.len() - offset >= 32 {
        let start = big(bytes, offset, 4);
        let end = big(bytes, offset + 4, 4);
        let data_version = u8::try_from(big(bytes, offset + 8, 1)).unwrap_or(0);
        let summary_type = u8::try_from(big(bytes, offset + 9, 1)).unwrap_or(0);
        let summary_length = usize::try_from(big(bytes, offset + 10, 2)).unwrap_or(0);
        let detail_length = usize::try_from(big(bytes, offset + 12, 4)).unwrap_or(0);
        offset += 32;

        let mut summary = Vec::new();
        if data_version == 1 && summary_length > 0 {
            if bytes.len() - offset < summary_length {
                break;
            }
            summary = bytes[offset..offset + summary_length].to_vec();
            offset += summary_length;
        }
        let mut details = Vec::new();
        if detail_length > 0 {
            if bytes.len() - offset < detail_length {
                break;
            }
            details = bytes[offset..offset + detail_length].to_vec();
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
    Ok((header, records))
}

/// Port of `HuaweiFileParsers.parseSequenceSummary` plus `sequenceValue`.
fn decode_summary(summary: &[u8]) -> Result<Vec<(u32, DictionaryValue)>, String> {
    let outer = huabridge_proto::tlv::Tlv::parse(summary).map_err(|error| error.to_string())?;
    let mut values = Vec::new();
    for item in outer.fields() {
        if item.tag & 0x80 == 0 {
            continue;
        }
        let Ok(inner) = huabridge_proto::tlv::Tlv::parse(&item.value) else {
            continue;
        };
        for entry in inner.fields() {
            if entry.tag & 0x80 == 0 {
                continue;
            }
            let Ok(fields) = huabridge_proto::tlv::Tlv::parse(&entry.value) else {
                continue;
            };
            let (Some(id), Some(data_type), Some(value)) =
                (fields.first(0x03), fields.first(0x04), fields.first(0x05))
            else {
                continue;
            };
            let Some(decoded) = dictionary_value(big(data_type, 0, data_type.len()), value) else {
                continue;
            };
            values.push((big(id, 0, id.len()), decoded));
        }
    }
    Ok(values)
}

/// Port of `HuaweiFileParsers.sequenceValue`: 1/2/4 int, 3 long, 5 string, 6 double bits, and
/// `0xBF800000` means missing.
fn dictionary_value(data_type: u32, value: &[u8]) -> Option<DictionaryValue> {
    if value == [0xbf, 0x80, 0x00, 0x00] {
        return None;
    }
    match data_type {
        1..=4 => Some(DictionaryValue::Int(i64::from(big(value, 0, value.len())))),
        5 => Some(DictionaryValue::Text(
            String::from_utf8(value.to_vec()).ok()?,
        )),
        6 if value.len() == 8 => {
            let mut bits = 0_u64;
            for &byte in value {
                bits = (bits << 8) | u64::from(byte);
            }
            Some(DictionaryValue::Double(f64::from_bits(bits)))
        }
        _ => None,
    }
}

/// Dictionary 700013 field names (`HuaweiFileParsers.sleepDictionaryNames`).
fn sleep_name(id: u32) -> Option<&'static str> {
    Some(match id {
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

/// Port of `HuaweiFileParsers.sleepSummary`.
fn sleep_summary(summary: &[u8]) -> Result<DecodedSummary, String> {
    let mut decoded = DecodedSummary::default();
    for (id, value) in decode_summary(summary)? {
        match sleep_name(id) {
            Some(name) => {
                decoded.named.insert(name, value);
            }
            None => {
                decoded.unmapped.insert(id, value);
            }
        }
    }
    Ok(decoded)
}

/// Port of `HuaweiFileParsers.sleepStages`: 8-byte little-endian records, one stage per minute,
/// consecutive equal statuses merged.
fn decode_stages(details: &[u8], start: u32) -> Vec<Stage> {
    if details.is_empty() || !details.len().is_multiple_of(4) {
        return Vec::new();
    }
    let mut time = start;
    let mut stages: Vec<Stage> = Vec::new();
    let mut offset = 0;
    while details.len() - offset >= 8 {
        let duration = little(details, offset, 4);
        let status = details[offset + 4];
        offset += 8;
        if duration == 0 || !duration.is_multiple_of(60) || status == 0 || duration / 60 > 1_440 {
            continue;
        }
        let minutes = duration / 60;
        if let Some(last) = stages.last_mut()
            && last.status == status
            && last.start + last.minutes * 60 == time
        {
            last.minutes += minutes;
        } else {
            stages.push(Stage {
                start: time,
                minutes,
                status,
            });
        }
        time += duration;
    }
    stages
}

/// Expands merged stages into one status per minute.
fn expand_stages(stages: &[Stage], origin: u32) -> Vec<u8> {
    let mut minutes = Vec::new();
    for stage in stages {
        let offset = i64::from(stage.start) - i64::from(origin);
        assert!(offset >= 0, "stage starts before the record");
        let position = usize::try_from(offset / 60).expect("minute offset");
        assert_eq!(position, minutes.len(), "stages are contiguous");
        for _ in 0..stage.minutes {
            minutes.push(stage.status);
        }
    }
    minutes
}

#[test]
fn sequence_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("files", "sequence-data");
    suite.assert_all(|case| match case.name.as_str() {
        "full-file-summary-and-stages" => {
            let bytes = case.hex_in("fileHex");
            let (header, records) = decode_sequence(&bytes)?;
            let expected = case.json_out("header");
            common::check(
                header.data_size as usize == bytes.len(),
                "dataSize is the file length",
            )?;
            common::check(
                header.data_size as u64 == json_u64(expected, &["dataSize"]),
                "dataSize",
            )?;
            common::check(
                header.dict_id as u64 == json_u64(expected, &["dictID"]),
                "dictID",
            )?;
            common::check(
                u64::from(header.file_type) == json_u64(expected, &["fileType"]),
                "fileType",
            )?;
            common::check(
                u64::from(header.file_version) == json_u64(expected, &["fileVersion"]),
                "fileVersion",
            )?;
            common::check(
                hex::encode(&header.extra) == json_text(expected, &["extraHex"]),
                "extra bytes",
            )?;

            common::check(records.len() == 1, "one record")?;
            let record = &records[0];
            let expected_records = case.json_out("records");
            let record_json = &expected_records[0];
            common::check(
                u64::from(record.data_version) == json_u64(record_json, &["dataVersion"]),
                "dataVersion",
            )?;
            common::check(
                u64::from(record.summary_type) == json_u64(record_json, &["summaryType"]),
                "summaryType",
            )?;
            common::check(
                u64::from(record.start) == json_u64(record_json, &["start"]),
                "start",
            )?;
            common::check(
                u64::from(record.end) == json_u64(record_json, &["end"]),
                "end",
            )?;
            common::check(
                hex::encode(&record.summary) == json_text(record_json, &["summaryHex"]),
                "summary bytes",
            )?;
            common::check(
                hex::encode(&record.details) == json_text(record_json, &["detailsHex"]),
                "detail bytes",
            )?;

            let summary = sleep_summary(&record.summary)?;
            let expected_summary = case.json_out("sleepSummary");
            common::check(
                summary.named.get("fallAsleepTime")
                    == Some(&DictionaryValue::Int(
                        json_u64(expected_summary, &["fallAsleepTime"]) as i64,
                    )),
                "fallAsleepTime",
            )?;
            common::check(
                summary.named.get("sleepScore")
                    == Some(&DictionaryValue::Int(
                        json_u64(expected_summary, &["sleepScore"]) as i64,
                    )),
                "sleepScore",
            )?;
            common::check(
                iso(json_u64(expected_summary, &["fallAsleepTime"]) as i64)
                    == json_text(expected_summary, &["fallAsleepTimeISO"]),
                "fallAsleepTimeISO",
            )?;

            let stages = decode_stages(&record.details, record.start);
            compare_stages(case.json_out("sleepStages"), &stages)
        }
        "summary-unknown-dictionary-id" => {
            let summary = sleep_summary(&case.hex_in("summaryHex"))?;
            let expected = case.json_out("output");
            let unmapped = json_path(expected, &["unmapped"]);
            let value = unmapped
                .get("700013999")
                .and_then(Value::as_u64)
                .ok_or("the fixture has no 700013999 value")?;
            common::check(
                summary.unmapped.get(&700_013_999) == Some(&DictionaryValue::Int(value as i64)),
                "unknown dictionary id is kept",
            )?;
            common::check(summary.named.is_empty(), "no named value")?;
            Ok(())
        }
        "summary-double-value" => {
            let summary = sleep_summary(&case.hex_in("summaryHex"))?;
            let expected = json_f64(case.json_out("output"), &["hrvDayToBaseline"]);
            match summary.named.get("hrvDayToBaseline") {
                Some(DictionaryValue::Double(value)) => {
                    common::check((value - expected).abs() < 1e-12, "double value")
                }
                other => Err(format!("expected a double, got {other:?}")),
            }
        }
        "stages-merge-consecutive-same-status" => {
            let stages = decode_stages(&case.hex_in("detailsHex"), case.u64_in("start") as u32);
            compare_stages(case.json_out("stages"), &stages)
        }
        "rejects-file-shorter-than-header" => {
            let error = decode_sequence(&case.hex_in("fileHex"))
                .err()
                .ok_or("expected a header error")?;
            common::check(
                error == "sequence file is shorter than its header",
                "header guard message",
            )
        }
        "truncated-detail-block-stops-at-last-complete-record" => {
            let (_, records) = decode_sequence(&case.hex_in("fileHex"))?;
            common::check(
                records.len() as u64 == case.u64_out("recordCount"),
                "partial record is dropped",
            )
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

/// Compares decoded stage spans with the fixture's `minutes`/`start`/`status` objects.
fn compare_stages(expected: &Value, stages: &[Stage]) -> Result<(), String> {
    let expected = expected.as_array().ok_or("stages are not an array")?;
    common::check(
        stages.len() == expected.len(),
        &format!("stage count {} != {}", stages.len(), expected.len()),
    )?;
    for (stage, expected) in stages.iter().zip(expected) {
        common::check(
            u64::from(stage.minutes) == json_u64(expected, &["minutes"]),
            "stage minutes",
        )?;
        common::check(
            u64::from(stage.start) == json_u64(expected, &["start"]),
            "stage start",
        )?;
        common::check(
            u64::from(stage.status) == json_u64(expected, &["status"]),
            "stage status",
        )?;
        common::check(
            iso(i64::from(stage.start)) == json_text(expected, &["startISO"]),
            "stage startISO",
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// GPS and PDR

/// One decoded GPS point.
#[derive(Debug, Clone)]
struct GpsPoint {
    t: i64,
    latitude: f64,
    longitude: f64,
    altitude: Option<f64>,
    pause: bool,
}

/// Port of `HuaweiFileParsers.parseGPS`.
fn decode_gps(bytes: &[u8]) -> Result<(bool, Vec<GpsPoint>), String> {
    if bytes.len() <= 0x20 {
        return Err("GPS file is too short".to_owned());
    }
    let file_type = bytes[0x20];
    let altitude_supported = (file_type & 0x03) == 0x03;
    let degrees_to_radians = std::f64::consts::PI / 180.0;
    if bytes.len() < 0x25 {
        return Err("GPS header is truncated".to_owned());
    }
    let mut timestamp = little_signed(bytes, 0x21, 4);
    if bytes.len() < 0x2d {
        return Err("GPS header is truncated".to_owned());
    }
    let lon0 = little_double(bytes, 0x25) * degrees_to_radians;
    let lat0 = little_double(bytes, 0x2d) * degrees_to_radians;
    if altitude_supported && bytes.len() < 0x35 {
        return Err("GPS header is truncated".to_owned());
    }
    let mut offset = if altitude_supported { 70 } else { 62 };
    let record_size = if altitude_supported { 19 } else { 15 };
    if bytes.len() <= offset {
        return Err("GPS header is truncated".to_owned());
    }
    let mut lat = lat0;
    let mut lon = lon0;
    let mut points = Vec::new();
    while bytes.len() - offset >= record_size {
        let delta = little_signed(bytes, offset, 2);
        offset += 2;
        offset += 2;
        let lon_delta = f64::from(little_float(bytes, offset));
        offset += 4;
        let lat_delta = f64::from(little_float(bytes, offset));
        offset += 4;
        offset += 1;
        offset += 1;
        let pause = bytes[offset] == 1;
        offset += 1;
        timestamp += delta;
        lat += lat_delta;
        lon += lon_delta;
        let mut point = GpsPoint {
            t: timestamp,
            latitude: (lat / 6_378_245.0 + lat0) / degrees_to_radians,
            longitude: (lon / 6_378_245.0 / lat0.cos() + lon0) / degrees_to_radians,
            altitude: None,
            pause,
        };
        if altitude_supported && bytes.len() - offset >= 4 {
            let altitude = f64::from(i16::try_from(little_signed(bytes, offset, 2)).unwrap_or(0));
            offset += 2;
            offset += 2;
            point.altitude = Some(altitude);
        }
        points.push(point);
    }
    Ok((altitude_supported, points))
}

/// One decoded PDR point.
#[derive(Debug, Clone)]
struct PdrPoint {
    t: i64,
    yaw_degrees: f64,
    distance_meters: f64,
    quality: u8,
}

/// Port of `HuaweiFileParsers.parsePDR`.
fn decode_pdr(bytes: &[u8]) -> Result<Vec<PdrPoint>, String> {
    if bytes.len() <= 0x26 {
        return Err("PDR file is too short".to_owned());
    }
    let mut timestamp = little_signed(bytes, 0x20, 4);
    let mut offset = 0x26;
    let mut points = Vec::new();
    while bytes.len() - offset >= 6 {
        let delta = little_signed(bytes, offset, 2);
        let yaw = little(bytes, offset + 2, 2);
        let distance = bytes[offset + 4];
        let quality = bytes[offset + 5];
        offset += 6;
        timestamp += delta;
        points.push(PdrPoint {
            t: timestamp,
            yaw_degrees: f64::from(yaw) * 0.01,
            distance_meters: f64::from(distance) * 0.1,
            quality,
        });
    }
    Ok(points)
}

#[test]
fn gps_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("files", "gps");
    suite.assert_all(|case| match case.name.as_str() {
        "no-altitude-first-point" | "altitude-supported-paused-point" => {
            let (altitude_supported, points) = decode_gps(&case.hex_in("fileHex"))?;
            let expected = case.json_out("output");
            common::check(
                altitude_supported
                    == case.json_out("output")["altitudeSupported"]
                        .as_bool()
                        .unwrap(),
                "altitude flag",
            )?;
            let expected_points = json_path(expected, &["points"])
                .as_array()
                .ok_or("points are not an array")?;
            common::check(points.len() == expected_points.len(), "point count")?;
            for (point, expected) in points.iter().zip(expected_points) {
                common::check(point.t == json_u64(expected, &["t"]) as i64, "timestamp")?;
                common::check(
                    (point.latitude - json_f64(expected, &["latitude"])).abs() < 1e-9,
                    "latitude",
                )?;
                common::check(
                    (point.longitude - json_f64(expected, &["longitude"])).abs() < 1e-9,
                    "longitude",
                )?;
                common::check(
                    point.pause == expected["pause"].as_bool().unwrap_or(false),
                    "pause",
                )?;
                match expected.get("altitude").and_then(Value::as_f64) {
                    Some(altitude) => common::check(
                        (point.altitude.unwrap_or(f64::NAN) - altitude).abs() < 1e-9,
                        "altitude",
                    )?,
                    None => common::check(point.altitude.is_none(), "no altitude")?,
                }
            }
            Ok(())
        }
        "short-file" => {
            let error = decode_gps(&case.hex_in("fileHex"))
                .err()
                .ok_or("expected a header error")?;
            common::check(error == "GPS file is too short", "header guard message")
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn pdr_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("files", "pdr");
    suite.assert_all(|case| match case.name.as_str() {
        "two-points" => {
            let points = decode_pdr(&case.hex_in("fileHex"))?;
            let expected = json_path(case.json_out("output"), &["points"])
                .as_array()
                .ok_or("points are not an array")?;
            common::check(points.len() == expected.len(), "point count")?;
            for (point, expected) in points.iter().zip(expected) {
                common::check(point.t == json_u64(expected, &["t"]) as i64, "timestamp")?;
                common::check(
                    (point.yaw_degrees - json_f64(expected, &["yawDegrees"])).abs() < 1e-9,
                    "yaw",
                )?;
                common::check(
                    (point.distance_meters - json_f64(expected, &["distanceMeters"])).abs() < 1e-9,
                    "distance",
                )?;
                common::check(
                    u64::from(point.quality) == json_u64(expected, &["quality"]),
                    "quality",
                )?;
            }
            Ok(())
        }
        "short-file" => {
            let error = decode_pdr(&case.hex_in("fileHex"))
                .err()
                .ok_or("expected a header error")?;
            common::check(error == "PDR file is too short", "header guard message")
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

// ---------------------------------------------------------------------------------------------
// stress

/// One decoded stress entry.
#[derive(Debug)]
struct StressEntry {
    start: u32,
    end: u32,
    algorithm: u32,
    score: u8,
    level: u8,
    c_flag: u8,
    type_code: u8,
    acc_flag: u8,
    ppg_flag: u8,
    features: Vec<f32>,
}

/// Decoded `rrisqi_data.bin`.
#[derive(Debug)]
struct StressFile {
    version: u16,
    file_size: u64,
    bitmap: u16,
    entries: Vec<StressEntry>,
}

/// Port of `HuaweiFileParsers.parseStress`; entries are decoded structurally even for versions the
/// client refuses, because the file generator's ground truth still needs checking.
fn decode_stress(bytes: &[u8]) -> Result<StressFile, String> {
    if bytes.len() < 48 {
        return Err("stress file is shorter than its header".to_owned());
    }
    let mut file_size = 0_u64;
    for &byte in &bytes[0..8] {
        file_size = (file_size << 8) | u64::from(byte);
    }
    let version = u16::try_from(big(bytes, 12, 2)).unwrap_or(0);
    let mut entries = Vec::new();
    if version == 3 {
        let mut offset = 48;
        while bytes.len() - offset >= 66 {
            let start = big(bytes, offset, 4);
            let end = big(bytes, offset + 4, 4);
            let mut features = Vec::with_capacity(12);
            for index in 0..12 {
                features.push(little_float(bytes, offset + 18 + index * 4));
            }
            if start != 0 && end != 0 {
                entries.push(StressEntry {
                    start,
                    end,
                    algorithm: big(bytes, offset + 8, 4),
                    score: bytes[offset + 12],
                    level: bytes[offset + 13],
                    c_flag: bytes[offset + 14],
                    type_code: bytes[offset + 15],
                    acc_flag: bytes[offset + 16],
                    ppg_flag: bytes[offset + 17],
                    features,
                });
            }
            offset += 66;
        }
    }
    Ok(StressFile {
        version,
        file_size,
        bitmap: u16::try_from(big(bytes, 8, 2)).unwrap_or(0),
        entries,
    })
}

#[test]
fn stress_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("files", "stress");
    suite.assert_all(|case| match case.name.as_str() {
        "version-3-entry" | "version-3-multiple-entries-with-negative-features" => {
            let file = decode_stress(&case.hex_in("fileHex"))?;
            let expected = case.json_out("output");
            common::check(file.version == 3, "version")?;
            common::check(
                file.file_size == json_u64(expected, &["fileSize"]),
                "fileSize",
            )?;
            common::check(
                u64::from(file.bitmap) == json_u64(expected, &["bitmap"]),
                "bitmap",
            )?;
            let expected_entries = json_path(expected, &["entries"])
                .as_array()
                .ok_or("entries are not an array")?;
            common::check(file.entries.len() == expected_entries.len(), "entry count")?;
            for (entry, expected) in file.entries.iter().zip(expected_entries) {
                common::check(
                    u64::from(entry.start) == json_u64(expected, &["start"]),
                    "start",
                )?;
                common::check(u64::from(entry.end) == json_u64(expected, &["end"]), "end")?;
                common::check(
                    u64::from(entry.algorithm) == json_u64(expected, &["algorithm"]),
                    "algorithm",
                )?;
                common::check(
                    u64::from(entry.score) == json_u64(expected, &["score"]),
                    "score",
                )?;
                common::check(
                    u64::from(entry.level) == json_u64(expected, &["level"]),
                    "level",
                )?;
                common::check(
                    u64::from(entry.c_flag) == json_u64(expected, &["cFlag"]),
                    "cFlag",
                )?;
                common::check(
                    u64::from(entry.type_code) == json_u64(expected, &["type"]),
                    "type",
                )?;
                common::check(
                    u64::from(entry.acc_flag) == json_u64(expected, &["accFlag"]),
                    "accFlag",
                )?;
                common::check(
                    u64::from(entry.ppg_flag) == json_u64(expected, &["ppgFlag"]),
                    "ppgFlag",
                )?;
                let expected_features = json_path(expected, &["features"])
                    .as_array()
                    .ok_or("features are not an array")?;
                common::check(
                    entry.features.len() == expected_features.len(),
                    "feature count",
                )?;
                for (feature, expected) in entry.features.iter().zip(expected_features) {
                    common::check(
                        (f64::from(*feature) - expected.as_f64().unwrap_or(0.0)).abs() < 1e-6,
                        "feature",
                    )?;
                }
            }
            Ok(())
        }
        "version-2-is-not-parsed" => {
            let file = decode_stress(&case.hex_in("fileHex"))?;
            common::check(file.version == 2, "version")?;
            common::check(file.entries.is_empty(), "no entries for other versions")
        }
        "short-file" => {
            let error = decode_stress(&case.hex_in("fileHex"))
                .err()
                .ok_or("expected a header error")?;
            common::check(
                error == "stress file is shorter than its header",
                "header guard message",
            )
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

// ---------------------------------------------------------------------------------------------
// ECG

/// One decoded ECG record.
#[derive(Debug)]
struct EcgRecord {
    start: u32,
    end: u32,
    app_version: String,
    arrhythmia_type: u32,
    average_heart_rate: u16,
    user_symptoms: u32,
    samples: Vec<f32>,
}

/// Decoded ECG file.
#[derive(Debug)]
struct EcgFile {
    version: u16,
    package_name: String,
    records: Vec<EcgRecord>,
}

/// Port of `HuaweiFileParsers.parseECG`; an unsupported version is reported, not parsed.
fn decode_ecg(bytes: &[u8]) -> Result<Result<EcgFile, u16>, String> {
    if bytes.len() < 32 {
        return Err("ECG file is shorter than its header".to_owned());
    }
    let version = u16::try_from(big(bytes, 6, 2)).unwrap_or(0);
    if version != 0 {
        return Ok(Err(version));
    }
    let package_length = usize::from(bytes[8]);
    let mut offset = 9 + 23;
    if bytes.len() < offset + package_length {
        return Err("ECG package name is truncated".to_owned());
    }
    let package_name =
        String::from_utf8_lossy(&bytes[offset..offset + package_length]).into_owned();
    offset += package_length;
    let mut records = Vec::new();
    while bytes.len() - offset >= 56 {
        let start = big(bytes, offset, 4);
        let end = big(bytes, offset + 4, 4);
        let length = usize::try_from(big(bytes, offset + 8, 4)).unwrap_or(0);
        let app_version = String::from_utf8_lossy(&bytes[offset + 12..offset + 44])
            .trim_end()
            .to_owned();
        let arrhythmia_type = big(bytes, offset + 44, 4);
        let average_heart_rate = u16::try_from(big(bytes, offset + 48, 2)).unwrap_or(0);
        let user_symptoms = big(bytes, offset + 52, 4);
        offset += 56;
        if length == 0 || bytes.len() - offset < length || length % 4 != 0 {
            break;
        }
        let mut samples = Vec::with_capacity(length / 4);
        for index in 0..length / 4 {
            samples.push(little_float(bytes, offset + index * 4));
        }
        offset += length;
        records.push(EcgRecord {
            start,
            end,
            app_version,
            arrhythmia_type,
            average_heart_rate,
            user_symptoms,
            samples,
        });
    }
    Ok(Ok(EcgFile {
        version,
        package_name,
        records,
    }))
}

#[test]
fn ecg_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("files", "ecg");
    suite.assert_all(|case| match case.name.as_str() {
        "version-0-with-samples" | "version-0-without-samples" => {
            let file = decode_ecg(&case.hex_in("fileHex"))?
                .map_err(|version| format!("expected a parsed ECG file, got version {version}"))?;
            let expected = case.json_out("output");
            common::check(
                u64::from(file.version) == json_u64(expected, &["version"]),
                "version",
            )?;
            common::check(
                file.package_name == json_text(expected, &["packageName"]),
                "packageName",
            )?;
            let expected_records = json_path(expected, &["records"])
                .as_array()
                .ok_or("records are not an array")?;
            common::check(file.records.len() == expected_records.len(), "record count")?;
            for (record, expected) in file.records.iter().zip(expected_records) {
                common::check(
                    u64::from(record.start) == json_u64(expected, &["start"]),
                    "start",
                )?;
                common::check(u64::from(record.end) == json_u64(expected, &["end"]), "end")?;
                common::check(
                    record.app_version == json_text(expected, &["appVersion"]),
                    "appVersion",
                )?;
                common::check(
                    u64::from(record.arrhythmia_type) == json_u64(expected, &["arrhythmiaType"]),
                    "arrhythmiaType",
                )?;
                common::check(
                    u64::from(record.average_heart_rate)
                        == json_u64(expected, &["averageHeartRate"]),
                    "averageHeartRate",
                )?;
                common::check(
                    u64::from(record.user_symptoms) == json_u64(expected, &["userSymptoms"]),
                    "userSymptoms",
                )?;
                common::check(
                    record.samples.len() as u64 == json_u64(expected, &["sampleCount"]),
                    "sampleCount",
                )?;
                match expected.get("samples").and_then(Value::as_array) {
                    Some(samples) => {
                        common::check(
                            record.samples.len() == samples.len(),
                            "sample array length",
                        )?;
                        for (sample, expected) in record.samples.iter().zip(samples) {
                            common::check(
                                (f64::from(*sample) - expected.as_f64().unwrap_or(0.0)).abs()
                                    < 1e-6,
                                "sample",
                            )?;
                        }
                    }
                    None => common::check(
                        !case.bool_in("includeSamples"),
                        "samples omitted only when not requested",
                    )?,
                }
            }
            Ok(())
        }
        "unsupported-version" => {
            let version = decode_ecg(&case.hex_in("fileHex"))?
                .err()
                .ok_or("expected an unsupported version")?;
            common::check(
                u64::from(version) == json_u64(case.json_out("output"), &["version"]),
                "version",
            )
        }
        "short-file" => {
            let error = decode_ecg(&case.hex_in("fileHex"))
                .err()
                .ok_or("expected a header error")?;
            common::check(
                error == "ECG file is shorter than its header",
                "header guard message",
            )
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

// ---------------------------------------------------------------------------------------------
// Generated files against the dataset

#[test]
fn sequence_file_round_trips_through_the_dataset() {
    let dataset = dataset_for_round_trip();
    let bytes = files::sequence_data(&dataset);
    let (header, records) = decode_sequence(&bytes).expect("generated file parses");

    assert_eq!(header.data_size as usize, bytes.len());
    assert_eq!(header.dict_id, TRU_SLEEP_DICT_ID);
    assert_eq!(header.file_type, 0x16);
    assert_eq!(header.file_version, files::SEQUENCE_FILE_VERSION);
    assert_eq!(records.len(), dataset.tru_sleep.records.len());
    assert_eq!(records.len(), TRU_SLEEP_RECORD_COUNT);

    // The observed dictionary is stale: nothing recent lives in it.
    let stale_cutoff = u32::try_from(now_epoch() - 30 * 24 * 60 * 60).expect("epoch fits");
    for (decoded, truth) in records.iter().zip(&dataset.tru_sleep.records) {
        assert_eq!(decoded.start, truth.start);
        assert_eq!(decoded.end, truth.end);
        assert!(
            decoded.end < stale_cutoff,
            "record {} is not stale",
            truth.start
        );
        assert_eq!(decoded.data_version, 1);
        assert_eq!(decoded.summary_type, 2);

        let summary = sleep_summary(&decoded.summary).expect("summary parses");
        for entry in &truth.summary {
            let name = sleep_name(entry.dict_id).expect("dataset uses documented ids");
            let expected = match &entry.value {
                TruSleepValue::Int(value) => DictionaryValue::Int(i64::from(*value)),
                TruSleepValue::Long(value) => DictionaryValue::Int(*value),
                TruSleepValue::String(value) => DictionaryValue::Text(value.clone()),
                TruSleepValue::Double(value) => DictionaryValue::Double(*value),
            };
            assert_eq!(
                summary.named.get(name),
                Some(&expected),
                "dictionary value {name}"
            );
        }
        assert!(summary.unmapped.is_empty(), "every id is mapped");

        let stages = decode_stages(&decoded.details, decoded.start);
        let mut expected_minutes = Vec::new();
        for stage in &truth.stages {
            let minutes = stage.duration_seconds.div_ceil(60).max(1);
            for _ in 0..minutes {
                expected_minutes.push(stage.status);
            }
        }
        assert_eq!(
            expand_stages(&stages, decoded.start),
            expected_minutes,
            "stage minutes of record {}",
            truth.start
        );
    }
}

#[test]
fn stress_file_reports_the_unparsed_version() {
    let dataset = dataset_for_round_trip();
    let bytes = files::stress(&dataset);
    let file = decode_stress(&bytes).expect("stress header parses");
    assert_eq!(file.version, files::STRESS_VERSION);
    assert_ne!(file.version, 3, "the client only parses version 3");
    assert_eq!(file.file_size, bytes.len() as u64);
    assert_eq!(file.bitmap, 0);
    assert_eq!(
        bytes.len(),
        files::STRESS_HEADER_LEN + 28 * files::STRESS_ENTRY_LEN
    );
    assert!(
        file.entries.is_empty(),
        "unparseable version yields no entries"
    );
    assert_eq!(bytes, files::stress(&dataset), "the file is deterministic");
}

#[test]
fn gps_tracks_round_trip_through_the_dataset() {
    let dataset = dataset_for_round_trip();
    let workouts: Vec<_> = dataset
        .workouts
        .workouts
        .iter()
        .filter(|workout| !workout.gps_track.is_empty())
        .collect();
    assert!(
        workouts.len() >= 3,
        "the dataset has several workouts with GPS tracks"
    );

    for workout in workouts.iter().take(4) {
        let bytes = files::gps(workout);
        assert!(
            !bytes.is_empty(),
            "workout {} has a GPS file",
            workout.number
        );
        let (altitude_supported, points) = decode_gps(&bytes).expect("generated GPS file parses");
        let truth = &workout.gps_track;
        assert_eq!(
            altitude_supported,
            truth.iter().any(|point| point.altitude_meters.is_some()),
            "altitude flag of workout {}",
            workout.number
        );
        assert_eq!(
            points.len(),
            truth.len() - 1,
            "the header origin is the first point"
        );
        for (decoded, truth) in points.iter().zip(&truth[1..]) {
            assert_eq!(decoded.t, i64::from(truth.timestamp));
            // Both clients add the header origin a second time (`(lat / R + lat0) / deg`), which
            // shifts every decoded point by about `origin / R`: roughly 1 m at 52 degrees. The
            // encoder writes deltas relative to the previous point, as the watch does, so the
            // shift is constant and tiny.
            assert!(
                (decoded.latitude - truth.latitude_degrees).abs() < 2e-5,
                "latitude drift on workout {}: {} vs {}",
                workout.number,
                decoded.latitude,
                truth.latitude_degrees
            );
            assert!(
                (decoded.longitude - truth.longitude_degrees).abs() < 2e-5,
                "longitude drift on workout {}: {} vs {}",
                workout.number,
                decoded.longitude,
                truth.longitude_degrees
            );
            assert_eq!(decoded.pause, truth.paused);
            if let Some(altitude) = truth.altitude_meters {
                let decoded = decoded.altitude.expect("altitude column is present");
                assert!((decoded - altitude.round()).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn pdr_tracks_round_trip_through_the_dataset() {
    let dataset = dataset_for_round_trip();
    let workouts: Vec<_> = dataset
        .workouts
        .workouts
        .iter()
        .filter(|workout| !workout.pdr_track.is_empty())
        .collect();
    assert!(workouts.len() >= 3, "the dataset has several PDR tracks");

    for workout in workouts.iter().take(4) {
        let bytes = files::pdr(workout);
        let points = decode_pdr(&bytes).expect("generated PDR file parses");
        let truth = &workout.pdr_track;
        assert_eq!(points.len(), truth.len() - 1);
        for (decoded, truth) in points.iter().zip(&truth[1..]) {
            assert_eq!(decoded.t, i64::from(truth.timestamp));
            assert!((decoded.yaw_degrees - truth.yaw_degrees).abs() < 1e-6);
            assert!((decoded.distance_meters - truth.distance_meters).abs() < 1e-6);
            assert_eq!(decoded.quality, truth.quality);
        }
    }
}

#[test]
fn the_long_run_matches_the_observed_point_counts() {
    let dataset = dataset_for_round_trip();
    let long_run = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| workout.max_met == LONG_RUN_MAX_MET)
        .expect("the dataset contains the 21.3 km run");
    assert_eq!(long_run.gps_track.len(), 7_542);
    assert_eq!(long_run.pdr_track.len(), 7_549);

    let (_, gps) = decode_gps(&files::gps(long_run)).expect("GPS file parses");
    let pdr = decode_pdr(&files::pdr(long_run)).expect("PDR file parses");
    assert_eq!(gps.len(), 7_541);
    assert_eq!(pdr.len(), 7_548);
}

#[test]
fn ecg_file_round_trips() {
    let dataset = dataset_for_round_trip();
    let bytes = files::ecg(&dataset);
    let file = decode_ecg(&bytes)
        .expect("ECG file parses")
        .expect("ECG version 0");
    assert_eq!(file.version, files::ECG_VERSION);
    assert_eq!(file.package_name, files::ECG_PACKAGE);
    assert_eq!(file.records.len(), 2);
    for record in &file.records {
        assert!(record.end > record.start);
        assert_eq!(record.samples.len(), 100);
        assert_eq!(record.average_heart_rate, 71);
        assert_eq!(record.arrhythmia_type, 0);
        assert!(record.app_version.starts_with("ECGSynthetic1.0"));
        assert!(record.samples.iter().all(|sample| sample.abs() <= 0.5));
    }
    assert_eq!(bytes, files::ecg(&dataset), "the file is deterministic");
}

#[test]
fn legacy_sleep_files_round_trip() {
    let dataset = dataset_for_round_trip();
    let state = files::sleep_state(&dataset);
    assert_eq!(
        state.len(),
        dataset.tru_sleep.records.len() * files::SLEEP_STATE_RECORD_LEN
    );
    for (index, truth) in dataset.tru_sleep.records.iter().enumerate() {
        let offset = index * files::SLEEP_STATE_RECORD_LEN;
        assert_eq!(little(&state, offset, 4), truth.start);
        assert_eq!(little(&state, offset + 4, 4), truth.end);
    }

    let raw = files::sleep_data(&dataset);
    assert!(raw.len() > files::SLEEP_STATE_RECORD_LEN);
    assert_eq!(
        raw,
        files::sleep_data(&dataset),
        "the file is deterministic"
    );
}

/// The shared fixed dataset for the round-trip tests.
fn dataset_for_round_trip() -> SimDataset {
    SimDataset::generate(41, now())
}

/// The fixed clock as epoch seconds.
fn now_epoch() -> i64 {
    common::NOW_EPOCH
}
