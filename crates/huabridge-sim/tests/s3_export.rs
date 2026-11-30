#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! Deterministic fixture export.
//!
//! `export::documents` must produce the same bytes for the same seed and clock, one fixture suite
//! per area, and `export::write` must put them on disk with the `fixtures/sim` names. The suites
//! carry the dataset ground truth plus the decrypted traffic the engine served.

use std::path::PathBuf;
use std::process::Command;

use huabridge_sim::areas::other::WATCHFACE_COUNT;
use huabridge_sim::dataset::SimDataset;
use huabridge_sim::engine::{DEFAULT_NOW_EPOCH, SimConfig};
use huabridge_sim::export;

fn temp_directory(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "huabridge-sim-export-{}-{name}",
        std::process::id()
    ))
}

#[test]
fn export_is_deterministic_for_a_fixed_seed() {
    let config = SimConfig::default();
    let first = export::documents(&config).expect("first export");
    let second = export::documents(&config).expect("second export");
    assert_eq!(
        first, second,
        "same seed and clock must produce the same files"
    );

    let names: Vec<&str> = first.iter().map(|file| file.name.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "capabilities.json",
            "device.json",
            "activity.json",
            "sleep.json",
            "workouts.json",
            "alarms.json",
            "watchfaces.json",
            "apps.json",
            "music.json",
            "contacts.json",
            "files.json",
            "p2p.json",
        ]
    );

    for file in &first {
        let suite: serde_json::Value = serde_json::from_str(&file.json).expect("suite is JSON");
        assert_eq!(suite["schema"], 1);
        assert_eq!(suite["generatedBy"], "huabridge-sim-helper export");
        let expected_suite = format!("sim.{}", file.name.trim_end_matches(".json"));
        assert_eq!(suite["suite"], expected_suite);
        let cases = suite["cases"].as_array().expect("cases array");
        assert_eq!(cases.len(), file.cases);
        assert!(cases.len() >= 2, "{} has only the dataset case", file.name);
        for case in cases {
            assert!(case["name"].as_str().is_some_and(|name| !name.is_empty()));
            assert!(case["source"].as_str().is_some_and(|name| !name.is_empty()));
        }
    }

    let other = export::documents(&config.clone().with_seed(99)).expect("other seed");
    assert_ne!(
        first, other,
        "a different seed must change the dataset cases"
    );

    let now = chrono::DateTime::from_timestamp(DEFAULT_NOW_EPOCH + 86_400, 0).expect("clock");
    let later = export::documents(&config.with_now(now)).expect("other clock");
    assert_ne!(
        first, later,
        "a different clock must change the dataset cases"
    );
}

#[test]
fn exported_ground_truth_matches_the_dataset() {
    let config = SimConfig::default();
    let files = export::documents(&config).expect("export");
    let activity = files
        .iter()
        .find(|file| file.name == "activity.json")
        .expect("activity suite");
    let suite: serde_json::Value = serde_json::from_str(&activity.json).expect("suite JSON");
    let truth = &suite["cases"][0]["expected"];
    let dataset = SimDataset::generate(config.seed, config.now);
    assert_eq!(
        truth["records"].as_array().expect("records").len(),
        dataset.activity.records.len()
    );
    assert_eq!(truth["totals"]["steps"], dataset.activity.totals.steps);

    let device = files
        .iter()
        .find(|file| file.name == "device.json")
        .expect("device suite");
    let suite: serde_json::Value = serde_json::from_str(&device.json).expect("suite JSON");
    assert_eq!(
        suite["cases"][0]["expected"]["deviceName"],
        dataset.device.device_name
    );

    // The decrypted request/response payloads are hex and decode.
    let capabilities = files
        .iter()
        .find(|file| file.name == "capabilities.json")
        .expect("capabilities suite");
    let suite: serde_json::Value = serde_json::from_str(&capabilities.json).expect("suite JSON");
    let case = suite["cases"]
        .as_array()
        .expect("cases")
        .iter()
        .find(|case| case["name"] == "supported-services")
        .expect("supported services case");
    let request = case["input"]["payloadHex"].as_str().expect("payload hex");
    assert!(hex::decode(request).is_ok());
    let replies = case["expected"]["payloadsHex"]
        .as_array()
        .expect("payloads");
    assert_eq!(replies.len(), 1);
    assert!(hex::decode(replies[0].as_str().expect("payload")).is_ok());
}

