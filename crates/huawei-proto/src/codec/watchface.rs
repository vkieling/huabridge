//! Watchface parameters, list, names and activate/delete (`27/01`, `27/02`, `27/06`, `27/03`).
//! Lane C4.
//!
//! Read port of `HuaweiWatchfaceReader`
//! (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`) plus the operation request and
//! reply of `Watchface.WatchfaceOperation` (`devices/huawei/packets/Watchface.java`) and
//! `SendWatchfaceOperation` (`service/devices/huawei/requests/SendWatchfaceOperation.java`); spec:
//! `docs/data/watchfaces.md` §1.5 and `docs/data/other.md`. Installing a `.hwt` (`28` type `1`)
//! and the upload confirmation (`27/05`) stay out of scope.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

/// Service id of the watchface family.
pub const SERVICE: u8 = 0x27;

/// Command id of the watchface parameters.
pub const PARAMETERS: u8 = 0x01;

/// Command id of the installed-watchface list.
pub const INSTALLED: u8 = 0x02;

/// Command id of the activate/delete operation.
pub const OPERATION: u8 = 0x03;

/// Command id of the watchface display names.
pub const NAMES: u8 = 0x06;

/// The `0x7f` result code that means "OK".
const SUCCESS: u64 = 100_000;

/// The `0x7f` result code that means "OK", for the operation reply.
pub const OPERATION_SUCCESS: u32 = 100_000;

/// The second `27/03` acknowledgement the Fit 4 sends.
///
/// The live Fit 4 answered an activation with `7f = 0` on 2026-11-25 while the watch really
/// switched face (`docs/data/watchfaces.md` §1.5). Gadgetbridge ignores the operation reply and
/// re-reads `27/02`, so this client accepts zero as an acknowledgement too; the re-read decides
/// whether the operation was applied.
pub const OPERATION_ACK_ZERO: u32 = 0;

/// The only two `27/03` operations Gadgetbridge defines.
///
/// Port of `Watchface.WatchfaceOperation.operationActive` (`1`) and `operationDelete` (`2`)
/// (`devices/huawei/packets/Watchface.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WatchfaceOperation {
    /// Make the named face the watch's active face.
    Activate,
    /// Remove the named face from the watch.
    Delete,
}

impl WatchfaceOperation {
    /// The operation byte for "make this face active".
    pub const ACTIVATE: u8 = 1;
    /// The operation byte for "remove this face".
    pub const DELETE: u8 = 2;

    /// The wire byte (`03` tag).
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Activate => Self::ACTIVATE,
            Self::Delete => Self::DELETE,
        }
    }

    /// Parses the wire byte; every other value is not an operation Gadgetbridge defines.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            Self::ACTIVATE => Some(Self::Activate),
            Self::DELETE => Some(Self::Delete),
            _ => None,
        }
    }

    /// Short name used by diagnostics and the CLI's JSON.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Activate => "activate",
            Self::Delete => "delete",
        }
    }
}

/// The parsed reply to a `27/03` operation.
///
/// Gadgetbridge has no `parseTlv` for `WatchfaceOperation.Response`: any TLV reply is accepted and
/// the manager re-reads `27/02` to see the effect. This type keeps the optional `7f` result so a
/// caller can report what the watch answered while still re-reading the list; a missing `7f` and
/// the Fit 4's `0` acknowledgement both count as success.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WatchfaceOperationReply {
    /// The watch's `0x7f` result, when it sent one.
    pub result_code: Option<u32>,
}

impl WatchfaceOperationReply {
    /// True when the reply carried no result code, the Fit 4's zero acknowledgement, or the
    /// documented success code.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        matches!(
            self.result_code,
            None | Some(OPERATION_ACK_ZERO) | Some(OPERATION_SUCCESS)
        )
    }
}

