//! Raw file generator for the simulator's file transfers. Lane S2b.
//!
//! Byte layouts come from `docs/data/files.md` (stress, ECG, GPS, PDR) and `docs/data/sleep.md`
//! (TruSleep container); parser behaviour from `HuaweiFileParsers`
//! (`macos/Sources/HuaweiWatchData/HuaweiFileParsers.swift`); values from the [`SimDataset`]
//! ground truth.
//!
//! Every generator is deterministic: the same dataset produces byte-identical files. The Fit 4
//! quirks are part of the content:
//!
//! - `sequence_data` holds only stale nights from about 200 days before the dataset clock
//!   (`docs/data/fit4-observed.md`, quirk 4);
//! - `rrisqi_data.bin` uses version 3584, which the client cannot parse (`files.md`);
//! - ECG is generated on demand because the observed watch has no ECG service and bit 106 unset.

use huabridge_proto::tlv::{Tlv, TlvField};

use crate::dataset::{
    GeoPointTruth, PdrPointTruth, SimDataset, TruSleepStageTruth, TruSleepSummaryValue,
    TruSleepValue, WorkoutTruth,
};

/// Version word the observed stress file reports; only version 3 is parsed (`files.md`).
pub const STRESS_VERSION: u16 = 3584;

/// Header length of `rrisqi_data.bin`: `fileSize u64 | bitmap u16 | version u16`, then padding.
pub const STRESS_HEADER_LEN: usize = 48;

/// Size of one stress entry: `start u32 | end u32 | algorithm u32 | score u8 | level u8 |
/// cFlag u8 | type u8 | accFlag u8 | ppgFlag u8 | 12 × float32`.
pub const STRESS_ENTRY_LEN: usize = 66;

/// Stress windows written after the header. The version makes them unreadable to the client; the
/// count only has to produce a plausible file.
const STRESS_ENTRY_COUNT: u32 = 28;

/// Seconds covered by one stress entry (six hours).
const STRESS_ENTRY_SECONDS: u32 = 6 * 60 * 60;

/// `sequence_data` header length: `dataSize u32 | dictId u32 | fileType u16 | fileVersion u16 |
/// 20 bytes`.
pub const SEQUENCE_HEADER_LEN: usize = 32;

/// `sequence_data` record header length before the summary bytes.
pub const SEQUENCE_RECORD_HEADER_LEN: usize = 32;

/// `sequence_data` file version the development watch reported (`docs/data/sleep.md`).
pub const SEQUENCE_FILE_VERSION: u16 = 1;

/// `dataVersion` that makes the summary a TLV body (`docs/data/sleep.md`).
const SEQUENCE_DATA_VERSION: u8 = 1;

/// `summaryType` the dictionary summaries use.
const SEQUENCE_SUMMARY_TYPE: u8 = 2;

/// Legacy `sleep_state.bin` record length (`docs/data/sleep.md`).
pub const SLEEP_STATE_RECORD_LEN: usize = 16;

/// Samples in the opaque `sleep_data.bin` stand-in. Small enough that the file fits one legacy
/// block, so a client that reached it after `sleep_state.bin` succeeds.
const SLEEP_DATA_SAMPLES: usize = 96;

/// ECG header length before the package name (`HuaweiFileParsers.parseECG`).
pub const ECG_HEADER_LEN: usize = 32;

/// ECG container version the parser accepts.
pub const ECG_VERSION: u16 = 0;

/// Companion package name the observed watch reports for ECG records.
pub const ECG_PACKAGE: &str = "com.huawei.ecg";

/// App version stamped into every ECG record (padded to 32 bytes).
pub const ECG_APP_VERSION: &[u8] = b"ECGSynthetic1.0";

/// ECG records generated when the scenario enables ECG.
const ECG_RECORD_COUNT: u32 = 2;

/// Seconds covered by one ECG record.
const ECG_RECORD_SECONDS: u32 = 10;

/// Samples per ECG record.
const ECG_SAMPLES_PER_RECORD: u32 = 100;

/// Heart rate stamped into the synthetic ECG records.
const ECG_AVERAGE_HEART_RATE: u16 = 71;

