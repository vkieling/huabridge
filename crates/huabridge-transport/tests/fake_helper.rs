//! End-to-end tests for the helper client, driven by the test-only `fake-helper` binary.
//!
//! The fake helper is spawned through a tiny shell script so each test can pass misbehaviour
//! flags without a production API for helper arguments. Nothing here touches Bluetooth.

#![cfg(unix)]
// Integration tests are test code even though they are not `#[cfg(test)]` modules, so the
// workspace's unwrap/expect/panic denials (normally relaxed by `clippy.toml` inside test
// modules) need the same relaxation here.
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use huabridge_transport::swift_helper::process::{OpenOptions, SpawnOptions, SwiftHelper};
use huabridge_transport::swift_helper::protocol::{self, ClosedReason, ErrorCode, Event};
use huabridge_transport::{
    DeviceKind, DeviceRef, Discovery, ServiceRecord, Transport, TransportError,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{ChildStdin, ChildStdout};

const FAKE_HELPER: &str = env!("CARGO_BIN_EXE_fake-helper");
const ADDRESS: &str = "AA:BB:CC:DD:EE:FF";

/// Address for one test's open.
///
/// The client's stray-helper guard is process-wide (`SwiftHelper::open`), so two tests that open on
/// the same address in parallel would terminate each other's helpers. Each open test therefore uses
/// its own obviously fake address; the fake helper ignores the value.
fn open_address(last: u8) -> String {
    format!("AA:BB:CC:DD:EE:{last:02X}")
}

/// Waits for a child to disappear, failing the test when it does not.
async fn await_exit(pid: u32) {
    for _ in 0..150 {
        if !is_running(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the fake helper ({pid}) is still running");
}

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

/// Spawns the script, retrying Linux `ETXTBSY`: a parallel test that forks while the script is
/// still open for writing briefly holds that write handle in its child until the child execs.
async fn spawn_script(path: &Path, options: SpawnOptions) -> Result<SwiftHelper, TransportError> {
    let mut attempts = 0;
    loop {
        match SwiftHelper::spawn_with(path, options.clone()).await {
            Err(TransportError::Failed(message))
                if message.contains("Text file busy") && attempts < 20 =>
            {
                attempts += 1;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            result => return result,
        }
    }
}

async fn spawn(flags: &[&str]) -> (tempfile::TempDir, SwiftHelper) {
    let (directory, path) = helper_script(flags);
    let helper = spawn_script(&path, options())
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
    let address = open_address(1);
    let (_directory, helper) = spawn(&[]).await;
    let mut transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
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
    let address = open_address(2);
    let (_directory, helper) = spawn(&["--slow-data", "50"]).await;
    let mut transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("channel opens");

    transport.write(b"slow").await.expect("write succeeds");
    assert_eq!(transport.read().await, Some(b"slow".to_vec()));
}

#[tokio::test]
async fn a_remote_close_ends_the_transport_reads() {
    let address = open_address(3);
    let (_directory, helper) = spawn(&["--close-after-open"]).await;
    let mut transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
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
    let result = spawn_script(&path, short_options()).await;
    assert!(matches!(result, Err(TransportError::Timeout)));
}

#[tokio::test]
async fn a_wrong_protocol_version_is_rejected() {
    let (_directory, path) = helper_script(&["--version", "2"]);
    let result = spawn_script(&path, options()).await;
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
    let address = open_address(4);
    let (_directory, helper) = spawn(&["--fail-open"]).await;
    let result = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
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
    let address = open_address(5);
    let (_directory, helper) = spawn(&["--crash-after-open"]).await;
    let mut transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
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
async fn a_write_result_can_carry_opt_in_timing_and_is_still_a_success() {
    let address = open_address(7);
    let (_directory, helper) = spawn(&["--write-timing", "1500:1200:3"]).await;
    let mut transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("channel opens");

    transport
        .write(b"ping")
        .await
        .expect("timing is additive, never a write failure");
    transport.close().await;
}

#[tokio::test]
async fn a_write_result_without_timing_is_unchanged() {
    let (_directory, path) = helper_script(&[]);
    let mut helper = RawHelper::start(&path).await;
    assert!(matches!(helper.event().await, Event::Hello(_)));

    helper
        .send(r#"{"request":"open","id":1,"address":"AA:BB:CC:DD:EE:FF"}"#)
        .await;
    assert!(matches!(helper.event().await, Event::Result(result) if result.ok));
    helper
        .send(r#"{"request":"write","id":2,"b64":"cGluZw=="}"#)
        .await;
    match helper.event().await {
        Event::Result(result) => {
            assert!(result.ok);
            assert_eq!(result.timing, None, "no opt-in means no timing field");
            assert_eq!(
                result.mtu, None,
                "a write result does not grow an MTU or a new event type"
            );
        }
        other => panic!("expected a result event, got {other:?}"),
    }
    helper.finish().await;
}

#[tokio::test]
async fn a_missing_helper_binary_is_an_error() {
    let result = SwiftHelper::spawn_with("/nonexistent/huabridge-bt-helper", options()).await;
    assert!(matches!(result, Err(TransportError::Failed(_))));
}

#[tokio::test]
async fn dropping_the_helper_kills_the_child() {
    let (_directory, helper) = spawn(&[]).await;
    let pid = helper.pid().expect("helper has a pid");
    assert!(is_running(pid), "the fake helper is running");

    drop(helper);

    await_exit(pid).await;
}

/// One area's transport must take its helper process with it: no helper outlives its area.
#[tokio::test]
async fn closing_a_transport_terminates_the_helper_and_awaits_its_exit() {
    let address = open_address(11);
    let (_directory, helper) = spawn(&[]).await;
    let pid = helper.pid().expect("helper has a pid");
    let mut transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("channel opens");
    assert!(is_running(pid), "the helper served the open");

    transport.close().await;

    // `close` waits for the exit, so no polling is needed: a live process here is the bug.
    assert!(!is_running(pid), "close left the helper ({pid}) running");
}

#[tokio::test]
async fn dropping_a_transport_kills_its_helper() {
    let address = open_address(12);
    let (_directory, helper) = spawn(&[]).await;
    let pid = helper.pid().expect("helper has a pid");
    let transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("channel opens");

    drop(transport);

    await_exit(pid).await;
}

/// The 2026-11-23 bug: an open the host gave up on completed later in a helper that stayed alive and
/// held the RFCOMM channel, so every later area's open failed with `0x38f`. A timed-out open must
/// terminate the helper instead.
#[tokio::test]
async fn a_timed_out_open_terminates_the_helper_that_could_have_completed_it_late() {
    let address = open_address(13);
    // The result is held back well past the host's deadline: without the fix the helper would still
    // be alive when it reports the open, and would then hold the channel.
    let (_directory, helper) = spawn(&["--hang-open", "600"]).await;
    let pid = helper.pid().expect("helper has a pid");
    let options = OpenOptions::new(&address, Duration::from_millis(20))
        .with_host_margin(Duration::from_millis(80));

    let result = helper.open(options).await;

    assert_eq!(result.err(), Some(TransportError::Timeout));
    assert!(
        !is_running(pid),
        "the abandoned open's helper ({pid}) survived the timeout"
    );
}

/// A failed area leaves no process behind, so the next area's open succeeds on a fresh helper.
#[tokio::test]
async fn after_a_failed_open_the_next_helper_opens_normally() {
    let address = open_address(14);
    let (_failed_directory, failing) = spawn(&["--fail-open"]).await;
    let failed_pid = failing.pid().expect("helper has a pid");
    let result = failing
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await;
    assert!(matches!(result, Err(TransportError::Failed(_))));
    await_exit(failed_pid).await;

    let (_next_directory, next) = spawn(&[]).await;
    let next_pid = next.pid().expect("helper has a pid");
    let mut transport = next
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("the next area's open succeeds");
    assert!(is_running(next_pid));

    transport.close().await;
    assert!(!is_running(next_pid));
}

/// Before opening, a process that still holds a live helper for the same device closes it first, so
/// a stray from an earlier area cannot grab the channel.
#[tokio::test]
async fn opening_a_second_helper_terminates_the_stray_one_for_the_same_device() {
    let address = open_address(15);
    let (_first_directory, first) = spawn(&[]).await;
    let first_pid = first.pid().expect("first helper has a pid");
    let first_transport = first
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("first channel opens");
    assert!(is_running(first_pid));

    let (_second_directory, second) = spawn(&[]).await;
    let second_pid = second.pid().expect("second helper has a pid");
    assert_ne!(first_pid, second_pid);
    let mut second_transport = second
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("second channel opens");

    // The guard closed the stray before the second open was sent, and awaited its exit.
    assert!(
        !is_running(first_pid),
        "the stray helper ({first_pid}) outlived the new open"
    );
    assert!(is_running(second_pid), "the new helper owns the channel");

    // A helper on another device stays untouched.
    let other_address = open_address(16);
    let (_third_directory, third) = spawn(&[]).await;
    let third_pid = third.pid().expect("third helper has a pid");
    let mut third_transport = third
        .open(OpenOptions::new(&other_address, Duration::from_secs(1)))
        .await
        .expect("another device's channel opens");
    assert!(is_running(second_pid), "another address is left alone");
    assert!(is_running(third_pid));

    second_transport.close().await;
    third_transport.close().await;
    assert!(!is_running(second_pid));
    assert!(!is_running(third_pid));
    drop(first_transport);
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

/// A helper serves one area: a second open is busy, and after `close` the process is gone, so the
/// next area starts a fresh one.
#[tokio::test]
async fn a_second_open_is_busy_and_close_ends_the_helper() {
    let address = open_address(6);
    let (_directory, helper) = spawn(&[]).await;
    let pid = helper.pid().expect("helper has a pid");
    let mut first = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("first channel opens");

    let second = helper
        .open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await;
    assert!(matches!(second, Err(TransportError::Busy)));

    first.close().await;
    assert!(!is_running(pid), "close terminates the helper");

    let (_next_directory, next) = spawn(&[]).await;
    next.open(OpenOptions::new(&address, Duration::from_secs(1)))
        .await
        .expect("a fresh helper opens the same device after close");
}