#[test]
fn exported_request_shapes_match_the_client() {
    use huabridge_proto::tlv::Tlv;

    let config = SimConfig::default();
    let files = export::documents(&config).expect("export");
    let suite = |name: &str| -> serde_json::Value {
        let file = files
            .iter()
            .find(|file| file.name == name)
            .unwrap_or_else(|| panic!("{name} suite"));
        serde_json::from_str(&file.json).expect("suite JSON")
    };
    let case = |suite: &serde_json::Value, name: &str| -> serde_json::Value {
        suite["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .find(|case| case["name"] == name)
            .unwrap_or_else(|| panic!("{name} case"))
            .clone()
    };
    let request = |case: &serde_json::Value| -> Vec<u8> {
        hex::decode(case["input"]["payloadHex"].as_str().expect("payload hex"))
            .expect("request hex")
    };

    // 01/03: every service in one 0x81, exactly like DeviceConfig.SupportedCommands.Request.
    let capabilities = suite("capabilities.json");
    let commands = request(&case(&capabilities, "supported-commands"));
    let outer = Tlv::parse(&commands).expect("01/03 TLV");
    assert_eq!(outer.all(0x81).count(), 1, "one 0x81 container");
    let container = Tlv::parse(outer.first(0x81).expect("0x81")).expect("container TLV");
    let services: Vec<u8> = container
        .fields()
        .iter()
        .filter(|field| field.tag == 0x02)
        .map(|field| field.value[0])
        .collect();
    assert_eq!(services.first(), Some(&0x01));
    assert!(
        services.len() > 20,
        "every advertised service is asked about"
    );
    assert_eq!(
        container
            .fields()
            .iter()
            .filter(|field| field.tag == 0x03)
            .count(),
        services.len()
    );

    // 2A/06 and 2A/03 ask with empty 0x81 only (App.AppInfoParams / App.AppNames).
    let apps = suite("apps.json");
    assert_eq!(
        request(&case(&apps, "app-parameters")),
        Tlv::encode_empty_tags(&[0x81])
    );
    assert_eq!(
        request(&case(&apps, "installed-apps")),
        Tlv::encode_empty_tags(&[0x81])
    );

    // 27/01 asks 01..05, 0e, 0f; 27/02 asks 01 and 06 = 3; 27/06 asks 01 = 1 and one 83/04 per
    // face, in one 82 container.
    let watchfaces = suite("watchfaces.json");
    assert_eq!(
        request(&case(&watchfaces, "watchface-parameters")),
        Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x0e, 0x0f])
    );
    let installed = request(&case(&watchfaces, "installed-watchfaces"));
    let installed_tlv = Tlv::parse(&installed).expect("27/02 TLV");
    assert_eq!(installed_tlv.first(0x01), Some([].as_slice()));
    assert_eq!(installed_tlv.first(0x06), Some([3].as_slice()));
    let names = request(&case(&watchfaces, "watchface-names"));
    let names_tlv = Tlv::parse(&names).expect("27/06 TLV");
    assert_eq!(names_tlv.first(0x01), Some([1].as_slice()));
    let containers: Vec<&[u8]> = names_tlv.all(0x82).collect();
    assert_eq!(containers.len(), 1);
    let entries = Tlv::parse(containers[0]).expect("0x82");
    assert_eq!(
        entries.all(0x83).count(),
        WATCHFACE_COUNT,
        "one entry per installed face"
    );
    for entry in entries.all(0x83) {
        let entry = Tlv::parse(entry).expect("0x83");
        assert!(
            entry
                .first(0x04)
                .and_then(|name| std::str::from_utf8(name).ok())
                .is_some_and(|name| name.ends_with(".hwt"))
        );
    }

    // 25/04 asks 01, 02, 03; 25/05 asks frame 0 and end index 0xffff (MusicControl.MusicList).
    let music = suite("music.json");
    assert_eq!(
        request(&case(&music, "music-parameters")),
        Tlv::encode_empty_tags(&[0x01, 0x02, 0x03])
    );
    let tracks = request(&case(&music, "music-tracks"));
    let tracks_tlv = Tlv::parse(&tracks).expect("25/05 TLV");
    assert_eq!(tracks_tlv.first(0x01), Some([0, 0].as_slice()));
    assert_eq!(tracks_tlv.first(0x04), Some([0xff, 0xff].as_slice()));
    assert_eq!(tracks_tlv.len(), 2);

    // 2C/03 asks the file id plus empty 02..05; 2C/04 asks the 1022-byte block from 2C/03.
    let files_suite = suite("files.json");
    let info = request(&case(&files_suite, "file-info"));
    let info_tlv = Tlv::parse(&info).expect("2C/03 TLV");
    assert_eq!(info_tlv.first(0x01), Some([1].as_slice()));
    for tag in [0x02, 0x03, 0x04, 0x05] {
        assert_eq!(
            info_tlv.first(tag),
            Some([].as_slice()),
            "empty tag {tag:02x}"
        );
    }
    let block = request(&case(&files_suite, "file-block-000"));
    let block_tlv = Tlv::parse(&block).expect("2C/04 TLV");
    assert_eq!(block_tlv.first(0x03), Some([0, 0, 0x03, 0xfe].as_slice()));
    assert_eq!(
        block_tlv.first(0x04),
        Some([0, 0x0a, 0xae, 0x6d].as_slice())
    );

    // P2P: the sequence is a two-byte short (docs/data/p2p.md).
    let p2p = suite("p2p.json");
    let ping = request(&case(&p2p, "p2p-ping"));
    let ping_tlv = Tlv::parse(&ping).expect("ping TLV");
    assert_eq!(ping_tlv.first(0x02), Some([0, 1].as_slice()));
    let dictionary = request(&case(&p2p, "p2p-dictionary-request"));
    let dictionary_tlv = Tlv::parse(&dictionary).expect("dictionary TLV");
    assert_eq!(dictionary_tlv.first(0x01), Some([2].as_slice()));
    assert_eq!(dictionary_tlv.first(0x02), Some([0, 2].as_slice()));
    assert!(dictionary_tlv.first(0x05).is_some(), "source fingerprint");
    assert!(
        dictionary_tlv.first(0x06).is_some(),
        "destination fingerprint"
    );
    assert!(dictionary_tlv.first(0x07).is_some(), "dictionary data body");
}

