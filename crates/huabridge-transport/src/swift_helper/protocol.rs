//! NDJSON request/event types for the Swift helper.
//!
//! The wire contract is `docs/helper-protocol.md`, which the Swift `huabridge-bt-helper`
//! (`macos/Sources/HuaBridgeBTHelper`) and `huabridge-sim-helper` both speak. Nothing here does
//! I/O: the types, the base64 field and the line codec are shared so every front end agrees on
//! the same JSON.
//!
//! Requests are one object per line with an `id` and a request name:
//! `{"id":1,"request":"open","address":"AA:BB:CC:DD:EE:FF","timeout_ms":5000}`. Events carry an
//! `event` name instead: `{"event":"result","id":1,"ok":true,"mtu":244}`.

use std::fmt;

use base64::prelude::{BASE64_STANDARD, Engine as _};
use serde::de::{self, Deserializer};
use serde::ser::{self, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use thiserror::Error;

/// Protocol version this client speaks. The helper's `hello` must match it.
pub const PROTOCOL_VERSION: u32 = 1;

/// Environment variable that turns on the opt-in write and upload timing summaries.
///
/// Read once when a helper transport opens and once per upload. It does not change the protocol,
/// the write deadline or any command; it only makes both sides record durations and counts.
pub const UPLOAD_TIMING_ENV: &str = huabridge_config::env::HUABRIDGE_UPLOAD_TIMING;

/// Dedicated tracing target for the timing summaries.
///
/// The CLI installs only this target for a timing-only run, so the ordinary per-frame wire trace
/// (`huabridge_proto::trace`, `huabridge_session::*`, `huabridge_transport::swift_helper`) stays off and the
/// stdio/IPC cost being measured is not perturbed.
pub const UPLOAD_TIMING_TARGET: &str = "huabridge_upload_timing";

/// True when the timing environment value is the literal `1`.
#[must_use]
pub fn timing_requested(raw: Option<&str>) -> bool {
    raw.is_some_and(|value| value.trim() == "1")
}

/// Reads [`UPLOAD_TIMING_ENV`] once.
#[must_use]
pub fn upload_timing_enabled() -> bool {
    timing_requested(huabridge_config::env::string(UPLOAD_TIMING_ENV).as_deref())
}

/// Canonical Huawei RFCOMM service UUID used when `open` does not name another one.
pub const HUAWEI_SERVICE_UUID: &str = "82FF3820-8411-400C-B85A-55BDB32CF060";

/// Error while encoding or decoding one helper protocol line.
#[derive(Debug, Error)]
pub enum ProtocolError {
    /// The line was not valid JSON for the expected message.
    #[error("helper protocol JSON error: {0}")]
    Json(#[from] serde_json::Error),
    /// A line contained only whitespace.
    #[error("empty helper protocol line")]
    EmptyLine,
    /// The helper announced a version this client cannot speak.
    #[error("unsupported helper protocol version {version} (expected {expected})")]
    UnsupportedVersion { version: u32, expected: u32 },
}

/// Byte payload carried as standard base64 without line breaks.
///
/// `Debug` reports only the length so payload bytes cannot leak through a trace or a panic
/// message. The wire form is still the `b64` string the protocol specifies.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Payload(Vec<u8>);

impl Payload {
    /// Wraps bytes for the wire.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// Borrows the decoded bytes.
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    /// Returns the decoded bytes.
    pub fn into_vec(self) -> Vec<u8> {
        self.0
    }

    /// Number of decoded bytes.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the payload is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Payload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Payload(len = {})", self.0.len())
    }
}

impl Serialize for Payload {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&BASE64_STANDARD.encode(self.0.as_slice()))
    }
}

impl<'de> Deserialize<'de> for Payload {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let encoded = String::deserialize(deserializer)?;
        BASE64_STANDARD
            .decode(encoded.as_bytes())
            .map(Self)
            .map_err(de::Error::custom)
    }
}

