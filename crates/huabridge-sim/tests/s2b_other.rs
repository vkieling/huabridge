//! Alarms, watchfaces, apps, music and contacts against `fixtures/data/`.
//!
//! Each decoder is written from `docs/data/other.md` and proven against the Swift-generated canned
//! responses before it is applied to the simulator's replies. The observed Fit 4 has no event
//! alarms, no smart alarm, 19 watchfaces with names, 2 apps, no music (`frameCount = 0`, one empty
//! playlist) and no contacts service.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "s2b_common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use huabridge_sim::areas::RESULT_NO_DATA;
use huabridge_sim::areas::other::{
    APP_COUNT, APP_PLATFORM_TYPE, APP_SCREEN_SHAPE, APP_WIDTH, App, MAX_CONTACTS,
    MUSIC_FRAME_COUNT, MUSIC_MAX_COUNT, OtherResponder, PLAYLIST_ID, PLAYLIST_NAME,
    WATCHFACE_COUNT, WATCHFACE_MAX_VERSION, WATCHFACE_OPERATION_ACTIVE, WATCHFACE_OPERATION_DELETE,
    WATCHFACE_WIDTH, Watchface, account_pushes, watchfaces,
};
use huabridge_sim::{Responder, SimContext};

use common::{
    check, context, dataset, handle_single, int, json_bool, json_path, json_text, json_u64,
    request, result_code, text, tlv,
};

/// Helper: decodes a canned response of a fixture case.
fn canned(case: &huabridge_test_fixtures::Case, key: &str) -> Vec<u8> {
    let responses = case.json_in("responses");
    let hex = responses
        .get(key)
        .and_then(serde_json::Value::as_str)
        .unwrap_or_else(|| panic!("fixture case {} has no response {key}", case.name));
    hex::decode(hex).expect("response is hex")
}

/// One decoded event alarm.
#[derive(Debug, PartialEq, Eq)]
struct Alarm {
    index: u8,
    enabled: bool,
    hour: u8,
    minute: u8,
    repeat: u8,
    name: Option<String>,
}

/// Port of `HuaweiAlarmReader.eventAlarms`.
fn decode_alarms(payload: &[u8]) -> Vec<Alarm> {
    let mut alarms = Vec::new();
    for container in tlv(payload).all(0x81) {
        let Ok(container) = huabridge_proto::tlv::Tlv::parse(container) else {
            continue;
        };
        for item in container.all(0x82) {
            let Ok(item) = huabridge_proto::tlv::Tlv::parse(item) else {
                continue;
            };
            let time = item.first(0x05).map(int).unwrap_or(0);
            alarms.push(Alarm {
                index: item
                    .first(0x03)
                    .map(int)
                    .and_then(|value| u8::try_from(value).ok())
                    .unwrap_or(0),
                enabled: item.first(0x04).map(int).unwrap_or(0) != 0,
                hour: u8::try_from((time >> 8) & 0xff).unwrap_or(0),
                minute: u8::try_from(time & 0xff).unwrap_or(0),
                repeat: item
                    .first(0x06)
                    .map(int)
                    .and_then(|value| u8::try_from(value).ok())
                    .unwrap_or(0),
                name: item.first(0x07).map(text),
            });
        }
    }
    alarms
}

/// One decoded smart alarm.
#[derive(Debug, PartialEq, Eq)]
struct SmartAlarm {
    enabled: bool,
    hour: u8,
    minute: u8,
    repeat: u8,
    ahead_minutes: u8,
}

/// Port of `HuaweiAlarmReader.smartAlarm`.
fn decode_smart_alarm(payload: &[u8]) -> Option<SmartAlarm> {
    let tlv = tlv(payload);
    let container = tlv.all(0x81).next()?;
    let container = huabridge_proto::tlv::Tlv::parse(container).ok()?;
    let item = container.all(0x82).next()?;
    let item = huabridge_proto::tlv::Tlv::parse(item).ok()?;
    let time = item.first(0x05).map(int).unwrap_or(0);
    Some(SmartAlarm {
        enabled: item.first(0x04).map(int).unwrap_or(0) != 0,
        hour: u8::try_from((time >> 8) & 0xff).unwrap_or(0),
        minute: u8::try_from(time & 0xff).unwrap_or(0),
        repeat: item
            .first(0x06)
            .map(int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0),
        ahead_minutes: item
            .first(0x07)
            .map(int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0),
    })
}

/// Watchface parameters from `27/01`.
#[derive(Debug, PartialEq, Eq)]
struct WatchfaceParameters {
    max_version: String,
    width: u16,
    height: u16,
    file_type: u8,
    sort: u8,
    other_versions: String,
}

/// Port of `HuaweiWatchfaceReader.parameters`.
fn decode_watchface_parameters(payload: &[u8]) -> WatchfaceParameters {
    let tlv = tlv(payload);
    WatchfaceParameters {
        max_version: tlv.first(0x01).map(text).unwrap_or_default(),
        width: tlv
            .first(0x02)
            .map(int)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or(0),
        height: tlv
            .first(0x03)
            .map(int)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or(0),
        file_type: tlv
            .first(0x04)
            .map(int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0),
        sort: tlv
            .first(0x05)
            .map(int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0),
        other_versions: tlv.first(0x06).map(text).unwrap_or_default(),
    }
}