/// Reassembles the `2C/05` or `0A/05` pushes of every exported block under `prefix`.
fn reassemble(suite: &serde_json::Value, prefix: &str, service: u8, header: usize) -> Vec<u8> {
    let mut data = Vec::new();
    for case in suite["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().unwrap_or_default();
        if !name.starts_with(prefix) || !name.contains("-block-") {
            continue;
        }
        let services = case["expected"]["services"].as_array().expect("services");
        let commands = case["expected"]["commands"].as_array().expect("commands");
        let payloads = case["expected"]["payloadsHex"]
            .as_array()
            .expect("payloads");
        for (index, payload) in payloads.iter().enumerate() {
            if services[index].as_u64() != Some(u64::from(service))
                || commands[index].as_u64() != Some(5)
            {
                continue;
            }
            let payload = hex::decode(payload.as_str().expect("payload")).expect("reply hex");
            assert!(payload.len() >= header);
            data.extend_from_slice(&payload[header..]);
        }
    }
    data
}

#[test]
fn files_suite_carries_every_block_and_the_whole_file_hash() {
    let config = SimConfig::default();
    let files = export::documents(&config).expect("export");
    let file = files
        .iter()
        .find(|file| file.name == "files.json")
        .expect("files suite");
    let suite: serde_json::Value = serde_json::from_str(&file.json).expect("suite JSON");
    let dataset = SimDataset::generate(config.seed, config.now);
    let truth = &suite["cases"][0]["expected"];

    let expected = |name: &str| -> &serde_json::Value {
        truth["files"]
            .as_array()
            .expect("files")
            .iter()
            .find(|entry| entry["name"] == name)
            .unwrap_or_else(|| panic!("{name} truth"))
    };
    let sequence = huabridge_sim::generate::files::sequence_data(&dataset);
    let stress = huabridge_sim::generate::files::stress(&dataset);
    let sleep_state = huabridge_sim::generate::files::sleep_state(&dataset);
    let sleep_data = huabridge_sim::generate::files::sleep_data(&dataset);

    for (prefix, service, header, name, bytes) in [
        (
            "file-",
            0x2c_u8,
            6_usize,
            "sequence_data",
            sequence.as_slice(),
        ),
        ("stress-", 0x2c, 6, "rrisqi_data.bin", stress.as_slice()),
    ] {
        let data = reassemble(&suite, prefix, service, header);
        assert_eq!(
            &data, bytes,
            "{name} must reassemble from every exported block"
        );
        assert_eq!(
            truth_hash(&data),
            expected(name)["sha256"].as_str().expect("sha256")
        );
        assert_eq!(
            data.len(),
            usize::try_from(expected(name)["length"].as_u64().expect("length")).expect("length")
        );
    }

    for (prefix, service, header, name, bytes) in [
        (
            "legacy-sleep-state-",
            0x0a_u8,
            1_usize,
            "sleep_state.bin",
            sleep_state.as_slice(),
        ),
        (
            "legacy-sleep-data-",
            0x0a,
            1,
            "sleep_data.bin",
            sleep_data.as_slice(),
        ),
    ] {
        let data = reassemble(&suite, prefix, service, header);
        assert_eq!(
            &data, bytes,
            "{name} must reassemble from every exported block"
        );
        assert_eq!(
            truth_hash(&data),
            expected(name)["sha256"].as_str().expect("sha256")
        );
        assert_eq!(
            data.len(),
            usize::try_from(expected(name)["length"].as_u64().expect("length")).expect("length")
        );
    }

    // GPS and PDR for at least two workouts, every block, with the truth hash and point counts.
    let tracks = truth["tracks"].as_array().expect("tracks");
    let with_tracks: Vec<&serde_json::Value> = tracks
        .iter()
        .filter(|track| track["gpsPointsInFile"].as_u64().unwrap_or(0) > 0)
        .collect();
    assert!(with_tracks.len() >= 2, "GPS coverage needs two workouts");
    let longest = tracks
        .iter()
        .max_by_key(|track| track["gpsLength"].as_u64().unwrap_or(0))
        .expect("longest track");
    let selected = [with_tracks[0], longest];
    for track in selected {
        let number = track["workoutNumber"].as_u64().expect("number");
        let workout = dataset
            .workout(u16::try_from(number).expect("workout number"))
            .expect("workout");
        let gps = huabridge_sim::generate::files::gps(workout);
        let pdr = huabridge_sim::generate::files::pdr(workout);
        let gps_data = reassemble(&suite, &format!("gps-{number}-"), 0x2c, 6);
        assert_eq!(gps_data, gps, "GPS {number} reassembles");
        assert_eq!(
            truth_hash(&gps_data).as_str(),
            track["gpsSha256"].as_str().expect("gps hash"),
            "GPS {number} hash"
        );
        assert_eq!(Some(gps_data.len() as u64), track["gpsLength"].as_u64());
        let pdr_data = reassemble(&suite, &format!("pdr-{number}-"), 0x2c, 6);
        assert_eq!(pdr_data, pdr, "PDR {number} reassembles");
        assert_eq!(
            truth_hash(&pdr_data).as_str(),
            track["pdrSha256"].as_str().expect("pdr hash"),
            "PDR {number} hash"
        );
        assert_eq!(Some(pdr_data.len() as u64), track["pdrLength"].as_u64());
    }

    // Every file's block count follows from its length and the block size in 2C/03 (1022) or
    // 0A/02 (256).
    let blocks = |prefix: &str| -> usize {
        suite["cases"]
            .as_array()
            .expect("cases")
            .iter()
            .filter(|case| {
                let name = case["name"].as_str().unwrap_or_default();
                name.starts_with(prefix) && name.contains("-block-")
            })
            .count()
    };
    assert_eq!(blocks("file-"), sequence.len().div_ceil(1022));
    assert_eq!(blocks("stress-"), stress.len().div_ceil(1022));
    assert_eq!(
        blocks("legacy-sleep-state-"),
        sleep_state.len().div_ceil(256)
    );
    assert_eq!(blocks("legacy-sleep-data-"), sleep_data.len().div_ceil(256));
    for track in selected {
        let number = track["workoutNumber"].as_u64().expect("number");
        let gps_length = track["gpsLength"].as_u64().unwrap_or(0);
        let pdr_length = track["pdrLength"].as_u64().unwrap_or(0);
        assert_eq!(
            blocks(&format!("gps-{number}-")),
            (gps_length as usize).div_ceil(1022)
        );
        if pdr_length > 0 {
            assert_eq!(
                blocks(&format!("pdr-{number}-")),
                (pdr_length as usize).div_ceil(1022)
            );
        }
    }
}