/// Helper error codes from `docs/helper-protocol.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// macOS refused Bluetooth access.
    PermissionDenied,
    /// No matching device or service.
    NotFound,
    /// The operation exceeded its deadline.
    Timeout,
    /// The SDP query failed.
    SdpFailed,
    /// The RFCOMM channel could not be opened.
    OpenFailed,
    /// Bluetooth pairing (bonding) failed.
    PairingFailed,
    /// No channel is open.
    NotOpen,
    /// Another operation owns the link.
    Busy,
    /// An I/O failure.
    Io,
    /// The request could not be parsed.
    BadRequest,
    /// A code this build does not know; the message carries the detail.
    #[serde(other)]
    Unknown,
}

impl ErrorCode {
    /// Protocol spelling of the code.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::PermissionDenied => "permission_denied",
            Self::NotFound => "not_found",
            Self::Timeout => "timeout",
            Self::SdpFailed => "sdp_failed",
            Self::OpenFailed => "open_failed",
            Self::PairingFailed => "pairing_failed",
            Self::NotOpen => "not_open",
            Self::Busy => "busy",
            Self::Io => "io",
            Self::BadRequest => "bad_request",
            Self::Unknown => "unknown",
        }
    }
}

/// Failure detail attached to a `result` event with `ok: false`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelperError {
    /// Machine-readable code.
    pub code: ErrorCode,
    /// Human-readable detail. The helper keeps identifiers out of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// Transport family of a device in a `devices` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WireDeviceKind {
    /// Bluetooth Classic, the Fit 4 path.
    Classic,
    /// Bluetooth Low Energy.
    Le,
}

/// One entry of a `devices` list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Colons-separated address.
    pub address: String,
    /// Advertised or paired name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Transport family.
    pub kind: WireDeviceKind,
}

/// One entry of a `services` list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServiceInfo {
    /// Service UUID.
    pub uuid: String,
    /// Human-readable service name, when SDP provided one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// RFCOMM channel, when the record is an RFCOMM service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rfcomm_channel: Option<u8>,
}

/// Request body without its `id`.
///
/// The variants match the request table in `docs/helper-protocol.md`; the enclosing [`Request`]
/// adds the correlation id on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "request", rename_all = "snake_case")]
pub enum RequestKind {
    /// Report what macOS already knows about one address. No radio traffic.
    Diagnose {
        /// Device address to inspect in the local paired-device list.
        address: String,
    },
    /// List devices already paired with this machine.
    PairedDevices,
    /// Run a bounded inquiry.
    Scan {
        /// Inquiry duration in milliseconds. The helper defaults to 10 000 and caps at 120 000
        /// when it is omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Query SDP records for one device.
    Services {
        /// Device address.
        address: String,
        /// Deadline in milliseconds. The helper defaults to 12 000 and caps at 120 000 when it
        /// is omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Bond (pair) with the device through the OS before opening RFCOMM.
    Bond {
        /// Device address.
        address: String,
        /// Deadline in milliseconds. The helper defaults to 30 000 and caps at 120 000 when it
        /// is omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Open the RFCOMM channel and start streaming `data` events.
    Open {
        /// Device address.
        address: String,
        /// Service UUID; defaults to [`HUAWEI_SERVICE_UUID`].
        #[serde(default = "default_uuid")]
        uuid: String,
        /// Explicit RFCOMM channel, skipping SDP channel discovery.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u8>,
        /// Deadline for SDP and channel opening, in milliseconds. The helper defaults to 12 000
        /// and caps at 120 000 when it is omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Write bytes to the open channel.
    Write {
        /// Bytes to send.
        #[serde(rename = "b64")]
        bytes: Payload,
        /// Deadline in milliseconds. The helper defaults to 12 000 and caps at 120 000 when it
        /// is omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
    /// Close the open channel.
    Close,
}

/// One request line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// Correlation id; the matching `result` event carries it back.
    pub id: u64,
    /// What to do.
    pub kind: RequestKind,
}

impl Serialize for Request {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut value = serde_json::to_value(&self.kind).map_err(ser::Error::custom)?;
        if let Value::Object(ref mut map) = value {
            map.insert("id".to_owned(), Value::from(self.id));
        }
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Request {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let id = value
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| de::Error::missing_field("id"))?;
        let kind = serde_json::from_value(value).map_err(de::Error::custom)?;
        Ok(Self { id, kind })
    }
}

/// Reason carried by a `closed` event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClosedReason {
    /// The watch or macOS closed the channel.
    Remote,
    /// This side closed the channel.
    Local,
    /// The channel failed.
    Error,
}

/// Optional timings a helper attaches to a successful `write` result.
///
/// Diagnostic only and additive within protocol version 1: a helper that does not measure writes
/// omits the whole `timing` object, and a client that does not read it ignores the unknown field.
/// Values are durations and counts, never payload bytes, names or addresses.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteTiming {
    /// Time from the helper handling the request to the write completion, in microseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command_us: Option<u64>,
    /// Time from the first RFCOMM fragment submission to the last completion, in microseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragment_us: Option<u64>,
    /// Number of RFCOMM fragments the command was split into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fragments: Option<u32>,
}

impl WriteTiming {
    /// True when the object carries no measurement at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.command_us.is_none() && self.fragment_us.is_none() && self.fragments.is_none()
    }
}

