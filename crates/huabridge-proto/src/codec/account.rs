//! The same-account command (`1a/05`). Lane A.
//!
//! Port of `HuaweiAccountCommand` and `HuaweiAccountID`
//! (`macos/Sources/HuaweiWatchCore/HuaweiAccountCommand.swift`); spec:
//! `devices/huawei/packets/AccountRelated.java` (`SendExtendedAccountToDevice`) and
//! `service/devices/huawei/requests/SendExtendedAccountRequest.java`.
//!
//! The reply has never been observed (`docs/fit4-connection-flow.md`, "Open points"), so it is
//! parsed for well-formedness and reported as [`AccountResponseAssessment::ReceivedButUnclassified`]
//! exactly like Gadgetbridge, which logs it without interpreting it.

use thiserror::Error;

use crate::codec::capabilities::Capabilities;
use crate::error::ProtoError;
use crate::tlv::{Tlv, TlvField};

/// Service id of the account family.
pub const SERVICE: u8 = 0x1a;

/// Command id of the extended same-account command.
pub const COMMAND: u8 = 0x05;

/// The command id that must be advertised for account judgment.
pub const JUDGMENT_COMMAND: u8 = 0x05;

/// The command id that must be advertised for account switching.
pub const SWITCH_COMMAND: u8 = 0x06;

/// Expanded-capability bit that enables the tag-`03` pairing optimization.
pub const DIFF_ACCOUNT_PAIRING_OPTIMIZATION_BIT: u16 = 0x00ac;

/// The longest accepted account id.
///
/// Port of `HuaweiAccountID.maximumLength` (`HuaweiAccountCommand.swift`). This is an input-sanity
/// bound, not a Huawei protocol limit; the id is never truncated.
pub const MAXIMUM_ACCOUNT_ID_LENGTH: usize = 64;

/// Error produced while building the account command.
///
/// Port of `HuaweiAccountCommandError` (`HuaweiAccountCommand.swift`).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AccountCommandError {
    /// The account id is empty, longer than 64 bytes, or not ASCII decimal digits.
    #[error("Huawei account ID must contain 1–64 ASCII decimal digits.")]
    InvalidAccountId,
    /// The watch has not advertised both account commands.
    #[error("The watch has not advertised both required account-pairing commands.")]
    UnsupportedCapabilities,
}

/// Result of looking at the `1a/05` reply.
///
/// Port of `HuaweiAccountResponseAssessment` (`HuaweiAccountCommand.swift`). Receipt alone must
/// not be presented as accepted account identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountResponseAssessment {
    /// The packet was well-formed TLV, but no result/status field is known.
    ReceivedButUnclassified,
}

impl AccountResponseAssessment {
    /// The stable name used by the fixture export.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ReceivedButUnclassified => "receivedButUnclassified",
        }
    }
}

/// Returns true when `value` is 1–64 ASCII decimal digits.
///
/// Port of `HuaweiAccountID.isValid(_:)` (`HuaweiAccountCommand.swift`).
#[must_use]
pub fn is_valid_account_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAXIMUM_ACCOUNT_ID_LENGTH
        && bytes.iter().all(u8::is_ascii_digit)
}

/// Masks an account id for output: the last four digits are visible when available.
///
/// Port of `HuaweiAccountID.masked(_:)` (`HuaweiAccountCommand.swift`).
#[must_use]
pub fn masked_account_id(value: &str) -> String {
    if !is_valid_account_id(value) {
        return "not configured".to_owned();
    }
    let count = value.len();
    let visible = if count > 4 { 4 } else { 0 };
    let mut masked = "•".repeat(count - visible);
    if visible > 0 {
        masked.push_str(&value[count - visible..]);
    }
    masked
}

