//! Ordered tag-length-value encoding used by every Huawei command payload.

use crate::error::ProtoError;

/// Largest TLV value accepted when parsing unless the caller sets another limit.
///
/// Port of the `maximumValueLength` default in `HuaweiTLV.parse`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
pub const MAXIMUM_VALUE_LENGTH: usize = 1_048_576;

/// Longest varint length field accepted; ports the five-byte guard in `decodeVarInt`.
const MAXIMUM_VARINT_BYTES: usize = 5;

/// One TLV field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlvField {
    /// One-byte tag.
    pub tag: u8,
    /// Raw value bytes; may be empty.
    pub value: Vec<u8>,
}

impl TlvField {
    /// Creates a field.
    pub fn new(tag: u8, value: impl Into<Vec<u8>>) -> Self {
        Self {
            tag,
            value: value.into(),
        }
    }
}

/// An ordered list of TLV fields. Duplicate tags and their order are preserved.
///
/// Port of `HuaweiTLV` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`); spec:
/// `devices/huawei/HuaweiTLV.java`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tlv {
    fields: Vec<TlvField>,
}

impl Tlv {
    /// Builds a TLV from already-decoded fields.
    pub fn from_fields(fields: impl IntoIterator<Item = TlvField>) -> Self {
        Self {
            fields: fields.into_iter().collect(),
        }
    }

    /// Appends one field.
    pub fn push(&mut self, tag: u8, value: impl Into<Vec<u8>>) {
        self.fields.push(TlvField::new(tag, value));
    }

    /// All fields in wire order.
    pub fn fields(&self) -> &[TlvField] {
        &self.fields
    }

    /// Number of fields.
    pub fn len(&self) -> usize {
        self.fields.len()
    }

    /// True when the message carried no fields.
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Value of the first field with `tag`.
    ///
    /// Port of `HuaweiTLV.firstValue(for:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    pub fn first(&self, tag: u8) -> Option<&[u8]> {
        self.fields
            .iter()
            .find(|field| field.tag == tag)
            .map(|field| field.value.as_slice())
    }

    /// Values of every field with `tag`, in wire order.
    ///
    /// Port of `HuaweiTLV.allValues(for:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    pub fn all(&self, tag: u8) -> impl Iterator<Item = &[u8]> {
        self.fields
            .iter()
            .filter(move |field| field.tag == tag)
            .map(|field| field.value.as_slice())
    }

    /// Parses a payload with the default maximum value length.
    ///
    /// Port of `HuaweiTLV.parse(_:maximumValueLength:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`); spec:
    /// `devices/huawei/HuaweiTLV.java` (`parse`).
    pub fn parse(data: &[u8]) -> Result<Self, ProtoError> {
        Self::parse_with_limit(data, MAXIMUM_VALUE_LENGTH)
    }

    /// Parses a payload, rejecting values longer than `maximum_value_length`.
    ///
    /// Port of `HuaweiTLV.parse(_:maximumValueLength:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    pub fn parse_with_limit(data: &[u8], maximum_value_length: usize) -> Result<Self, ProtoError> {
        let mut fields = Vec::new();
        let mut offset = 0usize;

        while offset < data.len() {
            let tag = data[offset];
            offset += 1;
            let length = decode_varint(data, &mut offset)?;
            if length > maximum_value_length {
                return Err(ProtoError::Malformed(format!(
                    "TLV value length {length} exceeds the configured limit"
                )));
            }
            let remaining = data.len() - offset;
            if length > remaining {
                return Err(ProtoError::Malformed(
                    "TLV value extends beyond the packet".to_owned(),
                ));
            }
            fields.push(TlvField::new(tag, data[offset..offset + length].to_vec()));
            offset += length;
        }
        Ok(Self { fields })
    }

    /// Encodes the given fields.
    ///
    /// Port of `HuaweiTLV.encode(_:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`); spec:
    /// `devices/huawei/HuaweiTLV.java` (`serialize`).
    pub fn encode(fields: &[TlvField]) -> Vec<u8> {
        let mut data = Vec::new();
        for field in fields {
            data.push(field.tag);
            data.extend_from_slice(&encode_length(field.value.len()));
            data.extend_from_slice(&field.value);
        }
        data
    }

    /// Encodes empty fields for each tag, preserving order.
    ///
    /// Port of `HuaweiTLV.encodeEmptyTags(_:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    pub fn encode_empty_tags(tags: &[u8]) -> Vec<u8> {
        Self::encode(
            &tags
                .iter()
                .map(|&tag| TlvField::new(tag, Vec::new()))
                .collect::<Vec<_>>(),
        )
    }

    /// Encodes a UTF-8 string value. The caller supplies the tag when building the field.
    ///
    /// Port of `HuaweiTLV.encodeString(_:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    pub fn encode_string(value: &str) -> Vec<u8> {
        value.as_bytes().to_vec()
    }
}