/// First event of every helper session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HelloEvent {
    /// Protocol version; must equal [`PROTOCOL_VERSION`].
    pub version: u32,
    /// Platform that produced the event, `macos` for the Swift helper.
    pub platform: String,
}

/// The one reply to a request, identified by its `id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResultEvent {
    /// Id of the request this answers.
    pub id: u64,
    /// Whether the request succeeded.
    pub ok: bool,
    /// Failure detail when `ok` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<HelperError>,
    /// `diagnose` payload: the fields of `BluetoothClient.diagnose`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagnosis: Option<Map<String, Value>>,
    /// `paired_devices` and `scan` payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Vec<DeviceInfo>>,
    /// `services` payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub services: Option<Vec<ServiceInfo>>,
    /// `open` payload: the negotiated RFCOMM MTU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u16>,
    /// `bond` payload: the device is bonded (paired) with this machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bonded: Option<bool>,
    /// `bond` payload: the OS already had the device paired, so nothing touched the radio.
    #[serde(
        default,
        rename = "alreadyPaired",
        skip_serializing_if = "Option::is_none"
    )]
    pub already_paired: Option<bool>,
    /// `write` payload: opt-in diagnostic timings; absent on normal helpers and results.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timing: Option<WriteTiming>,
}

/// A chunk of received bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DataEvent {
    /// Received bytes, base64 on the wire.
    #[serde(rename = "b64")]
    pub bytes: Payload,
}

/// The channel was closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosedEvent {
    /// Who closed it.
    pub reason: ClosedReason,
}

/// Unsolicited failure that is not the result of a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorEvent {
    /// Machine-readable code.
    pub code: ErrorCode,
}

/// One event line.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Handshake event; always first.
    Hello(HelloEvent),
    /// Reply to a request.
    Result(ResultEvent),
    /// Received bytes.
    Data(DataEvent),
    /// The channel closed.
    Closed(ClosedEvent),
    /// Unsolicited failure.
    Error(ErrorEvent),
}

impl Serialize for Event {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (tag, mut value) = match self {
            Self::Hello(event) => (
                "hello",
                serde_json::to_value(event).map_err(ser::Error::custom)?,
            ),
            Self::Result(event) => (
                "result",
                serde_json::to_value(event).map_err(ser::Error::custom)?,
            ),
            Self::Data(event) => (
                "data",
                serde_json::to_value(event).map_err(ser::Error::custom)?,
            ),
            Self::Closed(event) => (
                "closed",
                serde_json::to_value(event).map_err(ser::Error::custom)?,
            ),
            Self::Error(event) => (
                "error",
                serde_json::to_value(event).map_err(ser::Error::custom)?,
            ),
        };
        if let Value::Object(ref mut map) = value {
            map.insert("event".to_owned(), Value::from(tag));
        }
        value.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Event {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let tag = value
            .get("event")
            .and_then(Value::as_str)
            .ok_or_else(|| de::Error::missing_field("event"))?
            .to_owned();
        fn decode<T: for<'a> Deserialize<'a>>(value: Value) -> Result<T, serde_json::Error> {
            serde_json::from_value(value)
        }
        let event = match tag.as_str() {
            "hello" => decode(value).map(Self::Hello),
            "result" => decode(value).map(Self::Result),
            "data" => decode(value).map(Self::Data),
            "closed" => decode(value).map(Self::Closed),
            "error" => decode(value).map(Self::Error),
            _ => {
                return Err(de::Error::unknown_variant(
                    &tag,
                    &["hello", "result", "data", "closed", "error"],
                ));
            }
        };
        event.map_err(de::Error::custom)
    }
}

