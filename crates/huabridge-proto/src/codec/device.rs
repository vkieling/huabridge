//! Device information and DeviceConfig (`01`) reads. Lane A.
//!
//! Port of `HuaweiDeviceReader` (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` and
//! `service/devices/huawei/requests/{GetProductInformationRequest,GetBatteryLevelRequest,GetSettingRelatedRequest,GetWearStatusRequest,GetConnectStatusRequest}.java`.
//! Layouts are documented in `docs/data/device.md`.
//!
//! These are request builders and pure reply parsers. The `read()` orchestration (which sub-reads
//! run, and how a failed one becomes `<name>Error`) belongs to `huabridge-session`.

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
/// [`crate::policy::Experiment::CONFIGURE`] (`docs/fit4-connection-flow.md`, "Post-auth configure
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

/// Builds the `01/3d` wear-status request payload.
///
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

// -------------------------------------------------------------------------------------------
// Gadgetbridge's dynamic init queue (`HUABRIDGE_EXPERIMENT_GB_INIT`).
//
// `initializeDynamicServices` (`service/devices/huawei/HuaweiSupportProvider.java:1055-1102`)
// queues these after capability discovery. Only the reads and the session/handshake steps are
// here; the settings writes stay out of every intent (`docs/fit4-connection-flow.md`,
// "Gadgetbridge init queue experiment"). The builders live in this file because `codec/mod.rs`'s
// module list is frozen, like the DataSync block below; the ones with an existing codec module
// reuse that module instead (`codec::watchface::parameters_request` and friends).
// -------------------------------------------------------------------------------------------

/// Command id of the `01/3C` dual-channel negotiation (`GetDualChannelRequest`).
pub const DUAL_CHANNEL_COMMAND: u8 = 0x3c;

/// Builds the `01/3C` dual-channel request.
///
/// Port of `DeviceConfig.DualChannel.Request`
/// (`devices/huawei/packets/DeviceConfig.java:2018-2035`), queued by `GetDualChannelRequest` when
/// expanded bit 56 is set. Empty tags `01` and `02`; the extend format adds empty `03` and `04`.
#[must_use]
pub fn dual_channel_request_payload(supports_extend: bool) -> Vec<u8> {
    if supports_extend {
        Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04])
    } else {
        Tlv::encode_empty_tags(&[0x01, 0x02])
    }
}

/// Command id of the `01/30` agreement acceptance (`AcceptAgreementRequest`).
pub const ACCEPT_AGREEMENT_COMMAND: u8 = 0x30;

/// The three statements `AcceptAgreement.Request` accepts, in wire order.
///
/// `DeviceConfig.AcceptAgreement.Request`
/// (`devices/huawei/packets/DeviceConfig.java:1737-1767`).
pub const ACCEPT_AGREEMENT_STATEMENTS: [&str; 3] = [
    "software_update_service_statement",
    "device_information_management",
    "user_license_agreement",
];

/// The agreement version Gadgetbridge sends, verbatim.
pub const ACCEPT_AGREEMENT_VERSION: &str = "20230508-20230508-0-0";

/// Builds the `01/30` agreement acceptance.
///
/// Port of `DeviceConfig.AcceptAgreement.Request` (`devices/huawei/packets/DeviceConfig.java`),
/// queued by `AcceptAgreementsRequest` when the watch advertises `01/30`. The body is
/// `81 { 82 { 03 statement, 04 = 01, 05 version, 06 timestamp } × 3 }`; the timestamp is
/// `String.valueOf(System.currentTimeMillis())` in Gadgetbridge, so the host's millisecond value
/// is written as its decimal ASCII digits. **Write:** this records consent on the watch and is
/// reachable only through [`crate::policy::Experiment::GB_INIT`].
#[must_use]
pub fn accept_agreement_request_payload(timestamp_millis: i64) -> Vec<u8> {
    let timestamp = timestamp_millis.to_string();
    let statement = |name: &str| {
        Tlv::encode(&[
            TlvField::new(0x03, name.as_bytes().to_vec()),
            TlvField::new(0x04, vec![0x01]),
            TlvField::new(0x05, ACCEPT_AGREEMENT_VERSION.as_bytes().to_vec()),
            TlvField::new(0x06, timestamp.as_bytes().to_vec()),
        ])
    };
    let mut list = Vec::new();
    for name in ACCEPT_AGREEMENT_STATEMENTS {
        list.extend_from_slice(&Tlv::encode(&[TlvField::new(0x82, statement(name))]));
    }
    Tlv::encode(&[TlvField::new(0x81, list)])
}