/// `0x20`-byte prefix every GPS/PDR file starts with.
pub const TRACK_PREFIX_LEN: usize = 0x20;

/// GPS header length when the file has no altitude column (`HuaweiFileParsers.parseGPS`).
pub const GPS_HEADER_LEN: usize = 62;

/// GPS header length when altitude is present.
pub const GPS_ALTITUDE_HEADER_LEN: usize = 70;

/// GPS file-type byte bit meaning "altitude column present".
const GPS_ALTITUDE_FLAG: u8 = 0x03;

/// Krassovsky radius Gadgetbridge uses to turn radian deltas into metres.
pub const KRASSOVSKY_RADIUS_M: f64 = 6_378_245.0;

/// PDR header length: prefix, timestamp, two unknown bytes (`HuaweiFileParsers.parsePDR`).
pub const PDR_HEADER_LEN: usize = 0x26;

/// Encodes the stale TruSleep dictionary file (`sequence_data`, dictionary 700013).
///
/// Port of the container in `docs/data/sleep.md`; reader `HuaweiFileParsers.parseSequence` and
/// `sleepStages`. Stage durations are rounded up to whole minutes because the details records are
/// `[durationSeconds u32][stage u8][3 reserved]` and the client only accepts multiples of 60.
#[must_use]
pub fn sequence_data(dataset: &SimDataset) -> Vec<u8> {
    let mut body = Vec::new();
    for record in &dataset.tru_sleep.records {
        let summary = summary_tlv(&record.summary);
        let details = stage_records(&record.stages);
        body.extend_from_slice(&record.start.to_be_bytes());
        body.extend_from_slice(&record.end.to_be_bytes());
        body.push(SEQUENCE_DATA_VERSION);
        body.push(SEQUENCE_SUMMARY_TYPE);
        body.extend_from_slice(
            &u16::try_from(summary.len())
                .unwrap_or(u16::MAX)
                .to_be_bytes(),
        );
        body.extend_from_slice(
            &u32::try_from(details.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes(),
        );
        body.extend_from_slice(&[0_u8; 16]);
        body.extend_from_slice(&summary);
        body.extend_from_slice(&details);
    }

    let data_size = SEQUENCE_HEADER_LEN.saturating_add(body.len());
    let mut file = Vec::with_capacity(data_size);
    file.extend_from_slice(&u32::try_from(data_size).unwrap_or(u32::MAX).to_be_bytes());
    file.extend_from_slice(&dataset.tru_sleep.dict_id.to_be_bytes());
    file.extend_from_slice(&dataset.tru_sleep.file_type.to_be_bytes());
    file.extend_from_slice(&SEQUENCE_FILE_VERSION.to_be_bytes());
    file.extend_from_slice(&[0_u8; 20]);
    file.extend_from_slice(&body);
    file
}

/// Encodes `rrisqi_data.bin` with version 3584, which the client reports but does not parse.
///
/// Port of the header and entry layout in `docs/data/files.md`; reader
/// `HuaweiFileParsers.parseStress`.
#[must_use]
pub fn stress(dataset: &SimDataset) -> Vec<u8> {
    let now = epoch_seconds(dataset);
    let entry_count = usize::try_from(STRESS_ENTRY_COUNT).unwrap_or(0);
    let mut entries = Vec::with_capacity(entry_count * STRESS_ENTRY_LEN);
    for window in 0..STRESS_ENTRY_COUNT {
        let end = now.saturating_sub(window.saturating_mul(STRESS_ENTRY_SECONDS));
        let start = end.saturating_sub(STRESS_ENTRY_SECONDS);
        entries.extend_from_slice(&start.to_be_bytes());
        entries.extend_from_slice(&end.to_be_bytes());
        entries.extend_from_slice(&7_u32.to_be_bytes());
        entries.push(u8::try_from(50 + window % 30).unwrap_or(50));
        entries.push(u8::try_from(1 + window % 4).unwrap_or(1));
        entries.push(0);
        entries.push(0);
        entries.push(1);
        entries.push(1);
        entries.extend_from_slice(&[0_u8; 12 * 4]);
    }

    let total_len = STRESS_HEADER_LEN.saturating_add(entries.len());
    let mut file = vec![0_u8; STRESS_HEADER_LEN];
    file[0..8].copy_from_slice(&u64::try_from(total_len).unwrap_or(u64::MAX).to_be_bytes());
    file[12..14].copy_from_slice(&STRESS_VERSION.to_be_bytes());
    file.extend_from_slice(&entries);
    file
}

/// Encodes the legacy `sleep_state.bin`: 16-byte little-endian `start`/`end` records.
///
/// Port of `docs/data/sleep.md` ("Legacy TruSleep"); reader `HuaweiFileReader.readLegacyTruSleep`.
#[must_use]
pub fn sleep_state(dataset: &SimDataset) -> Vec<u8> {
    let mut file = Vec::with_capacity(dataset.tru_sleep.records.len() * SLEEP_STATE_RECORD_LEN);
    for record in &dataset.tru_sleep.records {
        file.extend_from_slice(&record.start.to_le_bytes());
        file.extend_from_slice(&record.end.to_le_bytes());
        // Three unknown bytes and five padding bytes.
        file.extend_from_slice(&[0_u8; SLEEP_STATE_RECORD_LEN - 8]);
    }
    file
}

/// Encodes a stable stand-in for `sleep_data.bin`.
///
/// The client stores this file raw and never analyses it (`docs/data/sleep.md`: Gadgetbridge's
/// PPG/ACC analysis is a FIXME), so the simulator only owes the transfer a deterministic blob.
#[must_use]
pub fn sleep_data(dataset: &SimDataset) -> Vec<u8> {
    let mut file = Vec::with_capacity(4 + SLEEP_DATA_SAMPLES * 2);
    file.extend_from_slice(&1_u16.to_le_bytes());
    file.extend_from_slice(&25_u16.to_le_bytes());
    for index in 0..SLEEP_DATA_SAMPLES {
        let step = u32::try_from(index).unwrap_or(0);
        let seed = u32::try_from(dataset.seed).unwrap_or(0);
        let sample =
            i16::try_from((step.wrapping_mul(31).wrapping_add(seed)) % 129).unwrap_or(64) - 64;
        file.extend_from_slice(&sample.to_le_bytes());
    }
    file
}

/// Encodes `ecg_analysis_data.bin` for a scenario that advertises ECG.
///
/// Port of the header and record layout in `docs/data/files.md`; reader
/// `HuaweiFileParsers.parseECG`. The observed Fit 4 has no ECG service, so this file is only
/// generated when the files responder is explicitly told to serve it.
#[must_use]
pub fn ecg(dataset: &SimDataset) -> Vec<u8> {
    let now = epoch_seconds(dataset);
    let mut file = vec![0_u8; ECG_HEADER_LEN];
    file[6..8].copy_from_slice(&ECG_VERSION.to_be_bytes());
    file[8] = u8::try_from(ECG_PACKAGE.len()).unwrap_or(0);
    file.extend_from_slice(ECG_PACKAGE.as_bytes());

    let mut app_version = vec![0_u8; 32];
    let copy = ECG_APP_VERSION.len().min(app_version.len());
    app_version[..copy].copy_from_slice(&ECG_APP_VERSION[..copy]);

    for record in 0..ECG_RECORD_COUNT {
        let start = now
            .saturating_sub(3_600)
            .saturating_add(record.saturating_mul(ECG_RECORD_SECONDS));
        let end = start.saturating_add(ECG_RECORD_SECONDS);
        let data_len = ECG_SAMPLES_PER_RECORD.saturating_mul(4);
        file.extend_from_slice(&start.to_be_bytes());
        file.extend_from_slice(&end.to_be_bytes());
        file.extend_from_slice(&data_len.to_be_bytes());
        file.extend_from_slice(&app_version);
        file.extend_from_slice(&0_u32.to_be_bytes()); // arrhythmiaType
        file.extend_from_slice(&ECG_AVERAGE_HEART_RATE.to_be_bytes());
        file.extend_from_slice(&0_u16.to_be_bytes()); // unknown
        file.extend_from_slice(&0_u32.to_be_bytes()); // userSymptoms
        for sample in 0..ECG_SAMPLES_PER_RECORD {
            // Triangle wave from integer arithmetic so the bytes never depend on libm.
            let step = i32::try_from(sample % 20).unwrap_or(0) - 10;
            let value = f32::from(i16::try_from(step).unwrap_or(0)) / 20.0;
            file.extend_from_slice(&value.to_le_bytes());
        }
    }
    file
}

/// Encodes `<number>_gps.bin` from a workout's GPS track.
///
/// Port of `docs/data/files.md` ("little-endian: skip `0x20`, file type (bit `0x03` = altitude),
/// base timestamp, longitude, latitude, [altitude], then 15/19-byte deltas"); writer side of
/// `HuaweiFileParsers.parseGPS`. The first track point is the header origin, so the records
/// describe `track[1..]`.
#[must_use]
pub fn gps(workout: &WorkoutTruth) -> Vec<u8> {
    let track = &workout.gps_track;
    let Some(first) = track.first() else {
        return Vec::new();
    };
    let altitude_supported = track.iter().any(|point| point.altitude_meters.is_some());
    let header_len = if altitude_supported {
        GPS_ALTITUDE_HEADER_LEN
    } else {
        GPS_HEADER_LEN
    };

    let mut file = vec![0_u8; TRACK_PREFIX_LEN];
    file.push(if altitude_supported {
        GPS_ALTITUDE_FLAG
    } else {
        0x00
    });
    file.extend_from_slice(&first.timestamp.to_le_bytes());
    file.extend_from_slice(&first.longitude_degrees.to_le_bytes());
    file.extend_from_slice(&first.latitude_degrees.to_le_bytes());
    if altitude_supported {
        file.extend_from_slice(&first.altitude_meters.unwrap_or(0.0).to_le_bytes());
    }
    file.resize(header_len, 0);

    let degrees_to_radians = std::f64::consts::PI / 180.0;
    let latitude0 = first.latitude_degrees * degrees_to_radians;
    // The reader divides a longitude delta by `cos(latitude0)`, so the writer multiplies by it.
    let cosine = latitude0.cos();

    for window in track.windows(2) {
        append_gps_record(
            &mut file,
            &window[0],
            &window[1],
            altitude_supported,
            cosine,
        );
    }
    file
}

/// Appends one 15- or 19-byte GPS delta record.
///
/// The reader starts its accumulator at the header origin and adds each delta in radians scaled
/// by [`KRASSOVSKY_RADIUS_M`]; longitude is divided by `cos(latitude0)` again, so the writer
/// multiplies by it.
fn append_gps_record(
    file: &mut Vec<u8>,
    previous: &GeoPointTruth,
    point: &GeoPointTruth,
    altitude_supported: bool,
    cosine: f64,
) {
    let degrees_to_radians = std::f64::consts::PI / 180.0;
    let previous_latitude = previous.latitude_degrees * degrees_to_radians;
    let previous_longitude = previous.longitude_degrees * degrees_to_radians;
    let latitude = point.latitude_degrees * degrees_to_radians;
    let longitude = point.longitude_degrees * degrees_to_radians;

    let seconds = i64::from(point.timestamp) - i64::from(previous.timestamp);
    let seconds = i16::try_from(seconds).unwrap_or(0);
    let longitude_delta = ((longitude - previous_longitude) * KRASSOVSKY_RADIUS_M * cosine) as f32;
    let latitude_delta = ((latitude - previous_latitude) * KRASSOVSKY_RADIUS_M) as f32;

    file.extend_from_slice(&seconds.to_le_bytes());
    file.extend_from_slice(&[0_u8, 0_u8]); // unknown / possible bearing
    file.extend_from_slice(&longitude_delta.to_le_bytes());
    file.extend_from_slice(&latitude_delta.to_le_bytes());
    file.push(0); // unknown / possible accuracy
    file.push(0); // unknown / possible velocity
    file.push(u8::from(point.paused));
    if altitude_supported {
        let altitude = point.altitude_meters.unwrap_or(0.0).round() as i64;
        file.extend_from_slice(&i16::try_from(altitude).unwrap_or(0).to_le_bytes());
        file.extend_from_slice(&[0_u8, 0_u8]);
    }
}

/// Encodes `<number>_pdr.bin` from a workout's PDR track.
///
/// Port of `docs/data/files.md` ("skip `0x20`, timestamp, 2 bytes, then 6-byte records
/// `[dt i16][yaw u16 ×0.01°][distance u8 ×0.1 m][quality u8]`"); writer side of
/// `HuaweiFileParsers.parsePDR`. The first track point supplies the header timestamp, so the
/// records describe `track[1..]`.
#[must_use]
pub fn pdr(workout: &WorkoutTruth) -> Vec<u8> {
    let track: &[PdrPointTruth] = &workout.pdr_track;
    if track.is_empty() {
        return Vec::new();
    }
    let mut file = vec![0_u8; PDR_HEADER_LEN];
    file[TRACK_PREFIX_LEN..TRACK_PREFIX_LEN + 4].copy_from_slice(&track[0].timestamp.to_le_bytes());
    for window in track.windows(2) {
        let (previous, point) = (&window[0], &window[1]);
        let seconds = i64::from(point.timestamp) - i64::from(previous.timestamp);
        let seconds = i16::try_from(seconds).unwrap_or(0);
        let yaw = (point.yaw_degrees * 100.0).round() as i64;
        let yaw = u16::try_from(yaw.rem_euclid(36_000)).unwrap_or(0);
        let distance = (point.distance_meters * 10.0).round() as i64;
        let distance = u8::try_from(distance.clamp(0, 255)).unwrap_or(0);
        file.extend_from_slice(&seconds.to_le_bytes());
        file.extend_from_slice(&yaw.to_le_bytes());
        file.push(distance);
        file.push(point.quality);
    }
    file
}

/// Wraps dictionary values in the two container levels the summary parser expects.
///
/// `HuaweiFileParsers.parseSequenceSummary`: any high-bit tag nests, then `03` dict id, `04` type
/// and `05` value.
fn summary_tlv(values: &[TruSleepSummaryValue]) -> Vec<u8> {
    let mut entries = Vec::with_capacity(values.len());
    for entry in values {
        let (type_code, raw) = encode_value(&entry.value);
        entries.push(TlvField::new(
            0x82,
            Tlv::encode(&[
                TlvField::new(0x03, entry.dict_id.to_be_bytes()),
                TlvField::new(0x04, [type_code]),
                TlvField::new(0x05, raw),
            ]),
        ));
    }
    Tlv::encode(&[TlvField::new(0x81, Tlv::encode(&entries))])
}

/// Maps a dictionary value to its wire type and bytes (`HuaweiSequenceDataParserBase.getValueAsLong`).
fn encode_value(value: &TruSleepValue) -> (u8, Vec<u8>) {
    match value {
        TruSleepValue::Int(number) => (1, number.to_be_bytes().to_vec()),
        TruSleepValue::Long(number) => (3, number.to_be_bytes().to_vec()),
        TruSleepValue::String(text) => (5, text.as_bytes().to_vec()),
        TruSleepValue::Double(number) => (6, number.to_bits().to_be_bytes().to_vec()),
    }
}

/// Encodes the little-endian 8-byte stage records.
///
/// The client expands each record into one stage per minute and skips durations that are not a
/// multiple of 60 (`HuaweiFileParsers.sleepStages`), so a dataset stage in 600–3 600 s becomes
/// `ceil(seconds / 60)` minutes on the wire.
fn stage_records(stages: &[TruSleepStageTruth]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(stages.len() * 8);
    for stage in stages {
        let minutes = stage.duration_seconds.div_ceil(60).max(1);
        bytes.extend_from_slice(&minutes.saturating_mul(60).to_le_bytes());
        bytes.push(stage.status);
        bytes.extend_from_slice(&[0_u8; 3]);
    }
    bytes
}

/// Dataset clock in epoch seconds.
fn epoch_seconds(dataset: &SimDataset) -> u32 {
    u32::try_from(dataset.generated_at.timestamp()).unwrap_or_default()
}
