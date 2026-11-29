//! Shared test-only helpers for the core area responders.
//!
//! The decoders here are written from `docs/data/*.md` and the Swift readers, not from the
//! simulator's encoders. Every responder suite first proves its decoder against a Swift-generated
//! fixture and only then applies it to the simulator's replies.

#![allow(dead_code, reason = "shared helpers are not used by every test binary")]
#![allow(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "test code asserts with unwrap/expect/panic"
)]

use std::sync::Arc;

use chrono::{DateTime, Utc};
use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;
use rand::SeedableRng;
use rand_chacha::ChaCha20Rng;

pub use huabridge_sim::dataset::SimDataset;
pub use huabridge_sim::{Responder, Scenario, SimContext};

/// Fixed wall clock used by every suite: 2023-11-14T22:13:20Z.
pub const NOW_EPOCH: i64 = 1_700_000_000;

/// The `now` every test passes to [`SimDataset::generate`].
#[must_use]
pub fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(NOW_EPOCH, 0).expect("valid fixed clock")
}

/// Generates the shared dataset for `seed`.
#[must_use]
pub fn dataset(seed: u64) -> Arc<SimDataset> {
    Arc::new(SimDataset::generate(seed, now()))
}

/// A simulator context with a fresh deterministic RNG.
#[must_use]
pub fn context(encrypted: bool) -> SimContext {
    SimContext {
        now: now(),
        encrypted,
        rng: ChaCha20Rng::seed_from_u64(1),
        commands_served: 0,
        scenario: Scenario::Default,
        model: huabridge_sim::SimModel::WatchFit4,
    }
}

/// Builds a decoded request message.
#[must_use]
pub fn request(service: u8, command: u8, payload: impl Into<Vec<u8>>) -> Message {
    Message::new(service, command, payload)
}

/// Runs one responder and returns its single reply.
pub fn handle_single<R: Responder>(
    responder: &mut R,
    request: &Message,
    context: &mut SimContext,
) -> Message {
    let mut replies = responder.handle(request, context).unwrap_or_else(|| {
        panic!(
            "{:02x}/{:02x} is not handled",
            request.service, request.command
        )
    });
    assert_eq!(replies.len(), 1, "expected exactly one reply");
    replies.remove(0)
}

/// Returns `Ok(())` when `condition` holds, otherwise a fixture-style failure message.
pub fn check(condition: bool, message: &str) -> Result<(), String> {
    if condition {
        Ok(())
    } else {
        Err(message.to_owned())
    }
}

/// Parses a reply payload as TLV.
pub fn tlv(payload: &[u8]) -> Tlv {
    Tlv::parse(payload).expect("reply payload is TLV")
}

/// Parses every container field with `tag`.
pub fn containers(tlv: &Tlv, tag: u8) -> Vec<Tlv> {
    tlv.all(tag)
        .map(|value| Tlv::parse(value).expect("container is TLV"))
        .collect()
}

/// Reads an unsigned big-endian integer of one to four bytes.
pub fn int(bytes: &[u8]) -> u32 {
    assert!(!bytes.is_empty() && bytes.len() <= 4, "integer width");
    bytes
        .iter()
        .fold(0_u32, |value, &byte| (value << 8) | u32::from(byte))
}

/// Reads a two-byte unsigned integer.
pub fn int16(bytes: &[u8]) -> u16 {
    u16::try_from(int(bytes)).expect("two-byte integer")
}

/// Reads a signed four-byte big-endian integer (elevation fields).
pub fn signed32(bytes: &[u8]) -> i32 {
    let mut padded = [0_u8; 4];
    let start = 4 - bytes.len();
    padded[start..].copy_from_slice(bytes);
    i32::from_be_bytes(padded)
}

/// Reads a UTF-8 string value.
pub fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).expect("UTF-8 value")
}

/// Reads the `0x7F` result code, when the reply carries one.
#[must_use]
pub fn result_code(message: &Message) -> Option<u32> {
    tlv(&message.payload).first(0x7f).map(int)
}

/// Asserts that a reply is not an `0x7F` error.
pub fn assert_ok(message: &Message) {
    if let Some(code) = result_code(message) {
        panic!(
            "{:02x}/{:02x} returned 0x{code:08x}",
            message.service, message.command
        );
    }
}