/// Type-flag names the Swift reader derives (`HuaweiWatchfaceReader.typeFlags`).
fn face_flag_names(flags: u8) -> Vec<&'static str> {
    const NAMES: [(u8, &str); 7] = [
        (0x01, "current"),
        (0x02, "factory"),
        (0x08, "editable"),
        (0x10, "video"),
        (0x20, "photo"),
        (0x40, "trial"),
        (0x80, "kaleidoscope"),
    ];
    NAMES
        .iter()
        .filter(|(bit, _)| flags & bit != 0)
        .map(|(_, name)| *name)
        .collect()
}

/// One decoded watchface.
#[derive(Debug, PartialEq, Eq)]
struct Face {
    file_name: String,
    version: String,
    type_flags: u8,
    expanded_type: Option<u8>,
    flags: Vec<&'static str>,
}

/// Port of `HuaweiWatchfaceReader.installed`.
fn decode_watchfaces(payload: &[u8]) -> Vec<Face> {
    let mut faces = Vec::new();
    for container in tlv(payload).all(0x81) {
        let Ok(container) = huabridge_proto::tlv::Tlv::parse(container) else {
            continue;
        };
        for item in container.all(0x82) {
            let Ok(item) = huabridge_proto::tlv::Tlv::parse(item) else {
                continue;
            };
            let type_flags = item
                .first(0x05)
                .map(int)
                .and_then(|value| u8::try_from(value).ok())
                .unwrap_or(0);
            faces.push(Face {
                file_name: item.first(0x03).map(text).unwrap_or_default(),
                version: item.first(0x04).map(text).unwrap_or_default(),
                type_flags,
                expanded_type: item
                    .first(0x07)
                    .map(int)
                    .and_then(|value| u8::try_from(value).ok()),
                flags: face_flag_names(type_flags),
            });
        }
    }
    faces
}

/// Port of `HuaweiWatchfaceReader.names`.
fn decode_watchface_names(payload: &[u8]) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    for container in tlv(payload).all(0x82) {
        let Ok(container) = huabridge_proto::tlv::Tlv::parse(container) else {
            continue;
        };
        for item in container.all(0x83) {
            let Ok(item) = huabridge_proto::tlv::Tlv::parse(item) else {
                continue;
            };
            let Some(file) = item.first(0x04).map(text) else {
                continue;
            };
            names.insert(file, item.first(0x05).map(text).unwrap_or_default());
        }
    }
    names
}

/// App platform parameters from `2A/06`.
#[derive(Debug, PartialEq, Eq)]
struct AppParameters {
    kind: u8,
    os_api_level: u8,
    os_version: String,
    screen_shape: String,
    width: u16,
    height: u16,
    build_level: u8,
    build_type: String,
}

/// Port of `HuaweiAppReader.parameters`.
fn decode_app_parameters(payload: &[u8]) -> AppParameters {
    let outer = tlv(payload)
        .all(0x81)
        .next()
        .and_then(|value| huabridge_proto::tlv::Tlv::parse(value).ok())
        .expect("2A/06 has an 81 container");
    let item = outer
        .all(0x82)
        .next()
        .and_then(|value| huabridge_proto::tlv::Tlv::parse(value).ok())
        .expect("2A/06 has an 82 container");
    AppParameters {
        kind: item
            .first(0x03)
            .map(int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0),
        os_api_level: item
            .first(0x04)
            .map(int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0),
        os_version: item.first(0x05).map(text).unwrap_or_default(),
        screen_shape: item.first(0x06).map(text).unwrap_or_default(),
        width: item
            .first(0x07)
            .map(int)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or(0),
        height: item
            .first(0x08)
            .map(int)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or(0),
        build_level: item
            .first(0x09)
            .map(int)
            .and_then(|value| u8::try_from(value).ok())
            .unwrap_or(0),
        build_type: item.first(0x0a).map(text).unwrap_or_default(),
    }
}

/// One decoded installed application.
#[derive(Debug, Default, PartialEq, Eq)]
struct Application {
    package: Option<String>,
    version: Option<String>,
    size: Option<u32>,
    name: Option<String>,
    install_time: Option<u32>,
    version_code: Option<u32>,
    package_type: Option<u32>,
}

/// Port of `HuaweiAppReader.installed`.
fn decode_apps(payload: &[u8]) -> Vec<Application> {
    let mut apps = Vec::new();
    for container in tlv(payload).all(0x81) {
        let Ok(container) = huabridge_proto::tlv::Tlv::parse(container) else {
            continue;
        };
        for item in container.all(0x82) {
            let Ok(item) = huabridge_proto::tlv::Tlv::parse(item) else {
                continue;
            };
            apps.push(Application {
                package: item.first(0x03).map(text),
                version: item.first(0x04).map(text),
                size: item.first(0x05).map(int),
                name: item.first(0x06).map(text),
                install_time: item.first(0x07).map(int),
                version_code: item.first(0x09).map(int),
                package_type: item.first(0x0d).map(int),
            });
        }
    }
    apps
}

/// Music capabilities from `25/04`.
#[derive(Debug, PartialEq, Eq)]
struct MusicCapabilities {
    frame_count: u32,
    available_space: Option<u32>,
    format_bits: Option<Vec<u8>>,
    formats: Vec<String>,
    max_music_count: Option<u32>,
    current_music_count: Option<u32>,
}