/// Builds the `1a/05` request payload.
///
/// Port of `HuaweiAccountCommand.requestPayload(accountID:capabilities:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAccountCommand.swift`); spec:
/// `devices/huawei/packets/AccountRelated.java` (`SendExtendedAccountToDevice.Request`).
///
/// The id is checked before the capability gate, matching the Swift order. Tag `03` is only
/// appended when expanded capability `0xac` is advertised.
pub fn request_payload(
    account_id: &str,
    capabilities: &Capabilities,
) -> Result<Vec<u8>, AccountCommandError> {
    if !is_valid_account_id(account_id) {
        return Err(AccountCommandError::InvalidAccountId);
    }
    if !capabilities.supports_same_account_pairing() {
        return Err(AccountCommandError::UnsupportedCapabilities);
    }

    let mut fields = vec![TlvField::new(0x01, Tlv::encode_string(account_id))];
    if capabilities.supports_diff_account_pairing_optimization() {
        fields.push(TlvField::new(0x03, [0x01]));
    }
    Ok(Tlv::encode(&fields))
}

/// Parses the `1a/05` reply without inferring an acceptance state.
///
/// Port of `HuaweiAccountCommand.assessResponse(_:)` (`HuaweiAccountCommand.swift`); spec:
/// `service/devices/huawei/requests/SendExtendedAccountRequest.java` (`processResponse` only logs).
/// Gadgetbridge currently accepts the packet without parsing any result/status field, and the
/// reply has not been captured on a Fit 4, so any well-formed TLV is unclassified.
pub fn assess_response(payload: &[u8]) -> Result<AccountResponseAssessment, ProtoError> {
    Tlv::parse(payload)?;
    Ok(AccountResponseAssessment::ReceivedButUnclassified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn pairing_capabilities(optimized: bool) -> Capabilities {
        Capabilities::new(
            [SERVICE],
            [(SERVICE, BTreeSet::from([JUDGMENT_COMMAND, SWITCH_COMMAND]))],
            if optimized {
                BTreeSet::from([DIFF_ACCOUNT_PAIRING_OPTIMIZATION_BIT])
            } else {
                BTreeSet::new()
            },
        )
    }

    #[test]
    fn request_keeps_a_twenty_digit_id_and_gates_tag_03() {
        // codec.account fixtures; AuthenticationAndAccountTests.
        let basic = request_payload("12345678901234567890", &pairing_capabilities(false))
            .expect("valid request");
        assert_eq!(
            basic,
            vec![
                0x01, 0x14, 0x31, 0x32, 0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30, 0x31, 0x32,
                0x33, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x30,
            ]
        );

        let optimized = request_payload("12345678901234567", &pairing_capabilities(true))
            .expect("valid request");
        let mut expected = vec![0x01, 0x11];
        expected.extend_from_slice(b"12345678901234567");
        expected.extend_from_slice(&[0x03, 0x01, 0x01]);
        assert_eq!(optimized, expected);
    }

    #[test]
    fn request_rejects_bad_ids_and_missing_switch() {
        // HuaweiAccountCommandError.
        assert_eq!(
            request_payload("account-id", &pairing_capabilities(false)),
            Err(AccountCommandError::InvalidAccountId)
        );
        let only_judgment = Capabilities::new(
            [SERVICE],
            [(SERVICE, BTreeSet::from([JUDGMENT_COMMAND]))],
            BTreeSet::new(),
        );
        assert_eq!(
            request_payload("12345678901234567", &only_judgment),
            Err(AccountCommandError::UnsupportedCapabilities)
        );
    }

    #[test]
    fn account_id_bounds_and_masking_are_reported_without_the_id() {
        assert!(is_valid_account_id("12345678901234567"));
        assert!(!is_valid_account_id(""));
        assert!(is_valid_account_id(&"1".repeat(MAXIMUM_ACCOUNT_ID_LENGTH)));
        assert!(!is_valid_account_id(
            &"1".repeat(MAXIMUM_ACCOUNT_ID_LENGTH + 1)
        ));
        assert_eq!(masked_account_id("12345678901234567"), "•••••••••••••4567");
        assert_eq!(masked_account_id("1234"), "••••");
        assert_eq!(masked_account_id("nope"), "not configured");
    }

    #[test]
    fn any_well_formed_reply_stays_unclassified() {
        assert_eq!(
            assess_response(&[]),
            Ok(AccountResponseAssessment::ReceivedButUnclassified)
        );
        assert_eq!(
            AccountResponseAssessment::ReceivedButUnclassified.as_str(),
            "receivedButUnclassified"
        );
    }
}