fn default_uuid() -> String {
    HUAWEI_SERVICE_UUID.to_owned()
}

/// Serialises one value as a single NDJSON line, including the trailing newline.
pub fn encode_line<T: Serialize>(value: &T) -> Result<String, ProtocolError> {
    let mut line = serde_json::to_string(value)?;
    line.push('\n');
    Ok(line)
}

/// Parses exactly one request line. The trailing newline is optional.
pub fn decode_request(line: &str) -> Result<Request, ProtocolError> {
    decode_line(line)
}

/// Parses exactly one event line. The trailing newline is optional.
pub fn decode_event(line: &str) -> Result<Event, ProtocolError> {
    decode_line(line)
}

fn decode_line<T: for<'de> Deserialize<'de>>(line: &str) -> Result<T, ProtocolError> {
    let line = line.trim_end_matches(['\n', '\r']);
    if line.trim().is_empty() {
        return Err(ProtocolError::EmptyLine);
    }
    serde_json::from_str(line).map_err(ProtocolError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_wire_shape_matches_the_documented_fields() {
        let request = Request {
            id: 7,
            kind: RequestKind::PairedDevices,
        };
        assert_eq!(
            serde_json::to_string(&request).expect("request serialises"),
            r#"{"id":7,"request":"paired_devices"}"#
        );
    }

    #[test]
    fn open_defaults_the_service_uuid_and_omits_an_absent_channel() {
        let request: Request = serde_json::from_str(
            r#"{"id":3,"request":"open","address":"AA:BB:CC:DD:EE:FF","timeout_ms":5000}"#,
        )
        .expect("open request parses");
        assert_eq!(
            request.kind,
            RequestKind::Open {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                uuid: HUAWEI_SERVICE_UUID.to_owned(),
                channel: None,
                timeout_ms: Some(5000),
            }
        );

        let encoded = serde_json::to_value(&request).expect("open request serialises");
        assert_eq!(encoded["uuid"], Value::from(HUAWEI_SERVICE_UUID));
        assert!(encoded.get("channel").is_none());
    }

    #[test]
    fn timeouts_are_optional_on_every_request_that_takes_one() {
        let services: Request = serde_json::from_str(
            r#"{"id":1,"request":"services","address":"AA:BB:CC:DD:EE:FF","timeout_ms":9000}"#,
        )
        .expect("services with a timeout parses");
        assert_eq!(
            services.kind,
            RequestKind::Services {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                timeout_ms: Some(9000),
            }
        );

        let write: Request =
            serde_json::from_str(r#"{"id":2,"request":"write","b64":"","timeout_ms":12000}"#)
                .expect("write with a timeout parses");
        assert_eq!(
            write.kind,
            RequestKind::Write {
                bytes: Payload::new(Vec::new()),
                timeout_ms: Some(12000),
            }
        );

        let scan: Request =
            serde_json::from_str(r#"{"id":3,"request":"scan"}"#).expect("scan without a timeout");
        assert_eq!(scan.kind, RequestKind::Scan { timeout_ms: None });

        let open = Request {
            id: 4,
            kind: RequestKind::Open {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                uuid: HUAWEI_SERVICE_UUID.to_owned(),
                channel: None,
                timeout_ms: None,
            },
        };
        let value = serde_json::to_value(open).expect("open serialises");
        assert!(
            value.get("timeout_ms").is_none(),
            "an omitted timeout lets the helper apply its default"
        );
    }

    #[test]
    fn an_unattributable_line_is_a_bad_request_result_with_id_zero() {
        let event = decode_event(
            r#"{"event":"result","id":0,"ok":false,"error":{"code":"bad_request","message":"bad line"}}"#,
        )
        .expect("bad_request result parses");
        match event {
            Event::Result(result) => {
                assert_eq!(result.id, 0);
                assert!(!result.ok);
                assert_eq!(
                    result.error,
                    Some(HelperError {
                        code: ErrorCode::BadRequest,
                        message: Some("bad line".to_owned()),
                    })
                );
            }
            other => panic!("expected a result event, got {other:?}"),
        }
    }

    #[test]
    fn write_and_data_carry_base64_without_line_breaks() {
        let request = Request {
            id: 9,
            kind: RequestKind::Write {
                bytes: Payload::new(b"ping".to_vec()),
                timeout_ms: None,
            },
        };
        let encoded = serde_json::to_string(&request).expect("write serialises");
        assert_eq!(encoded, r#"{"b64":"cGluZw==","id":9,"request":"write"}"#);

        let decoded: Request = serde_json::from_str(&encoded).expect("write parses");
        assert_eq!(decoded, request);

        let event = Event::Data(DataEvent {
            bytes: Payload::new(b"pong".to_vec()),
        });
        assert_eq!(
            serde_json::to_string(&event).expect("data serialises"),
            r#"{"b64":"cG9uZw==","event":"data"}"#
        );
    }

    #[test]
    fn every_request_kind_round_trips_through_the_line_codec() {
        let requests = [
            RequestKind::Diagnose {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
            },
            RequestKind::PairedDevices,
            RequestKind::Scan {
                timeout_ms: Some(1500),
            },
            RequestKind::Services {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                timeout_ms: None,
            },
            RequestKind::Bond {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                timeout_ms: Some(30_000),
            },
            RequestKind::Open {
                address: "AA:BB:CC:DD:EE:FF".to_owned(),
                uuid: HUAWEI_SERVICE_UUID.to_owned(),
                channel: Some(5),
                timeout_ms: Some(10_000),
            },
            RequestKind::Write {
                bytes: Payload::new(vec![0x00, 0xff, 0x7f]),
                timeout_ms: Some(12_000),
            },
            RequestKind::Close,
        ];
        for (index, kind) in requests.into_iter().enumerate() {
            let request = Request {
                id: u64::try_from(index + 1).expect("small index"),
                kind,
            };
            let line = encode_line(&request).expect("request encodes");
            assert!(line.ends_with('\n'));
            assert_eq!(line.matches('\n').count(), 1);
            assert_eq!(
                decode_request(&line).expect("request decodes"),
                request,
                "request {index} round trip"
            );
        }
    }

    #[test]
    fn every_event_kind_round_trips_through_the_line_codec() {
        let mut diagnosis = Map::new();
        diagnosis.insert(
            "bluetoothAuthorization".to_owned(),
            Value::from("allowedAlways"),
        );
        diagnosis.insert("controllerPowered".to_owned(), Value::from(true));
        let events = [
            Event::Hello(HelloEvent {
                version: PROTOCOL_VERSION,
                platform: "macos".to_owned(),
            }),
            Event::Result(ResultEvent {
                id: 1,
                ok: true,
                error: None,
                diagnosis: Some(diagnosis),
                devices: None,
                services: None,
                mtu: None,
                bonded: None,
                already_paired: None,
                timing: None,
            }),
            Event::Result(ResultEvent {
                id: 2,
                ok: true,
                error: None,
                diagnosis: None,
                devices: Some(vec![DeviceInfo {
                    address: "AA:BB:CC:DD:EE:FF".to_owned(),
                    name: Some("HUAWEI WATCH FIT 4".to_owned()),
                    kind: WireDeviceKind::Classic,
                }]),
                services: None,
                mtu: None,
                bonded: None,
                already_paired: None,
                timing: None,
            }),
            Event::Result(ResultEvent {
                id: 3,
                ok: true,
                error: None,
                diagnosis: None,
                devices: None,
                services: Some(vec![ServiceInfo {
                    uuid: HUAWEI_SERVICE_UUID.to_owned(),
                    name: Some("Huawei Service".to_owned()),
                    rfcomm_channel: Some(5),
                }]),
                mtu: None,
                bonded: None,
                already_paired: None,
                timing: None,
            }),
            Event::Result(ResultEvent {
                id: 4,
                ok: true,
                error: None,
                diagnosis: None,
                devices: None,
                services: None,
                mtu: Some(244),
                bonded: None,
                already_paired: None,
                timing: None,
            }),
            Event::Result(ResultEvent {
                id: 5,
                ok: false,
                error: Some(HelperError {
                    code: ErrorCode::NotOpen,
                    message: Some("no channel is open".to_owned()),
                }),
                diagnosis: None,
                devices: None,
                services: None,
                mtu: None,
                bonded: None,
                already_paired: None,
                timing: None,
            }),
            Event::Data(DataEvent {
                bytes: Payload::new(vec![1, 2, 3]),
            }),
            Event::Closed(ClosedEvent {
                reason: ClosedReason::Remote,
            }),
            Event::Error(ErrorEvent {
                code: ErrorCode::Io,
            }),
        ];
        for (index, event) in events.into_iter().enumerate() {
            let line = encode_line(&event).expect("event encodes");
            assert_eq!(
                decode_event(&line).expect("event decodes"),
                event,
                "event {index} round trip"
            );
        }
    }

    #[test]
    fn result_payload_keys_use_the_documented_names() {
        let event = Event::Result(ResultEvent {
            id: 1,
            ok: true,
            error: None,
            diagnosis: None,
            devices: None,
            services: None,
            mtu: Some(244),
            bonded: None,
            already_paired: None,
            timing: None,
        });
        let value = serde_json::to_value(event).expect("result serialises");
        assert_eq!(value["event"], Value::from("result"));
        assert_eq!(value["id"], Value::from(1));
        assert_eq!(value["ok"], Value::from(true));
        assert_eq!(value["mtu"], Value::from(244));
        assert!(value.get("error").is_none());
        assert!(
            value.get("timing").is_none(),
            "a normal helper result carries no timing object"
        );
    }

    /// The optional helper metrics are additive in protocol version 1: a client that does not know
    /// them ignores the field, and a helper that measures nothing omits it. Durations are
    /// microseconds and counts only.
    #[test]
    fn an_opt_in_write_timing_object_is_read_and_unknown_fields_are_ignored() {
        let event: Event = serde_json::from_str(
            r#"{"event":"result","id":9,"ok":true,"timing":{"command_us":1200,"fragment_us":900,"fragments":3,"future_metric":7},"future_field":true}"#,
        )
        .expect("a result with optional timing and unknown fields parses");
        let Event::Result(result) = event else {
            panic!("expected a result event");
        };
        assert_eq!(result.id, 9);
        assert_eq!(
            result.timing,
            Some(WriteTiming {
                command_us: Some(1_200),
                fragment_us: Some(900),
                fragments: Some(3),
            })
        );

        let absent: Event = serde_json::from_str(r#"{"event":"result","id":10,"ok":true}"#)
            .expect("a result without timing parses");
        let Event::Result(result) = absent else {
            panic!("expected a result event");
        };
        assert_eq!(result.timing, None);
    }

    #[test]
    fn an_empty_timing_object_is_not_mistaken_for_a_measurement() {
        assert!(WriteTiming::default().is_empty());
        assert!(
            !WriteTiming {
                fragments: Some(0),
                ..WriteTiming::default()
            }
            .is_empty()
        );
    }

    #[test]
    fn unknown_error_codes_degrade_to_unknown() {
        let event: Event = serde_json::from_str(r#"{"event":"error","code":"radio_gremlin"}"#)
            .expect("unknown code parses");
        assert_eq!(
            event,
            Event::Error(ErrorEvent {
                code: ErrorCode::Unknown
            })
        );
    }

    #[test]
    fn blank_lines_are_rejected() {
        assert!(matches!(
            decode_request(" \r\n"),
            Err(ProtocolError::EmptyLine)
        ));
    }

    #[test]
    fn a_missing_id_or_event_tag_is_rejected() {
        assert!(decode_request(r#"{"request":"close"}"#).is_err());
        assert!(decode_event(r#"{"id":1,"ok":true}"#).is_err());
    }

    #[test]
    fn payload_debug_reports_only_the_length() {
        let payload = Payload::new(b"health-data".to_vec());
        assert_eq!(format!("{payload:?}"), "Payload(len = 11)");
    }
}
