//! Ground truth for each area, in the dataset's own terms.

use serde_json::{Value, json};

use huabridge_proto::crypto::primitives::sha256;
use huabridge_proto::policy::Area;

use crate::areas::other;
use crate::areas::p2p;
use crate::dataset::{SimDataset, TruSleepValue, WorkoutTruth};
use crate::generate::files as generate;

use super::requests::activity_window;

/// Ground truth for one area, in the dataset's own terms.
pub(super) fn dataset_truth(area: Area, dataset: &SimDataset) -> Value {
    match area {
        Area::Capabilities => capabilities_truth(dataset),
        Area::Device => device_truth(dataset),
        Area::Activity => activity_truth(dataset),
        Area::Sleep => sleep_truth(dataset),
        Area::Workouts => workouts_truth(dataset),
        Area::Alarms => json!({
            "eventAlarms": 0,
            "smartAlarmAdvertised": dataset.capabilities.supports_command(0x08, 0x04),
        }),
        Area::Watchfaces => watchface_truth(),
        Area::Apps => apps_truth(dataset),
        Area::Music => music_truth(),
        Area::Contacts => json!({
            "serviceAdvertised": dataset.capabilities.supports_service(0x03),
            "maxContacts": other::MAX_CONTACTS,
        }),
        Area::Files => files_truth(dataset),
        Area::P2p => p2p_truth(),
    }
}

fn capabilities_truth(dataset: &SimDataset) -> Value {
    let services: Vec<u8> = dataset.capabilities.services.iter().copied().collect();
    let mut commands = serde_json::Map::new();
    for (service, supported) in &dataset.capabilities.commands {
        commands.insert(
            format!("0x{service:02x}"),
            Value::from(supported.iter().copied().collect::<Vec<_>>()),
        );
    }
    json!({
        "services": services,
        "commands": commands,
        "expandedBits": dataset.capabilities.expanded.iter().copied().collect::<Vec<_>>(),
    })
}

fn device_truth(dataset: &SimDataset) -> Value {
    let device = &dataset.device;
    json!({
        "productModel": device.product_model,
        "hardwareVersion": device.hardware_version,
        "firmwareVersion": device.firmware_version,
        "serialNumber": device.serial_number,
        "deviceName": device.device_name,
        "packageName": device.package_name,
        "regionCode": device.region_code,
        "otaSignatureLength": device.ota_signature_length,
        "batteryLevel": device.battery_level,
        "componentLevels": device.component_levels,
        "componentStatus": device.component_status,
        // `01/31` (docs/data/files.md): bit 1 truSleep, bit 2 RRI, bit 3 GPS; tag 03 is the
        // firmware version. `01/3D` and `01/35` are the raw TLVs the CLI reports because they are
        // not decoded.
        "fileSyncFlags": 0x0e,
        "smartWatchVersion": device.firmware_version,
        "wearStatus": [
            {"tag": "0x01", "length": 1, "value": 0},
            {"tag": "0x02", "length": 2, "value": 0x0102},
        ],
        "connectStatus": [
            {"tag": "0x01", "length": 1, "value": 1},
        ],
    })
}

fn activity_truth(dataset: &SimDataset) -> Value {
    let (since, until) = activity_window(dataset);
    let records: Vec<Value> = dataset
        .activity
        .records
        .iter()
        .map(|record| {
            let samples: Vec<Value> = record
                .samples
                .iter()
                .map(|sample| {
                    json!({
                        "timestamp": sample.timestamp,
                        "steps": sample.steps,
                        "caloriesMillicalories": sample.calories_millicalories,
                        "distanceMeters": sample.distance_meters,
                        "heartRate": sample.heart_rate,
                        "spo2": sample.spo2,
                        "restingHeartRate": sample.resting_heart_rate,
                    })
                })
                .collect();
            json!({
                "index": record.index,
                "baseTimestamp": record.base_timestamp,
                "samples": samples,
            })
        })
        .collect();
    json!({
        "totals": {
            "steps": dataset.activity.totals.steps,
            "calories": dataset.activity.totals.calories,
            "distanceMeters": dataset.activity.totals.distance_meters,
        },
        "since": since,
        "until": until,
        "records": records,
    })
}