/// Gadgetbridge `HuaweiMusicUtils.parseFormatBits`, reimplemented for the test decoder.
fn format_names(bits: &[u8]) -> Vec<String> {
    const TABLES: [&[&str]; 3] = [
        &["mp3", "wav", "aac", "sbc", "msbc", "hwa", "cvsd"],
        &["pcm", "ape", "m4a", "flac", "opus", "ogg", "butt"],
        &["amr", "imy"],
    ];
    let mut names = Vec::new();
    for (index, byte) in bits.iter().take(TABLES.len()).enumerate() {
        for (bit, name) in TABLES[index].iter().enumerate() {
            if byte & (1_u8 << bit) != 0 {
                names.push((*name).to_owned());
            }
        }
        if byte & 0x80 == 0 {
            break;
        }
    }
    names
}

/// Port of `HuaweiMusicReader.infoParams`.
fn decode_music_capabilities(payload: &[u8]) -> MusicCapabilities {
    let tlv = tlv(payload);
    let format_bits = tlv.first(0x03).map(<[u8]>::to_vec);
    let formats = format_bits
        .as_ref()
        .map(|bits| format_names(bits))
        .unwrap_or_default();
    MusicCapabilities {
        frame_count: tlv.first(0x01).map(int).unwrap_or(0),
        available_space: tlv.first(0x02).map(int),
        format_bits,
        formats,
        max_music_count: tlv.first(0x04).map(int),
        current_music_count: tlv.first(0x05).map(int),
    }
}

/// One decoded track.
#[derive(Debug, PartialEq, Eq)]
struct Track {
    index: u32,
    title: String,
    artist: String,
    file: String,
}

/// Port of `HuaweiMusicReader.list`.
fn decode_tracks(payload: &[u8]) -> Vec<Track> {
    let mut tracks = Vec::new();
    for container in tlv(payload).all(0x82) {
        let Ok(container) = huabridge_proto::tlv::Tlv::parse(container) else {
            continue;
        };
        for item in container.all(0x83) {
            let Ok(item) = huabridge_proto::tlv::Tlv::parse(item) else {
                continue;
            };
            tracks.push(Track {
                index: item.first(0x04).map(int).unwrap_or(0),
                title: item.first(0x05).map(text).unwrap_or_default(),
                artist: item.first(0x06).map(text).unwrap_or_default(),
                file: item.first(0x07).map(text).unwrap_or_default(),
            });
        }
    }
    tracks
}

/// One decoded playlist.
#[derive(Debug, PartialEq, Eq)]
struct Playlist {
    id: u32,
    name: String,
    frame_count: u32,
}

/// Port of `HuaweiMusicReader.playlists`.
fn decode_playlists(payload: &[u8]) -> Vec<Playlist> {
    let mut playlists = Vec::new();
    for container in tlv(payload).all(0x81) {
        let Ok(container) = huabridge_proto::tlv::Tlv::parse(container) else {
            continue;
        };
        for item in container.all(0x82) {
            let Ok(item) = huabridge_proto::tlv::Tlv::parse(item) else {
                continue;
            };
            playlists.push(Playlist {
                id: item.first(0x03).map(int).unwrap_or(0),
                name: item.first(0x04).map(text).unwrap_or_default(),
                frame_count: item.first(0x05).map(int).unwrap_or(0),
            });
        }
    }
    playlists
}

/// Port of `HuaweiContactsReader.read`: `01` is the capacity.
fn decode_contacts(payload: &[u8]) -> Option<u32> {
    tlv(payload).first(0x01).map(int)
}

// ---------------------------------------------------------------------------------------------
// Fixture cases

/// Reads an alarm from the fixture JSON.
fn expected_alarm(value: &serde_json::Value) -> Alarm {
    Alarm {
        index: u8::try_from(json_u64(value, &["index"])).expect("index"),
        enabled: json_bool(value, &["enabled"]),
        hour: u8::try_from(json_u64(value, &["hour"])).expect("hour"),
        minute: u8::try_from(json_u64(value, &["minute"])).expect("minute"),
        repeat: u8::try_from(json_u64(value, &["repeat"])).expect("repeat"),
        name: value
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
    }
}

/// Reads a smart alarm from the fixture JSON.
fn expected_smart_alarm(value: &serde_json::Value) -> SmartAlarm {
    SmartAlarm {
        enabled: json_bool(value, &["enabled"]),
        hour: u8::try_from(json_u64(value, &["hour"])).expect("hour"),
        minute: u8::try_from(json_u64(value, &["minute"])).expect("minute"),
        repeat: u8::try_from(json_u64(value, &["repeat"])).expect("repeat"),
        ahead_minutes: u8::try_from(json_u64(value, &["aheadMinutes"])).expect("aheadMinutes"),
    }
}

/// Reads an installed application from the fixture JSON.
fn expected_app(value: &serde_json::Value) -> Application {
    Application {
        package: value
            .get("package")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        version: value
            .get("version")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        size: value
            .get("size")
            .and_then(serde_json::Value::as_u64)
            .map(|size| u32::try_from(size).expect("size")),
        name: value
            .get("name")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        install_time: value
            .get("installTime")
            .and_then(serde_json::Value::as_u64)
            .map(|time| u32::try_from(time).expect("installTime")),
        version_code: value
            .get("versionCode")
            .and_then(serde_json::Value::as_u64)
            .map(|code| u32::try_from(code).expect("versionCode")),
        package_type: value
            .get("packageType")
            .and_then(serde_json::Value::as_u64)
            .map(|kind| u32::try_from(kind).expect("packageType")),
    }
}

