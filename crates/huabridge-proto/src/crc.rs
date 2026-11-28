//! CRC16 used by every Huawei frame.

/// Calculates the Huawei CRC16 with an initial value of zero.
///
/// Port of `HuaweiCRC16.calculate` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`);
/// matches Gadgetbridge `CheckSums.getCRC16(data, 0x0000)`.
pub fn crc16(bytes: &[u8]) -> u16 {
    crc16_with_initial(bytes, 0)
}

/// Calculates the Huawei CRC16 starting from `initial`.
///
/// Port of `HuaweiCRC16.calculate(_:initialValue:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
pub fn crc16_with_initial(bytes: &[u8], initial: u16) -> u16 {
    let mut crc = u32::from(initial);
    for &byte in bytes {
        crc = ((crc >> 8) | (crc << 8)) & 0xffff;
        crc ^= u32::from(byte);
        crc ^= (crc & 0xff) >> 4;
        crc ^= (crc << 12) & 0xffff;
        crc ^= ((crc & 0xff) << 5) & 0xffff;
    }
    // The 16-bit mask above keeps the value in range.
    crc as u16
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc16_matches_known_huawei_request_vector() {
        // Same frame as ProtocolTests.testCRC16MatchesKnownHuaweiRequestVector.
        let request = [
            0x5a, 0x00, 0x0b, 0x00, 0x01, 0x01, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00,
        ];
        assert_eq!(crc16(&request), 0xf13b);
    }

    #[test]
    fn crc16_is_defined_for_an_initial_value() {
        // Feeding the bytes one by one must produce the same result as a single pass.
        let bytes = [0x01, 0x02, 0x03, 0x04, 0x05];
        let all_at_once = crc16(&bytes);
        let staged = crc16_with_initial(&bytes[..2], 0);
        let staged = crc16_with_initial(&bytes[2..], staged);
        assert_eq!(all_at_once, staged);
    }
}
