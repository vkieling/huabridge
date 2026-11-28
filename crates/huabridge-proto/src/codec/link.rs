//! Link parameters, device status and capability discovery codecs. Lane A.
//!
//! Phase 0a ports the `01/01` exchange from `HuaweiProtocol.swift` because every lane needs it
//! and `ProtocolTests` covers it; lane A extends this file with the rest of the link codecs.

use serde::Serialize;

use crate::error::ProtoError;
use crate::frame;
use crate::message::Message;
use crate::tlv::Tlv;

/// Service id of the device-configuration family.
pub const SERVICE: u8 = 0x01;

/// Command id of the link-parameters exchange.
pub const COMMAND: u8 = 0x01;

/// Encodes the plaintext link-parameters request.
///
/// Port of `HuaweiLinkParameters.request()`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`); spec:
/// `devices/huawei/packets/DeviceConfig.java` (`LinkParams.Request`) and
/// `requests/GetLinkParamsRequest.java`.
pub fn request() -> Vec<u8> {
    let message = Message::new(
        SERVICE,
        COMMAND,
        Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
    );
    // The request is always one frame at any negotiated slice size (10 content bytes).
    match frame::encode(&message, 244) {
        Ok(mut frames) if frames.len() == 1 => frames.remove(0),
        // Unreachable: the body is ten bytes. Returning an empty frame keeps the function
        // panic-free; callers validate the reply and never send an empty request.
        _ => Vec::new(),
    }
}

/// Redacted view of a link-parameters reply, as printed by `probe`.
///
/// Port of `HuaweiLinkParameters.parse(_:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`), which deliberately reports the
/// server nonce length instead of the nonce itself. JSON keys match the Swift dictionary keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkParametersSummary {
    /// Tag `01`: protocol version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol_version: Option<u8>,
    /// Tag `02`: per-frame content size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slice_size: Option<u16>,
    /// Tag `03`: MTU.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mtu: Option<u16>,
    /// Tag `04`: keep-alive interval.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<u16>,
    /// Byte 1 of tag `05`: authentication version.
    pub authentication_version: u8,
    /// Length of the server nonce in tag `05`, never the nonce itself.
    pub server_nonce_length: usize,
    /// Tag `07`: device support type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_support_type: Option<u8>,
    /// Tag `08`: authentication algorithm; the Fit 4 omits it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authentication_algorithm: Option<u8>,
    /// Tag `09`: bond state.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bond_state: Option<u8>,
    /// Tag `0c`: encryption method; the Fit 4 omits it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub encryption_method: Option<u8>,
}

/// Fully decoded link-parameters reply, including the server nonce.
///
/// Port of `HuaweiLinkParametersValue`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`). The nonce is key material: `Debug`
/// redacts it and there is no `Serialize` implementation.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkParameters {
    /// Tag `01`: protocol version.
    pub protocol_version: Option<u8>,
    /// Tag `02`: per-frame content size.
    pub slice_size: Option<u16>,
    /// Tag `03`: MTU.
    pub mtu: Option<u16>,
    /// Tag `04`: keep-alive interval.
    pub interval: Option<u16>,
    /// Byte 1 of tag `05`: authentication version.
    pub authentication_version: u8,
    /// Tag `05`, bytes 2..18: 16-byte server nonce.
    pub server_nonce: [u8; 16],
    /// Tag `07`: device support type.
    pub device_support_type: Option<u8>,
    /// Tag `08`: authentication algorithm, defaulting to `0x00` when absent (Fit 4 quirk).
    pub authentication_algorithm: u8,
    /// Tag `09`: bond state.
    pub bond_state: Option<u8>,
    /// Tag `0c`: encryption method, defaulting to `0x00` when absent (Fit 4 quirk).
    pub encryption_method: u8,
}

impl std::fmt::Debug for LinkParameters {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LinkParameters")
            .field("protocol_version", &self.protocol_version)
            .field("slice_size", &self.slice_size)
            .field("mtu", &self.mtu)
            .field("interval", &self.interval)
            .field("authentication_version", &self.authentication_version)
            .field("server_nonce", &"[REDACTED; 16]")
            .field("device_support_type", &self.device_support_type)
            .field("authentication_algorithm", &self.authentication_algorithm)
            .field("bond_state", &self.bond_state)
            .field("encryption_method", &self.encryption_method)
            .finish()
    }
}

