//! Shared codec helpers (big-endian reads, ordered-map lookups). Lane A.
//!
//! Port of the TLV helpers in `HuaweiDataEncoding`
//! (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`); the unified `0x7f` result
//! tag is specified by `docs/data/capabilities.md` ("`0x7f` in a response is the unified
//! error/result code; `0x000186A0` (100000) is OK").

use std::fmt;

use thiserror::Error;

use crate::error::ProtoError;
use crate::tlv::{Tlv, TlvField};

/// Tag carrying the unified error/result code in watch replies.
///
/// Port of `HuaweiDataEncoding.checkError` (`HuaweiDataEncoding.swift`); the tag is documented
/// in `docs/data/capabilities.md`.
pub const RESULT_TAG: u8 = 0x7f;

/// Result code that means "OK" (`0x000186A0`, 100000).
pub const OK_CODE: u32 = 0x0001_86a0;

/// A watch result code from tag `0x7f`.
///
/// Every other code is a rejection; the named constants cover the ones the reference and
/// `docs/data/fit4-observed.md` act on. The remaining values are kept verbatim so a caller can
/// report them without losing information.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WatchError(pub u32);

impl WatchError {
    /// The transaction needs the encryption envelope before the watch answers.
    ///
    /// Documented Fit 4 quirk: `01/07` and `01/08` sent plaintext return this code
    /// (`docs/data/fit4-observed.md`, `docs/data/device.md`).
    pub const NEEDS_ENCRYPTION: Self = Self(0x0001_86aa);

    /// The requested session/window is longer than the watch accepts.
    pub const SESSION_TOO_LONG: Self = Self(0x0001_86a4);

    /// The requested workout/data window is too wide.
    ///
    /// `docs/data/fit4-observed.md` treats it as "no workouts" for a very wide range.
    pub const WINDOW_TOO_WIDE: Self = Self(0x0001_e079);

    /// The watch has no data for the requested file and window.
    ///
    /// Observed 2026-11-22 on the Fit 4 for `sequence_data` with a 30-day window; treated as no
    /// data, so the legacy `sleep_state.bin` fallback runs (`docs/data/files.md`).
    pub const NO_DATA: Self = Self(0x0002_3281);

    /// The raw numeric code.
    #[must_use]
    pub const fn code(self) -> u32 {
        self.0
    }
}

impl fmt::Display for WatchError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "0x{:08x}", self.0)
    }
}

/// Error produced by the data-encoding helpers.
///
/// Port of `HuaweiDataError.watchError` (`HuaweiDataEncoding.swift`).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum EncodingError {
    /// The watch answered with a non-OK `0x7f` result code.
    #[error("The watch rejected {request} ({code}).")]
    Watch {
        /// The code the watch returned.
        code: WatchError,
        /// The request label used by the reference (`01/07`, `17/07`, …).
        request: String,
    },
}

/// Encodes the low `width` bytes of an unsigned integer, big-endian.
///
/// Port of `HuaweiDataEncoding.bigEndian(_:width:)` (`HuaweiDataEncoding.swift`). Widths above
/// eight yield all eight bytes; a width of zero yields nothing, matching Swift's `suffix(width)`.
#[must_use]
pub fn big_endian(value: u64, width: usize) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let keep = width.min(bytes.len());
    bytes[bytes.len() - keep..].to_vec()
}

/// Reads a big-endian unsigned integer of up to eight bytes.
///
/// Port of `HuaweiDataEncoding.int(_:)` (`HuaweiDataEncoding.swift`). The Swift version converts
/// the accumulated `UInt64` to `Int`, which traps for values above `Int.max`; returning `u64`
/// keeps the helper panic-free without changing any value that occurs on the wire.
#[must_use]
pub fn int(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    Some(
        bytes
            .iter()
            .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte)),
    )
}

/// Reads a big-endian signed 32-bit integer from the first `width` bytes.
///
/// Port of `HuaweiDataEncoding.signedInt(_:width:)` (`HuaweiDataEncoding.swift`).
#[must_use]
pub fn signed_int(bytes: &[u8], width: usize) -> Option<i32> {
    if width > 4 || bytes.len() < width {
        return None;
    }
    if width == 0 {
        return Some(0);
    }
    let value = bytes[..width]
        .iter()
        .fold(0_u32, |value, byte| (value << 8) | u32::from(*byte));
    let shift = (4 - width) * 8;
    Some(((value << shift) as i32) >> shift)
}

/// Reads a big-endian IEEE-754 double from exactly eight bytes.
///
/// Port of `HuaweiDataEncoding.double(_:)` (`HuaweiDataEncoding.swift`).
#[must_use]
pub fn double(bytes: &[u8]) -> Option<f64> {
    let value = int(bytes)?;
    if bytes.len() != 8 {
        return None;
    }
    Some(f64::from_bits(value))
}

/// Decodes a UTF-8 string value.
///
/// Port of `HuaweiDataEncoding.string(_:)` (`HuaweiDataEncoding.swift`).
#[must_use]
pub fn string(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok()
}

/// Decodes a boolean: any non-zero integer is true.
///
/// Port of `HuaweiDataEncoding.bool(_:)` (`HuaweiDataEncoding.swift`).
#[must_use]
pub fn bool(bytes: &[u8]) -> Option<bool> {
    int(bytes).map(|value| value != 0)
}

/// Parses every value of `tag` as a nested TLV container.
///
/// Port of `HuaweiDataEncoding.nested(_:tag:)` (`HuaweiDataEncoding.swift`). The reply is a list
/// because a reply may carry several containers with the same tag.
pub fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, ProtoError> {
    tlv.all(tag).map(Tlv::parse).collect()
}