/// Command id of the `01/12` activity-type query (`GetActivityTypeRequest`).
pub const ACTIVITY_TYPE_COMMAND: u8 = 0x12;

/// Builds the `01/12` activity-type request.
///
/// Port of `DeviceConfig.ActivityType.Request` (`devices/huawei/packets/DeviceConfig.java:595-624`),
/// queued by `GetActivityTypeRequest` when `01/12` is advertised. Empty tag `01`.
#[must_use]
pub fn activity_type_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Command id of the `01/1D` DND/lift-wrist type read (`GetDndLiftWristTypeRequest`).
pub const DND_LIFT_WRIST_TYPE_COMMAND: u8 = 0x1d;

/// Builds the `01/1D` DND/lift-wrist type request.
///
/// Port of `DeviceConfig.DndLiftWristType.Request`
/// (`devices/huawei/packets/DeviceConfig.java:966-995`), queued by `GetDndLiftWristTypeRequest`
/// when `01/1D` is advertised. A read of the watch's DND type; empty tag `01`.
#[must_use]
pub fn dnd_lift_wrist_type_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Command id of the `01/21` default-switch read (`SendGetDefaultSwitch`).
pub const DEFAULT_SWITCH_COMMAND: u8 = 0x21;

/// Builds the `01/21` default-switch request.
///
/// Port of `DeviceConfig.GetDefaultSwitch.Request`
/// (`devices/huawei/packets/DeviceConfig.java:1000-1014`), queued by `SendGetDefaultSwitch` when
/// `01/21` is advertised. Empty tag `01`.
#[must_use]
pub fn default_switch_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Service id of the notifications family (`Notifications.id`).
pub const NOTIFICATIONS_SERVICE: u8 = 0x02;

/// Command id of the `02/05` notification-capabilities read (`GetNotificationCapabilitiesRequest`).
pub const NOTIFICATION_CAPABILITIES_COMMAND: u8 = 0x05;

/// Command id of the `02/01` notification alert (`HuaweiState.supportsNotificationAlert`).
///
/// Not a request of its own in the init queue; it is the command whose advertisement gates the
/// `02/02` constraints read.
pub const NOTIFICATION_ALERT_COMMAND: u8 = 0x01;

/// Command id of the `02/02` notification-constraints read (`GetNotificationConstraintsRequest`).
pub const NOTIFICATION_CONSTRAINTS_COMMAND: u8 = 0x02;

/// Builds the `02/05` notification-capabilities request.
///
/// Port of `Notifications.NotificationCapabilities.Request`
/// (`devices/huawei/packets/Notifications.java:304-336`), queued by
/// `GetNotificationCapabilitiesRequest` when `supportsPromptPushMessage()` holds and the
/// negotiated protocol version is 2. Empty tag `01`.
#[must_use]
pub fn notification_capabilities_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Builds the `02/02` notification-constraints request.
///
/// Port of `Notifications.NotificationConstraints.Request`
/// (`devices/huawei/packets/Notifications.java:167-239`), queued by
/// `GetNotificationConstraintsRequest` when `02/01` is advertised and the protocol version is 2.
/// Empty tag `01`.
#[must_use]
pub fn notification_constraints_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Service id of the OTA family (`OTA.id`).
pub const OTA_SERVICE: u8 = 0x09;

/// Command id of the `09/15` OTA changelog read (`GetOTAChangeLog`).
pub const OTA_CHANGE_LOG_COMMAND: u8 = 0x15;

/// Builds the `09/15` OTA changelog request.
///
/// Port of `OTA.GetChangeLog.Request` (`devices/huawei/packets/OTA.java:432-447`), queued by
/// `GetOTAChangeLog` when expanded bit 52 is set **and** the watch's OTA software version is
/// known. Tag `01` is that version string, tag `02` the language (`"en"` in Gadgetbridge,
/// behind a TODO for a proper locale).
#[must_use]
pub fn ota_change_log_request_payload(version: &str, language: &str) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x01, version.as_bytes().to_vec()),
        TlvField::new(0x02, language.as_bytes().to_vec()),
    ])
}

//
// `DataSync.ConfigCommand` (`devices/huawei/packets/DataSync.java`) is the message the Fit 4
// sends on its own during fetch and upload sessions and repeats three times before it ends the
// connection (`docs/data/fit4-observed.md` quirk 13). It lives in this file because
// `codec/mod.rs`'s module list is frozen for this lane; the lane report asks for a
// `codec/datasync.rs` when the list may change.
// -------------------------------------------------------------------------------------------