/// Parses a link-parameters reply without exposing the server nonce.
///
/// Port of `HuaweiLinkParameters.parse(_:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`). Tag `05` must contain at least a
/// version byte and a 16-byte nonce.
pub fn parse(payload: &[u8]) -> Result<LinkParametersSummary, ProtoError> {
    let tlv = Tlv::parse(payload)?;
    let authentication = unique_value(&tlv, 0x05)?.ok_or_else(|| {
        ProtoError::Malformed(
            "link-parameters response is missing the authentication version/server nonce field"
                .to_owned(),
        )
    })?;
    if authentication.len() < 18 {
        return Err(ProtoError::Malformed(
            "link-parameters response is missing the authentication version/server nonce field"
                .to_owned(),
        ));
    }

    Ok(LinkParametersSummary {
        protocol_version: optional_byte(unique_value(&tlv, 0x01)?, "protocol version")?,
        slice_size: optional_u16(unique_value(&tlv, 0x02)?, "slice size")?,
        mtu: optional_u16(unique_value(&tlv, 0x03)?, "MTU")?,
        interval: optional_u16(unique_value(&tlv, 0x04)?, "interval")?,
        authentication_version: authentication[1],
        server_nonce_length: authentication.len() - 2,
        device_support_type: optional_byte(unique_value(&tlv, 0x07)?, "device support type")?,
        authentication_algorithm: optional_byte(
            unique_value(&tlv, 0x08)?,
            "authentication algorithm",
        )?,
        bond_state: optional_byte(unique_value(&tlv, 0x09)?, "bond state")?,
        encryption_method: optional_byte(unique_value(&tlv, 0x0c)?, "encryption method")?,
    })
}

/// Parses a link-parameters reply into the typed value used by authentication.
///
/// Port of `HuaweiLinkParameters.parseTyped(_:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`), including the documented Fit 4
/// quirk: absent tags `08` and `0c` default to `0x00` exactly as Gadgetbridge's
/// `DeviceConfig.LinkParams.Response` does.
pub fn parse_typed(payload: &[u8]) -> Result<LinkParameters, ProtoError> {
    let tlv = Tlv::parse(payload)?;
    let authentication = unique_value(&tlv, 0x05)?.ok_or_else(|| {
        ProtoError::Malformed(
            "link-parameters authentication field must contain a version and exactly 16 nonce bytes"
                .to_owned(),
        )
    })?;
    if authentication.len() != 18 {
        return Err(ProtoError::Malformed(
            "link-parameters authentication field must contain a version and exactly 16 nonce bytes"
                .to_owned(),
        ));
    }
    let mut server_nonce = [0u8; 16];
    server_nonce.copy_from_slice(&authentication[2..18]);

    Ok(LinkParameters {
        protocol_version: optional_byte(unique_value(&tlv, 0x01)?, "protocol version")?,
        slice_size: optional_u16(unique_value(&tlv, 0x02)?, "slice size")?,
        mtu: optional_u16(unique_value(&tlv, 0x03)?, "MTU")?,
        interval: optional_u16(unique_value(&tlv, 0x04)?, "interval")?,
        authentication_version: authentication[1],
        server_nonce,
        device_support_type: optional_byte(unique_value(&tlv, 0x07)?, "device support type")?,
        // Gadgetbridge defaults both absent security fields to 0x00; the Watch Fit 4 omits them.
        authentication_algorithm: optional_byte(
            unique_value(&tlv, 0x08)?,
            "authentication algorithm",
        )?
        .unwrap_or(0x00),
        bond_state: optional_byte(unique_value(&tlv, 0x09)?, "bond state")?,
        encryption_method: optional_byte(unique_value(&tlv, 0x0c)?, "encryption method")?
            .unwrap_or(0x00),
    })
}

/// Returns one tag's value, rejecting duplicates.
///
/// Port of `HuaweiLinkParameters.uniqueValue` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
fn unique_value(tlv: &Tlv, tag: u8) -> Result<Option<&[u8]>, ProtoError> {
    let mut values = tlv.all(tag);
    let first = values.next();
    if values.next().is_some() {
        return Err(ProtoError::Malformed(format!(
            "link-parameters tag 0x{tag:02x} is duplicated"
        )));
    }
    Ok(first)
}

/// Parses an optional one-byte field.
fn optional_byte(value: Option<&[u8]>, name: &str) -> Result<Option<u8>, ProtoError> {
    match value {
        None => Ok(None),
        Some(value) => one_byte(value, name).map(Some),
    }
}

/// Parses an optional big-endian 16-bit field.
fn optional_u16(value: Option<&[u8]>, name: &str) -> Result<Option<u16>, ProtoError> {
    match value {
        None => Ok(None),
        Some(value) => big_endian_u16(value, name).map(Some),
    }
}