/// Compares decoded parameters with the fixture's `parameters` object.
fn compare_app_parameters(
    actual: &AppParameters,
    expected: &serde_json::Value,
) -> Result<(), String> {
    check(
        u64::from(actual.kind) == json_u64(expected, &["type"]),
        "type",
    )?;
    check(
        u64::from(actual.os_api_level) == json_u64(expected, &["osApiLevel"]),
        "osApiLevel",
    )?;
    check(
        actual.os_version == json_text(expected, &["osVersion"]),
        "osVersion",
    )?;
    check(
        actual.screen_shape == json_text(expected, &["screenShape"]),
        "screenShape",
    )?;
    check(
        u64::from(actual.width) == json_u64(expected, &["width"]),
        "width",
    )?;
    check(
        u64::from(actual.height) == json_u64(expected, &["height"]),
        "height",
    )?;
    check(
        u64::from(actual.build_level) == json_u64(expected, &["buildLevel"]),
        "buildLevel",
    )?;
    check(
        actual.build_type == json_text(expected, &["buildType"]),
        "buildType",
    )
}

/// Reads a watchface from the fixture JSON.
fn expected_face(value: &serde_json::Value) -> Face {
    Face {
        file_name: json_text(value, &["fileName"]).to_owned(),
        version: json_text(value, &["version"]).to_owned(),
        type_flags: u8::try_from(json_u64(value, &["type"])).expect("type"),
        expanded_type: value
            .get("expandedType")
            .and_then(serde_json::Value::as_u64)
            .map(|value| u8::try_from(value).expect("expandedType")),
        flags: json_path(value, &["flags"])
            .as_array()
            .expect("flags")
            .iter()
            .map(|flag| flag.as_str().expect("flag").to_owned())
            .map(|flag| match flag.as_str() {
                "current" => "current",
                "factory" => "factory",
                "editable" => "editable",
                "video" => "video",
                "photo" => "photo",
                "trial" => "trial",
                "kaleidoscope" => "kaleidoscope",
                other => panic!("unknown flag {other}"),
            })
            .collect(),
    }
}