fn sleep_truth(dataset: &SimDataset) -> Value {
    let records: Vec<Value> = dataset
        .sleep
        .records
        .iter()
        .map(|record| {
            let periods: Vec<Value> = record
                .periods
                .iter()
                .map(|period| {
                    json!({
                        "typeCode": period.type_code,
                        "start": period.start,
                        "minutes": period.minutes,
                    })
                })
                .collect();
            json!({"index": record.index, "periods": periods})
        })
        .collect();
    json!({
        "since": dataset.sleep.since,
        "until": dataset.sleep.until,
        "records": records,
    })
}

fn workouts_truth(dataset: &SimDataset) -> Value {
    let workouts: Vec<Value> = dataset
        .workouts
        .workouts
        .iter()
        .map(|workout| {
            json!({
                "number": workout.number,
                "activityType": workout.activity_type,
                "status": workout.status,
                "start": workout.start,
                "end": workout.end,
                "calories": workout.calories,
                "distanceMeters": workout.distance_meters,
                "steps": workout.steps,
                "totalTime": workout.total_time,
                "durationSeconds": workout.duration_seconds,
                "elevationGainTenths": workout.elevation_gain_tenths,
                "elevationLossTenths": workout.elevation_loss_tenths,
                "maxAltitudeTenths": workout.max_altitude_tenths,
                "minAltitudeTenths": workout.min_altitude_tenths,
                "minHeartRate": workout.min_heart_rate,
                "maxHeartRate": workout.max_heart_rate,
                "workoutLoad": workout.workout_load,
                "aerobicEffectTenths": workout.aerobic_effect_tenths,
                "anaerobicEffectTenths": workout.anaerobic_effect_tenths,
                "maxMet": workout.max_met,
                "vo2Max": workout.vo2_max_ml_kg_min(),
                "recoveryTimeMinutes": workout.recovery_time_minutes,
                "dataPageCount": workout.data_pages.len(),
                "pacePageCount": workout.pace_pages.len(),
                "spo2PageCount": workout.spo2_pages.len(),
                "sectionsPageCount": workout.sections_pages.len(),
                "gpsPointCount": workout.gps_track.len(),
                "pdrPointCount": workout.pdr_track.len(),
                "pdrFileMissing": workout.pdr_file_missing,
            })
        })
        .collect();
    let pages = dataset
        .workouts
        .workouts
        .first()
        .map(workout_pages_truth)
        .unwrap_or(Value::Null);
    json!({
        "supportsNewSteps": dataset.workouts.supports_new_steps,
        "workouts": workouts,
        "pages": pages,
    })
}

/// Ground truth for the `17/0A`, `17/0C`, `17/14` and `17/16` pages the suite replays (workout 1).
fn workout_pages_truth(workout: &WorkoutTruth) -> Value {
    let data: Vec<Value> = workout
        .data_pages
        .iter()
        .map(|page| {
            let samples: Vec<Value> = page
                .samples
                .iter()
                .map(|sample| {
                    json!({
                        "timestamp": sample.timestamp,
                        "heartRate": sample.heart_rate,
                        "speedTenthsMps": sample.speed_tenths_mps,
                        "altitudeTenthsM": sample.altitude_tenths_m,
                    })
                })
                .collect();
            json!({
                "baseTimestamp": page.base_timestamp,
                "intervalSeconds": page.interval_seconds,
                "samples": samples,
            })
        })
        .collect();
    let pace: Vec<Value> = workout
        .pace_pages
        .iter()
        .map(|page| {
            Value::Array(
                page.iter()
                    .map(|block| {
                        json!({
                            "distance": block.distance,
                            "unit": block.unit,
                            "paceSeconds": block.pace_seconds,
                            "pointIndex": block.point_index,
                            "correction": block.correction,
                        })
                    })
                    .collect(),
            )
        })
        .collect();
    let spo2: Vec<Value> = workout
        .spo2_pages
        .iter()
        .map(|page| {
            Value::Array(
                page.iter()
                    .map(|point| json!({"interval": point.interval, "value": point.value}))
                    .collect(),
            )
        })
        .collect();
    let sections: Vec<Value> = workout
        .sections_pages
        .iter()
        .map(|page| {
            Value::Array(
                page.iter()
                    .map(|section| {
                        json!({
                            "number": section.number,
                            "timeSeconds": section.time_seconds,
                            "distanceMeters": section.distance_meters,
                            "paceSeconds": section.pace_seconds,
                            "heartRate": section.heart_rate,
                            "cadence": section.cadence,
                            "stepLength": section.step_length,
                            "totalRise": section.total_rise,
                            "totalDescend": section.total_descend,
                            "groundContactTime": section.ground_contact_time,
                            "groundImpact": section.ground_impact,
                            "swingAngle": section.swing_angle,
                            "eversion": section.eversion,
                            "averageCadence": section.average_cadence,
                            "intervalType": section.interval_type,
                        })
                    })
                    .collect(),
            )
        })
        .collect();
    json!({
        "workoutNumber": workout.number,
        "data": data,
        "pace": pace,
        "spo2": spo2,
        "sections": sections,
    })
}

