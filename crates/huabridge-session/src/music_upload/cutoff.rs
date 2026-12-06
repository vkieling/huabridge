//! The watch's refusal codes: the `28/02` status text and the plaintext `28/06` cut-off marker.

use huabridge_proto::tlv::Tlv;

/// The `0x7f` code in a watch cut-off frame, when the payload is a plaintext TLV with one.
///
/// The `0x7f` code is optional: a frame without the tag is still a cut-off.
pub(super) fn plaintext_cutoff_code(payload: &[u8]) -> Option<u32> {
    let tlv = Tlv::parse(payload).ok()?;
    let value = tlv.first(0x7f)?;
    if value.is_empty() || value.len() > 4 {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0_u32, |number, byte| (number << 8) | u32::from(*byte)),
    )
}

#[cfg(test)]
mod tests {
    use super::super::CutoffCode;
    use super::*;

    #[test]
    fn a_cutoff_code_is_read_from_a_plaintext_seven_f_error_tlv() {
        // `7f` with a four-byte value, exactly the 6-byte payload of the live burst.
        assert_eq!(
            plaintext_cutoff_code(&[0x7f, 0x04, 0x00, 0x01, 0x86, 0xa4]),
            Some(0x0001_86a4)
        );
        assert_eq!(
            plaintext_cutoff_code(&[0x7f, 0x01, 0x05]),
            Some(5),
            "a one-byte value is read the same way"
        );
        assert_eq!(plaintext_cutoff_code(&[0x01, 0x00]), None);
        assert_eq!(plaintext_cutoff_code(&[]), None);
        assert_eq!(plaintext_cutoff_code(&[0xff, 0xff, 0xff]), None);
        assert_eq!(
            CutoffCode(Some(0x0001_86a4)).to_string(),
            ", 28/06 error 0x000186a4"
        );
        assert_eq!(CutoffCode(None).to_string(), "");
    }
}