#[test]
fn alarm_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("data", "alarms");
    suite.assert_all(|case| match case.name.as_str() {
        "event-alarms" => {
            let alarms = decode_alarms(&canned(case, "8/3"));
            let expected = case.json_out("output").as_array().expect("array");
            check(alarms.len() == expected.len(), "alarm count")?;
            for (alarm, expected) in alarms.iter().zip(expected) {
                check(alarm == &expected_alarm(expected), "alarm fields")?;
            }
            Ok(())
        }
        "smart-alarm" => {
            let alarm = decode_smart_alarm(&canned(case, "8/4")).expect("smart alarm");
            check(
                alarm == expected_smart_alarm(case.json_out("output")),
                "smart alarm fields",
            )
        }
        "read-event-and-smart-alarms" => {
            let alarms = decode_alarms(&canned(case, "8/3"));
            let smart = decode_smart_alarm(&canned(case, "8/4")).expect("smart alarm");
            let expected = case.json_out("output");
            let expected_alarms = json_path(expected, &["eventAlarms"])
                .as_array()
                .expect("eventAlarms");
            check(alarms.len() == expected_alarms.len(), "alarm count")?;
            for (alarm, expected) in alarms.iter().zip(expected_alarms) {
                check(alarm == &expected_alarm(expected), "alarm fields")?;
            }
            check(
                smart == expected_smart_alarm(json_path(expected, &["smartAlarm"])),
                "smart alarm",
            )
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn watchface_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("data", "watchfaces");
    suite.assert_all(|case| match case.name.as_str() {
        "parameters" => {
            let parameters = decode_watchface_parameters(&canned(case, "39/1"));
            let expected = case.json_out("output");
            check(
                parameters
                    == WatchfaceParameters {
                        max_version: json_text(expected, &["maxVersion"]).to_owned(),
                        width: u16::try_from(json_u64(expected, &["width"])).expect("width"),
                        height: u16::try_from(json_u64(expected, &["height"])).expect("height"),
                        file_type: u8::try_from(json_u64(expected, &["fileType"]))
                            .expect("fileType"),
                        sort: u8::try_from(json_u64(expected, &["sort"])).expect("sort"),
                        other_versions: json_text(expected, &["otherVersions"]).to_owned(),
                    },
                "parameters",
            )
        }
        "installed-faces" => {
            let faces = decode_watchfaces(&canned(case, "39/2"));
            let expected = case.json_out("output").as_array().expect("array");
            check(faces.len() == expected.len(), "face count")?;
            for (face, expected) in faces.iter().zip(expected) {
                check(face == &expected_face(expected), "face fields")?;
            }
            Ok(())
        }
        "display-names" => {
            let names = decode_watchface_names(&canned(case, "39/6"));
            let expected = case.json_out("output").as_object().expect("object");
            check(names.len() == expected.len(), "name count")?;
            for (file, name) in expected {
                check(
                    names.get(file).map(String::as_str) == name.as_str(),
                    "display name",
                )?;
            }
            Ok(())
        }
        "read-parameters-faces-and-names" => {
            let parameters = decode_watchface_parameters(&canned(case, "39/1"));
            let faces = decode_watchfaces(&canned(case, "39/2"));
            let names = decode_watchface_names(&canned(case, "39/6"));
            let expected = case.json_out("output");
            let expected_parameters = json_path(expected, &["parameters"]);
            check(
                parameters
                    == WatchfaceParameters {
                        max_version: json_text(expected_parameters, &["maxVersion"]).to_owned(),
                        width: u16::try_from(json_u64(expected_parameters, &["width"]))
                            .expect("width"),
                        height: u16::try_from(json_u64(expected_parameters, &["height"]))
                            .expect("height"),
                        file_type: u8::try_from(json_u64(expected_parameters, &["fileType"]))
                            .expect("fileType"),
                        sort: u8::try_from(json_u64(expected_parameters, &["sort"])).expect("sort"),
                        other_versions: json_text(expected_parameters, &["otherVersions"])
                            .to_owned(),
                    },
                "parameters",
            )?;
            let expected_faces = json_path(expected, &["faces"]).as_array().expect("faces");
            check(faces.len() == expected_faces.len(), "face count")?;
            for (face, expected) in faces.iter().zip(expected_faces) {
                check(face == &expected_face(expected), "face fields")?;
            }
            let expected_names = json_path(expected, &["names"]).as_object().expect("names");
            check(names.len() == expected_names.len(), "name count")?;
            for (file, name) in expected_names {
                check(
                    names.get(file).map(String::as_str) == name.as_str(),
                    "display name",
                )?;
            }
            Ok(())
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn app_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("data", "apps");
    suite.assert_all(|case| match case.name.as_str() {
        "parameters" => {
            let parameters = decode_app_parameters(&canned(case, "42/6"));
            let expected = case.json_out("output");
            check(
                parameters.kind == u8::try_from(json_u64(expected, &["type"])).expect("type"),
                "type",
            )?;
            check(
                parameters.os_api_level
                    == u8::try_from(json_u64(expected, &["osApiLevel"])).expect("osApiLevel"),
                "osApiLevel",
            )?;
            check(
                parameters.os_version == json_text(expected, &["osVersion"]),
                "osVersion",
            )?;
            check(
                parameters.screen_shape == json_text(expected, &["screenShape"]),
                "screenShape",
            )?;
            check(
                parameters.width == u16::try_from(json_u64(expected, &["width"])).expect("width"),
                "width",
            )?;
            check(
                parameters.height
                    == u16::try_from(json_u64(expected, &["height"])).expect("height"),
                "height",
            )?;
            check(
                parameters.build_level
                    == u8::try_from(json_u64(expected, &["buildLevel"])).expect("buildLevel"),
                "buildLevel",
            )?;
            check(
                parameters.build_type == json_text(expected, &["buildType"]),
                "buildType",
            )
        }
        "installed-apps" => {
            let apps = decode_apps(&canned(case, "42/3"));
            let expected = case.json_out("output").as_array().expect("array");
            check(apps.len() == expected.len(), "app count")?;
            for (app, expected) in apps.iter().zip(expected) {
                check(app == &expected_app(expected), "app fields")?;
            }
            Ok(())
        }
        "read-parameters-and-apps" => {
            let parameters = decode_app_parameters(&canned(case, "42/6"));
            let apps = decode_apps(&canned(case, "42/3"));
            let expected = case.json_out("output");
            compare_app_parameters(&parameters, json_path(expected, &["parameters"]))?;
            let expected_apps = json_path(expected, &["apps"]).as_array().expect("apps");
            check(apps.len() == expected_apps.len(), "app count")?;
            for (app, expected) in apps.iter().zip(expected_apps) {
                check(app == &expected_app(expected), "app fields")?;
            }
            Ok(())
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

#[test]
fn music_fixture_case_decodes() {
    let suite = huabridge_test_fixtures::load("data", "music");
    suite.assert_all(|case| {
        let capabilities = decode_music_capabilities(&canned(case, "37/4"));
        let tracks = decode_tracks(&canned(case, "37/5"));
        let playlists = decode_playlists(&canned(case, "37/6"));
        let expected = case.json_out("output");
        check(
            u64::from(capabilities.frame_count) == json_u64(expected, &["frameCount"]),
            "frameCount",
        )?;
        let expected_capabilities = json_path(expected, &["capabilities"]);
        check(
            capabilities.available_space.map(u64::from)
                == Some(json_u64(expected_capabilities, &["availableSpace"])),
            "availableSpace",
        )?;
        check(
            capabilities.current_music_count.map(u64::from)
                == Some(json_u64(expected_capabilities, &["currentMusicCount"])),
            "currentMusicCount",
        )?;
        check(
            capabilities.max_music_count.map(u64::from)
                == Some(json_u64(expected_capabilities, &["maxMusicCount"])),
            "maxMusicCount",
        )?;
        let expected_formats: Vec<&str> = json_path(expected_capabilities, &["formats"])
            .as_array()
            .expect("formats")
            .iter()
            .map(|format| format.as_str().expect("format"))
            .collect();
        check(capabilities.formats == expected_formats, "format names")?;
        let expected_bits: Vec<u64> = json_path(expected_capabilities, &["formatBits"])
            .as_array()
            .expect("formatBits")
            .iter()
            .map(|bit| bit.as_u64().expect("bit"))
            .collect();
        check(
            capabilities
                .format_bits
                .as_ref()
                .map(|bits| bits.iter().map(|&bit| u64::from(bit)).collect::<Vec<_>>())
                .unwrap_or_default()
                == expected_bits,
            "formatBits",
        )?;
        let expected_tracks = json_path(expected, &["tracks"]).as_array().expect("tracks");
        check(tracks.len() == expected_tracks.len(), "track count")?;
        check(
            tracks[0].index
                == u32::try_from(json_u64(&expected_tracks[0], &["index"])).expect("index"),
            "track index",
        )?;
        check(
            tracks[0].title == json_text(&expected_tracks[0], &["title"]),
            "track title",
        )?;
        check(
            tracks[0].artist == json_text(&expected_tracks[0], &["artist"]),
            "track artist",
        )?;
        check(
            tracks[0].file == json_text(&expected_tracks[0], &["file"]),
            "track file",
        )?;
        let expected_playlists = json_path(expected, &["playlists"])
            .as_array()
            .expect("playlists");
        check(
            playlists.len() == expected_playlists.len(),
            "playlist count",
        )?;
        check(
            playlists[0].name == json_text(&expected_playlists[0], &["name"]),
            "playlist name",
        )?;
        check(
            playlists[0].id
                == u32::try_from(json_u64(&expected_playlists[0], &["id"])).expect("id"),
            "playlist id",
        )?;
        check(
            u64::from(playlists[0].frame_count)
                == json_u64(&expected_playlists[0], &["frameCount"]),
            "playlist frameCount",
        )
    });
}

#[test]
fn contacts_fixture_cases_decode() {
    let suite = huabridge_test_fixtures::load("data", "contacts");
    suite.assert_all(|case| match case.name.as_str() {
        "max-contact-capacity" => {
            let capacity = decode_contacts(&canned(case, "3/2")).expect("capacity");
            check(
                u64::from(capacity) == json_u64(case.json_out("output"), &["maxContacts"]),
                "maxContacts",
            )
        }
        "rejects-missing-command-capability" => {
            // The case proves the reader gate. The simulator's equivalent is that the observed
            // Fit 4 does not advertise `0x03`, so the responder leaves `03/02` unanswered.
            let dataset = dataset(41);
            check(
                !dataset.capabilities.supports_command(0x03, 0x02),
                "the observed Fit 4 has no contacts service",
            )
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

// ---------------------------------------------------------------------------------------------
// Responder

#[test]
fn responder_reports_no_alarms_and_no_smart_alarm() {
    let dataset = dataset(41);
    let mut responder = OtherResponder::new(dataset);
    let mut ctx: SimContext = context(true);

    let reply = handle_single(
        &mut responder,
        &request(
            0x08,
            0x03,
            huabridge_proto::tlv::Tlv::encode_empty_tags(&[0x01]),
        ),
        &mut ctx,
    );
    assert!(decode_alarms(&reply.payload).is_empty());
    assert_eq!(result_code(&reply), None);

    // `08/04` is not advertised by the observed watch, so the read fails per sub-read.
    let reply = handle_single(
        &mut responder,
        &request(
            0x08,
            0x04,
            huabridge_proto::tlv::Tlv::encode_empty_tags(&[0x01]),
        ),
        &mut ctx,
    );
    assert_eq!(result_code(&reply), Some(RESULT_NO_DATA));
}

#[test]
fn responder_lists_the_nineteen_watchfaces_and_their_names() {
    let dataset = dataset(41);
    let mut responder = OtherResponder::new(dataset);
    let mut ctx = context(true);

    let parameters = handle_single(
        &mut responder,
        &request(
            0x27,
            0x01,
            huabridge_proto::tlv::Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05]),
        ),
        &mut ctx,
    );
    let parameters = decode_watchface_parameters(&parameters.payload);
    assert_eq!(parameters.max_version, WATCHFACE_MAX_VERSION);
    assert_eq!(parameters.width, WATCHFACE_WIDTH);
    assert_eq!(parameters.height, 450);

    let installed = handle_single(
        &mut responder,
        &request(
            0x27,
            0x02,
            huabridge_proto::tlv::Tlv::encode(&[
                huabridge_proto::tlv::TlvField::new(0x01, Vec::new()),
                huabridge_proto::tlv::TlvField::new(0x06, vec![0x03]),
            ]),
        ),
        &mut ctx,
    );
    let faces = decode_watchfaces(&installed.payload);
    assert_eq!(faces.len(), WATCHFACE_COUNT);
    assert_eq!(faces, decoded_faces());
    assert_eq!(faces[0].flags, vec!["current", "factory", "editable"]);
    assert_eq!(faces[2].flags, vec!["factory", "photo"]);

    // The names request asks for every file; the reply maps each to its display name.
    let expected = watchfaces();
    let mut entries = Vec::new();
    for face in &expected {
        entries.extend_from_slice(&huabridge_proto::tlv::Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(
                0x83,
                huabridge_proto::tlv::Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                    0x04,
                    face.file_name.as_bytes().to_vec(),
                )]),
            ),
        ]));
    }
    let names_request = huabridge_proto::tlv::Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, vec![0x01]),
        huabridge_proto::tlv::TlvField::new(0x82, entries),
    ]);
    let names = handle_single(
        &mut responder,
        &request(0x27, 0x06, names_request),
        &mut ctx,
    );
    let names = decode_watchface_names(&names.payload);
    assert_eq!(names.len(), WATCHFACE_COUNT);
    for face in &expected {
        assert_eq!(
            names.get(&face.file_name).map(String::as_str),
            Some(face.display_name.as_str())
        );
    }

    // A subset answers only the requested names.
    let subset_request = huabridge_proto::tlv::Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, vec![0x01]),
        huabridge_proto::tlv::TlvField::new(
            0x82,
            huabridge_proto::tlv::Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                0x83,
                huabridge_proto::tlv::Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                    0x04,
                    b"face019.hwt".to_vec(),
                )]),
            )]),
        ),
    ]);
    let names = handle_single(
        &mut responder,
        &request(0x27, 0x06, subset_request),
        &mut ctx,
    );
    let names = decode_watchface_names(&names.payload);
    assert_eq!(names.len(), 1);
    assert_eq!(
        names.get("face019.hwt").map(String::as_str),
        Some("Synthetic Face 19")
    );
}