/// Service id of the DataSync family (`DataSync.id`).
pub const DATASYNC_SERVICE: u8 = 0x37;

/// Command id of `DataSync.ConfigCommand`.
pub const DATASYNC_CONFIG_COMMAND: u8 = 0x01;

/// Result code that means "OK" in a DataSync reply (`HuaweiDataSyncCommon.REPLY_OK`).
///
/// Gadgetbridge's `DataSync.getError` returns it when the reply has no `0x7f` tag, so both an
/// omitted and an explicit `0x000186A0` are success.
pub const DATASYNC_REPLY_OK: u32 = encoding::OK_CODE;

/// Tag holding the source package name (`DataSync.ConfigCommand.Request` tag `01`).
pub const DATASYNC_SOURCE_TAG: u8 = 0x01;

/// Tag holding the destination package name (tag `02`).
pub const DATASYNC_DESTINATION_TAG: u8 = 0x02;

/// Tag holding the config item list (tag `83`).
pub const DATASYNC_LIST_TAG: u8 = 0x83;

/// Tag holding one config item inside the list (tag `84`).
pub const DATASYNC_ITEM_TAG: u8 = 0x84;

/// Tag holding one item's config id (tag `05`, a four-byte big-endian int).
pub const DATASYNC_CONFIG_ID_TAG: u8 = 0x05;

/// Tag holding one item's action (tag `06`, one byte).
pub const DATASYNC_ACTION_TAG: u8 = 0x06;

/// Tag holding one item's config data (tag `07`). The codec keeps only its length.
pub const DATASYNC_DATA_TAG: u8 = 0x07;

/// Tag holding one item's undocumented trailing value (tag `08`).
pub const DATASYNC_UNKNOWN_TAG: u8 = 0x08;

/// Package Gadgetbridge registers a DataSync callback for and answers (`HuaweiDataSyncFeatureManager.PKG_NAME`).
pub const DATASYNC_FEATURE_MANAGER_PACKAGE: &str = "featureManager";

/// Package Gadgetbridge's feature answer comes from (`HuaweiDataSyncFeatureManager.SRC_PKG_NAME`).
pub const DATASYNC_CONFIG_MANAGER_PACKAGE: &str = "hw.unitedevice.configManager";

/// Config id of the feature list (`HuaweiDataSyncFeatureManager`, `featuresConfigData.configId`).
pub const DATASYNC_FEATURES_CONFIG_ID: i32 = 900_100_007;

/// Action Gadgetbridge answers with the feature list (`sendCommonFeaturesData((byte) 2, …)`).
pub const DATASYNC_FEATURES_ACTION: u8 = 0x02;

/// Config data of that answer (`new byte[]{0x30, 0x31}`).
pub const DATASYNC_FEATURES_DATA: [u8; 2] = [0x30, 0x31];

/// The config request or reply was not the documented shape.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DataSyncError {
    /// The payload was not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
    /// Tag `01` was missing, so no package could be named.
    #[error("the DataSync message has no source package (tag 01)")]
    MissingSource,
    /// Tag `02` was missing.
    #[error("the DataSync message has no destination package (tag 02)")]
    MissingDestination,
    /// The `83` config list was not itself a TLV.
    #[error("the DataSync config list (tag 83) is not TLV")]
    MalformedList,
    /// One `84` config item was not itself a TLV.
    #[error("a DataSync config item (tag 84) is not TLV")]
    MalformedItem,
}

/// One item of a DataSync config command.
///
/// Port of `HuaweiDataSyncCommon.ConfigData` as filled by `DataSync.ConfigCommand.Response.parseTlv`.
/// The data bytes are deliberately not kept: only the length is, so no trace or debug output can
/// ever print them (`docs/data/fit4-observed.md` quirk 13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataSyncConfigItem {
    /// Tag `05`, `configId`; `-1` in Gadgetbridge means absent.
    pub config_id: Option<i32>,
    /// Tag `06`, `configAction`.
    pub action: Option<u8>,
    /// Length of tag `07`, `configData`. Never the bytes.
    pub data_len: usize,
    /// Tag `08`, `configUnknown`, whose meaning the protocol does not document.
    pub unknown: Option<i64>,
}