/// Watchface type bits and their names, in bit order.
///
/// Port of `HuaweiWatchfaceReader.typeFlags`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`); spec:
/// `devices/huawei/packets/Watchface.java` (`InstalledWatchfaceInfo` comments).
pub const TYPE_FLAGS: [(u64, &str); 7] = [
    (1, "current"),
    (2, "factory"),
    (8, "editable"),
    (16, "video"),
    (32, "photo"),
    (64, "trial"),
    (128, "kaleidoscope"),
];

/// Device parameters from a `27/01` reply.
///
/// Port of `HuaweiWatchfaceReader.parameters`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`); spec:
/// `devices/huawei/packets/Watchface.java` (`WatchfaceDeviceParams`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchfaceParameters {
    /// Tag `01`: highest supported watchface version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_version: Option<String>,
    /// Tag `02`: watchface width in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u64>,
    /// Tag `03`: watchface height in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u64>,
    /// Tag `04`: supported file type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_type: Option<u64>,
    /// Tag `05`: sort order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<u64>,
    /// Tag `06`: other supported versions, semicolon-separated.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other_versions: Option<String>,
}

/// One installed watchface from a `27/02` reply.
///
/// Port of `HuaweiWatchfaceReader.installed`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`); spec:
/// `devices/huawei/packets/Watchface.java` (`InstalledWatchfaceInfo`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchfaceFace {
    /// Tag `03`: file name on the watch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_name: Option<String>,
    /// Tag `04`: watchface version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Tag `05`: raw type byte, as sent by the watch.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub r#type: Option<u64>,
    /// Tag `05`: the named bits of `type`, in [`TYPE_FLAGS`] order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flags: Option<Vec<String>>,
    /// Tag `07`: expanded type, absent on older faces.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expanded_type: Option<u64>,
}

/// Combined output of the watchface area.
///
/// Port of the dictionary built by `HuaweiWatchfaceReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`). The parameter read is allowed to
/// fail (`parametersError`); the face list is required and names are best-effort.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchfacesRead {
    /// `parameters`: present when `27/01` parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<WatchfaceParameters>,
    /// `parametersError`: the `27/01` failure text, present instead of `parameters`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters_error: Option<String>,
    /// `faces`: installed watchfaces, always present, empty when the watch sent none.
    pub faces: Vec<WatchfaceFace>,
    /// `names`: file name to display name; absent when no faces were listed and `{}` when the
    /// name request failed, exactly like the Swift `try? … ?? [:]`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub names: Option<BTreeMap<String, String>>,
}

/// Everything that can go wrong while reading watchfaces.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WatchfaceError {
    /// The reply is not the expected TLV shape.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// The reply carried a `0x7f` code other than `0x000186A0`.
    #[error("The watch rejected {request} (0x{code:08x}).")]
    WatchError { code: u32, request: String },
    /// The reply is not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
}

impl WatchfaceError {
    /// Stable fixture kind, matching `FixtureErrorKind.name` in the Swift exporter.
    #[must_use]
    pub fn kind(&self) -> String {
        match self {
            Self::Malformed(_) | Self::Protocol(_) => "malformed".to_owned(),
            Self::WatchError { code, .. } => format!("watchError({code})"),
        }
    }

    /// The Swift `localizedDescription` text for this error.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

/// Builds the `27/01` request: empty tags `01`–`05`, `0e` and `0f`.
///
/// Port of `WatchfaceParams.Request` (`devices/huawei/packets/Watchface.java`) as used by
/// `HuaweiWatchfaceReader.parameters`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`).
#[must_use]
pub fn parameters_request() -> Message {
    Message::new(
        SERVICE,
        PARAMETERS,
        Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x0e, 0x0f]),
    )
}

/// Builds the `27/02` request: empty `01` and `06 = 3` (overseas, non-test).
///
/// Port of `DeviceWatchInfo.Request` (`devices/huawei/packets/Watchface.java`) as used by
/// `HuaweiWatchfaceReader.installed`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`).
#[must_use]
pub fn installed_request() -> Message {
    Message::new(
        SERVICE,
        INSTALLED,
        Tlv::encode(&[
            TlvField::new(0x01, Vec::new()),
            TlvField::new(0x06, vec![0x03]),
        ]),
    )
}