#[test]
fn responder_activates_and_deletes_faces_through_27_03() {
    let mut faces = watchfaces();
    // Turn the second face into a user face (editable, no factory bit) so it can be deleted.
    faces[1].type_flags = 0x08;
    let mut responder = OtherResponder::new(dataset(41)).with_watchfaces(faces);
    let mut ctx = context(true);

    let operation = |operation: u8| {
        huabridge_proto::tlv::Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, b"face002".to_vec()),
            huabridge_proto::tlv::TlvField::new(0x02, b"1.0".to_vec()),
            huabridge_proto::tlv::TlvField::new(0x03, vec![operation]),
        ])
    };
    let installed = || {
        huabridge_proto::tlv::Tlv::encode(&[
            huabridge_proto::tlv::TlvField::new(0x01, Vec::new()),
            huabridge_proto::tlv::TlvField::new(0x06, vec![0x03]),
        ])
    };

    // Activate face002: it becomes current and the old face001 loses the bit.
    let activated = handle_single(
        &mut responder,
        &request(0x27, 0x03, operation(WATCHFACE_OPERATION_ACTIVE as u8)),
        &mut ctx,
    );
    assert_eq!(result_code(&activated), Some(100_000));
    let reply = handle_single(&mut responder, &request(0x27, 0x02, installed()), &mut ctx);
    let list = decode_watchfaces(&reply.payload);
    assert_eq!(list.len(), WATCHFACE_COUNT);
    assert!(list[1].flags.contains(&"current"));
    assert!(!list[0].flags.contains(&"current"));

    // A factory face is never deleted by the virtual watch.
    let refused = handle_single(
        &mut responder,
        &request(
            0x27,
            0x03,
            huabridge_proto::tlv::Tlv::encode(&[
                huabridge_proto::tlv::TlvField::new(0x01, b"face001".to_vec()),
                huabridge_proto::tlv::TlvField::new(0x02, b"1.0".to_vec()),
                huabridge_proto::tlv::TlvField::new(0x03, vec![WATCHFACE_OPERATION_DELETE as u8]),
            ]),
        ),
        &mut ctx,
    );
    assert_eq!(result_code(&refused), Some(RESULT_NO_DATA));

    // The user face deletes, and the next 27/02 and 27/06 no longer know it.
    let deleted = handle_single(
        &mut responder,
        &request(0x27, 0x03, operation(WATCHFACE_OPERATION_DELETE as u8)),
        &mut ctx,
    );
    assert_eq!(result_code(&deleted), Some(100_000));
    let reply = handle_single(&mut responder, &request(0x27, 0x02, installed()), &mut ctx);
    let list = decode_watchfaces(&reply.payload);
    assert_eq!(list.len(), WATCHFACE_COUNT - 1);
    assert!(list.iter().all(|face| face.file_name != "face002.hwt"));

    let names_request = huabridge_proto::tlv::Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, vec![0x01]),
        huabridge_proto::tlv::TlvField::new(
            0x82,
            huabridge_proto::tlv::Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                0x83,
                huabridge_proto::tlv::Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                    0x04,
                    b"face002.hwt".to_vec(),
                )]),
            )]),
        ),
    ]);
    let names = handle_single(
        &mut responder,
        &request(0x27, 0x06, names_request),
        &mut ctx,
    );
    let names = decode_watchface_names(&names.payload);
    assert!(names.is_empty(), "a deleted face has no name");
}

