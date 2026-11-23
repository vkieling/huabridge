//! Device information and DeviceConfig (`01`) reads. Lane A.
//!
//! Port of `HuaweiDeviceReader` (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` and
//! `service/devices/huawei/requests/{GetProductInformationRequest,GetBatteryLevelRequest,GetSettingRelatedRequest,GetWearStatusRequest,GetConnectStatusRequest}.java`.
//! Layouts are documented in `docs/data/device.md`.
//!
//! These are request builders and pure reply parsers. The `read()` orchestration (which sub-reads
//! run, and how a failed one becomes `<name>Error`) belongs to `huawei-session`.

use serde::Serialize;
use thiserror::Error;

use crate::codec::encoding::{self, EncodingError, RESULT_TAG};
use crate::error::ProtoError;
use crate::tlv::{Tlv, TlvField};

/// Service id of the device-configuration family.
pub const SERVICE: u8 = 0x01;

/// Command id of the product-information read.
pub const PRODUCT_INFORMATION_COMMAND: u8 = 0x07;

/// Command id of the battery-level read.
pub const BATTERY_COMMAND: u8 = 0x08;

/// Command id of the setting-related (file-sync flags) read.
pub const SETTING_RELATED_COMMAND: u8 = 0x31;

/// Command id of the wear-status read.
pub const WEAR_STATUS_COMMAND: u8 = 0x3d;

/// Command id of the connect-status read.
pub const CONNECT_STATUS_COMMAND: u8 = 0x35;

/// Tags requested from `01/07`, in the order Gadgetbridge sends them.
pub const PRODUCT_INFORMATION_TAGS: [u8; 16] = [
    0x01, 0x02, 0x07, 0x09, 0x0a, 0x11, 0x12, 0x16, 0x1a, 0x1d, 0x1e, 0x1f, 0x20, 0x21, 0x22, 0x23,
];

/// Tags requested from `01/31`.
pub const SETTING_RELATED_TAGS: [u8; 6] = [0x01, 0x02, 0x03, 0x04, 0x05, 0x06];

/// Error produced by a device read.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DeviceError {
    /// The reply was not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
    /// The watch rejected the read with a `0x7f` code.
    #[error(transparent)]
    Watch(#[from] EncodingError),
}

/// Product information from `01/07`.
///
/// Port of the dictionary returned by `HuaweiDeviceReader.productInformation(using:)`
/// (`HuaweiDeviceReader.swift`); the serde names are exactly the Swift JSON keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProductInformation {
    /// Tag `7f`: the request failed; no other field is meaningful.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Tag `03`: hardware version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardware_version: Option<String>,
    /// Tag `07`: software/firmware version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub software_version: Option<String>,
    /// Tag `09`: serial number. An identifier: keep it local.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial_number: Option<String>,
    /// Tag `0a`: product model, whitespace-trimmed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_model: Option<String>,
    /// Tag `0f`: package name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package_name: Option<String>,
    /// Tag `11`: device name. An identifier: keep it local.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_name: Option<String>,
    /// Tag `14`: region code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region_code: Option<u64>,
    /// Tag `27`: OTA signature length.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ota_signature_length: Option<u64>,
}

/// Battery state from `01/08`.
///
/// Port of the dictionary returned by `HuaweiDeviceReader.battery(using:)`
/// (`HuaweiDeviceReader.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Battery {
    /// Tag `7f`: the request failed; no other field is meaningful.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Tag `01`: battery percentage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<u64>,
    /// Tag `02`: per-component levels, one byte each.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component_levels: Option<Vec<u8>>,
    /// Tag `03`: per-component status; `1` means charging.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component_status: Option<Vec<u8>>,
}

/// File-sync flags from `01/31`.
///
/// Port of the dictionary returned by `HuaweiDeviceReader.settingRelated(using:)`
/// (`HuaweiDeviceReader.swift`); the flags are documented in `docs/data/device.md`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingRelated {
    /// Tag `02` bit `0x02`: new TruSleep sync.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tru_sleep_new_sync: Option<bool>,
    /// Tag `02` bit `0x04`: new RRI sync.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rri_new_sync: Option<bool>,
    /// Tag `02` bit `0x08`: new GPS sync.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gps_new_sync: Option<bool>,
    /// Tag `02`: the raw bitmap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<u64>,
    /// Tag `03`: smartwatch version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smart_watch_version: Option<String>,
}

