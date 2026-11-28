//! Sans-IO implementation of the Huawei watch wire protocol.
//!
//! Owner: lane A (link/capabilities), lane B1/B2 (crypto/auth), lanes C1–C4 (codecs and
//! parsers), Phase 0a (CRC, TLV, frames, command policy, trace). No Bluetooth or filesystem
//! access lives here; every module is pure byte handling so it can be reused by the CLI, the
//! desktop app and `huabridge-sim`.
#![allow(unused_crate_dependencies)]
#![forbid(unsafe_code)]

pub mod auth;
pub mod codec;
pub mod crc;
pub mod crypto;
pub mod error;
pub mod frame;
pub mod message;
pub mod parsers;
pub mod policy;
pub mod tlv;
pub mod trace;

pub use error::ProtoError;
pub use frame::{FrameDecoder, encode as encode_frames};
pub use message::Message;
pub use tlv::Tlv;