/// Parses exactly one byte.
fn one_byte(value: &[u8], name: &str) -> Result<u8, ProtoError> {
    if value.len() != 1 {
        return Err(ProtoError::Malformed(format!(
            "{name} TLV must contain exactly one byte"
        )));
    }
    Ok(value[0])
}

/// Parses exactly two big-endian bytes.
fn big_endian_u16(value: &[u8], name: &str) -> Result<u16, ProtoError> {
    if value.len() != 2 {
        return Err(ProtoError::Malformed(format!(
            "{name} TLV must contain exactly two bytes"
        )));
    }
    Ok((u16::from(value[0]) << 8) | u16::from(value[1]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tlv::TlvField;

    /// A complete Fit 4-style reply.
    fn fit4_reply() -> Vec<u8> {
        Tlv::encode(&[
            TlvField::new(0x01, [0x02]),
            TlvField::new(0x02, [0x03, 0xfe]),
            TlvField::new(0x03, [0x02, 0x9a]),
            TlvField::new(0x04, [0x00, 0x00]),
            TlvField::new(0x05, {
                let mut value = vec![0x00, 0x01];
                value.extend_from_slice(&[0x5a; 16]);
                value
            }),
            TlvField::new(0x07, [0x04]),
            TlvField::new(0x09, [0x02]),
        ])
    }

    #[test]
    fn request_matches_gadgetbridge_frame_layout() {
        // ProtocolTests.testLinkParametersRequestMatchesGadgetbridgeFrameLayout.
        assert_eq!(
            request(),
            vec![
                0x5a, 0x00, 0x0b, 0x00, 0x01, 0x01, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00,
                0xf1, 0x3b,
            ]
        );
    }

    #[test]
    fn summary_does_not_expose_the_server_nonce() {
        // ProtocolTests.testLinkParameterDecoderDoesNotExposeServerNonce.
        let summary = parse(&fit4_reply()).expect("valid reply");
        assert_eq!(summary.protocol_version, Some(2));
        assert_eq!(summary.slice_size, Some(1022));
        assert_eq!(summary.mtu, Some(666));
        assert_eq!(summary.authentication_version, 1);
        assert_eq!(summary.server_nonce_length, 16);
        assert_eq!(summary.device_support_type, Some(4));

        let json = serde_json::to_string(&summary).expect("serializes");
        assert!(json.contains("\"serverNonceLength\":16"));
        assert!(!json.contains("5a5a"));
        assert!(!json.contains("serverNonce\""));
    }

    #[test]
    fn summary_requires_the_authentication_nonce_field() {
        // ProtocolTests.testLinkParameterDecoderRequiresAuthenticationNonceField.
        assert!(parse(&[0x01, 0x01, 0x02]).is_err());
    }

    #[test]
    fn typed_rejects_duplicate_security_fields_and_unexpected_nonce_length() {
        // ProtocolTests.testTypedLinkParametersRejectDuplicateSecurityFieldsAndUnexpectedNonceLength.
        let authentication = TlvField::new(0x05, {
            let mut value = vec![0x00, 0x01];
            value.extend_from_slice(&[0x5a; 16]);
            value
        });
        let duplicate_support_type = Tlv::encode(&[
            authentication.clone(),
            TlvField::new(0x07, [0x00]),
            TlvField::new(0x07, [0x02]),
        ]);
        assert!(parse_typed(&duplicate_support_type).is_err());

        let oversized_nonce = Tlv::encode(&[TlvField::new(0x05, {
            let mut value = vec![0x00, 0x01];
            value.extend_from_slice(&[0x5a; 17]);
            value
        })]);
        assert!(parse_typed(&oversized_nonce).is_err());
    }

    #[test]
    fn typed_defaults_absent_security_tags_to_zero_for_the_fit4() {
        // docs/fit4-connection-flow.md: the Fit 4 omits 08 and 0c.
        let parameters = parse_typed(&fit4_reply()).expect("valid reply");
        assert_eq!(parameters.authentication_algorithm, 0x00);
        assert_eq!(parameters.encryption_method, 0x00);
        assert_eq!(parameters.server_nonce, [0x5a; 16]);
        assert_eq!(parameters.bond_state, Some(2));
        assert_eq!(parameters.authentication_version, 1);
    }

    #[test]
    fn typed_debug_redacts_the_server_nonce() {
        let parameters = parse_typed(&fit4_reply()).expect("valid reply");
        let debug = format!("{parameters:?}");
        assert!(debug.contains("REDACTED"));
        assert!(!debug.contains("5a"));
    }
}