fn truth_hash(bytes: &[u8]) -> String {
    use huabridge_proto::crypto::primitives::sha256;
    hex::encode(sha256(bytes))
}

#[test]
fn committed_fixtures_match_a_fresh_export() {
    let config = SimConfig::default();
    let files = export::documents(&config).expect("export");
    let directory = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/sim"));
    for file in &files {
        let path = directory.join(&file.name);
        let on_disk = std::fs::read_to_string(&path).unwrap_or_else(|error| {
            panic!(
                "read {}: {error}; regenerate with `huabridge-sim-helper export --out fixtures/sim`",
                path.display()
            )
        });
        assert_eq!(
            on_disk, file.json,
            "{} is stale; regenerate with `huabridge-sim-helper export --out fixtures/sim`",
            file.name
        );
    }
}

#[test]
fn write_creates_one_file_per_area() {
    let directory = temp_directory("write");
    let _ = std::fs::remove_dir_all(&directory);
    let report = export::write(&SimConfig::default(), &directory).expect("write export");
    assert_eq!(report.files.len(), 12);
    assert!(report.cases >= 12 * 2);
    for name in &report.files {
        let path = directory.join(name);
        assert!(path.is_file(), "missing {}", path.display());
    }
    let sleep = std::fs::read_to_string(directory.join("sleep.json")).expect("sleep suite");
    let suite: serde_json::Value = serde_json::from_str(&sleep).expect("suite JSON");
    assert_eq!(suite["suite"], "sim.sleep");
    std::fs::remove_dir_all(&directory).expect("clean up export directory");
}

#[test]
fn the_helper_binary_exports_a_directory() {
    let directory = temp_directory("cli");
    let _ = std::fs::remove_dir_all(&directory);
    let output = Command::new(env!("CARGO_BIN_EXE_huabridge-sim-helper"))
        .args([
            "export",
            "--out",
            directory.to_str().expect("utf-8 temp path"),
            "--seed",
            "3",
            "--now",
            "1700000000",
        ])
        .output()
        .expect("run huabridge-sim-helper export");
    assert!(
        output.status.success(),
        "export failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(directory.join("capabilities.json").is_file());
    assert!(directory.join("files.json").is_file());
    assert!(directory.join("p2p.json").is_file());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("12 files"), "stderr: {stderr}");
    std::fs::remove_dir_all(&directory).expect("clean up export directory");
}
