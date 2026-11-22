#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Lane S3: deterministic fixture export.
//!
//! `export::documents` must produce the same bytes for the same seed and clock, one Phase 0b suite
//! per area, and `export::write` must put them on disk with the `fixtures/sim` names. The suites
//! carry the dataset ground truth plus the decrypted traffic the engine served.

use std::path::PathBuf;
use std::process::Command;

use huawei_sim::dataset::SimDataset;
use huawei_sim::engine::{DEFAULT_NOW_EPOCH, SimConfig};
use huawei_sim::export;

fn temp_directory(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("huawei-sim-export-{}-{name}", std::process::id()))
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
        assert_eq!(suite["generatedBy"], "huawei-sim-helper export");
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
    let output = Command::new(env!("CARGO_BIN_EXE_huawei-sim-helper"))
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
        .expect("run huawei-sim-helper export");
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