/// A decoded `37/01` DataSync config command.
///
/// Port of `DataSync.ConfigCommand.Response.parseTlv` and the dispatch in
/// `AsynchronousResponse.handleDataSyncCommands` /
/// `HuaweiDataSyncManager.handleConfigCommandResponse`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSyncConfig {
    /// Tag `01`: the package that sent the command.
    pub source: String,
    /// Tag `02`: the package the command is addressed to.
    pub destination: String,
    /// Tag `7f` when present. Gadgetbridge treats both absent and `100000` as success.
    pub code: Option<u32>,
    /// The `83`/`84` items, in wire order.
    pub items: Vec<DataSyncConfigItem>,
}

impl DataSyncConfig {
    /// True for the one request Gadgetbridge's feature manager answers: a `featureManager` source
    /// with a first item whose action is `2` (`HuaweiDataSyncFeatureManager.onConfigCommand`).
    #[must_use]
    pub fn is_feature_request(&self) -> bool {
        self.source == DATASYNC_FEATURE_MANAGER_PACKAGE
            && self.first_action() == Some(DATASYNC_FEATURES_ACTION)
    }

    /// The first item's action, which the answer trace line reports.
    #[must_use]
    pub fn first_action(&self) -> Option<u8> {
        self.items.first().and_then(|item| item.action)
    }

    /// The source package with possible identifiers masked, for debug lines.
    #[must_use]
    pub fn masked_source(&self) -> String {
        mask_package(&self.source)
    }

    /// One redacted debug line per item, in the shape lane DC asks for.
    ///
    /// The lines carry the package names, the config id, the action and the data length only;
    /// `copy` is the per-connection count of identical requests. A request with no items still
    /// produces one line so the arrival is visible.
    #[must_use]
    pub fn trace_lines(&self, copy: u32) -> Vec<String> {
        let src = self.masked_source();
        let dst = mask_package(&self.destination);
        let line = |item: Option<&DataSyncConfigItem>| {
            let config_id = item
                .and_then(|item| item.config_id)
                .map_or_else(|| "-".to_owned(), |id| id.to_string());
            let action = item
                .and_then(|item| item.action)
                .map_or_else(|| "-".to_owned(), |action| action.to_string());
            let data_len = item.map_or(0, |item| item.data_len);
            format!(
                "datasync config src={src} dst={dst} config_id={config_id} action={action} \
                 data_len={data_len} copy={copy}"
            )
        };
        if self.items.is_empty() {
            return vec![line(None)];
        }
        self.items.iter().map(|item| line(Some(item))).collect()
    }
}

/// Masks every run of 6 or more hex digits in a package name.
///
/// The same rule as `redact_peer_text` in `auth/hichain_classic.rs`: package names are protocol
/// identifiers, but a long hex run in one could be an account id, so it becomes `<id>`.
fn mask_package(text: &str) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let flush = |run: &mut String, out: &mut String| {
        if run.len() >= 6 {
            out.push_str("<id>");
        } else {
            out.push_str(run);
        }
        run.clear();
    };
    for ch in text
        .chars()
        .filter(|ch| ch.is_ascii() && !ch.is_ascii_control())
    {
        if ch.is_ascii_hexdigit() {
            run.push(ch);
        } else {
            flush(&mut run, &mut out);
            out.push(ch);
        }
    }
    flush(&mut run, &mut out);
    out.trim().chars().take(120).collect()
}

/// Parses a `37/01` DataSync config command.
///
/// Port of `DataSync.ConfigCommand.Response.parseTlv`: tags `01`/`02` are the packages, tag `83`
/// holds `84` items with `05` config id, `06` action, `07` data and `08` an unknown, and a `7f`
/// code other than `100000` ends the parse (`DataSync.getError`,
/// `HuaweiDataSyncCommon.REPLY_OK`).
///
/// # Errors
///
/// [`DataSyncError`] when the payload is not TLV, a package tag is missing, or the `83`/`84`
/// containers are malformed.
pub fn parse_datasync_config(payload: &[u8]) -> Result<DataSyncConfig, DataSyncError> {
    let tlv = Tlv::parse(payload)?;
    let source = utf8_field(tlv.first(DATASYNC_SOURCE_TAG)).ok_or(DataSyncError::MissingSource)?;
    let destination =
        utf8_field(tlv.first(DATASYNC_DESTINATION_TAG)).ok_or(DataSyncError::MissingDestination)?;
    let code = tlv
        .first(RESULT_TAG)
        .and_then(encoding::int)
        .map(|code| u32::try_from(code).unwrap_or(u32::MAX));
    if code.is_some_and(|code| code != DATASYNC_REPLY_OK) {
        return Ok(DataSyncConfig {
            source,
            destination,
            code,
            items: Vec::new(),
        });
    }
    let mut items = Vec::new();
    if let Some(list) = tlv.first(DATASYNC_LIST_TAG) {
        let list = Tlv::parse(list).map_err(|_| DataSyncError::MalformedList)?;
        for item in list.all(DATASYNC_ITEM_TAG) {
            let item = Tlv::parse(item).map_err(|_| DataSyncError::MalformedItem)?;
            items.push(DataSyncConfigItem {
                config_id: item
                    .first(DATASYNC_CONFIG_ID_TAG)
                    .and_then(encoding::int)
                    .and_then(|id| i32::try_from(id).ok()),
                action: item
                    .first(DATASYNC_ACTION_TAG)
                    .and_then(|value| value.first().copied()),
                data_len: item.first(DATASYNC_DATA_TAG).map_or(0, |data| data.len()),
                unknown: item
                    .first(DATASYNC_UNKNOWN_TAG)
                    .and_then(encoding::int)
                    .and_then(|value| i64::try_from(value).ok()),
            });
        }
    }
    Ok(DataSyncConfig {
        source,
        destination,
        code,
        items,
    })
}

