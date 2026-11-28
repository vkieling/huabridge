//! Errors shared by the protocol modules.

use thiserror::Error;

/// Error produced while encoding, decoding or interpreting Huawei protocol data.
///
/// Port of `HuaweiProtocolError` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`);
/// spec: `devices/huawei/HuaweiPacket.java`.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ProtoError {
    /// A packet violates the wire format (bad length, truncated value, unexpected marker).
    #[error("malformed Huawei packet: {0}")]
    Malformed(String),
    /// A packet uses a feature this implementation does not support.
    #[error("unsupported Huawei packet: {0}")]
    Unsupported(String),
    /// CRC16 mismatch between the received and the calculated checksum.
    #[error("Huawei packet CRC mismatch (received 0x{expected:04x}, calculated 0x{actual:04x})")]
    Checksum { expected: u16, actual: u16 },
    /// The function is declared for a later feature and intentionally empty today.
    #[error("not implemented yet: {0}")]
    Unimplemented(&'static str),
}