/// Builds the `27/06` request that asks for the display name of every listed face.
///
/// Port of `HuaweiWatchfaceReader.names` and `WatchfaceNameInfo.Request`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`,
/// `devices/huawei/packets/Watchface.java`). Faces without a file name are skipped, like the
/// Swift `compactMap`; the `82` container is always present, even when empty.
#[must_use]
pub fn names_request(faces: &[WatchfaceFace]) -> Message {
    let mut entries = Vec::new();
    for face in faces {
        if let Some(file_name) = &face.file_name {
            entries.extend_from_slice(&Tlv::encode(&[TlvField::new(
                0x83,
                Tlv::encode(&[TlvField::new(0x04, file_name.as_bytes().to_vec())]),
            )]));
        }
    }
    let payload = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x82, entries),
    ]);
    Message::new(SERVICE, NAMES, payload)
}

/// Builds a `27/03` activate/delete request.
///
/// Port of `Watchface.WatchfaceOperation.Request`
/// (`devices/huawei/packets/Watchface.java`) as used by `SendWatchfaceOperation`
/// (`service/devices/huawei/requests/SendWatchfaceOperation.java`): tag `01` is the watch's file
/// name, tag `02` its version and tag `03` the operation byte. Gadgetbridge builds both strings by
/// splitting its `name_version` UUID label on `_`; this client already has the two `27/02` fields
/// separately and sends them unchanged.
#[must_use]
pub fn operation_request(file_name: &str, version: &str, operation: WatchfaceOperation) -> Message {
    Message::new(
        SERVICE,
        OPERATION,
        Tlv::encode(&[
            TlvField::new(0x01, file_name.as_bytes().to_vec()),
            TlvField::new(0x02, version.as_bytes().to_vec()),
            TlvField::new(0x03, vec![operation.code()]),
        ]),
    )
}

/// Parses a `27/03` reply.
///
/// Gadgetbridge's `WatchfaceOperation.Response` has no `parseTlv`, so the only documented field is
/// the optional `0x7f` result. The caller must re-read `27/02`; the result code alone does not
/// prove the operation happened (`docs/data/watchfaces.md` §1.5).
///
/// # Errors
///
/// [`WatchfaceError::Protocol`] when the payload is not valid TLV.
pub fn parse_operation_reply(payload: &[u8]) -> Result<WatchfaceOperationReply, WatchfaceError> {
    let tlv = Tlv::parse(payload)?;
    let result_code = tlv
        .first(0x7f)
        .and_then(value_u64)
        .map(|code| u32::try_from(code).unwrap_or(u32::MAX));
    Ok(WatchfaceOperationReply { result_code })
}

/// Parses a `27/01` reply.
///
/// Port of `HuaweiWatchfaceReader.parameters`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`); spec:
/// `devices/huawei/packets/Watchface.java` (`WatchfaceParams.Response`).
pub fn parse_parameters(payload: &[u8]) -> Result<WatchfaceParameters, WatchfaceError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "27/01")?;

    let mut parameters = WatchfaceParameters::default();
    if let Some(value) = tlv.first(0x01) {
        parameters.max_version = value_string(value);
    }
    if let Some(value) = tlv.first(0x02) {
        parameters.width = value_u64(value);
    }
    if let Some(value) = tlv.first(0x03) {
        parameters.height = value_u64(value);
    }
    if let Some(value) = tlv.first(0x04) {
        parameters.file_type = value_u64(value);
    }
    if let Some(value) = tlv.first(0x05) {
        parameters.sort = value_u64(value);
    }
    if let Some(value) = tlv.first(0x06) {
        parameters.other_versions = value_string(value);
    }
    Ok(parameters)
}

