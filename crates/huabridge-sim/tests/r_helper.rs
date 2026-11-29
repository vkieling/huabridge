#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! `huabridge-sim-helper --sim-files`.
//!
//! The flag loads one synthetic run, prints exactly one privacy line, and starts the NDJSON helper;
//! a fixtures directory is refused before the helper speaks. Nothing here touches a watch.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use chrono::{DateTime, Utc};
use huabridge_sim::dataset::SimDataset;
use huabridge_sim::generate::files as generate;
use huabridge_sim::replay::PRIVACY_NOTICE;

const BINARY: &str = env!("CARGO_BIN_EXE_huabridge-sim-helper");

fn temp_directory(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "huabridge-sim-replay-helper-{}-{name}",
        std::process::id()
    ))
}

/// Writes a one-file run under `<temp>/<name>`.
fn write_run(name: &str) -> PathBuf {
    let now = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).expect("clock");
    let dataset = SimDataset::generate(7, now);
    let directory = temp_directory(name);
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(directory.join("raw")).expect("create raw directory");
    std::fs::write(
        directory.join("raw").join("sleep_data.bin"),
        generate::sleep_data(&dataset),
    )
    .expect("write raw file");
    let meta = serde_json::json!({
        "device": "SIM Replay Device",
        "intent": "reconnect",
        "since": "2023-11-13T22:13:20Z",
        "until": "2023-11-14T22:13:20Z",
        "connectionsPerArea": true,
    });
    std::fs::write(
        directory.join("meta.json"),
        serde_json::to_vec_pretty(&meta).expect("meta JSON"),
    )
    .expect("write meta.json");
    directory
}

fn run(args: &[&str]) -> Output {
    Command::new(BINARY)
        .args(args)
        .output()
        .expect("run huabridge-sim-helper")
}

#[test]
fn helper_loads_a_run_prints_one_notice_and_exits_on_eof() {
    let directory = write_run("notice");
    let output = run(&[
        "--sim-files",
        directory.to_str().expect("utf-8 path"),
        "--seed",
        "7",
    ]);
    assert!(
        output.status.success(),
        "helper failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        stderr.lines().filter(|line| !line.is_empty()).count(),
        1,
        "stderr should be the one privacy line, got: {stderr}"
    );
    assert_eq!(stderr.trim_end(), PRIVACY_NOTICE);
    assert!(!stderr.contains("SIM Replay Device"));
    assert!(!stderr.contains("sleep_data"));
    assert!(!stderr.contains(directory.to_str().expect("utf-8 path")));
    // The helper still says hello on stdout.
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"hello\""), "stdout: {stdout}");
    std::fs::remove_dir_all(&directory).expect("clean up run");
}

#[test]
fn helper_refuses_a_fixtures_directory_without_loading_it() {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("fixtures");
    let output = run(&["--sim-files", repository.to_str().expect("utf-8 path")]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("refusing"), "stderr: {stderr}");
    assert!(stderr.contains("fixtures"), "stderr: {stderr}");
    assert!(!stderr.contains(PRIVACY_NOTICE));
    assert!(String::from_utf8_lossy(&output.stdout).is_empty());
}

#[test]
fn export_rejects_the_replay_flag() {
    let directory = write_run("export");
    let out = temp_directory("export-out");
    let _ = std::fs::remove_dir_all(&out);
    let output = run(&[
        "export",
        "--out",
        out.to_str().expect("utf-8 path"),
        "--sim-files",
        directory.to_str().expect("utf-8 path"),
    ]);
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--sim-files"), "stderr: {stderr}");
    assert!(!out.exists(), "export must not write anything");
    std::fs::remove_dir_all(&directory).expect("clean up run");
}