/// One tag of a not-yet-decoded reply.
///
/// Port of `HuaweiDeviceReader.describe(_:)` (`HuaweiDeviceReader.swift`): tag, length and a
/// numeric value when the value fits in four bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlvEntry {
    /// Tag as `0xNN`.
    pub tag: String,
    /// Value length in bytes.
    pub length: usize,
    /// Numeric value when the tag carries at most four bytes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<u64>,
}

/// A reply Gadgetbridge does not decode yet, reported as a tag list.
///
/// Port of the dictionary returned by `HuaweiDeviceReader.wearStatus(using:)` and
/// `connectStatus(using:)` (`HuaweiDeviceReader.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlvDescription {
    /// Every TLV field in wire order.
    pub tlv: Vec<TlvEntry>,
}

/// Builds the `01/07` product-information request payload.
///
/// Port of `HuaweiDeviceReader.productInformation(using:)` request
/// (`HuaweiDeviceReader.swift`); spec: `GetProductInformationRequest.java`.
#[must_use]
pub fn product_information_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&PRODUCT_INFORMATION_TAGS)
}

/// Builds the `01/08` battery request payload.
///
/// Port of `HuaweiDeviceReader.battery(using:)` request (`HuaweiDeviceReader.swift`); spec:
/// `GetBatteryLevelRequest.java`.
#[must_use]
pub fn battery_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Builds the `01/31` setting-related request payload.
///
/// Port of `HuaweiDeviceReader.settingRelated(using:)` request (`HuaweiDeviceReader.swift`); spec:
/// `GetSettingRelatedRequest.java`.
#[must_use]
pub fn setting_related_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&SETTING_RELATED_TAGS)
}

/// Command id of the set-time write (`DeviceConfig.TimeRequest.id`).
///
/// Experiment-only: the write is on [`crate::policy::DENIED`] and reachable only through
/// [`crate::policy::Experiment::Configure`] (`docs/fit4-connection-flow.md`, "Post-auth configure
/// experiment").
pub const SET_TIME_COMMAND: u8 = 0x05;

/// Builds the `01/05` set-time payload for one instant and zone offset.
///
/// Port of `DeviceConfig.TimeRequest` (`devices/huawei/packets/DeviceConfig.java:384-400`) over
/// `HuaweiUtil.getTimeAndZoneId` (`devices/huawei/HuaweiUtil.java:97-106`), as queued by
/// `SetTimeRequest`. Gadgetbridge builds a 6-byte buffer, then sends:
///
/// - tag `01`: the buffer's first four bytes, the Unix time in **seconds**, big-endian;
/// - tag `02`: the remaining two bytes as a short, the zone hour byte then the minute byte.
///
/// The hour byte is `offset_hours` for east-of-UTC zones and `128 + |offset_hours|` for west-of-UTC
/// ones, truncated to whole hours. The minute byte is `offset_seconds / 60 % 60` with Java's
/// signed remainder, so a zone at -3:30 sends `0x83 0xe2`. The zone *name* is never sent.
#[must_use]
pub fn set_time_payload(unix_seconds: i64, zone_offset_seconds: i32) -> Vec<u8> {
    let seconds = i32::try_from(unix_seconds).unwrap_or(0);
    // Java casts to `byte`, so a negative east/west value truncates the same way here.
    let hour = if zone_offset_seconds < 0 {
        (-zone_offset_seconds / 3600 + 128) as u8
    } else {
        (zone_offset_seconds / 3600) as u8
    };
    let minute = (zone_offset_seconds / 60 % 60) as u8;
    Tlv::encode(&[
        TlvField::new(0x01, seconds.to_be_bytes().to_vec()),
        TlvField::new(0x02, vec![hour, minute]),
    ])
}

/// Command id of the reverse-capabilities declaration (`DeviceConfig.ReverseCapabilities.id`).
///
/// Experiment-only: reachable through [`crate::policy::Experiment::MAIN_DEVICE`] and never through
/// [`crate::policy::is_allowed`] (`docs/fit4-connection-flow.md`, "Main-device declaration
/// (experiment, user-approved 2026-11-23)").
pub const REVERSE_CAPABILITIES_COMMAND: u8 = 0x3f;