/// Encodes a varint-length field: big-endian seven-bit groups, high bit set while more follow.
///
/// Port of `HuaweiTLV.encodeLength` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`);
/// spec: `devices/huawei/HuaweiTLV.java` (`serialize`).
fn encode_length(length: usize) -> Vec<u8> {
    let mut remainder = length;
    let mut bytes = vec![(remainder & 0x7f) as u8];
    remainder >>= 7;
    while remainder > 0 {
        bytes.push((remainder & 0x7f) as u8);
        remainder >>= 7;
    }
    bytes.reverse();
    if bytes.len() > 1 {
        let last = bytes.len() - 1;
        for byte in &mut bytes[..last] {
            *byte |= 0x80;
        }
    }
    bytes
}

/// Decodes one varint length, advancing `offset`.
///
/// Port of `HuaweiTLV.decodeVarInt` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
fn decode_varint(data: &[u8], offset: &mut usize) -> Result<usize, ProtoError> {
    let mut value: u64 = 0;
    let mut count = 0usize;

    loop {
        if *offset >= data.len() {
            return Err(ProtoError::Malformed("truncated TLV length".to_owned()));
        }
        let byte = data[*offset];
        *offset += 1;
        count += 1;
        if count > MAXIMUM_VARINT_BYTES {
            return Err(ProtoError::Malformed(
                "TLV length varint is longer than five bytes".to_owned(),
            ));
        }
        value = (value << 7) | u64::from(byte & 0x7f);
        if value > usize::MAX as u64 {
            return Err(ProtoError::Malformed(
                "TLV length overflows this platform".to_owned(),
            ));
        }
        if byte & 0x80 == 0 {
            // Checked for overflow above and by the five-byte cap.
            return Ok(value as usize);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(tag: u8, value: impl Into<Vec<u8>>) -> TlvField {
        TlvField::new(tag, value)
    }

    #[test]
    fn parses_multi_byte_length_and_keeps_repeated_tags() {
        // ProtocolTests.testTLVParsesMultiByteLengthAndKeepsRepeatedTags.
        let value: Vec<u8> = (0..130).map(|index| index as u8).collect();
        let mut encoded = vec![0x2a, 0x81, 0x02];
        encoded.extend_from_slice(&value);
        encoded.extend_from_slice(&[0x2a, 0x00]);

        let parsed = Tlv::parse(&encoded).expect("valid TLV");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed.first(0x2a), Some(value.as_slice()));
        assert_eq!(parsed.fields()[1].value, Vec::<u8>::new());
        assert_eq!(parsed.all(0x2a).count(), 2);
    }

    #[test]
    fn rejects_truncated_values_and_length_varints() {
        // ProtocolTests.testTLVRejectsTruncatedValuesAndLengthVarints.
        assert!(Tlv::parse(&[0x01, 0x02, 0xff]).is_err());
        assert!(Tlv::parse(&[0x01, 0x80]).is_err());
    }

    #[test]
    fn rejects_values_above_the_configured_limit() {
        let encoded = vec![0x01, 0x03, 0xaa, 0xbb, 0xcc];
        assert!(Tlv::parse_with_limit(&encoded, 2).is_err());
        assert!(Tlv::parse_with_limit(&encoded, 3).is_ok());
    }

    #[test]
    fn encodes_lengths_big_endian_with_continuation_bits() {
        assert_eq!(encode_length(0), vec![0x00]);
        assert_eq!(encode_length(0x7f), vec![0x7f]);
        assert_eq!(encode_length(0x80), vec![0x81, 0x00]);
        assert_eq!(encode_length(130), vec![0x81, 0x02]);
        assert_eq!(encode_length(16_384), vec![0x81, 0x80, 0x00]);
    }

    #[test]
    fn encode_empty_tags_matches_gadgetbridge_link_parameters_request() {
        // ProtocolTests.testLinkParametersRequestMatchesGadgetbridgeFrameLayout encodes 01..04.
        assert_eq!(
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
            vec![0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00]
        );
    }

    #[test]
    fn encode_then_parse_round_trips_fields_in_order() {
        let fields = [
            field(0x05, vec![0x00, 0x01]),
            field(0x2a, vec![0xaa; 130]),
            field(0x2a, Vec::new()),
            field(0x03, b"text".to_vec()),
        ];
        let encoded = Tlv::encode(&fields);
        let parsed = Tlv::parse(&encoded).expect("valid TLV");
        assert_eq!(parsed.fields(), fields.as_slice());
    }
}
