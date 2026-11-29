//! Device information and DeviceConfig (`01`) reads.
//!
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

/// Tags requested from `01/07`, in the order the watch expects them.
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

/// A reply the host does not decode yet, reported as a tag list.
///
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TlvDescription {
    /// Every TLV field in wire order.
    pub tlv: Vec<TlvEntry>,
}

/// Builds the `01/07` product-information request payload.
///
#[must_use]
pub fn product_information_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&PRODUCT_INFORMATION_TAGS)
}

/// Builds the `01/08` battery request payload.
///
#[must_use]
pub fn battery_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Builds the `01/31` setting-related request payload.
///
#[must_use]
pub fn setting_related_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&SETTING_RELATED_TAGS)
}

/// Builds the `01/3d` wear-status request payload.
///
#[must_use]
pub fn wear_status_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Builds the `01/35` connect-status request payload.
///
#[must_use]
pub fn connect_status_request_payload() -> Vec<u8> {
    Tlv::encode(&[TlvField::new(0x01, [0x01])])
}

/// Parses the `01/07` product-information reply.
///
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
/// The `7f`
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
/// The host does not decode this reply yet; only the TLV tags are reported.
pub fn parse_wear_status(payload: &[u8]) -> Result<TlvDescription, DeviceError> {
    Ok(TlvDescription {
        tlv: describe(&Tlv::parse(payload)?),
    })
}

/// Parses the `01/35` connect-status reply without decoding it.
///
pub fn parse_connect_status(payload: &[u8]) -> Result<TlvDescription, DeviceError> {
    Ok(TlvDescription {
        tlv: describe(&Tlv::parse(payload)?),
    })
}

/// Small, privacy-safe view of a TLV: tag, length and a numeric value when it fits.
///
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

// `DataSync.ConfigCommand` is the message the Fit 4 sends on its own during fetch and upload
// sessions and repeats three times before it ends the connection (`docs/data/fit4-observed.md`
// quirk 13). It lives in this file because `codec/mod.rs`'s module list is frozen; a future change
// may split it into `codec/datasync.rs`.

/// Service id of the DataSync family (`DataSync.id`).
pub const DATASYNC_SERVICE: u8 = 0x37;

/// Command id of `DataSync.ConfigCommand`.
pub const DATASYNC_CONFIG_COMMAND: u8 = 0x01;

/// Result code that means "OK" in a DataSync reply (`HuaweiDataSyncCommon.REPLY_OK`).
///
/// The reply omits it on success, so both an omitted and an explicit `0x000186A0` are success.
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
/// One `83`/`84` item. The data bytes are deliberately not kept: only the length is, so no
/// trace or debug output can ever print them (`docs/data/fit4-observed.md` quirk 13).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataSyncConfigItem {
    /// Tag `05`, `configId`; `-1` means absent.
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
/// The decoded `83`/`84` items plus the source, destination and result code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataSyncConfig {
    /// Tag `01`: the package that sent the command.
    pub source: String,
    /// Tag `02`: the package the command is addressed to.
    pub destination: String,
    /// Tag `7f` when present. Both absent and `100000` mean success.
    pub code: Option<u32>,
    /// The `83`/`84` items, in wire order.
    pub items: Vec<DataSyncConfigItem>,
}

impl DataSyncConfig {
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

    /// One redacted debug line per item, in the shape the trace convention uses.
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

/// Reads a UTF-8 TLV value, lossily.
fn utf8_field(value: Option<&[u8]>) -> Option<String> {
    value.map(|value| String::from_utf8_lossy(value).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_match_the_documented_tag_lists() {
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

    /// The bytes `DataSync.ConfigCommand.Request` serialises for one item.
    ///
    /// Built from the Java builder rather than from the reply helpers:
    /// `01`/`02` are UTF-8 strings, `83` holds `84` items, `05` is a four-byte big-endian int,
    /// `06` one byte and `07` the raw config data (`HuaweiTLV.put(int, int)` uses
    /// `ByteBuffer.allocate(4)`).
    fn datasync_config_request(config_id: i32, action: u8, data: &[u8]) -> Vec<u8> {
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
    fn datasync_config_parses_the_documented_layout() {
        let payload = datasync_config_request(900_300_007, 2, &[0x01, 0x01, 0x01]);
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
    fn datasync_trace_lines_carry_ids_and_lengths_but_never_data() {
        let secret = vec![0xde, 0xad, 0xbe, 0xef, 0x00, 0x11];
        let payload = datasync_config_request(900_300_007, 2, &secret);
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
}