fn watchface_truth() -> Value {
    let faces: Vec<Value> = other::watchfaces()
        .iter()
        .map(|face| {
            json!({
                "fileName": face.file_name,
                "version": face.version,
                "typeFlags": face.type_flags,
                "expandedType": face.expanded_type,
                "displayName": face.display_name,
            })
        })
        .collect();
    json!({
        "parameters": {
            "maxVersion": other::WATCHFACE_MAX_VERSION,
            "width": other::WATCHFACE_WIDTH,
            "height": other::WATCHFACE_HEIGHT,
            "fileType": other::WATCHFACE_FILE_TYPE,
            "sort": other::WATCHFACE_SORT,
            "otherVersions": other::WATCHFACE_OTHER_VERSIONS,
        },
        "faces": faces,
    })
}

fn apps_truth(dataset: &SimDataset) -> Value {
    let apps: Vec<Value> = other::App::observed(dataset)
        .iter()
        .map(|app| {
            json!({
                "package": app.package,
                "version": app.version,
                "size": app.size,
                "name": app.name,
                "installTime": app.install_time,
                "versionCode": app.version_code,
                "packageType": app.package_type,
            })
        })
        .collect();
    json!({
        "platform": {
            "platformType": other::APP_PLATFORM_TYPE,
            "osApiLevel": other::APP_OS_API_LEVEL,
            "osVersion": other::APP_OS_VERSION,
            "screenShape": other::APP_SCREEN_SHAPE,
            "width": other::APP_WIDTH,
            "height": other::APP_HEIGHT,
            "buildLevel": other::APP_BUILD_LEVEL,
            "buildType": other::APP_BUILD_TYPE,
        },
        "apps": apps,
    })
}

fn music_truth() -> Value {
    json!({
        "frameCount": other::MUSIC_FRAME_COUNT,
        "availableSpace": other::MUSIC_AVAILABLE_SPACE,
        "formatBits": other::MUSIC_FORMAT_BITS,
        "maxCount": other::MUSIC_MAX_COUNT,
        "currentCount": other::MUSIC_CURRENT_COUNT,
        "playlists": [{"id": other::PLAYLIST_ID, "name": other::PLAYLIST_NAME, "frameCount": other::MUSIC_FRAME_COUNT}],
    })
}

fn files_truth(dataset: &SimDataset) -> Value {
    let tru_sleep_records: Vec<Value> = dataset
        .tru_sleep
        .records
        .iter()
        .map(|record| {
            let summary: Vec<Value> = record
                .summary
                .iter()
                .map(|value| {
                    json!({
                        "dictId": value.dict_id,
                        "value": tru_sleep_value(&value.value),
                    })
                })
                .collect();
            let stages: Vec<Value> = record
                .stages
                .iter()
                .map(|stage| {
                    json!({
                        "durationSeconds": stage.duration_seconds,
                        "status": stage.status,
                    })
                })
                .collect();
            json!({"start": record.start, "end": record.end, "summary": summary, "stages": stages})
        })
        .collect();

    let files = vec![
        file_truth("sequence_data", &generate::sequence_data(dataset)),
        file_truth("rrisqi_data.bin", &generate::stress(dataset)),
        file_truth("sleep_state.bin", &generate::sleep_state(dataset)),
        file_truth("sleep_data.bin", &generate::sleep_data(dataset)),
    ];
    let tracks: Vec<Value> = dataset.workouts.workouts.iter().map(track_truth).collect();

    json!({
        "truSleep": {
            "dictId": dataset.tru_sleep.dict_id,
            "fileType": dataset.tru_sleep.file_type,
            "records": tru_sleep_records,
        },
        "files": files,
        "tracks": tracks,
    })
}