/// Parses a `27/02` reply into the installed faces, in wire order.
///
/// Port of `HuaweiWatchfaceReader.installed`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`); spec:
/// `devices/huawei/packets/Watchface.java` (`DeviceWatchInfo.Response`).
pub fn parse_installed(payload: &[u8]) -> Result<Vec<WatchfaceFace>, WatchfaceError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "27/02")?;

    let mut faces = Vec::new();
    for container in nested(&tlv, 0x81)? {
        for item in nested(&container, 0x82)? {
            let mut face = WatchfaceFace::default();
            if let Some(value) = item.first(0x03) {
                face.file_name = value_string(value);
            }
            if let Some(value) = item.first(0x04) {
                face.version = value_string(value);
            }
            if let Some(face_type) = item.first(0x05).and_then(value_u64) {
                face.flags = Some(flags(face_type));
                face.r#type = Some(face_type);
            }
            if let Some(value) = item.first(0x07) {
                face.expanded_type = value_u64(value);
            }
            faces.push(face);
        }
    }
    Ok(faces)
}

/// Parses a `27/06` reply into file name to display name.
///
/// Port of `HuaweiWatchfaceReader.names`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`); spec:
/// `devices/huawei/packets/Watchface.java` (`WatchfaceNameInfo.Response`). The Swift reader does
/// not check the `0x7f` result tag here, so this one does not either.
pub fn parse_names(payload: &[u8]) -> Result<BTreeMap<String, String>, WatchfaceError> {
    let tlv = Tlv::parse(payload)?;

    let mut names = BTreeMap::new();
    for container in nested(&tlv, 0x82)? {
        for item in nested(&container, 0x83)? {
            let Some(file_name) = item.first(0x04).and_then(value_string) else {
                continue;
            };
            let name = item.first(0x05).and_then(value_string).unwrap_or_default();
            names.insert(file_name, name);
        }
    }
    Ok(names)
}

/// Returns the names of the [`TYPE_FLAGS`] bits set in `face_type`.
///
/// Port of the `typeFlags.filter` expression in `HuaweiWatchfaceReader.installed`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`).
#[must_use]
pub fn flags(face_type: u64) -> Vec<String> {
    TYPE_FLAGS
        .iter()
        .filter(|(bit, _)| face_type & bit != 0)
        .map(|(_, name)| (*name).to_owned())
        .collect()
}

/// Reads parameters, installed faces and their names.
///
/// Port of `HuaweiWatchfaceReader.read(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiWatchfaceReader.swift`). `request` sends one message and
/// returns the decrypted reply payload; framing and encryption stay in the caller.
pub fn read<F>(mut request: F) -> Result<WatchfacesRead, WatchfaceError>
where
    F: FnMut(&Message) -> Result<Vec<u8>, WatchfaceError>,
{
    let mut result = WatchfacesRead::default();

    let parameters = request(&parameters_request()).and_then(|payload| parse_parameters(&payload));
    match parameters {
        Ok(parameters) => result.parameters = Some(parameters),
        Err(error) => result.parameters_error = Some(error.description()),
    }

    let faces = request(&installed_request()).and_then(|payload| parse_installed(&payload))?;
    if !faces.is_empty() {
        result.names = Some(
            request(&names_request(&faces))
                .and_then(|payload| parse_names(&payload))
                .unwrap_or_default(),
        );
    }
    result.faces = faces;
    Ok(result)
}

/// Value of `0x7f`, rejecting anything but the documented success code.
///
/// Port of `HuaweiDataEncoding.checkError`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn check_error(tlv: &Tlv, request: &str) -> Result<(), WatchfaceError> {
    let Some(raw) = tlv.first(0x7f) else {
        return Ok(());
    };
    let Some(code) = value_u64(raw) else {
        return Ok(());
    };
    if code == SUCCESS {
        Ok(())
    } else {
        Err(WatchfaceError::WatchError {
            code: u32::try_from(code).unwrap_or(u32::MAX),
            request: request.to_owned(),
        })
    }
}

/// Parses every `tag` value as its own TLV.
///
/// Port of `HuaweiDataEncoding.nested`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, WatchfaceError> {
    tlv.all(tag)
        .map(Tlv::parse)
        .collect::<Result<Vec<_>, ProtoError>>()
        .map_err(WatchfaceError::from)
}