/// Wraps already-encoded `fields` in one container field.
///
/// Port of `HuaweiDataEncoding.container(_:_:)` (`HuaweiDataEncoding.swift`).
#[must_use]
pub fn container(tag: u8, fields: &[TlvField]) -> Vec<u8> {
    Tlv::encode(&[TlvField::new(tag, Tlv::encode(fields))])
}

/// Checks the unified `0x7f` result tag, if present.
///
/// Port of `HuaweiDataEncoding.checkError(_:request:)` (`HuaweiDataEncoding.swift`). A missing
/// tag or a value that is not a 1–8 byte integer is not an error, exactly like the Swift guard.
pub fn check_error(tlv: &Tlv, request: &str) -> Result<(), EncodingError> {
    let Some(raw) = tlv.first(RESULT_TAG) else {
        return Ok(());
    };
    let Some(code) = int(raw) else {
        return Ok(());
    };
    if code == u64::from(OK_CODE) {
        return Ok(());
    }
    // The Swift code truncates through `UInt32(code)`; keep that projection but saturate instead
    // of trapping for codes that cannot occur in a four-byte field.
    let code = u32::try_from(code).unwrap_or(u32::MAX);
    Err(EncodingError::Watch {
        code: WatchError(code),
        request: request.to_owned(),
    })
}

/// Formats a protocol timestamp as ISO-8601 UTC, as the readers print it.
///
/// Port of `HuaweiDataEncoding.iso(_:)` (`HuaweiDataEncoding.swift`). Swift's
/// `ISO8601DateFormatter` produces `2023-11-14T22:13:20Z`; `None` means the value is outside the
/// range `chrono` can represent.
#[must_use]
pub fn iso(unix_seconds: i64) -> Option<String> {
    chrono::DateTime::<chrono::Utc>::from_timestamp(unix_seconds, 0)
        .map(|time| time.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn big_endian_matches_swift_suffix_widths() {
        // HuaweiDataEncoding.bigEndian(_:width:).
        assert_eq!(big_endian(0x1234, 2), vec![0x12, 0x34]);
        assert_eq!(big_endian(0x1234, 1), vec![0x34]);
        assert_eq!(big_endian(0x1234, 4), vec![0x00, 0x00, 0x12, 0x34]);
        assert_eq!(big_endian(0x1234, 0), Vec::<u8>::new());
        assert_eq!(big_endian(0x1234, 9).len(), 8);
    }

    #[test]
    fn int_reads_big_endian_and_rejects_wide_values() {
        // HuaweiDataEncoding.int(_:).
        assert_eq!(int(&[0x00, 0x01, 0xe0, 0x79]), Some(123_001));
        assert_eq!(int(&[]), None);
        assert_eq!(int(&[0; 9]), None);
    }

    #[test]
    fn signed_int_takes_the_requested_prefix() {
        // HuaweiDataEncoding.signedInt(_:width:).
        assert_eq!(signed_int(&[0xff, 0xff, 0xff, 0xff], 4), Some(-1));
        assert_eq!(signed_int(&[0x80, 0x00], 2), Some(-32_768));
        assert_eq!(signed_int(&[0x00], 2), None);
        assert_eq!(signed_int(&[0x00, 0x00, 0x00, 0x00, 0x00], 5), None);
    }

    #[test]
    fn double_and_boolean_decode_swift_values() {
        // HuaweiDataEncoding.double(_:) and bool(_:).
        assert_eq!(double(&1.5_f64.to_be_bytes()), Some(1.5));
        assert_eq!(double(&[0; 7]), None);
        assert_eq!(bool(&[0x00]), Some(false));
        assert_eq!(bool(&[0x00, 0x01]), Some(true));
        assert_eq!(bool(&[]), None);
    }

    #[test]
    fn check_error_accepts_ok_and_rejects_known_codes() {
        // HuaweiDataEncoding.checkError; codec.error-7f fixtures.
        let ok = Tlv::from_fields([TlvField::new(0x7f, big_endian(u64::from(OK_CODE), 4))]);
        assert_eq!(check_error(&ok, "07/03"), Ok(()));

        let rejected = Tlv::from_fields([TlvField::new(
            0x7f,
            big_endian(u64::from(WatchError::NEEDS_ENCRYPTION.code()), 4),
        )]);
        assert_eq!(
            check_error(&rejected, "01/07"),
            Err(EncodingError::Watch {
                code: WatchError::NEEDS_ENCRYPTION,
                request: "01/07".to_owned()
            })
        );
        assert_eq!(
            check_error(&rejected, "01/07")
                .expect_err("rejected")
                .to_string(),
            "The watch rejected 01/07 (0x000186aa)."
        );
        assert_eq!(check_error(&Tlv::default(), "07/03"), Ok(()));
    }

    #[test]
    fn container_nests_already_encoded_fields() {
        // HuaweiDataEncoding.container(_:_:).
        let inner = Tlv::encode(&[TlvField::new(0x02, vec![0x01])]);
        let encoded = container(0x81, &[TlvField::new(0x02, vec![0x01])]);
        assert_eq!(encoded, {
            let mut expected = vec![0x81, 0x03];
            expected.extend_from_slice(&inner);
            expected
        });
        let parsed = Tlv::parse(&encoded).expect("valid TLV");
        assert_eq!(nested(&parsed, 0x81).expect("nested").len(), 1);
    }

    #[test]
    fn iso_formats_utc_seconds() {
        // HuaweiDataEncoding.iso(_:).
        assert_eq!(iso(1_700_000_000).as_deref(), Some("2023-11-14T22:13:20Z"));
    }
}