/// One workout's GPS/PDR file truth: bytes, hash, point counts and the first/last encoded point.
///
/// The file header carries the first track point as its origin and the records describe the rest,
/// so `pointsInFile = track.len() - 1`. The Swift GPS reader double-adds that origin (~1 m) and the
/// suite asserts every decoded point within 2 m of this truth.
fn track_truth(workout: &WorkoutTruth) -> Value {
    let gps = generate::gps(workout);
    let pdr = generate::pdr(workout);
    json!({
        "workoutNumber": workout.number,
        "gpsFile": format!("{}_gps.bin", workout.number),
        "gpsLength": gps.len(),
        "gpsSha256": hash_or_null(&gps),
        "gpsPointCount": workout.gps_track.len(),
        "gpsPointsInFile": workout.gps_track.len().saturating_sub(1),
        "gpsFirstPoint": workout.gps_track.get(1).map(|point| json!({
            "timestamp": point.timestamp,
            "latitudeDegrees": point.latitude_degrees,
            "longitudeDegrees": point.longitude_degrees,
            "altitudeMeters": point.altitude_meters,
            "paused": point.paused,
        })),
        "gpsLastPoint": workout.gps_track.last().map(|point| json!({
            "timestamp": point.timestamp,
            "latitudeDegrees": point.latitude_degrees,
            "longitudeDegrees": point.longitude_degrees,
            "altitudeMeters": point.altitude_meters,
            "paused": point.paused,
        })),
        "pdrFile": format!("{}_pdr.bin", workout.number),
        "pdrLength": pdr.len(),
        "pdrSha256": hash_or_null(&pdr),
        "pdrPointCount": workout.pdr_track.len(),
        "pdrPointsInFile": workout.pdr_track.len().saturating_sub(1),
        "pdrFirstPoint": workout.pdr_track.get(1).map(|point| json!({
            "timestamp": point.timestamp,
            "yawDegrees": point.yaw_degrees,
            "distanceMeters": point.distance_meters,
            "quality": point.quality,
        })),
        "pdrLastPoint": workout.pdr_track.last().map(|point| json!({
            "timestamp": point.timestamp,
            "yawDegrees": point.yaw_degrees,
            "distanceMeters": point.distance_meters,
            "quality": point.quality,
        })),
        "pdrFileMissing": workout.pdr_file_missing,
    })
}

/// Hash of a generated file, or JSON null when the watch has no such file.
fn hash_or_null(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        Value::Null
    } else {
        Value::from(hex::encode(sha256(bytes)))
    }
}

fn tru_sleep_value(value: &TruSleepValue) -> Value {
    match value {
        TruSleepValue::Int(value) => Value::from(*value),
        TruSleepValue::Long(value) => Value::from(*value),
        TruSleepValue::String(value) => Value::from(value.clone()),
        TruSleepValue::Double(value) => Value::from(*value),
    }
}

fn file_truth(name: &str, bytes: &[u8]) -> Value {
    json!({
        "name": name,
        "length": bytes.len(),
        "sha256": hex::encode(sha256(bytes)),
    })
}

fn p2p_truth() -> Value {
    json!({
        "pingCode": p2p::PING_CODE,
        "ackCode": p2p::ACK_CODE,
        "dataPageCount": 0,
        "dictionaryClasses": p2p::DICTIONARY_CLASSES,
        "skinTemperatureClass": p2p::SKIN_TEMPERATURE_CLASS,
        "hrvClass": p2p::HRV_CLASS,
        "emotionClass": p2p::EMOTION_CLASS,
        "sleepApneaClass": p2p::SLEEP_APNEA_CLASS,
    })
}
