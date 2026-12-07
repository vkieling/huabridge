#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! `huabridge-sim-helper` as a child process.
//!
//! The binary must speak `docs/helper-protocol.md` exactly like the Swift helper, because the
//! macOS Bluetooth path is tested through the same Rust client. This suite checks hello, device
//! listing, open, a real frame round-trip and close, plus EOF shutdown.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use huabridge_proto::frame::{FrameDecoder, encode};
use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;
use huabridge_transport::swift_helper::protocol::{
    self, ClosedEvent, ClosedReason, DeviceInfo, Event, HelloEvent, PROTOCOL_VERSION, Request,
    RequestKind, ResultEvent, WireDeviceKind,
};

/// Binary under test, built by Cargo for this integration test.
const BINARY: &str = env!("CARGO_BIN_EXE_huabridge-sim-helper");

fn spawn_helper() -> (Child, BufReader<ChildStdout>, ChildStdin) {
    let mut child = Command::new(BINARY)
        .args([
            "--scenario",
            "default",
            "--seed",
            "7",
            "--now",
            "1700000000",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn huabridge-sim-helper");
    let stdin = child.stdin.take().expect("helper stdin");
    let stdout = BufReader::new(child.stdout.take().expect("helper stdout"));
    (child, stdout, stdin)
}

fn send(stdin: &mut ChildStdin, request: Request) {
    let line = protocol::encode_line(&request).expect("encode request");
    stdin.write_all(line.as_bytes()).expect("write request");
    stdin.flush().expect("flush request");
}

fn next_event(stdout: &mut BufReader<ChildStdout>) -> Event {
    let mut line = String::new();
    let read = stdout.read_line(&mut line).expect("read event");
    assert!(read > 0, "helper closed stdout");
    protocol::decode_event(&line).expect("decode event")
}

fn expect_result(stdout: &mut BufReader<ChildStdout>, id: u64) -> ResultEvent {
    match next_event(stdout) {
        Event::Result(result) => {
            assert_eq!(result.id, id, "result id");
            result
        }
        other => panic!("expected a result for {id}, got {other:?}"),
    }
}

#[test]
fn hello_open_write_data_and_close() {
    let (mut child, mut stdout, mut stdin) = spawn_helper();

    assert_eq!(
        next_event(&mut stdout),
        Event::Hello(HelloEvent {
            version: PROTOCOL_VERSION,
            platform: "huabridge-sim".to_owned(),
        })
    );

    send(
        &mut stdin,
        Request {
            id: 1,
            kind: RequestKind::PairedDevices,
        },
    );
    let result = expect_result(&mut stdout, 1);
    assert!(result.ok);
    assert_eq!(
        result.devices,
        Some(vec![DeviceInfo {
            address: "AA:BB:CC:DD:EE:FF".to_owned(),
            name: Some("HUAWEI WATCH FIT 4".to_owned()),
            kind: WireDeviceKind::Classic,
        }])
    );

    send(
        &mut stdin,
        Request {
            id: 2,
            kind: RequestKind::Open {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                uuid: protocol::HUAWEI_SERVICE_UUID.to_owned(),
                channel: None,
                timeout_ms: Some(5_000),
            },
        },
    );
    let result = expect_result(&mut stdout, 2);
    assert!(result.ok);
    assert_eq!(result.mtu, Some(244));

    let frames = encode(
        &Message::new(
            0x01,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        ),
        244,
    )
    .expect("encode link parameters");
    send(
        &mut stdin,
        Request {
            id: 3,
            kind: RequestKind::Write {
                bytes: protocol::Payload::new(frames.concat()),
                timeout_ms: Some(5_000),
            },
        },
    );
    assert!(expect_result(&mut stdout, 3).ok);

    let Event::Data(data) = next_event(&mut stdout) else {
        panic!("expected a data event after the write result");
    };
    let mut decoder = FrameDecoder::new();
    let messages = decoder
        .push(data.bytes.as_slice())
        .expect("the reply is a frame");
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].service, 0x01);
    assert_eq!(messages[0].command, 0x01);
    let reply = Tlv::parse(&messages[0].payload).expect("link reply TLV");
    let slice = reply.first(0x02).expect("slice size");
    assert_eq!(u16::from_be_bytes([slice[0], slice[1]]), 1022);
    assert_eq!(
        reply.first(0x07).expect("support type"),
        [0x04],
        "the virtual watch reports the Fit 4 support type"
    );

    send(
        &mut stdin,
        Request {
            id: 4,
            kind: RequestKind::Close,
        },
    );
    assert!(expect_result(&mut stdout, 4).ok);
    assert_eq!(
        next_event(&mut stdout),
        Event::Closed(ClosedEvent {
            reason: ClosedReason::Local,
        })
    );

    drop(stdin);
    let status = child.wait().expect("helper exits");
    assert!(status.success(), "helper exit status: {status:?}");
}