#[test]
fn responder_refuses_activating_an_unknown_face() {
    let mut responder = OtherResponder::new(dataset(41));
    let mut ctx = context(true);
    let unknown = huabridge_proto::tlv::Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, b"no-such-face".to_vec()),
        huabridge_proto::tlv::TlvField::new(0x02, b"1.0".to_vec()),
        huabridge_proto::tlv::TlvField::new(0x03, vec![WATCHFACE_OPERATION_ACTIVE as u8]),
    ]);
    let reply = handle_single(&mut responder, &request(0x27, 0x03, unknown), &mut ctx);
    assert_eq!(result_code(&reply), Some(RESULT_NO_DATA));

    // The list is unchanged.
    let installed = huabridge_proto::tlv::Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x01, Vec::new()),
        huabridge_proto::tlv::TlvField::new(0x06, vec![0x03]),
    ]);
    let reply = handle_single(&mut responder, &request(0x27, 0x02, installed), &mut ctx);
    let list = decode_watchfaces(&reply.payload);
    assert_eq!(list.len(), WATCHFACE_COUNT);
    assert_eq!(
        list.iter()
            .filter(|face| face.flags.contains(&"current"))
            .count(),
        1
    );
}

/// The faces as the decoder represents them, for comparison with the generated list.
fn decoded_faces() -> Vec<Face> {
    watchfaces()
        .into_iter()
        .map(|face: Watchface| Face {
            file_name: face.file_name,
            version: face.version,
            type_flags: face.type_flags,
            expanded_type: Some(face.expanded_type),
            flags: face_flag_names(face.type_flags),
        })
        .collect()
}