/// The six capability bytes Gadgetbridge sends in `01/3f` tag `01`.
///
/// Port of `DeviceConfig.ReverseCapabilities.Request`
/// (`devices/huawei/packets/DeviceConfig.java:2168-2186`): `FD F7 33 FA 29 37`. They are not the
/// host's capabilities in any documented form; the watch only needs to receive them.
pub const REVERSE_CAPABILITIES: [u8; 6] = [0xfd, 0xf7, 0x33, 0xfa, 0x29, 0x37];

/// Builds the `01/3f` reverse-capabilities payload.
///
/// Port of `DeviceConfig.ReverseCapabilities.Request`; Gadgetbridge queues it from
/// `SendReverseCapabilitiesRequest` when expanded bit 182 is set
/// (`HuaweiState.supportsReverseCapabilities`).
#[must_use]
pub fn reverse_capabilities_payload() -> Vec<u8> {
    Tlv::encode(&[TlvField::new(0x01, REVERSE_CAPABILITIES.to_vec())])
}

/// Command id of the set-up-device-status declaration (`DeviceConfig.SetUpDeviceStatusRequest.id`).
///
/// Experiment-only: reachable through [`crate::policy::Experiment::MAIN_DEVICE`], like
/// [`REVERSE_CAPABILITIES_COMMAND`].
pub const SET_UP_DEVICE_STATUS_COMMAND: u8 = 0x3e;

/// Command id of the phone-information exchange (`DeviceConfig.PhoneInfo.id`).
///
/// The watch starts asking for it after the main-device declaration (`01/3e`); the host's answer
/// is experiment-only, like the declaration itself
/// (`docs/fit4-connection-flow.md`, "Main-device declaration (experiment, user-approved
/// 2026-11-23)").
pub const PHONE_INFO_COMMAND: u8 = 0x10;

/// What a watch-initiated `01/10` asks the host to do.
///
/// Port of `DeviceConfig.PhoneInfo.Response.parseTlv`
/// (`devices/huawei/packets/DeviceConfig.java:862-880`), which is also used to read the request's
/// tag list: a body that is exactly one `7f` tag with `0x000186A0` is an ack, anything else is a
/// list of requested tags in wire order (values are ignored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhoneInfoRequest {
    /// `7f = 0x000186A0`: an acknowledgement of a previous answer; the host replies nothing
    /// (`AsynchronousResponse.handlePhoneInfo`, `AsynchronousResponse.java:436-439`).
    Ack,
    /// The requested tag ids, in the request's order.
    Tags(Vec<u8>),
}

/// Parses a watch-initiated `01/10` request body.
///
/// Port of `DeviceConfig.PhoneInfo.Response.parseTlv`; see [`PhoneInfoRequest`].
///
/// # Errors
///
/// [`DeviceError::Protocol`] when the body is not TLV.
pub fn parse_phone_info_request(payload: &[u8]) -> Result<PhoneInfoRequest, DeviceError> {
    let tlv = Tlv::parse(payload)?;
    if tlv.len() == 1 && tlv.first(RESULT_TAG).and_then(encoding::int) == Some(0x0001_86a0) {
        return Ok(PhoneInfoRequest::Ack);
    }
    Ok(PhoneInfoRequest::Tags(
        tlv.fields().iter().map(|field| field.tag).collect(),
    ))
}

/// Builds the `01/10` reply the host sends for the requested tags.
///
/// Port of `DeviceConfig.PhoneInfo.Request` (`devices/huawei/packets/DeviceConfig.java:814-860`),
/// which `GetPhoneInfoRequest` builds from the tag list the watch sent
/// (`service/devices/huawei/requests/GetPhoneInfoRequest.java:36-58`). One TLV per requested tag,
/// in the request's order, with Gadgetbridge's forced values:
///
/// - `00` and `0f` are skipped (no TLV);
/// - `02` (manufacturer), `04` (model) and `15` (OS platform version) are empty strings;
/// - `08` (Android version) is the literal `"14"`;
/// - `11` (app version) is the int `1600103320` (`16.1.3.320`);
/// - every other tag, including `10`, `13`, `14` and `16`, is a single `0x00` byte.
#[must_use]
pub fn phone_info_reply_payload(tags: &[u8]) -> Vec<u8> {
    let mut fields = Vec::with_capacity(tags.len());
    for &tag in tags {
        match tag {
            0x00 | 0x0f => {}
            0x02 | 0x04 | 0x15 => fields.push(TlvField::new(tag, Vec::new())),
            0x08 => fields.push(TlvField::new(tag, b"14".to_vec())),
            0x11 => fields.push(TlvField::new(tag, 1_600_103_320_u32.to_be_bytes().to_vec())),
            _ => fields.push(TlvField::new(tag, vec![0x00])),
        }
    }
    Tlv::encode(&fields)
}

