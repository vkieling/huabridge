//! Redacted wire trace: tags, lengths and JSON key names only.
//!
//! Port of `HuaweiTrace` (`macos/Sources/HuaweiWatchCore/HuaweiTrace.swift`) and the trace
//! rules in `AGENTS.md`: `HUABRIDGE_TRACE=1` enables it, and values never leave the process.

use serde_json::Value;
use tracing::debug;

use crate::message::Message;
use crate::policy::Direction;
use crate::tlv::Tlv;

/// Environment variable that enables the trace.
pub const TRACE_ENV: &str = "HUABRIDGE_TRACE";

/// Pre-rename trace switch, still accepted with one deprecation line.
pub const TRACE_ENV_LEGACY: &str = "HUAWEI_FIT_TRACE";

/// One redacted trace line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TraceEvent {
    /// Whether the message was sent or received.
    pub direction: Direction,
    /// Service identifier.
    pub service: u8,
    /// Command identifier.
    pub command: u8,
    /// Payload length in bytes.
    pub payload_len: usize,
    /// TLV tags in wire order; empty when the payload is not TLV.
    pub tags: Vec<u8>,
    /// Sorted, deduplicated JSON key names found in TLV values, at most three levels deep.
    pub json_keys: Vec<String>,
}

/// True when `HUABRIDGE_TRACE=1` (or the pre-rename `HUAWEI_FIT_TRACE=1`) is set.
///
/// Port of `HuaweiTrace.enabled`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTrace.swift`).
pub fn enabled() -> bool {
    huabridge_config::env::var(TRACE_ENV, TRACE_ENV_LEGACY)
        .is_some_and(|value| value.as_encoded_bytes() == b"1")
}

/// Builds a redacted event for one message.
///
/// Port of `HuaweiTrace.log(_:_:_:_:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTrace.swift`). The Swift signature gets the direction
/// from its first argument; the Rust model carries it in the event instead of the `Message`.
pub fn summarize(direction: Direction, message: &Message) -> TraceEvent {
    let mut tags = Vec::new();
    let mut json_keys = Vec::new();

    if let Ok(tlv) = Tlv::parse(&message.payload) {
        for field in tlv.fields() {
            tags.push(field.tag);
            if let Some(keys) = json_keys_of(&field.value) {
                for key in keys {
                    if !json_keys.contains(&key) {
                        json_keys.push(key);
                    }
                }
            }
        }
    }
    json_keys.sort();

    TraceEvent {
        direction,
        service: message.service,
        command: message.command,
        payload_len: message.payload.len(),
        tags,
        json_keys,
    }
}

/// Logs one message at debug level when the trace is enabled.
///
/// Emits the same shape as the Swift trace: direction, service/command, payload length, TLV
/// tag:length pairs and JSON key names. Never emits values.
pub fn emit(direction: Direction, message: &Message) {
    if !enabled() {
        return;
    }
    let event = summarize(direction, message);
    debug!(
        direction = %event.direction,
        service = event.service,
        command = event.command,
        payload_len = event.payload_len,
        tags = ?event.tags,
        json_keys = ?event.json_keys,
        "huawei frame"
    );
}

/// Formats an event exactly like the Swift `[trace]` line.
///
/// Port of the string assembly in `HuaweiTrace.log`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTrace.swift`).
pub fn format(event: &TraceEvent) -> String {
    let mut line = format!(
        "[trace] {} {:02x}/{:02x} len={}",
        event.direction, event.service, event.command, event.payload_len
    );
    if event.tags.is_empty() && event.json_keys.is_empty() {
        line.push_str(" (not TLV)");
        return line;
    }
    line.push_str(" tlv[");
    line.push_str(
        &event
            .tags
            .iter()
            .map(|tag| format!("{tag:02x}"))
            .collect::<Vec<_>>()
            .join(", "),
    );
    if !event.json_keys.is_empty() {
        line.push_str(&format!("] json[{}]", event.json_keys.join(", ")));
        return line;
    }
    line.push(']');
    line
}

/// Collects key names from a JSON object TLV value, stripping trailing NUL padding.
///
/// Port of `HuaweiTrace.jsonShape` and `describe`
/// (`macos/Sources/HuaweiWatchCore/HuaweiTrace.swift`). Invalid JSON yields no keys.
fn json_keys_of(value: &[u8]) -> Option<Vec<String>> {
    if value.first() != Some(&b'{') {
        return None;
    }
    let end = value
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(0, |index| index + 1);
    let value: Value = serde_json::from_slice(&value[..end]).ok()?;
    let mut keys = Vec::new();
    collect_keys(&value, 0, &mut keys);
    Some(keys)
}

/// Walks a JSON value, collecting key names to a depth of three.
fn collect_keys(value: &Value, depth: usize, keys: &mut Vec<String>) {
    if depth >= 3 {
        return;
    }
    if let Value::Object(map) = value {
        for (key, child) in map {
            keys.push(key.clone());
            collect_keys(child, depth + 1, keys);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tlv::{Tlv, TlvField};

    #[test]
    fn link_parameters_request_reports_its_four_tags() {
        let message = Message::new(
            0x01,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        );
        let event = summarize(Direction::HostToWatch, &message);
        assert_eq!(event.service, 0x01);
        assert_eq!(event.command, 0x01);
        assert_eq!(event.payload_len, 8);
        assert_eq!(event.tags, vec![0x01, 0x02, 0x03, 0x04]);
        assert!(event.json_keys.is_empty());
    }

    #[test]
    fn json_values_yield_key_names_but_never_values() {
        let json = b"{\"message\":7,\"errorCode\":0,\"result\":{\"authToken\":\"secret\"}}\0\0";
        let message = Message::new(
            0x01,
            0x28,
            Tlv::encode(&[TlvField::new(0x03, json.to_vec())]),
        );
        let event = summarize(Direction::WatchToHost, &message);
        assert_eq!(event.tags, vec![0x03]);
        assert_eq!(
            event.json_keys,
            vec!["authToken", "errorCode", "message", "result"]
        );

        let line = format(&event);
        assert!(line.contains("json[authToken, errorCode, message, result]"));
        assert!(!line.contains("secret"));
        assert!(!line.contains('7'));
    }

    #[test]
    fn invalid_json_is_reported_without_keys() {
        let message = Message::new(
            0x01,
            0x28,
            Tlv::encode(&[TlvField::new(0x03, b"{\"broken\":".to_vec())]),
        );
        let event = summarize(Direction::WatchToHost, &message);
        assert_eq!(event.tags, vec![0x03]);
        assert!(event.json_keys.is_empty());
    }

    #[test]
    fn non_tlv_payloads_keep_their_length_and_no_tags() {
        let message = Message::new(0x07, 0x0b, vec![0x81, 0xff]);
        let event = summarize(Direction::WatchToHost, &message);
        assert_eq!(event.payload_len, 2);
        assert!(event.tags.is_empty());
        assert!(format(&event).ends_with("(not TLV)"));
    }
}
