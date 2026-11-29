#![cfg(unix)]
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! The Rust helper client against the real `huabridge-sim-helper` process.
//!
//! The fake helper in `huabridge-transport` can misbehave on request, which is what the
//! abandoned-open tests need. This suite instead drives the simulator binary the CLI's `--sim`
//! path and the conformance export use, so the "no helper outlives its area" rule is proven on the
//! same process a session really talks to: after `close` the child has exited, and a transport
//! dropped without `close` leaves no process behind either.

use std::process::Command;
use std::time::Duration;

use huabridge_transport::Transport;
use huabridge_transport::swift_helper::process::{OpenOptions, SwiftHelper};

/// Binary under test, built by Cargo for this integration test.
const BINARY: &str = env!("CARGO_BIN_EXE_huabridge-sim-helper");

/// Address for one test's channel.
///
/// The client's stray-helper guard is process-wide, so two tests that open on the same address in
/// parallel would terminate each other's helpers. The simulator ignores the value.
fn sim_address(last: u8) -> String {
    format!("AA:BB:CC:DD:EE:{last:02X}")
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

async fn await_exit(pid: u32) {
    for _ in 0..150 {
        if !is_running(pid) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("hw sim helper {pid} is still running");
}

#[tokio::test]
async fn closing_the_channel_exits_the_simulator_helper() {
    let address = sim_address(1);
    let helper = SwiftHelper::spawn(BINARY).await.expect("sim helper starts");
    let pid = helper.pid().expect("helper has a pid");
    let mut transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(5)))
        .await
        .expect("channel opens");
    assert_eq!(transport.mtu(), 244);
    assert!(is_running(pid));

    transport.close().await;

    // `close` waits for the exit, so a live process here is the bug.
    assert!(
        !is_running(pid),
        "the sim helper ({pid}) outlived its channel"
    );
}

#[tokio::test]
async fn dropping_a_transport_leaves_no_simulator_helper_behind() {
    let address = sim_address(2);
    let helper = SwiftHelper::spawn(BINARY).await.expect("sim helper starts");
    let pid = helper.pid().expect("helper has a pid");
    let transport = helper
        .open(OpenOptions::new(&address, Duration::from_secs(5)))
        .await
        .expect("channel opens");
    assert!(is_running(pid));

    drop(transport);

    await_exit(pid).await;
}

#[tokio::test]
async fn a_discovery_only_helper_exits_on_shutdown() {
    use huabridge_transport::Discovery;

    let helper = SwiftHelper::spawn(BINARY).await.expect("sim helper starts");
    let pid = helper.pid().expect("helper has a pid");
    let devices = helper
        .discovery()
        .paired_devices()
        .await
        .expect("paired devices");
    assert_eq!(devices.len(), 1);

    helper.shutdown().await;

    assert!(!is_running(pid), "the discovery helper ({pid}) survived");
}