/// The relationship byte that declares this host the watch's main device.
///
/// `SendSetUpDeviceStatusRequest.createRequest` hardcodes `relationShip = 1` with the comment
/// "1 = mainDevice" (`service/devices/huawei/requests/SendSetUpDeviceStatusRequest.java:45`).
pub const MAIN_DEVICE_RELATIONSHIP: u8 = 1;

/// Builds the `01/3e` set-up-device-status payload.
///
/// Port of `DeviceConfig.SetUpDeviceStatusRequest`
/// (`devices/huawei/packets/DeviceConfig.java:2150-2164`), as `SendSetUpDeviceStatusRequest`
/// builds it: tag `01` is the relationship byte ([`MAIN_DEVICE_RELATIONSHIP`] for main device),
/// tag `02` the device name, tag `03` a single `0x00`. `HuaweiTLV.put(int, String)` writes the
/// name's raw UTF-8 bytes, so a name longer than 127 bytes gets a multi-byte length varint, which
/// [`Tlv::encode`] produces.
#[must_use]
pub fn set_up_device_status_payload(relationship: u8, name: &str) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x01, vec![relationship]),
        TlvField::new(0x02, name.as_bytes().to_vec()),
        TlvField::new(0x03, vec![0x00]),
    ])
}

/// Builds the `01/3d` wear-status request payload.///
/// Port of `HuaweiDeviceReader.wearStatus(using:)` request (`HuaweiDeviceReader.swift`); spec:
/// `GetWearStatusRequest.java`.
#[must_use]
pub fn wear_status_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Builds the `01/35` connect-status request payload.
///
/// Port of `HuaweiDeviceReader.connectStatus(using:)` request (`HuaweiDeviceReader.swift`); spec:
/// `GetConnectStatusRequest.java` and `DeviceConfig.ConnectStatusRequest`.
#[must_use]
pub fn connect_status_request_payload() -> Vec<u8> {
    Tlv::encode(&[TlvField::new(0x01, [0x01])])
}

/// Parses the `01/07` product-information reply.
///
/// Port of `HuaweiDeviceReader.productInformation(using:)` (`HuaweiDeviceReader.swift`). A `7f`
/// tag short-circuits the result as `errorCode`, exactly like the Swift code. The Fit 4 requires
/// this request to be sent in the encrypted envelope (`docs/data/device.md`).
pub fn parse_product_information(payload: &[u8]) -> Result<ProductInformation, DeviceError> {
    let tlv = Tlv::parse(payload)?;
    let mut information = ProductInformation::default();
    if let Some(code) = tlv.first(RESULT_TAG).and_then(encoding::int) {
        information.error_code = Some(format!("0x{code:08x}"));
        return Ok(information);
    }
    information.hardware_version = tlv
        .first(0x03)
        .and_then(encoding::string)
        .map(str::to_owned);
    information.software_version = tlv
        .first(0x07)
        .and_then(encoding::string)
        .map(str::to_owned);
    information.serial_number = tlv
        .first(0x09)
        .and_then(encoding::string)
        .map(str::to_owned);
    information.product_model = tlv
        .first(0x0a)
        .and_then(encoding::string)
        .map(|model| model.trim().to_owned());
    information.package_name = tlv
        .first(0x0f)
        .and_then(encoding::string)
        .map(str::to_owned);
    information.device_name = tlv
        .first(0x11)
        .and_then(encoding::string)
        .map(str::to_owned);
    information.region_code = tlv.first(0x14).and_then(encoding::int);
    information.ota_signature_length = tlv.first(0x27).and_then(encoding::int);
    Ok(information)
}

/// Parses the `01/08` battery reply.
///
/// Port of `HuaweiDeviceReader.battery(using:)` (`HuaweiDeviceReader.swift`).
pub fn parse_battery(payload: &[u8]) -> Result<Battery, DeviceError> {
    let tlv = Tlv::parse(payload)?;
    let mut battery = Battery::default();
    if let Some(code) = tlv.first(RESULT_TAG).and_then(encoding::int) {
        battery.error_code = Some(format!("0x{code:08x}"));
        return Ok(battery);
    }
    battery.level = tlv.first(0x01).and_then(encoding::int);
    battery.component_levels = tlv.first(0x02).map(<[u8]>::to_vec);
    battery.component_status = tlv.first(0x03).map(<[u8]>::to_vec);
    Ok(battery)
}

