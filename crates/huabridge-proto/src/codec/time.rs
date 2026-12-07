//! `01/05` set-time request builder.
//!
//! The reference client's `DeviceConfig.TimeRequest` sends the host's Unix time and zone, and
//! `HuaweiUtil.getTimeAndZoneId` packs them as tag `01` (four big-endian seconds) and tag `02`
//! (two zone bytes). Only those first six payload bytes are meaningful; the response parser reads
//! tag `01` alone.
//!
//! The zone bytes are `[hour, minute]`. An eastern offset is its whole hours; a western one adds
//! `128`, matching the reference client's signed Java byte (`-3 h` is `0x83`, Java's `-125`). A
//! negative half-hour offset follows the reference client too: the minute byte is
//! `(offset / 60) % 60` computed on the absolute value, so `-03:30` is hour `131`, minute `30`.

use crate::tlv::{Tlv, TlvField};

/// Service id of the device-configuration family.
pub const SERVICE: u8 = 0x01;

/// Command id of the set-time write.
pub const COMMAND: u8 = 0x05;

/// Builds the `01/05` payload for one instant and local UTC offset.
///
/// `utc_offset_seconds` is seconds east of UTC (`+01:00` is `3600`, `-03:00` is `-10800`).
pub fn set_time_payload(unix_seconds: u32, utc_offset_seconds: i32) -> Vec<u8> {
    let (hour, minute) = zone_bytes(utc_offset_seconds);
    Tlv::encode(&[
        TlvField::new(0x01, unix_seconds.to_be_bytes().to_vec()),
        TlvField::new(0x02, vec![hour, minute]),
    ])
}

/// The reference client's `[hour, minute]` zone encoding.
fn zone_bytes(utc_offset_seconds: i32) -> (u8, u8) {
    let hour = if utc_offset_seconds >= 0 {
        utc_offset_seconds / 3600
    } else {
        // `-(offset / 3600) + 0x80`, e.g. `-03:00` -> `0x83`.
        -(utc_offset_seconds / 3600) + 128
    };
    let minute = (utc_offset_seconds.abs() / 60) % 60;
    (
        u8::try_from(hour).unwrap_or_default(),
        u8::try_from(minute).unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_payload_matches_the_reference_zone_encoding() {
        // 1_700_000_000 = 0x6553_f100.
        for (offset, zone) in [
            (0, [0x00, 0x00]),       // UTC
            (3600, [0x01, 0x00]),    // +01:00
            (19_800, [0x05, 0x1e]),  // +05:30
            (-10_800, [0x83, 0x00]), // -03:00
            (-12_600, [0x83, 0x1e]), // -03:30, the documented absolute-minute rule
        ] {
            let mut expected = vec![0x01, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x02, 0x02];
            expected.extend_from_slice(&zone);
            assert_eq!(
                set_time_payload(1_700_000_000, offset),
                expected,
                "offset {offset}"
            );
        }
    }
}