/// Starts the helper with `args`, opens the virtual channel and returns the `01/01` support type.
fn link_support_type(args: &[&str]) -> u8 {
    let mut child = Command::new(BINARY)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn huabridge-sim-helper");
    let mut stdin = child.stdin.take().expect("helper stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("helper stdout"));

    let _ = next_event(&mut stdout);
    send(
        &mut stdin,
        Request {
            id: 1,
            kind: RequestKind::Open {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                uuid: protocol::HUAWEI_SERVICE_UUID.to_owned(),
                channel: None,
                timeout_ms: Some(5_000),
            },
        },
    );
    assert!(expect_result(&mut stdout, 1).ok);
    let frames = encode(
        &Message::new(
            0x01,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        ),
        244,
    )
    .expect("encode link parameters");
    send(
        &mut stdin,
        Request {
            id: 2,
            kind: RequestKind::Write {
                bytes: protocol::Payload::new(frames.concat()),
                timeout_ms: Some(5_000),
            },
        },
    );
    assert!(expect_result(&mut stdout, 2).ok);
    let Event::Data(data) = next_event(&mut stdout) else {
        panic!("expected a data event after the write result");
    };
    let messages = FrameDecoder::new()
        .push(data.bytes.as_slice())
        .expect("the reply is a frame");
    let reply = Tlv::parse(&messages[0].payload).expect("link reply TLV");
    let support = reply.first(0x07).expect("support type")[0];
    drop(stdin);
    let _ = child.wait();
    support
}

#[test]
fn the_hichain_lite_scenario_negotiates_support_type_two() {
    assert_eq!(link_support_type(&["--scenario", "hichain-lite"]), 0x02);
    assert_eq!(link_support_type(&["--scenario", "default"]), 0x04);
}

#[test]
fn the_magicwatch2_model_answers_the_observed_link_parameters() {
    let mut child = Command::new(BINARY)
        .args(["--model", "magicwatch2", "--scenario", "default"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn huabridge-sim-helper");
    let mut stdin = child.stdin.take().expect("helper stdin");
    let mut stdout = BufReader::new(child.stdout.take().expect("helper stdout"));

    let _ = next_event(&mut stdout);
    send(
        &mut stdin,
        Request {
            id: 1,
            kind: RequestKind::PairedDevices,
        },
    );
    let result = expect_result(&mut stdout, 1);
    assert_eq!(
        result.devices,
        Some(vec![DeviceInfo {
            address: "AA:BB:CC:DD:EE:FF".to_owned(),
            name: Some("HONOR MagicWatch 2-XX11".to_owned()),
            kind: WireDeviceKind::Classic,
        }])
    );

    send(
        &mut stdin,
        Request {
            id: 2,
            kind: RequestKind::Open {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                uuid: protocol::HUAWEI_SERVICE_UUID.to_owned(),
                channel: None,
                timeout_ms: Some(5_000),
            },
        },
    );
    assert!(expect_result(&mut stdout, 2).ok);
    let frames = encode(
        &Message::new(
            0x01,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        ),
        244,
    )
    .expect("encode link parameters");
    send(
        &mut stdin,
        Request {
            id: 3,
            kind: RequestKind::Write {
                bytes: protocol::Payload::new(frames.concat()),
                timeout_ms: Some(5_000),
            },
        },
    );
    assert!(expect_result(&mut stdout, 3).ok);
    let Event::Data(data) = next_event(&mut stdout) else {
        panic!("expected a data event after the write result");
    };
    let messages = FrameDecoder::new()
        .push(data.bytes.as_slice())
        .expect("the reply is a frame");
    let reply = Tlv::parse(&messages[0].payload).expect("link reply TLV");
    // A live watch answered tags 01-05 only: no support type (07), 08, 09 or 0c. The client
    // defaults the absent support type to 0 and takes the legacy `01/13` path.
    let tags: Vec<u8> = reply.fields().iter().map(|field| field.tag).collect();
    assert_eq!(tags, [0x01, 0x02, 0x03, 0x04, 0x05]);

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn every_fit_family_model_is_selectable_and_advertises_support_type_four() {
    for (model, name) in [
        ("fit3", "HUAWEI WATCH FIT 3-XX31"),
        ("fit4pro", "HUAWEI WATCH FIT 4 Pro-XX41"),
        ("fit5", "HUAWEI WATCH FIT 5-XX51"),
        ("fit5pro", "HUAWEI WATCH FIT 5 Pro-XX52"),
    ] {
        let mut child = Command::new(BINARY)
            .args(["--model", model, "--scenario", "default"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn huabridge-sim-helper");
        let mut stdin = child.stdin.take().expect("helper stdin");
        let mut stdout = BufReader::new(child.stdout.take().expect("helper stdout"));

        let _ = next_event(&mut stdout);
        send(
            &mut stdin,
            Request {
                id: 1,
                kind: RequestKind::PairedDevices,
            },
        );
        let result = expect_result(&mut stdout, 1);
        assert_eq!(
            result.devices,
            Some(vec![DeviceInfo {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                name: Some(name.to_owned()),
                kind: WireDeviceKind::Classic,
            }]),
            "{model}"
        );

        send(
            &mut stdin,
            Request {
                id: 2,
                kind: RequestKind::Open {
                    address: "AA:BB:CC:DD:EE:FF".to_owned(),
                    uuid: protocol::HUAWEI_SERVICE_UUID.to_owned(),
                    channel: None,
                    timeout_ms: Some(5_000),
                },
            },
        );
        assert!(expect_result(&mut stdout, 2).ok);
        let frames = encode(
            &Message::new(
                0x01,
                0x01,
                Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
            ),
            244,
        )
        .expect("encode link parameters");
        send(
            &mut stdin,
            Request {
                id: 3,
                kind: RequestKind::Write {
                    bytes: protocol::Payload::new(frames.concat()),
                    timeout_ms: Some(5_000),
                },
            },
        );
        assert!(expect_result(&mut stdout, 3).ok);
        let Event::Data(data) = next_event(&mut stdout) else {
            panic!("expected a data event after the write result");
        };
        let messages = FrameDecoder::new()
            .push(data.bytes.as_slice())
            .expect("the reply is a frame");
        let reply = Tlv::parse(&messages[0].payload).expect("link reply TLV");
        assert_eq!(reply.first(0x07).expect("support type"), [0x04], "{model}");

        drop(stdin);
        let _ = child.wait();
    }
}

#[test]
fn unknown_scenario_is_a_usage_error() {
    let output = Command::new(BINARY)
        .args(["--scenario", "no-such-watch"])
        .output()
        .expect("run helper");
    assert_eq!(output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("unknown scenario"), "stderr: {stderr}");
}

#[test]
fn a_write_without_open_is_not_open() {
    let (mut child, mut stdout, mut stdin) = spawn_helper();
    let _ = next_event(&mut stdout);
    send(
        &mut stdin,
        Request {
            id: 1,
            kind: RequestKind::Write {
                bytes: protocol::Payload::new(vec![0x00]),
                timeout_ms: None,
            },
        },
    );
    let result = expect_result(&mut stdout, 1);
    assert!(!result.ok);
    assert_eq!(
        result.error.expect("error").code,
        protocol::ErrorCode::NotOpen
    );
    drop(stdin);
    let _ = child.wait();
}