/// Parses the `01/31` setting-related reply.
///
/// Port of `HuaweiDeviceReader.settingRelated(using:)` (`HuaweiDeviceReader.swift`). The `7f`
/// result tag is checked first, so a rejection becomes a [`DeviceError::Watch`].
pub fn parse_setting_related(payload: &[u8]) -> Result<SettingRelated, DeviceError> {
    let tlv = Tlv::parse(payload)?;
    encoding::check_error(&tlv, "01/31")?;
    let mut settings = SettingRelated::default();
    if let Some(flags) = tlv.first(0x02).and_then(encoding::int) {
        settings.tru_sleep_new_sync = Some(flags & 0x02 != 0);
        settings.rri_new_sync = Some(flags & 0x04 != 0);
        settings.gps_new_sync = Some(flags & 0x08 != 0);
        settings.raw = Some(flags);
    }
    settings.smart_watch_version = tlv
        .first(0x03)
        .and_then(encoding::string)
        .map(str::to_owned);
    Ok(settings)
}

/// Parses the `01/3d` wear-status reply without decoding it.
///
/// Port of `HuaweiDeviceReader.wearStatus(using:)` (`HuaweiDeviceReader.swift`). Gadgetbridge does
/// not decode this reply yet; only the TLV tags are reported.
pub fn parse_wear_status(payload: &[u8]) -> Result<TlvDescription, DeviceError> {
    Ok(TlvDescription {
        tlv: describe(&Tlv::parse(payload)?),
    })
}

/// Parses the `01/35` connect-status reply without decoding it.
///
/// Port of `HuaweiDeviceReader.connectStatus(using:)` (`HuaweiDeviceReader.swift`).
pub fn parse_connect_status(payload: &[u8]) -> Result<TlvDescription, DeviceError> {
    Ok(TlvDescription {
        tlv: describe(&Tlv::parse(payload)?),
    })
}

