//! App parameters and installed apps (`2A/06`, `2A/03`). Lane C4.
//!
//! Read-only port of `HuaweiAppReader` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`);
//! spec: `devices/huawei/packets/App.java` (`AppInfoParams`, `AppNames`) and
//! `docs/data/other.md`. Deleting an app (`2A/01`), install status pushes (`2A/02`) and uploads
//! (`28`) stay out of scope.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::Tlv;

/// Service id of the app family.
pub const SERVICE: u8 = 0x2a;

/// Command id of the installed-app list.
pub const INSTALLED: u8 = 0x03;

/// Command id of the app/device parameters.
pub const PARAMETERS: u8 = 0x06;

/// The `0x7f` result code that means "OK".
const SUCCESS: u64 = 100_000;

/// Device parameters from a `2A/06` reply.
///
/// Port of `HuaweiAppReader.parameters`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/App.java` (`AppDeviceParams`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppParameters {
    /// Tag `03`: device type (`38` is liteWearable in Gadgetbridge).
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub r#type: Option<u64>,
    /// Tag `04`: OS API level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_api_level: Option<u64>,
    /// Tag `05`: OS version string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub os_version: Option<String>,
    /// Tag `06`: screen shape, for example `round`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_shape: Option<String>,
    /// Tag `07`: screen width in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u64>,
    /// Tag `08`: screen height in pixels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u64>,
    /// Tag `09`: build level.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_level: Option<u64>,
    /// Tag `0a`: build type, for example `user`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build_type: Option<String>,
}

/// One installed app from a `2A/03` reply.
///
/// Port of `HuaweiAppReader.installed`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/App.java` (`InstalledAppInfo`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledApp {
    /// Tag `03`: package name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    /// Tag `04`: version string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Tag `05`: installed size in bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Tag `06`: display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Tag `07`: install time as Unix seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub install_time: Option<u64>,
    /// Tag `09`: numeric version code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_code: Option<u64>,
    /// Tag `0d`: package type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_type: Option<u64>,
}

/// Combined output of the app area.
///
/// Port of the dictionary built by `HuaweiAppReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`). The parameter read is allowed to
/// fail (`parametersError`); the app list is required.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppsRead {
    /// `parameters`: present when `2A/06` parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters: Option<AppParameters>,
    /// `parametersError`: the `2A/06` failure text, present instead of `parameters`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameters_error: Option<String>,
    /// `apps`: installed apps, always present.
    pub apps: Vec<InstalledApp>,
}

/// Everything that can go wrong while reading apps.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AppsError {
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

impl AppsError {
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

/// Builds the `2A/06` request: an empty `81` tag.
///
/// Port of `AppInfoParams.Request` (`devices/huawei/packets/App.java`) as used by
/// `HuaweiAppReader.parameters` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[must_use]
pub fn parameters_request() -> Message {
    Message::new(SERVICE, PARAMETERS, Tlv::encode_empty_tags(&[0x81]))
}

/// Builds the `2A/03` request: an empty `81` tag.
///
/// Port of `AppNames.Request` (`devices/huawei/packets/App.java`) as used by
/// `HuaweiAppReader.installed` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[must_use]
pub fn installed_request() -> Message {
    Message::new(SERVICE, INSTALLED, Tlv::encode_empty_tags(&[0x81]))
}

/// Parses a `2A/06` reply.
///
/// Port of `HuaweiAppReader.parameters`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/App.java` (`AppInfoParams.Response`), including the missing-container
/// error the Swift reader raises instead of returning an empty dictionary.
pub fn parse_parameters(payload: &[u8]) -> Result<AppParameters, AppsError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "2A/06")?;

    let outer = nested(&tlv, 0x81)?.into_iter().next().ok_or_else(|| {
        AppsError::Malformed("2A/06 response has no 0x81/0x82 container".to_owned())
    })?;
    let item = nested(&outer, 0x82)?.into_iter().next().ok_or_else(|| {
        AppsError::Malformed("2A/06 response has no 0x81/0x82 container".to_owned())
    })?;

    let mut parameters = AppParameters::default();
    if let Some(value) = item.first(0x03) {
        parameters.r#type = value_u64(value);
    }
    if let Some(value) = item.first(0x04) {
        parameters.os_api_level = value_u64(value);
    }
    if let Some(value) = item.first(0x05) {
        parameters.os_version = value_string(value);
    }
    if let Some(value) = item.first(0x06) {
        parameters.screen_shape = value_string(value);
    }
    if let Some(value) = item.first(0x07) {
        parameters.width = value_u64(value);
    }
    if let Some(value) = item.first(0x08) {
        parameters.height = value_u64(value);
    }
    if let Some(value) = item.first(0x09) {
        parameters.build_level = value_u64(value);
    }
    if let Some(value) = item.first(0x0a) {
        parameters.build_type = value_string(value);
    }
    Ok(parameters)
}

/// Parses a `2A/03` reply into the installed apps, in wire order.
///
/// Port of `HuaweiAppReader.installed`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/App.java` (`AppNames.Response`).
pub fn parse_installed(payload: &[u8]) -> Result<Vec<InstalledApp>, AppsError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "2A/03")?;

    let mut apps = Vec::new();
    for container in nested(&tlv, 0x81)? {
        for item in nested(&container, 0x82)? {
            let mut app = InstalledApp::default();
            if let Some(value) = item.first(0x03) {
                app.package = value_string(value);
            }
            if let Some(value) = item.first(0x04) {
                app.version = value_string(value);
            }
            if let Some(value) = item.first(0x05) {
                app.size = value_u64(value);
            }
            if let Some(value) = item.first(0x06) {
                app.name = value_string(value);
            }
            if let Some(value) = item.first(0x07) {
                app.install_time = value_u64(value);
            }
            if let Some(value) = item.first(0x09) {
                app.version_code = value_u64(value);
            }
            if let Some(value) = item.first(0x0d) {
                app.package_type = value_u64(value);
            }
            apps.push(app);
        }
    }
    Ok(apps)
}

