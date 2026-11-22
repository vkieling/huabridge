//! End-to-end tests for the helper client, driven by the test-only `fake-helper` binary.
//!
//! The fake helper is spawned through a tiny shell script so each test can pass misbehaviour
//! flags without a production API for helper arguments. Nothing here touches Bluetooth.

#![cfg(unix)]
// Integration tests are test code even though they are not `#[cfg(test)]` modules, so the
// workspace's unwrap/expect/panic denials (normally relaxed by `clippy.toml` inside test
// modules) need the same relaxation here.
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use huawei_transport::swift_helper::process::{OpenOptions, SpawnOptions, SwiftHelper};
use huawei_transport::swift_helper::protocol::{self, ClosedReason, ErrorCode, Event};
use huawei_transport::{
    DeviceKind, DeviceRef, Discovery, ServiceRecord, Transport, TransportError,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};

const FAKE_HELPER: &str = env!("CARGO_BIN_EXE_fake-helper");
const ADDRESS: &str = "AA:BB:CC:DD:EE:FF";

/// Generous so a loaded machine (parallel builds) never trips the handshake.
fn options() -> SpawnOptions {
    SpawnOptions {
        hello_timeout: Duration::from_secs(10),
    }
}

/// Short timeout for the test that expects the handshake to time out.
fn short_options() -> SpawnOptions {
    SpawnOptions {
        hello_timeout: Duration::from_millis(500),
    }
}

/// Writes an executable script that runs `fake-helper` with `flags` and keeps its tempdir alive.
fn helper_script(flags: &[&str]) -> (tempfile::TempDir, PathBuf) {
    let directory = tempfile::tempdir().expect("temp dir");
    let path = directory.path().join("fake-helper.sh");
    let mut script = format!("#!/bin/sh\nexec '{FAKE_HELPER}'");
    for flag in flags {
        script.push(' ');
        script.push_str(flag);
    }
    script.push('\n');
    fs::write(&path, script).expect("write script");
    let mut permissions = fs::metadata(&path).expect("script metadata").permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&path, permissions).expect("make script executable");
    (directory, path)
}

async fn spawn(flags: &[&str]) -> (tempfile::TempDir, SwiftHelper) {
    let (directory, path) = helper_script(flags);
    let helper = SwiftHelper::spawn_with(&path, options())
        .await
        .expect("fake helper starts");
    (directory, helper)
}

fn is_running(pid: u32) -> bool {
    let output = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "stat="])
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let state = String::from_utf8_lossy(&output.stdout);
            let state = state.trim();
            !state.is_empty() && !state.starts_with('Z')
        }
        _ => false,
    }
}