/// Small, privacy-safe view of a TLV: tag, length and a numeric value when it fits.
///
/// Port of `HuaweiDeviceReader.describe(_:)` (`HuaweiDeviceReader.swift`).
#[must_use]
pub fn describe(tlv: &Tlv) -> Vec<TlvEntry> {
    tlv.fields()
        .iter()
        .map(|field| TlvEntry {
            tag: format!("0x{:02x}", field.tag),
            length: field.value.len(),
            value: if field.value.len() <= 4 {
                encoding::int(&field.value)
            } else {
                None
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_time_matches_the_gadgetbridge_bytes_for_fixed_synthetic_instants() {
        // `DeviceConfig.TimeRequest`: tag 01 = (int)(millis / 1000) big-endian, tag 02 = the two
        // zone bytes `HuaweiUtil.getTimeAndZoneId` writes (hour, then minutes). The instant is
        // synthetic: 1_700_000_000 = 0x6553f100 = 2023-11-14T22:13:20Z.
        assert_eq!(
            set_time_payload(1_700_000_000, 0),
            vec![0x01, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x02, 0x02, 0x00, 0x00]
        );
        // East of UTC: whole hours, then the minutes.
        assert_eq!(
            set_time_payload(1_700_000_000, 3_600),
            vec![0x01, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x02, 0x02, 0x01, 0x00]
        );
        assert_eq!(
            set_time_payload(1_700_000_000, 19_800),
            vec![0x01, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x02, 0x02, 0x05, 0x1e]
        );
        // West of UTC sets bit 7 of the hour byte (`128 + |hours|`).
        assert_eq!(
            set_time_payload(1_700_000_000, -18_000),
            vec![0x01, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x02, 0x02, 0x85, 0x00]
        );
        // A half-hour zone keeps Java's signed remainder, so -3:30 sends 0xe2 and not 0x1e.
        assert_eq!(
            set_time_payload(1_700_000_000, -12_600),
            vec![0x01, 0x04, 0x65, 0x53, 0xf1, 0x00, 0x02, 0x02, 0x83, 0xe2]
        );
        // Out-of-range seconds never panic; the field is an int on the wire.
        assert_eq!(set_time_payload(i64::MAX, 0)[..6], [0x01, 0x04, 0, 0, 0, 0]);
    }

    #[test]
    fn reverse_capabilities_match_the_gadgetbridge_bytes() {
        // `DeviceConfig.ReverseCapabilities.Request`: tag 01 = `FD F7 33 FA 29 37`, no other tag.
        assert_eq!(
            reverse_capabilities_payload(),
            vec![0x01, 0x06, 0xfd, 0xf7, 0x33, 0xfa, 0x29, 0x37]
        );
        assert_eq!(REVERSE_CAPABILITIES_COMMAND, 0x3f);
    }

    #[test]
    fn set_up_device_status_matches_the_gadgetbridge_bytes() {
        // `DeviceConfig.SetUpDeviceStatusRequest`: tag 01 = relationship, tag 02 = the name's raw
        // UTF-8 bytes, tag 03 = 00. Hand-computed for the synthetic name "SIM Watch" (9 bytes,
        // 53 49 4d 20 57 61 74 63 68).
        assert_eq!(
            set_up_device_status_payload(MAIN_DEVICE_RELATIONSHIP, "SIM Watch"),
            vec![
                0x01, 0x01, 0x01, 0x02, 0x09, 0x53, 0x49, 0x4d, 0x20, 0x57, 0x61, 0x74, 0x63, 0x68,
                0x03, 0x01, 0x00,
            ]
        );
        assert_eq!(MAIN_DEVICE_RELATIONSHIP, 1);
        assert_eq!(SET_UP_DEVICE_STATUS_COMMAND, 0x3e);
        // Other relationships and an empty name keep the same tag order; `HuaweiTLV.put` writes an
        // empty string as a zero-length value rather than dropping the tag.
        assert_eq!(
            set_up_device_status_payload(2, ""),
            vec![0x01, 0x01, 0x02, 0x02, 0x00, 0x03, 0x01, 0x00]
        );
        // `HuaweiTLV.put(int, String)` is UTF-8, so the length is in bytes, not characters.
        assert_eq!(
            set_up_device_status_payload(1, "WATCH-é"),
            vec![
                0x01, 0x01, 0x01, 0x02, 0x08, 0x57, 0x41, 0x54, 0x43, 0x48, 0x2d, 0xc3, 0xa9, 0x03,
                0x01, 0x00,
            ]
        );
    }

    #[test]
    fn phone_info_requests_are_acknowledgements_or_tag_lists() {
        // `DeviceConfig.PhoneInfo.Response.parseTlv`: one `7f` with 0x000186A0 is the ack.
        let ack = Tlv::encode(&[TlvField::new(RESULT_TAG, 0x0001_86a0_u32.to_be_bytes())]);
        assert_eq!(
            parse_phone_info_request(&ack).expect("ack parses"),
            PhoneInfoRequest::Ack
        );
        // Any other code is just a tag.
        let refused = Tlv::encode(&[TlvField::new(RESULT_TAG, 0x0001_86a4_u32.to_be_bytes())]);
        assert_eq!(
            parse_phone_info_request(&refused).expect("code parses"),
            PhoneInfoRequest::Tags(vec![0x7f])
        );
        // A tag list keeps the request's order and ignores the values.
        let tags = Tlv::encode(&[
            TlvField::new(0x02, Vec::new()),
            TlvField::new(0x08, vec![0x01, 0x02]),
            TlvField::new(0x11, Vec::new()),
        ]);
        assert_eq!(
            parse_phone_info_request(&tags).expect("tags parse"),
            PhoneInfoRequest::Tags(vec![0x02, 0x08, 0x11])
        );
        assert!(parse_phone_info_request(&[0x02]).is_err(), "truncated TLV");
    }

    #[test]
    fn phone_info_reply_matches_the_gadgetbridge_forced_values() {
        // `DeviceConfig.PhoneInfo.Request`: one TLV per requested tag, in order, with the forced
        // values. The request list is `02 00 04 08 0f 11 15 16`; `00` and `0f` are skipped.
        assert_eq!(
            phone_info_reply_payload(&[0x02, 0x00, 0x04, 0x08, 0x0f, 0x11, 0x15, 0x16]),
            vec![
                0x02, 0x00, // manufacturer ""
                0x04, 0x00, // model ""
                0x08, 0x02, 0x31, 0x34, // "14"
                0x11, 0x04, 0x5f, 0x5f, 0xa3, 0x98, // int 1600103320
                0x15, 0x00, // buildOSPlatformVersion ""
                0x16, 0x01, 0x00, // phoneCapability 0x00
            ]
        );
        // Every remaining tag is a single zero byte, and a repeated tag stays repeated.
        assert_eq!(
            phone_info_reply_payload(&[0x10, 0x13, 0x14, 0x16, 0x10]),
            vec![
                0x10, 0x01, 0x00, 0x13, 0x01, 0x00, 0x14, 0x01, 0x00, 0x16, 0x01, 0x00, 0x10, 0x01,
                0x00,
            ]
        );
        assert_eq!(phone_info_reply_payload(&[]), Vec::<u8>::new());
        assert_eq!(
            phone_info_reply_payload(&[0x00, 0x0f]),
            Vec::<u8>::new(),
            "the two skipped tags produce no body"
        );
    }

    #[test]
    fn requests_match_the_gadgetbridge_tag_lists() {
        // HuaweiDeviceReader request payloads; GetProductInformationRequest and friends.
        assert_eq!(
            product_information_request_payload(),
            vec![
                0x01, 0x00, 0x02, 0x00, 0x07, 0x00, 0x09, 0x00, 0x0a, 0x00, 0x11, 0x00, 0x12, 0x00,
                0x16, 0x00, 0x1a, 0x00, 0x1d, 0x00, 0x1e, 0x00, 0x1f, 0x00, 0x20, 0x00, 0x21, 0x00,
                0x22, 0x00, 0x23, 0x00,
            ]
        );
        assert_eq!(battery_request_payload(), vec![0x01, 0x00]);
        assert_eq!(
            setting_related_request_payload(),
            vec![
                0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00, 0x05, 0x00, 0x06, 0x00
            ]
        );
        assert_eq!(wear_status_request_payload(), vec![0x01, 0x00]);
        assert_eq!(connect_status_request_payload(), vec![0x01, 0x01, 0x01]);
    }

    #[test]
    fn setting_flags_map_to_the_documented_bits() {
        // HuaweiDeviceReader.settingRelated; docs/data/device.md.
        let payload = Tlv::encode(&[
            TlvField::new(0x02, [0x0e]),
            TlvField::new(0x03, b"2.0.0.1".to_vec()),
        ]);
        let settings = parse_setting_related(&payload).expect("valid reply");
        assert_eq!(settings.tru_sleep_new_sync, Some(true));
        assert_eq!(settings.rri_new_sync, Some(true));
        assert_eq!(settings.gps_new_sync, Some(true));
        assert_eq!(settings.raw, Some(0x0e));
        assert_eq!(settings.smart_watch_version.as_deref(), Some("2.0.0.1"));
    }

    #[test]
    fn product_information_reports_a_7f_error_before_other_tags() {
        // HuaweiDeviceReader.productInformation; docs/data/device.md Fit 4 quirk.
        let payload = Tlv::encode(&[
            TlvField::new(0x07, b"1.0.0.1".to_vec()),
            TlvField::new(0x7f, [0x00, 0x01, 0x86, 0xaa]),
        ]);
        let information = parse_product_information(&payload).expect("valid reply");
        assert_eq!(information.error_code.as_deref(), Some("0x000186aa"));
        assert_eq!(information.software_version, None);
    }

    #[test]
    fn battery_decodes_component_arrays() {
        let payload = Tlv::encode(&[
            TlvField::new(0x01, [87]),
            TlvField::new(0x02, [87, 50]),
            TlvField::new(0x03, [0, 1]),
        ]);
        let battery = parse_battery(&payload).expect("valid reply");
        assert_eq!(battery.level, Some(87));
        assert_eq!(battery.component_levels, Some(vec![87, 50]));
        assert_eq!(battery.component_status, Some(vec![0, 1]));
    }

    #[test]
    fn undescribed_replies_report_tag_and_length_only() {
        let payload = Tlv::encode(&[
            TlvField::new(0x01, [0x00]),
            TlvField::new(0x02, [0x01, 0x02]),
            TlvField::new(0x03, [0x00; 5]),
        ]);
        let description = parse_wear_status(&payload).expect("valid reply");
        assert_eq!(
            description.tlv,
            vec![
                TlvEntry {
                    tag: "0x01".to_owned(),
                    length: 1,
                    value: Some(0)
                },
                TlvEntry {
                    tag: "0x02".to_owned(),
                    length: 2,
                    value: Some(258)
                },
                TlvEntry {
                    tag: "0x03".to_owned(),
                    length: 5,
                    value: None
                },
            ]
        );
    }
}