/// Reads device parameters and the installed app list.
///
/// Port of `HuaweiAppReader.read(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`). `request` sends one message and
/// returns the decrypted reply payload; framing and encryption stay in the caller.
pub fn read<F>(mut request: F) -> Result<AppsRead, AppsError>
where
    F: FnMut(&Message) -> Result<Vec<u8>, AppsError>,
{
    let mut result = AppsRead::default();

    let parameters = request(&parameters_request()).and_then(|payload| parse_parameters(&payload));
    match parameters {
        Ok(parameters) => result.parameters = Some(parameters),
        Err(error) => result.parameters_error = Some(error.description()),
    }

    result.apps = request(&installed_request()).and_then(|payload| parse_installed(&payload))?;
    Ok(result)
}

/// Value of `0x7f`, rejecting anything but the documented success code.
///
/// Port of `HuaweiDataEncoding.checkError`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn check_error(tlv: &Tlv, request: &str) -> Result<(), AppsError> {
    let Some(raw) = tlv.first(0x7f) else {
        return Ok(());
    };
    let Some(code) = value_u64(raw) else {
        return Ok(());
    };
    if code == SUCCESS {
        Ok(())
    } else {
        Err(AppsError::WatchError {
            code: u32::try_from(code).unwrap_or(u32::MAX),
            request: request.to_owned(),
        })
    }
}

/// Parses every `tag` value as its own TLV.
///
/// Port of `HuaweiDataEncoding.nested`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, AppsError> {
    tlv.all(tag)
        .map(Tlv::parse)
        .collect::<Result<Vec<_>, ProtoError>>()
        .map_err(AppsError::from)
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
    use crate::tlv::TlvField;

    #[test]
    fn requests_match_the_gadgetbridge_layout() {
        // AppInfoParams.Request and AppNames.Request both send a single empty 81.
        for request in [parameters_request(), installed_request()] {
            assert_eq!(request.service, 0x2a);
            assert_eq!(request.payload, vec![0x81, 0x00]);
        }
        assert_eq!(parameters_request().command, 0x06);
        assert_eq!(installed_request().command, 0x03);
    }

    #[test]
    fn parameters_require_the_nested_container() {
        let error = parse_parameters(&[]).expect_err("empty reply has no container");
        assert_eq!(error.kind(), "malformed");
        assert_eq!(
            error.description(),
            "Malformed Huawei data: 2A/06 response has no 0x81/0x82 container"
        );

        let outer_only = Tlv::encode(&[TlvField::new(0x81, Vec::new())]);
        assert!(parse_parameters(&outer_only).is_err());
    }

    #[test]
    fn parameters_read_every_documented_tag() {
        let payload = Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[
                    TlvField::new(0x03, vec![0x01]),
                    TlvField::new(0x04, vec![0x0a]),
                    TlvField::new(0x05, b"5.1".to_vec()),
                    TlvField::new(0x06, b"round".to_vec()),
                    TlvField::new(0x07, vec![0x01, 0x86]),
                    TlvField::new(0x08, vec![0x01, 0xc2]),
                    TlvField::new(0x09, vec![0x02]),
                    TlvField::new(0x0a, b"user".to_vec()),
                ]),
            )]),
        )]);
        let parameters = parse_parameters(&payload).expect("valid reply");
        assert_eq!(
            parameters,
            AppParameters {
                r#type: Some(1),
                os_api_level: Some(10),
                os_version: Some("5.1".to_owned()),
                screen_shape: Some("round".to_owned()),
                width: Some(390),
                height: Some(450),
                build_level: Some(2),
                build_type: Some("user".to_owned()),
            }
        );
    }

    #[test]
    fn installed_keeps_apps_with_only_a_package_name() {
        let payload = Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(0x03, b"com.example.two".to_vec())]),
            )]),
        )]);
        let apps = parse_installed(&payload).expect("valid reply");
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].package.as_deref(), Some("com.example.two"));
        assert_eq!(apps[0].version, None);
        assert_eq!(apps[0].size, None);
    }

    #[test]
    fn read_keeps_going_when_the_parameters_fail() {
        let installed = Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(0x03, b"com.example.one".to_vec())]),
            )]),
        )]);
        let result = read(|message| match message.command {
            0x06 => Err(AppsError::Malformed("no container".to_owned())),
            0x03 => Ok(installed.clone()),
            _ => Err(AppsError::Malformed("unexpected request".to_owned())),
        })
        .expect("app list is required");
        assert_eq!(result.parameters, None);
        assert_eq!(
            result.parameters_error.as_deref(),
            Some("Malformed Huawei data: no container")
        );
        assert_eq!(result.apps.len(), 1);
    }

    #[test]
    fn read_propagates_a_failing_app_list() {
        let error = read(|message| match message.command {
            0x06 => Ok(Vec::new()),
            0x03 => Err(AppsError::Malformed("2A/03 broken".to_owned())),
            _ => Err(AppsError::Malformed("unexpected request".to_owned())),
        })
        .expect_err("list failure must abort the area");
        assert_eq!(error.description(), "Malformed Huawei data: 2A/03 broken");
    }
}
