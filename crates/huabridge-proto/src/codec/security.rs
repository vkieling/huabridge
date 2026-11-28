//! Security negotiation and encrypted-envelope codecs. Lane A.
//!
//! Port of `HuaweiSecurityNegotiation` and `HuaweiAuthenticationPathSelector`
//! (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`) and of the DeviceStatus part of
//! `HuaweiAuthenticationExchanges` (`HuaweiAuthenticationExchanges.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` (`SecurityNegotiation`) and
//! `service/devices/huawei/requests/{GetSecurityNegotiationRequest,GetDeviceStatusRequest}.java`.

use std::fmt;

use thiserror::Error;

use crate::error::ProtoError;
use crate::tlv::{Tlv, TlvField};

/// Service id of the device-configuration family.
pub const SERVICE: u8 = 0x01;

/// Command id of the security negotiation (`01/33`).
pub const NEGOTIATION_COMMAND: u8 = 0x33;

/// Command id of the unauthenticated DeviceStatus exchange (`01/16`).
pub const DEVICE_STATUS_COMMAND: u8 = 0x16;

/// Error produced by the security codecs.
///
/// Port of `HuaweiAuthenticationError` and `HuaweiAuthenticationExchangeError`
/// (`HuaweiAuthentication.swift`, `HuaweiAuthenticationExchanges.swift`). The variants keep the
/// Swift case names so fixture `kind` values can be asserted directly.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SecurityError {
    /// The TLV itself could not be parsed.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
    /// The negotiation reply has an unexpected shape.
    #[error("Malformed Huawei authentication response: {0}")]
    MalformedResponse(String),
    /// A DeviceStatus or other authentication-exchange packet has an unexpected shape.
    #[error("Malformed Huawei authentication exchange: {0}")]
    MalformedPacket(String),
    /// Gadgetbridge only accepts the DeviceStatus values 0 and 1.
    #[error("Huawei DeviceStatus returned unrecognized value 0x{0:02x}.")]
    AmbiguousDeviceStatus(u8),
    /// The link parameters advertised a support type this implementation does not know.
    #[error("Unsupported Huawei authentication support mode 0x{0:02x}.")]
    UnsupportedMode(u8),
    /// The watch negotiated an authentication type that has no known path.
    #[error("Unsupported negotiated Huawei authentication type 0x{0:x}.")]
    UnsupportedNegotiatedType(i32),
}

/// The security negotiation reply (`01/33`).
///
/// Port of `HuaweiSecurityNegotiationResult` (`HuaweiAuthentication.swift`). The response nonce is
/// key material: `Debug` reports its length only and the buffer is zeroed when dropped.
#[derive(Clone, PartialEq, Eq)]
pub struct SecurityNegotiationResult {
    /// Gadgetbridge's `authType`; `-1` when the reply carried none of tags `01`/`02`/`7f`.
    pub negotiated_auth_type: i32,
    response_nonce: Option<Vec<u8>>,
}

impl SecurityNegotiationResult {
    /// The response nonce from tag `03`, when the watch sent one.
    #[must_use]
    pub fn response_nonce(&self) -> Option<&[u8]> {
        self.response_nonce.as_deref()
    }
}

impl fmt::Debug for SecurityNegotiationResult {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SecurityNegotiationResult")
            .field("negotiated_auth_type", &self.negotiated_auth_type)
            .field(
                "response_nonce",
                &self
                    .response_nonce
                    .as_ref()
                    .map(|nonce| format!("[REDACTED; {}]", nonce.len())),
            )
            .finish()
    }
}

impl Drop for SecurityNegotiationResult {
    fn drop(&mut self) {
        // The nonce feeds the HiChain key schedule; do not leave it in the allocator.
        use zeroize::Zeroize;
        if let Some(nonce) = self.response_nonce.as_mut() {
            nonce.zeroize();
        }
    }
}

/// Builds the `01/33` security negotiation request payload.
///
/// Port of `HuaweiSecurityNegotiation.requestPayload(authMode:deviceUUID:phoneModel:encryptionMethod:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
/// `devices/huawei/packets/DeviceConfig.java` (`SecurityNegotiation.Request`).
#[must_use]
pub fn negotiation_request_payload(
    auth_mode: u8,
    device_uuid: &[u8],
    phone_model: &str,
    encryption_method: Option<u8>,
) -> Vec<u8> {
    let mut fields = vec![TlvField::new(0x01, [auth_mode])];
    if auth_mode == 0x02 || auth_mode == 0x04 {
        fields.push(TlvField::new(0x02, [0x01]));
    }
    fields.push(TlvField::new(0x05, device_uuid.to_vec()));
    fields.push(TlvField::new(0x03, [0x01]));
    fields.push(TlvField::new(0x04, [0x00]));
    if auth_mode == 0x04 {
        fields.push(TlvField::new(0x06, Vec::new()));
        fields.push(TlvField::new(0x07, Tlv::encode_string(phone_model)));
    }
    if encryption_method == Some(0x01) {
        fields.push(TlvField::new(0x0d, [0x01]));
    }
    Tlv::encode(&fields)
}