/// Builds the answer Gadgetbridge's feature manager sends to a `featureManager` action-2 request.
///
/// Port of `HuaweiDataSyncFeatureManager.sendCommonFeaturesData((byte) 2, {0x30, 0x31})` through
/// `SendDataSyncConfigCommand` and `DataSync.ConfigCommand.Request`: source
/// `hw.unitedevice.configManager`, destination `featureManager`, one `83`/`84` item with config id
/// `900100007`, action `2` and the two bytes. Gadgetbridge then uploads a features file over
/// `28/02`, which this host does not do.
#[must_use]
pub fn datasync_feature_reply_payload() -> Vec<u8> {
    let item = Tlv::encode(&[
        TlvField::new(
            DATASYNC_CONFIG_ID_TAG,
            DATASYNC_FEATURES_CONFIG_ID.to_be_bytes().to_vec(),
        ),
        TlvField::new(DATASYNC_ACTION_TAG, vec![DATASYNC_FEATURES_ACTION]),
        TlvField::new(DATASYNC_DATA_TAG, DATASYNC_FEATURES_DATA.to_vec()),
    ]);
    let list = Tlv::encode(&[TlvField::new(DATASYNC_ITEM_TAG, item)]);
    Tlv::encode(&[
        TlvField::new(
            DATASYNC_SOURCE_TAG,
            DATASYNC_CONFIG_MANAGER_PACKAGE.as_bytes().to_vec(),
        ),
        TlvField::new(
            DATASYNC_DESTINATION_TAG,
            DATASYNC_FEATURE_MANAGER_PACKAGE.as_bytes().to_vec(),
        ),
        TlvField::new(DATASYNC_LIST_TAG, list),
    ])
}

/// Builds the generic DataSync success acknowledgement.
///
/// Gadgetbridge sends nothing for a package it has no callback for
/// (`HuaweiDataSyncManager.handleConfigCommandResponse` returns silently), so this reply has no
/// reference implementation. It swaps the two package tags, as a reply to a request does, and adds
/// the DataSync success code `7f = 100000` (`DataSync.getError`,
/// `HuaweiDataSyncCommon.REPLY_OK`). It carries no `83` items on purpose: echoing an item without
/// its `07` data could look like "this config value is now empty". Used only by the separately
/// named `ack` mode (see `docs/fit4-connection-flow.md`, "DataSync config reply experiment").
#[must_use]
pub fn datasync_config_ack_payload(config: &DataSyncConfig) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(DATASYNC_SOURCE_TAG, config.destination.clone().into_bytes()),
        TlvField::new(DATASYNC_DESTINATION_TAG, config.source.clone().into_bytes()),
        TlvField::new(RESULT_TAG, DATASYNC_REPLY_OK.to_be_bytes().to_vec()),
    ])
}