/// Big-endian unsigned integer, or `None` when empty or longer than eight bytes.
///
/// Port of `HuaweiDataEncoding.int`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn value_u64(value: &[u8]) -> Option<u64> {
    if value.is_empty() || value.len() > 8 {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0_u64, |number, byte| (number << 8) | u64::from(*byte)),
    )
}

/// UTF-8 string, or `None` when the bytes are not valid UTF-8.
///
/// Port of `HuaweiDataEncoding.string`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn value_string(value: &[u8]) -> Option<String> {
    std::str::from_utf8(value).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_match_the_gadgetbridge_layout() {
        // WatchfaceParams.Request: empty 01..05, 0e, 0f.
        assert_eq!(
            parameters_request().payload,
            vec![
                0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00, 0x05, 0x00, 0x0e, 0x00, 0x0f, 0x00
            ]
        );
        // DeviceWatchInfo.Request: empty 01 and 06 = 3.
        assert_eq!(
            installed_request().payload,
            vec![0x01, 0x00, 0x06, 0x01, 0x03]
        );
    }

    #[test]
    fn names_request_nests_each_file_name() {
        // WatchfaceNameInfo.Request: 01 = 1, 82 { 83 { 04 file } … }.
        let faces = vec![
            WatchfaceFace {
                file_name: Some("face001.hwt".to_owned()),
                ..WatchfaceFace::default()
            },
            WatchfaceFace::default(),
        ];
        let expected = hex::decode("010101820f830d040b666163653030312e687774").expect("hex");
        assert_eq!(names_request(&faces).payload, expected);
    }

    #[test]
    fn operation_request_matches_the_gadgetbridge_layout() {
        // Watchface.WatchfaceOperation.Request: 01 file, 02 version, 03 operation.
        let message = operation_request("face002", "1.0", WatchfaceOperation::Activate);
        assert_eq!(message.service, 0x27);
        assert_eq!(message.command, 0x03);
        assert_eq!(
            message.payload,
            hex::decode("0107666163653030320203312e30030101").expect("hex")
        );
        let delete = operation_request("face002", "1.0", WatchfaceOperation::Delete);
        assert_eq!(delete.payload.last(), Some(&0x02));
    }

    #[test]
    fn operation_codes_round_trip_and_reject_everything_else() {
        assert_eq!(
            WatchfaceOperation::from_code(1),
            Some(WatchfaceOperation::Activate)
        );
        assert_eq!(
            WatchfaceOperation::from_code(2),
            Some(WatchfaceOperation::Delete)
        );
        for code in [0, 3, 4, 0xff] {
            assert_eq!(WatchfaceOperation::from_code(code), None);
        }
        assert_eq!(WatchfaceOperation::Activate.code(), 1);
        assert_eq!(WatchfaceOperation::Delete.code(), 2);
        assert_eq!(WatchfaceOperation::Activate.name(), "activate");
        assert_eq!(WatchfaceOperation::Delete.name(), "delete");
    }

    #[test]
    fn operation_reply_treats_a_missing_result_as_success() {
        assert!(
            parse_operation_reply(&[])
                .expect("empty TLV is accepted, like Gadgetbridge")
                .succeeded()
        );
        let ok = Tlv::encode(&[TlvField::new(0x7f, 100_000_u32.to_be_bytes().to_vec())]);
        let reply = parse_operation_reply(&ok).expect("successful reply");
        assert_eq!(reply.result_code, Some(OPERATION_SUCCESS));
        assert!(reply.succeeded());
    }

    #[test]
    fn operation_reply_accepts_the_fit4_zero_acknowledgement() {
        // Observed 2026-11-25: activation switched the watch and the reply carried 7f = 0.
        let zero = Tlv::encode(&[TlvField::new(0x7f, 0_u32.to_be_bytes().to_vec())]);
        let reply = parse_operation_reply(&zero).expect("zero is valid TLV");
        assert_eq!(reply.result_code, Some(OPERATION_ACK_ZERO));
        assert!(reply.succeeded());
    }

    #[test]
    fn operation_reply_keeps_a_non_success_code() {
        let refused = Tlv::encode(&[TlvField::new(0x7f, 0x0001_E079_u32.to_be_bytes().to_vec())]);
        let reply = parse_operation_reply(&refused).expect("refusal is still valid TLV");
        assert_eq!(reply.result_code, Some(0x0001_E079));
        assert!(!reply.succeeded());
    }

    #[test]
    fn empty_face_list_still_sends_an_empty_container() {
        let expected = Tlv::encode(&[
            TlvField::new(0x01, vec![0x01]),
            TlvField::new(0x82, Vec::new()),
        ]);
        assert_eq!(names_request(&[]).payload, expected);
    }

    #[test]
    fn flags_keep_bit_order_and_ignore_the_unnamed_bit() {
        assert_eq!(flags(0x2b), vec!["current", "factory", "editable", "photo"]);
        assert_eq!(flags(0x04), Vec::<String>::new());
        assert_eq!(flags(0x80), vec!["kaleidoscope"]);
    }

    #[test]
    fn installed_face_without_type_has_no_flags() {
        let payload = Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(0x03, b"face.hwt".to_vec())]),
            )]),
        )]);
        let faces = parse_installed(&payload).expect("valid reply");
        assert_eq!(faces[0].file_name.as_deref(), Some("face.hwt"));
        assert_eq!(faces[0].r#type, None);
        assert_eq!(faces[0].flags, None);
    }

    #[test]
    fn names_default_a_missing_display_name_to_empty() {
        let payload = Tlv::encode(&[TlvField::new(
            0x82,
            Tlv::encode(&[TlvField::new(
                0x83,
                Tlv::encode(&[TlvField::new(0x04, b"face.hwt".to_vec())]),
            )]),
        )]);
        let names = parse_names(&payload).expect("valid reply");
        assert_eq!(names.get("face.hwt").map(String::as_str), Some(""));
    }

    #[test]
    fn names_ignore_the_result_tag_like_the_swift_reader() {
        let payload = Tlv::encode(&[
            TlvField::new(0x7f, vec![0x00, 0x01, 0x86, 0xaa]),
            TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(
                    0x83,
                    Tlv::encode(&[
                        TlvField::new(0x04, b"face.hwt".to_vec()),
                        TlvField::new(0x05, b"Name".to_vec()),
                    ]),
                )]),
            ),
        ]);
        let names = parse_names(&payload).expect("names ignore 0x7f");
        assert_eq!(names.get("face.hwt").map(String::as_str), Some("Name"));
    }

    #[test]
    fn read_reports_a_parameter_failure_but_keeps_the_faces() {
        let installed = Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(0x03, b"face.hwt".to_vec())]),
            )]),
        )]);
        let result = read(|message| match message.command {
            0x01 => Err(WatchfaceError::Malformed("27/01 broken".to_owned())),
            0x02 => Ok(installed.clone()),
            0x06 => Err(WatchfaceError::Malformed("27/06 broken".to_owned())),
            _ => Err(WatchfaceError::Malformed("unexpected request".to_owned())),
        })
        .expect("the face list is required but the rest is best-effort");
        assert_eq!(result.parameters, None);
        assert_eq!(
            result.parameters_error.as_deref(),
            Some("Malformed Huawei data: 27/01 broken")
        );
        assert_eq!(result.faces.len(), 1);
        assert_eq!(result.names, Some(BTreeMap::new()));
    }

    #[test]
    fn read_does_not_ask_for_names_without_faces() {
        let empty = Tlv::encode(&[TlvField::new(0x81, Vec::new())]);
        let result = read(|message| {
            assert_ne!(message.command, 0x06, "no faces means no name request");
            Ok(empty.clone())
        })
        .expect("empty face list");
        assert!(result.faces.is_empty());
        assert_eq!(result.names, None);
    }
}