/// Parses the `01/33` negotiation reply.
///
/// Port of `HuaweiSecurityNegotiation.parseResponse(_:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`); spec:
/// `devices/huawei/packets/DeviceConfig.java` (`SecurityNegotiation.Response.parseTlv`).
///
/// Tag `02` is the negotiated auth type; tag `01` = `04` XORs it by four (the HiChain3 rule), and
/// tag `7f` overrides both.
pub fn parse_negotiation_response(
    payload: &[u8],
) -> Result<SecurityNegotiationResult, SecurityError> {
    let tlv = Tlv::parse(payload)?;
    let mut auth_type = -1_i32;
    let mut xor_value: Option<u8> = None;

    if let Some(first) = unique_value(&tlv, 0x01)? {
        let value = one_byte(first, "tag 0x01")?;
        if value == 0x01 {
            auth_type = 0x0001_86a0;
        }
        if value == 0x04 {
            xor_value = Some(0x04);
        }
    }
    if let Some(second) = unique_value(&tlv, 0x02)? {
        let value = one_byte(second, "tag 0x02")?;
        auth_type = i32::from(value);
        if let Some(xor) = xor_value {
            auth_type ^= i32::from(xor);
        }
    }
    if let Some(override_value) = unique_value(&tlv, 0x7f)? {
        auth_type = i32::from(one_byte(override_value, "tag 0x7f")?);
    }

    Ok(SecurityNegotiationResult {
        negotiated_auth_type: auth_type,
        response_nonce: unique_value(&tlv, 0x03)?.map(<[u8]>::to_vec),
    })
}

/// Authentication path selected from the support type and the negotiation reply.
///
/// Port of `HuaweiAuthenticationPath` (`HuaweiAuthentication.swift`). `as_str` returns the Swift
/// `rawValue`, which the fixtures use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthenticationPath {
    /// Support type `0x00`: the legacy challenge exchange.
    Legacy,
    /// HiChain Lite (negotiated type 1 or 2).
    HiChainLite,
    /// Full HiChain/HiChain3 (negotiated `0x0186a0` or the XOR-4 values).
    HiChain,
}

impl AuthenticationPath {
    /// The Swift `rawValue` of the path (`legacy`, `hiChainLite`, `hiChain`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::HiChainLite => "hiChainLite",
            Self::HiChain => "hiChain",
        }
    }
}

/// Classifies Gadgetbridge's dispatch choice.
///
/// Port of `HuaweiAuthenticationPathSelector.select(deviceSupportType:negotiatedAuthType:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`). A support type of `0x00` is the
/// legacy path; `0x01`–`0x04` require a negotiated type and map through Gadgetbridge's HiChain3
/// XOR rule.
pub fn select_authentication_path(
    device_support_type: u8,
    negotiated_auth_type: Option<i32>,
) -> Result<AuthenticationPath, SecurityError> {
    match device_support_type {
        0x00 => Ok(AuthenticationPath::Legacy),
        0x01..=0x04 => {
            let Some(negotiated) = negotiated_auth_type.filter(|value| *value >= 0) else {
                return Err(SecurityError::UnsupportedNegotiatedType(
                    negotiated_auth_type.unwrap_or(-1),
                ));
            };
            if negotiated == 0x0001_86a0
                || (negotiated ^ 0x01) == 0x04
                || (negotiated ^ 0x02) == 0x04
            {
                return Ok(AuthenticationPath::HiChain);
            }
            if negotiated == 0x01 || negotiated == 0x02 {
                return Ok(AuthenticationPath::HiChainLite);
            }
            Err(SecurityError::UnsupportedNegotiatedType(negotiated))
        }
        other => Err(SecurityError::UnsupportedMode(other)),
    }
}

/// The `01/16` DeviceStatus request payload.
///
/// Port of `HuaweiAuthenticationExchanges.deviceStatusRequestPayload()`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthenticationExchanges.swift`).
#[must_use]
pub fn device_status_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Assessment of the `01/16` DeviceStatus reply.
///
/// Port of `HuaweiDeviceStatusAssessment` (`HuaweiAuthenticationExchanges.swift`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceStatusAssessment {
    /// No status TLV: Gadgetbridge treats it as -1 and continues authentication.
    NotReported,
    /// The watch reported one of the two continuation values, 0 or 1.
    Reported(u8),
}

impl DeviceStatusAssessment {
    /// The status value, or `None` for [`Self::NotReported`].
    #[must_use]
    pub const fn value(self) -> Option<u8> {
        match self {
            Self::NotReported => None,
            Self::Reported(value) => Some(value),
        }
    }
}

