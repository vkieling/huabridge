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

#[cfg(test)]
mod tests {
    use super::*;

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