/// Minimal line-level client, used to check the fake helper's own contract without the client.
struct RawHelper {
    child: tokio::process::Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl RawHelper {
    async fn start(path: &Path) -> Self {
        let mut child = tokio::process::Command::new(path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("fake helper starts");
        let stdin = child.stdin.take().expect("stdin pipe");
        let stdout = child.stdout.take().expect("stdout pipe");
        Self {
            child,
            stdin,
            stdout: BufReader::new(stdout),
        }
    }

    async fn send(&mut self, line: &str) {
        self.stdin
            .write_all(format!("{line}\n").as_bytes())
            .await
            .expect("request line written");
        self.stdin.flush().await.expect("request line flushed");
    }

    async fn event(&mut self) -> Event {
        let mut line = String::new();
        self.stdout
            .read_line(&mut line)
            .await
            .expect("event line read");
        protocol::decode_event(&line).expect("event line parses")
    }

    async fn finish(mut self) {
        let _ = self.stdin.shutdown().await;
        drop(self.stdin);
        let _ = self.child.wait().await;
    }
}

#[tokio::test]
async fn paired_devices_come_back_with_their_transport_kind() {
    let (_directory, helper) = spawn(&[]).await;
    let devices = helper
        .discovery()
        .paired_devices()
        .await
        .expect("paired devices");
    assert_eq!(
        devices,
        vec![DeviceRef {
            address: ADDRESS.to_owned(),
            name: Some("HUAWEI WATCH FIT 4".to_owned()),
            kind: DeviceKind::Classic,
        }]
    );
}

#[tokio::test]
async fn scan_and_services_use_the_same_request_ids_and_correlation() {
    let (_directory, helper) = spawn(&[]).await;
    let discovery = helper.discovery();

    let scanned = discovery
        .scan(Duration::from_millis(50))
        .await
        .expect("scan");
    assert_eq!(scanned.len(), 1);
    assert_eq!(scanned[0].address, ADDRESS);

    let services = discovery.services(ADDRESS).await.expect("services");
    assert_eq!(
        services,
        vec![ServiceRecord {
            uuid: "82FF3820-8411-400C-B85A-55BDB32CF060".to_owned(),
            name: Some("Huawei Service".to_owned()),
            rfcomm_channel: Some(5),
        }]
    );
}

#[tokio::test]
async fn diagnose_returns_the_local_state_map() {
    let (_directory, helper) = spawn(&[]).await;
    let diagnosis = helper
        .discovery()
        .diagnose(ADDRESS)
        .await
        .expect("diagnosis");

    assert_eq!(
        diagnosis.get("bluetoothAuthorization"),
        Some(&serde_json::Value::from("allowedAlways"))
    );
    assert_eq!(
        diagnosis.get("controllerPowered"),
        Some(&serde_json::Value::from(true))
    );
    assert_eq!(
        diagnosis.get("cachedHuaweiRFCOMMChannel"),
        Some(&serde_json::Value::from(5))
    );
    assert_eq!(
        diagnosis.get("cachedHuaweiRecord"),
        Some(&serde_json::Value::from(true))
    );
}

#[tokio::test]
async fn open_write_data_and_close_round_trip() {
    let (_directory, helper) = spawn(&[]).await;
    let mut transport = helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await
        .expect("channel opens");
    assert_eq!(transport.mtu(), 244);

    transport.write(b"ping").await.expect("write succeeds");
    assert_eq!(transport.read().await, Some(b"ping".to_vec()));

    transport.close().await;
    transport.close().await;
    assert_eq!(
        transport.write(b"after close").await,
        Err(TransportError::Closed)
    );
    assert_eq!(transport.read().await, None);
}

#[tokio::test]
async fn slow_data_still_reaches_the_reader() {
    let (_directory, helper) = spawn(&["--slow-data", "50"]).await;
    let mut transport = helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await
        .expect("channel opens");

    transport.write(b"slow").await.expect("write succeeds");
    assert_eq!(transport.read().await, Some(b"slow".to_vec()));
}

#[tokio::test]
async fn a_remote_close_ends_the_transport_reads() {
    let (_directory, helper) = spawn(&["--close-after-open"]).await;
    let mut transport = helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await
        .expect("channel opens");

    let chunk = tokio::time::timeout(Duration::from_secs(2), transport.read())
        .await
        .expect("read ends");
    assert_eq!(chunk, None);
}

#[tokio::test]
async fn a_missing_hello_times_out() {
    let (_directory, path) = helper_script(&["--no-hello"]);
    let result = SwiftHelper::spawn_with(&path, short_options()).await;
    assert!(matches!(result, Err(TransportError::Timeout)));
}

#[tokio::test]
async fn a_wrong_protocol_version_is_rejected() {
    let (_directory, path) = helper_script(&["--version", "2"]);
    let result = SwiftHelper::spawn_with(&path, options()).await;
    match result {
        Err(TransportError::Unsupported(message)) => assert!(message.contains('2')),
        Err(other) => panic!("expected an unsupported version error, got {other:?}"),
        Ok(_) => panic!("expected an unsupported version error, got a running helper"),
    }
}

#[tokio::test]
async fn a_malformed_line_stops_the_helper() {
    let (_directory, helper) = spawn(&["--malformed-line"]).await;
    let result = helper.discovery().paired_devices().await;
    assert!(
        matches!(result, Err(TransportError::Failed(_))),
        "a malformed line is a protocol failure"
    );
}

#[tokio::test]
async fn a_failed_open_result_is_reported() {
    let (_directory, helper) = spawn(&["--fail-open"]).await;
    let result = helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await;
    assert!(
        matches!(result, Err(TransportError::Failed(_))),
        "open_failed maps to a transport failure"
    );
}

#[tokio::test]
async fn permission_denials_and_not_found_map_to_transport_errors() {
    let (_directory, denied) = spawn(&["--permission-denied"]).await;
    assert_eq!(
        denied.discovery().paired_devices().await,
        Err(TransportError::PermissionDenied)
    );
    assert_eq!(
        denied.discovery().scan(Duration::from_millis(50)).await,
        Err(TransportError::PermissionDenied)
    );

    let (_directory, missing) = spawn(&["--not-found"]).await;
    assert!(matches!(
        missing.discovery().services(ADDRESS).await,
        Err(TransportError::NotFound(_))
    ));
}

#[tokio::test]
async fn a_helper_crash_mid_stream_fails_requests_and_reads() {
    let (_directory, helper) = spawn(&["--crash-after-open"]).await;
    let mut transport = helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await
        .expect("open result arrives before the crash");

    let write = tokio::time::timeout(Duration::from_secs(2), transport.write(b"ping"))
        .await
        .expect("write does not hang");
    assert!(
        matches!(write, Err(TransportError::Failed(_))),
        "a dead helper fails the write"
    );
    let chunk = tokio::time::timeout(Duration::from_secs(2), transport.read())
        .await
        .expect("read does not hang");
    assert_eq!(chunk, None);
}

#[tokio::test]
async fn a_missing_helper_binary_is_an_error() {
    let result = SwiftHelper::spawn_with("/nonexistent/huawei-bt-helper", options()).await;
    assert!(matches!(result, Err(TransportError::Failed(_))));
}

#[tokio::test]
async fn dropping_the_helper_kills_the_child() {
    let (_directory, helper) = spawn(&[]).await;
    let pid = helper.pid().expect("helper has a pid");
    assert!(is_running(pid), "the fake helper is running");

    drop(helper);

    for _ in 0..100 {
        if !is_running(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the fake helper ({pid}) survived the drop");
}

#[tokio::test]
async fn an_unattributable_request_line_is_a_bad_request_result_with_id_zero() {
    let (_directory, path) = helper_script(&[]);
    let mut helper = RawHelper::start(&path).await;
    assert!(matches!(helper.event().await, Event::Hello(_)));

    helper.send("this is not json").await;
    match helper.event().await {
        Event::Result(result) => {
            assert_eq!(result.id, 0, "an unattributable line answers id 0");
            assert!(!result.ok);
            assert_eq!(
                result.error.expect("error detail").code,
                ErrorCode::BadRequest
            );
        }
        other => panic!("expected a result event, got {other:?}"),
    }
    helper.finish().await;
}

#[tokio::test]
async fn close_is_idempotent_and_reports_a_local_close() {
    let (_directory, path) = helper_script(&[]);
    let mut helper = RawHelper::start(&path).await;
    assert!(matches!(helper.event().await, Event::Hello(_)));

    for _ in 0..2 {
        helper.send(r#"{"request":"close","id":7}"#).await;
        match helper.event().await {
            Event::Result(result) => {
                assert_eq!(result.id, 7);
                assert!(result.ok, "close succeeds even with no channel open");
            }
            other => panic!("expected a result event, got {other:?}"),
        }
        match helper.event().await {
            Event::Closed(closed) => assert_eq!(closed.reason, ClosedReason::Local),
            other => panic!("expected a closed event, got {other:?}"),
        }
    }
    helper.finish().await;
}

#[tokio::test]
async fn omitted_timeouts_take_the_helper_defaults() {
    let (_directory, path) = helper_script(&[]);
    let mut helper = RawHelper::start(&path).await;
    assert!(matches!(helper.event().await, Event::Hello(_)));

    helper.send(r#"{"request":"scan","id":1}"#).await;
    match helper.event().await {
        Event::Result(result) => {
            assert!(result.ok);
            assert_eq!(result.devices.expect("devices").len(), 1);
        }
        other => panic!("expected a scan result, got {other:?}"),
    }

    helper
        .send(r#"{"request":"services","id":2,"address":"AA:BB:CC:DD:EE:FF"}"#)
        .await;
    match helper.event().await {
        Event::Result(result) => {
            assert!(result.ok);
            assert_eq!(result.services.expect("services").len(), 1);
        }
        other => panic!("expected a services result, got {other:?}"),
    }

    helper
        .send(r#"{"request":"open","id":3,"address":"AA:BB:CC:DD:EE:FF"}"#)
        .await;
    match helper.event().await {
        Event::Result(result) => {
            assert!(result.ok);
            assert_eq!(result.mtu, Some(244));
        }
        other => panic!("expected an open result, got {other:?}"),
    }

    helper
        .send(r#"{"request":"write","id":4,"b64":"cGluZw=="}"#)
        .await;
    assert!(matches!(helper.event().await, Event::Result(result) if result.ok));
    match helper.event().await {
        Event::Data(data) => assert_eq!(data.bytes.as_slice(), b"ping"),
        other => panic!("expected a data event, got {other:?}"),
    }

    helper.finish().await;
}

#[tokio::test]
async fn write_before_open_reports_not_open() {
    let (_directory, path) = helper_script(&[]);
    let mut helper = RawHelper::start(&path).await;
    assert!(matches!(helper.event().await, Event::Hello(_)));

    helper
        .send(r#"{"request":"write","id":1,"b64":"cGluZw=="}"#)
        .await;
    match helper.event().await {
        Event::Result(result) => {
            assert!(!result.ok);
            assert_eq!(result.error.expect("error detail").code, ErrorCode::NotOpen);
        }
        other => panic!("expected a result event, got {other:?}"),
    }
    helper.finish().await;
}

#[tokio::test]
async fn a_second_open_is_busy_until_the_first_closes() {
    let (_directory, helper) = spawn(&[]).await;
    let mut first = helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await
        .expect("first channel opens");

    let second = helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await;
    assert!(matches!(second, Err(TransportError::Busy)));

    first.close().await;
    helper
        .open(OpenOptions::new(ADDRESS, Duration::from_secs(1)))
        .await
        .expect("a channel can open again after close");
}