/// Parses the `01/16` DeviceStatus reply.
///
/// Port of `HuaweiAuthenticationExchanges.parseDeviceStatus(_:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthenticationExchanges.swift`); spec:
/// `service/devices/huawei/requests/GetDeviceStatusRequest.java`. Only the documented continuation
/// values 0 and 1 are accepted; their semantics are deliberately not inferred.
pub fn parse_device_status(payload: &[u8]) -> Result<DeviceStatusAssessment, SecurityError> {
    let tlv =
        Tlv::parse(payload).map_err(|error| SecurityError::MalformedPacket(error.to_string()))?;
    let mut values = tlv.all(0x01);
    let Some(status) = values.next() else {
        return Ok(DeviceStatusAssessment::NotReported);
    };
    if values.next().is_some() {
        return Err(SecurityError::MalformedPacket(
            "tag 0x01 is duplicated".to_owned(),
        ));
    }
    if status.len() != 1 {
        return Err(SecurityError::MalformedPacket(
            "DeviceStatus tag 0x01 must be one byte".to_owned(),
        ));
    }
    match status[0] {
        0x00 | 0x01 => Ok(DeviceStatusAssessment::Reported(status[0])),
        other => Err(SecurityError::AmbiguousDeviceStatus(other)),
    }
}

/// Returns one tag's value, rejecting duplicates.
///
/// Port of `HuaweiSecurityNegotiation.uniqueValue(_:in:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiAuthentication.swift`).
fn unique_value(tlv: &Tlv, tag: u8) -> Result<Option<&[u8]>, SecurityError> {
    let mut values = tlv.all(tag);
    let first = values.next();
    if values.next().is_some() {
        return Err(SecurityError::MalformedResponse(format!(
            "tag 0x{tag:02x} is duplicated"
        )));
    }
    Ok(first)
}

/// Reads exactly one byte.
fn one_byte(value: &[u8], name: &str) -> Result<u8, SecurityError> {
    if value.len() != 1 {
        return Err(SecurityError::MalformedResponse(format!(
            "{name} must be one byte"
        )));
    }
    Ok(value[0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_mode_four_matches_the_gadgetbridge_layout() {
        // DeviceConfig.SecurityNegotiation.Request; codec.security-negotiation fixture.
        assert_eq!(
            negotiation_request_payload(0x04, &[0xaa, 0xbb], "Mac", Some(0x01)),
            vec![
                0x01, 0x01, 0x04, 0x02, 0x01, 0x01, 0x05, 0x02, 0xaa, 0xbb, 0x03, 0x01, 0x01, 0x04,
                0x01, 0x00, 0x06, 0x00, 0x07, 0x03, 0x4d, 0x61, 0x63, 0x0d, 0x01, 0x01,
            ]
        );
    }

    #[test]
    fn negotiation_applies_the_mode_four_xor_and_the_7f_override() {
        // HuaweiSecurityNegotiation.parseResponse; codec.security-negotiation fixtures.
        let result = parse_negotiation_response(&[0x01, 0x01, 0x04, 0x02, 0x01, 0x05]).expect("ok");
        assert_eq!(result.negotiated_auth_type, 1);
        assert_eq!(result.response_nonce(), None);

        let overridden =
            parse_negotiation_response(&[0x02, 0x01, 0x02, 0x7f, 0x01, 0x00]).expect("ok");
        assert_eq!(overridden.negotiated_auth_type, 0);
    }

    #[test]
    fn negotiation_keeps_the_nonce_out_of_debug() {
        let result =
            parse_negotiation_response(&[0x02, 0x01, 0x02, 0x03, 0x02, 0x10, 0x20]).expect("ok");
        assert_eq!(result.response_nonce(), Some([0x10, 0x20].as_slice()));
        let debug = format!("{result:?}");
        assert!(debug.contains("REDACTED; 2"));
        assert!(!debug.contains("1020"));
    }

    #[test]
    fn path_selector_follows_gadgetbridges_dispatch() {
        // HuaweiAuthenticationPathSelector.select.
        assert_eq!(
            select_authentication_path(0x00, None),
            Ok(AuthenticationPath::Legacy)
        );
        assert_eq!(
            select_authentication_path(0x02, Some(0x0001_86a0)),
            Ok(AuthenticationPath::HiChain)
        );
        assert_eq!(
            select_authentication_path(0x02, Some(0x05)),
            Ok(AuthenticationPath::HiChain)
        );
        assert_eq!(
            select_authentication_path(0x02, Some(0x01)),
            Ok(AuthenticationPath::HiChainLite)
        );
        assert_eq!(
            select_authentication_path(0x02, Some(0x07)),
            Err(SecurityError::UnsupportedNegotiatedType(0x07))
        );
        assert_eq!(
            select_authentication_path(0x05, Some(0x01)),
            Err(SecurityError::UnsupportedMode(0x05))
        );
    }

    #[test]
    fn device_status_accepts_only_the_documented_values() {
        // HuaweiAuthenticationExchanges.parseDeviceStatus; codec.device-status fixtures.
        assert_eq!(
            parse_device_status(&[]),
            Ok(DeviceStatusAssessment::NotReported)
        );
        assert_eq!(
            parse_device_status(&[0x01, 0x01, 0x00]),
            Ok(DeviceStatusAssessment::Reported(0))
        );
        assert_eq!(
            parse_device_status(&[0x01, 0x01, 0x02]),
            Err(SecurityError::AmbiguousDeviceStatus(2))
        );
        assert_eq!(
            parse_device_status(&[0x01, 0x01, 0x00, 0x01, 0x01, 0x01]),
            Err(SecurityError::MalformedPacket(
                "tag 0x01 is duplicated".to_owned()
            ))
        );
    }
}
