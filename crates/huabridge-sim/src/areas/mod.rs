//! Simulator area responders: capabilities, device, activity, sleep and workouts, plus files,
//! P2P and the remaining areas.
//!
//! Every responder is an independent implementation of the watch side: payloads are encoded from
//! the layouts in `docs/data/`, never with `huabridge_proto::codec`. The only shared primitives are
//! the TLV container format and the message type.

pub mod activity;
pub mod capabilities;
pub mod device;
pub mod files;
pub mod other;
pub mod p2p;
pub mod sleep;
pub mod workouts;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use crate::SimContext;

/// `0x7F` result: the command was served.
pub const RESULT_OK: u32 = 100_000;
/// `0x7F` result the Fit 4 returns for `01/07` and `01/08` when they are not encrypted.
pub const RESULT_NEEDS_ENCRYPTION: u32 = 100_010;
/// `0x7F` result the watch returns after a session has run too long.
pub const RESULT_SESSION_TOO_LONG: u32 = 100_004;
/// `0x7F` result the watch uses for "no data in this window" (workout count and sections).
pub const RESULT_NO_DATA: u32 = 0x0001_E079;

/// Commands one connection may serve before the watch starts refusing them.
///
/// The real limit is undocumented; the Swift fetcher avoids it by opening one connection per
/// area and the plan exercises the rejection deliberately. 4 096 is far above one area's read loop
/// and far below a runaway one, so a client that never reconnects fails visibly.
pub const SESSION_COMMAND_LIMIT: u32 = 4_096;

/// Builds an `0x7F` error payload.
pub(crate) fn error_payload(code: u32) -> Vec<u8> {
    Tlv::encode(&[TlvField::new(0x7f, code.to_be_bytes())])
}

/// Builds the reply that echoes the request's service and command with an `0x7F` error.
pub(crate) fn error_reply(request: &Message, code: u32) -> Message {
    Message::new(request.service, request.command, error_payload(code))
}

/// Returns the session-too-long reply when the connection has served its limit.
pub(crate) fn session_too_long(request: &Message, context: &SimContext) -> Option<Vec<Message>> {
    if context.commands_served >= SESSION_COMMAND_LIMIT {
        Some(vec![error_reply(request, RESULT_SESSION_TOO_LONG)])
    } else {
        None
    }
}

/// Parses a request payload, treating a malformed body as unanswerable.
pub(crate) fn request_tlv(request: &Message) -> Option<Tlv> {
    Tlv::parse(&request.payload).ok()
}

/// Big-endian unsigned integer of at most four bytes, as every Huawei tag stores it.
pub(crate) fn be_int(bytes: &[u8]) -> Option<u32> {
    if bytes.is_empty() || bytes.len() > 4 {
        return None;
    }
    let mut value = 0_u32;
    for &byte in bytes {
        value = (value << 8) | u32::from(byte);
    }
    Some(value)
}

/// Two-byte big-endian encoding.
pub(crate) fn be16(value: u16) -> [u8; 2] {
    value.to_be_bytes()
}

/// Four-byte big-endian encoding.
pub(crate) fn be32(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}

/// Wraps already-encoded fields in one container field.
pub(crate) fn container(tag: u8, fields: &[TlvField]) -> TlvField {
    TlvField::new(tag, Tlv::encode(fields))
}

/// `07/0A` and `07/0C`: `81 { 02 count }`.
pub(crate) fn count_reply(command: u8, count: usize) -> Message {
    let count = u16::try_from(count).unwrap_or(u16::MAX);
    Message::new(
        0x07,
        command,
        Tlv::encode(&[container(0x81, &[TlvField::new(0x02, be16(count))])]),
    )
}