#[test]
fn responder_lists_the_platform_and_the_two_apps() {
    let dataset = dataset(41);
    let mut responder = OtherResponder::new(dataset.clone());
    let mut ctx = context(true);

    let parameters = handle_single(
        &mut responder,
        &request(
            0x2a,
            0x06,
            huabridge_proto::tlv::Tlv::encode_empty_tags(&[0x81]),
        ),
        &mut ctx,
    );
    let parameters = decode_app_parameters(&parameters.payload);
    assert_eq!(parameters.kind, APP_PLATFORM_TYPE);
    assert_eq!(parameters.screen_shape, APP_SCREEN_SHAPE);
    assert_eq!(parameters.width, APP_WIDTH);

    let apps = handle_single(
        &mut responder,
        &request(
            0x2a,
            0x03,
            huabridge_proto::tlv::Tlv::encode_empty_tags(&[0x81]),
        ),
        &mut ctx,
    );
    let apps = decode_apps(&apps.payload);
    assert_eq!(apps.len(), APP_COUNT);
    let expected: Vec<App> = App::observed(&dataset);
    assert_eq!(
        apps[0].package.as_deref(),
        Some(expected[0].package.as_str())
    );
    assert_eq!(apps[0].size, Some(expected[0].size));
    assert_eq!(apps[0].install_time, Some(expected[0].install_time));
    assert_eq!(
        apps[1].package.as_deref(),
        Some(expected[1].package.as_str())
    );
    assert_eq!(
        apps[1].version_code,
        Some(u32::from(expected[1].version_code))
    );
}

#[test]
fn responder_reports_no_music_and_one_empty_playlist() {
    let dataset = dataset(41);
    let mut responder = OtherResponder::new(dataset);
    let mut ctx = context(true);

    let capabilities = handle_single(
        &mut responder,
        &request(
            0x25,
            0x04,
            huabridge_proto::tlv::Tlv::encode_empty_tags(&[0x01, 0x02, 0x03]),
        ),
        &mut ctx,
    );
    let capabilities = decode_music_capabilities(&capabilities.payload);
    assert_eq!(capabilities.frame_count, u32::from(MUSIC_FRAME_COUNT));
    assert_eq!(capabilities.current_music_count, Some(0));
    assert_eq!(
        capabilities.max_music_count,
        Some(u32::from(MUSIC_MAX_COUNT))
    );
    assert_eq!(capabilities.formats, vec!["mp3", "wav", "aac", "sbc"]);

    let tracks = handle_single(
        &mut responder,
        &request(
            0x25,
            0x05,
            huabridge_proto::tlv::Tlv::encode(&[
                huabridge_proto::tlv::TlvField::new(0x01, 0_u16.to_be_bytes()),
                huabridge_proto::tlv::TlvField::new(0x04, 65_535_u16.to_be_bytes()),
            ]),
        ),
        &mut ctx,
    );
    assert!(decode_tracks(&tracks.payload).is_empty());

    let playlists = handle_single(
        &mut responder,
        &request(
            0x25,
            0x06,
            huabridge_proto::tlv::Tlv::encode_empty_tags(&[0x01]),
        ),
        &mut ctx,
    );
    let playlists = decode_playlists(&playlists.payload);
    assert_eq!(playlists.len(), 1);
    assert_eq!(playlists[0].id, u32::from(PLAYLIST_ID));
    assert_eq!(playlists[0].name, PLAYLIST_NAME);
    assert_eq!(playlists[0].frame_count, u32::from(MUSIC_FRAME_COUNT));
}

#[test]
fn contacts_are_left_unanswered_when_the_service_is_absent() {
    let dataset = dataset(41);
    assert!(!dataset.capabilities.supports_service(0x03));
    let mut responder = OtherResponder::new(dataset.clone());
    let mut ctx = context(true);
    assert!(
        responder
            .handle(&request(0x03, 0x02, Vec::new()), &mut ctx)
            .is_none(),
        "03/02 is not ours on a watch without the contacts service"
    );

    // A dataset whose capability map does advertise 0x03 answers the capacity.
    let mut extended = (*dataset).clone();
    extended.capabilities.services.insert(0x03);
    extended
        .capabilities
        .commands
        .insert(0x03, [0x01, 0x02, 0x03, 0x04].into_iter().collect());
    let mut responder = OtherResponder::new(std::sync::Arc::new(extended));
    let reply = handle_single(
        &mut responder,
        &request(
            0x03,
            0x02,
            huabridge_proto::tlv::Tlv::encode(&[
                huabridge_proto::tlv::TlvField::new(0x01, Vec::new()),
                huabridge_proto::tlv::TlvField::new(0x02, Vec::new()),
            ]),
        ),
        &mut ctx,
    );
    assert_eq!(
        decode_contacts(&reply.payload),
        Some(u32::from(MAX_CONTACTS))
    );
}

#[test]
fn account_pushes_follow_the_documented_order() {
    let pushes = account_pushes();
    assert_eq!(pushes.len(), 2);
    assert_eq!((pushes[0].service, pushes[0].command), (0x37, 0x04));
    assert_eq!((pushes[1].service, pushes[1].command), (0x0f, 0x04));
    let dataset = dataset(41);
    let responder = OtherResponder::new(dataset);
    assert_eq!(responder.account_pushes(), pushes);
}