/// Reads a UTF-8 TLV value, lossily as Gadgetbridge's `new String(bytes, UTF_8)` does.
fn utf8_field(value: Option<&[u8]>) -> Option<String> {
    value.map(|value| String::from_utf8_lossy(value).into_owned())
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

    /// The bytes Gadgetbridge's `DataSync.ConfigCommand.Request` serialises for one item.
    ///
    /// Built from the Java builder rather than from [`super::datasync_config_ack_payload`]:
    /// `01`/`02` are UTF-8 strings, `83` holds `84` items, `05` is a four-byte big-endian int,
    /// `06` one byte and `07` the raw config data (`HuaweiTLV.put(int, int)` uses
    /// `ByteBuffer.allocate(4)`).
    fn gadgetbridge_config_request(config_id: i32, action: u8, data: &[u8]) -> Vec<u8> {
        let item = Tlv::encode(&[
            TlvField::new(0x05, config_id.to_be_bytes().to_vec()),
            TlvField::new(0x06, vec![action]),
            TlvField::new(0x07, data.to_vec()),
        ]);
        let list = Tlv::encode(&[TlvField::new(0x84, item)]);
        Tlv::encode(&[
            TlvField::new(0x01, b"example.source".to_vec()),
            TlvField::new(0x02, b"example.sink".to_vec()),
            TlvField::new(0x83, list),
        ])
    }

    #[test]
    fn datasync_config_parses_the_gadgetbridge_layout() {
        let payload = gadgetbridge_config_request(900_300_007, 2, &[0x01, 0x01, 0x01]);
        let config = parse_datasync_config(&payload).expect("valid config command");
        assert_eq!(
            config,
            DataSyncConfig {
                source: "example.source".to_owned(),
                destination: "example.sink".to_owned(),
                code: None,
                items: vec![DataSyncConfigItem {
                    config_id: Some(900_300_007),
                    action: Some(2),
                    data_len: 3,
                    unknown: None,
                }],
            }
        );
        // The data bytes are never part of the decoded value.
        assert!(!format!("{config:?}").contains("1, 1, 1"));
    }

    #[test]
    fn datasync_config_keeps_items_in_order_and_reports_an_error_code() {
        let first = Tlv::encode(&[
            TlvField::new(0x05, 7_i32.to_be_bytes().to_vec()),
            TlvField::new(0x06, vec![1]),
        ]);
        let second = Tlv::encode(&[
            TlvField::new(0x05, 8_i32.to_be_bytes().to_vec()),
            TlvField::new(0x06, vec![4]),
            TlvField::new(0x08, 42_i64.to_be_bytes().to_vec()),
        ]);
        let list = Tlv::encode(&[
            TlvField::new(0x84, first.clone()),
            TlvField::new(0x84, second),
        ]);
        let payload = Tlv::encode(&[
            TlvField::new(0x01, b"a".to_vec()),
            TlvField::new(0x02, b"b".to_vec()),
            TlvField::new(0x83, list),
        ]);
        let config = parse_datasync_config(&payload).expect("two items");
        assert_eq!(
            config
                .items
                .iter()
                .map(|item| (item.config_id, item.action, item.unknown))
                .collect::<Vec<_>>(),
            vec![(Some(7), Some(1), None), (Some(8), Some(4), Some(42))]
        );

        let rejected = Tlv::encode(&[
            TlvField::new(0x01, b"a".to_vec()),
            TlvField::new(0x02, b"b".to_vec()),
            TlvField::new(0x7f, 100_004_u32.to_be_bytes().to_vec()),
            TlvField::new(0x83, Tlv::encode(&[TlvField::new(0x84, first)])),
        ]);
        let config = parse_datasync_config(&rejected).expect("a rejection is still a config");
        assert_eq!(config.code, Some(100_004));
        assert!(config.items.is_empty(), "a rejection carries no items");
    }

    #[test]
    fn datasync_config_rejects_missing_packages_and_bad_containers() {
        assert_eq!(
            parse_datasync_config(&Tlv::encode(&[TlvField::new(0x02, b"b".to_vec())])),
            Err(DataSyncError::MissingSource)
        );
        assert_eq!(
            parse_datasync_config(&Tlv::encode(&[TlvField::new(0x01, b"a".to_vec())])),
            Err(DataSyncError::MissingDestination)
        );
        let bad_list = Tlv::encode(&[
            TlvField::new(0x01, b"a".to_vec()),
            TlvField::new(0x02, b"b".to_vec()),
            TlvField::new(0x83, vec![0x84, 0x05]),
        ]);
        assert_eq!(
            parse_datasync_config(&bad_list),
            Err(DataSyncError::MalformedList)
        );
        let bad_item = Tlv::encode(&[
            TlvField::new(0x01, b"a".to_vec()),
            TlvField::new(0x02, b"b".to_vec()),
            TlvField::new(0x83, Tlv::encode(&[TlvField::new(0x84, vec![0x05, 0x04])])),
        ]);
        assert_eq!(
            parse_datasync_config(&bad_item),
            Err(DataSyncError::MalformedItem)
        );
    }

    #[test]
    fn datasync_feature_reply_matches_the_gadgetbridge_bytes() {
        // `HuaweiDataSyncFeatureManager.sendCommonFeaturesData`: `hw.unitedevice.configManager` →
        // `featureManager`, one item with id 900100007 (0x35A66FA7), action 2 and data `30 31`.
        assert_eq!(
            datasync_feature_reply_payload(),
            vec![
                0x01, 0x1c, // source: 28 bytes
                b'h', b'w', b'.', b'u', b'n', b'i', b't', b'e', b'd', b'e', b'v', b'i', b'c', b'e',
                b'.', b'c', b'o', b'n', b'f', b'i', b'g', b'M', b'a', b'n', b'a', b'g', b'e', b'r',
                0x02, 0x0e, // destination: 14 bytes
                b'f', b'e', b'a', b't', b'u', b'r', b'e', b'M', b'a', b'n', b'a', b'g', b'e', b'r',
                0x83, 0x0f, // list: 15 bytes
                0x84, 0x0d, // item: 13 bytes
                0x05, 0x04, 0x35, 0xa6, 0x6f, 0xa7, // 900100007
                0x06, 0x01, 0x02, // action 2
                0x07, 0x02, 0x30, 0x31, // data "01"
            ]
        );
        // 01 (1+1+28) + 02 (1+1+14) + 83 (1+1+2+13).
        assert_eq!(datasync_feature_reply_payload().len(), 63);
    }

    #[test]
    fn datasync_feature_request_needs_the_registered_package_and_action_two() {
        let request = Tlv::encode(&[
            TlvField::new(0x01, b"featureManager".to_vec()),
            TlvField::new(0x02, b"hw.watch.health.osa".to_vec()),
        ]);
        let config = parse_datasync_config(&request).expect("no items is still a request");
        assert!(!config.is_feature_request(), "no action means no answer");

        let with_action = parse_datasync_config(&gadgetbridge_config_request(900_100_007, 2, &[]))
            .expect("config");
        assert!(
            !with_action.is_feature_request(),
            "the source is example.source"
        );

        let feature = Tlv::encode(&[
            TlvField::new(0x01, b"featureManager".to_vec()),
            TlvField::new(0x02, b"hw.unitedevice.configManager".to_vec()),
            TlvField::new(
                0x83,
                Tlv::encode(&[TlvField::new(
                    0x84,
                    Tlv::encode(&[
                        TlvField::new(0x05, 900_100_007_i32.to_be_bytes().to_vec()),
                        TlvField::new(0x06, vec![2]),
                    ]),
                )]),
            ),
        ]);
        assert!(
            parse_datasync_config(&feature)
                .expect("feature request")
                .is_feature_request()
        );
    }

    #[test]
    fn datasync_ack_swaps_the_packages_and_reports_success_only() {
        let payload = gadgetbridge_config_request(900_300_007, 2, &[0xaa, 0xbb]);
        let config = parse_datasync_config(&payload).expect("config");
        let ack = datasync_config_ack_payload(&config);
        assert_eq!(
            ack,
            Tlv::encode(&[
                TlvField::new(0x01, b"example.sink".to_vec()),
                TlvField::new(0x02, b"example.source".to_vec()),
                TlvField::new(0x7f, 100_000_u32.to_be_bytes().to_vec()),
            ])
        );
        // No `83` echo: an item without its data could read as an empty config value.
        let parsed = Tlv::parse(&ack).expect("valid ack");
        assert!(parsed.fields().iter().all(|field| field.tag != 0x83));
    }

    #[test]
    fn datasync_trace_lines_carry_ids_and_lengths_but_never_data() {
        let secret = vec![0xde, 0xad, 0xbe, 0xef, 0x00, 0x11];
        let payload = gadgetbridge_config_request(900_300_007, 2, &secret);
        let config = parse_datasync_config(&payload).expect("config");
        let lines = config.trace_lines(3);
        assert_eq!(lines.len(), 1);
        assert_eq!(
            lines[0],
            "datasync config src=example.source dst=example.sink config_id=900300007 \
             action=2 data_len=6 copy=3"
        );
        // Only the two contiguous data runs are distinctive enough to check: ids and lengths can
        // contain the same digits by accident.
        assert!(!lines[0].to_lowercase().contains("dead"));
        assert!(!lines[0].to_lowercase().contains("beef"));

        // A request without items still produces one line.
        let empty = parse_datasync_config(&Tlv::encode(&[
            TlvField::new(0x01, b"s".to_vec()),
            TlvField::new(0x02, b"d".to_vec()),
        ]))
        .expect("config");
        assert_eq!(
            empty.trace_lines(1),
            vec!["datasync config src=s dst=d config_id=- action=- data_len=0 copy=1".to_owned()]
        );
    }

    #[test]
    fn datasync_trace_masks_long_hex_runs_in_package_names() {
        let payload = Tlv::encode(&[
            TlvField::new(0x01, b"hw.0123456789ABCDEF.busy".to_vec()),
            TlvField::new(0x02, b"hw.example.sink".to_vec()),
        ]);
        let config = parse_datasync_config(&payload).expect("config");
        let line = &config.trace_lines(1)[0];
        assert!(line.contains("src=hw.<id>.busy"), "{line}");
        assert!(!line.contains("0123456789ABCDEF"));
        // Two short hex runs (a package name like "abc.def") stay readable.
        assert_eq!(mask_package("abc.def"), "abc.def");
        assert_eq!(mask_package("featureManager"), "featureManager");
    }

    #[test]
    fn init_queue_requests_match_the_gadgetbridge_tag_lists() {
        // `DeviceConfig.DualChannel.Request`: empty 01/02, plus 03/04 in the extend format.
        assert_eq!(
            dual_channel_request_payload(false),
            vec![0x01, 0x00, 0x02, 0x00]
        );
        assert_eq!(
            dual_channel_request_payload(true),
            vec![0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00]
        );
        // `DeviceConfig.ActivityType`, `DndLiftWristType` and `GetDefaultSwitch`: empty tag 01.
        for payload in [
            activity_type_request_payload(),
            dnd_lift_wrist_type_request_payload(),
            default_switch_request_payload(),
        ] {
            assert_eq!(payload, vec![0x01, 0x00]);
        }
        // `Notifications.NotificationCapabilities` and `NotificationConstraints`: empty tag 01.
        for payload in [
            notification_capabilities_request_payload(),
            notification_constraints_request_payload(),
        ] {
            assert_eq!(payload, vec![0x01, 0x00]);
        }
        // `OTA.GetChangeLog`: tag 01 is the version string, tag 02 the language.
        assert_eq!(
            ota_change_log_request_payload("2.0.0.1", "en"),
            vec![
                0x01, 0x07, b'2', b'.', b'0', b'.', b'0', b'.', b'1', 0x02, 0x02, b'e', b'n'
            ]
        );
    }

    #[test]
    fn accept_agreement_matches_the_gadgetbridge_bytes() {
        // `DeviceConfig.AcceptAgreement.Request`: 81 { 82 {03..06} × 3 }, tag 04 one byte and tag
        // 06 the millisecond value as decimal ASCII (String.valueOf).
        let payload = accept_agreement_request_payload(1_700_000_000_123);
        let outer = Tlv::parse(&payload).expect("outer 81");
        assert_eq!(outer.len(), 1);
        let list = Tlv::parse(outer.first(0x81).expect("81")).expect("list");
        let statements: Vec<_> = list.all(0x82).map(<[u8]>::to_vec).collect();
        assert_eq!(statements.len(), 3);
        let mut expected_names = ACCEPT_AGREEMENT_STATEMENTS.iter().copied();
        for statement in statements {
            let fields = Tlv::parse(&statement).expect("statement");
            assert_eq!(fields.len(), 4);
            assert_eq!(
                fields.first(0x03),
                Some(expected_names.next().expect("three names").as_bytes())
            );
            assert_eq!(fields.first(0x04), Some([0x01].as_slice()));
            assert_eq!(
                fields.first(0x05),
                Some(ACCEPT_AGREEMENT_VERSION.as_bytes()),
                "the agreement version is verbatim"
            );
            assert_eq!(fields.first(0x06), Some(b"1700000000123".as_slice()));
        }
        // The tag order inside one statement is 03, 04, 05 and 06, and 04 is one byte.
        let first = Tlv::parse(list.first(0x82).expect("first")).expect("statement");
        assert_eq!(
            first
                .fields()
                .iter()
                .map(|field| field.tag)
                .collect::<Vec<_>>(),
            vec![0x03, 0x04, 0x05, 0x06]
        );
        // A negative or zero instant still serialises as its decimal digits.
        let zero = Tlv::parse(&accept_agreement_request_payload(0)).expect("outer");
        let list = Tlv::parse(zero.first(0x81).expect("81")).expect("list");
        let first = Tlv::parse(list.first(0x82).expect("first")).expect("statement");
        assert_eq!(first.first(0x06), Some(b"0".as_slice()));
    }
}
