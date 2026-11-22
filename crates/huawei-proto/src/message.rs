//! One decoded Huawei message: service id, command id and payload.

use crate::error::ProtoError;
use crate::tlv::Tlv;

/// A decoded Huawei message.
///
/// Port of `HuaweiMessage` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`); spec:
/// `devices/huawei/HuaweiPacket.java` (`serviceId`, `commandId`, TLV body).
///
/// The Swift type keeps the raw wire bytes for `--capture`; the Rust model deliberately drops
/// them because captures are written by the transport layer before decoding.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Message {
    /// Service identifier, the first content byte of a frame.
    pub service: u8,
    /// Command identifier, the second content byte of a frame.
    pub command: u8,
    /// Everything after the service and command bytes.
    pub payload: Vec<u8>,
}

impl Message {
    /// Creates a message from its three wire fields.
    pub fn new(service: u8, command: u8, payload: impl Into<Vec<u8>>) -> Self {
        Self {
            service,
            command,
            payload: payload.into(),
        }
    }

    /// Parses the payload as TLV, as every Huawei command body is encoded.
    ///
    /// Port of `HuaweiMessage.payload` readers plus `HuaweiTLV.parse`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    pub fn tlv(&self) -> Result<Tlv, ProtoError> {
        Tlv::parse(&self.payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tlv_reads_the_payload() {
        let message = Message::new(0x01, 0x01, [0x01, 0x00, 0x02, 0x00]);
        let tlv = message.tlv().expect("payload is TLV");
        assert_eq!(tlv.fields().len(), 2);
        assert_eq!(tlv.first(0x02), Some([].as_slice()));
    }

    #[test]
    fn tlv_reports_a_truncated_payload() {
        let message = Message::new(0x01, 0x01, [0x01, 0x02, 0xff]);
        assert!(message.tlv().is_err());
    }
}
