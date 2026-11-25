//! Device area (`01`): product information, battery, file-sync flags and wear/connect status.
//!
//! Port of `HuaweiDeviceReader.read` and its sub-reads
//! (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` and `docs/data/device.md`.
//!
//! `01/07` and `01/08` are sealed in the transaction envelope only for a profile whose
//! `device_reads_must_be_encrypted` quirk is set: the Fit 4 answers them with
//! `7F = 0x000186AA` when they arrive as plaintext (`docs/data/fit4-observed.md` quirk 1), while
//! Gadgetbridge sends them unencrypted. Every other device read is always sealed. A failing
//! sub-read becomes a `<name>Error` key and does not abort the area, exactly like the Swift
//! `attempt` closure.

use serde::Serialize;

use huawei_devices::quirks::Quirks;
use huawei_proto::codec::device::{
    self, Battery, ProductInformation, SettingRelated, TlvDescription,
};

use super::{AreaError, exchange};
use crate::channel::EncryptedRequest;
use crate::connect::AuthenticatedSession;

/// Result of the device area.
///
/// Port of the dictionary `HuaweiDeviceReader.read` builds
/// (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`): a sub-read the watch does not
/// advertise leaves both its value and its error key out, a failing one keeps only the error.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRead {
    /// `01/07` product information.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_information: Option<ProductInformation>,
    /// `01/07` failure text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_information_error: Option<String>,
    /// `01/08` battery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery: Option<Battery>,
    /// `01/08` failure text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub battery_error: Option<String>,
    /// `01/31` file-sync flags, when advertised.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting_related: Option<SettingRelated>,
    /// `01/31` failure text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub setting_related_error: Option<String>,
    /// `01/3d` wear status, when advertised.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wear_status: Option<TlvDescription>,
    /// `01/3d` failure text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wear_status_error: Option<String>,
    /// `01/35` connect status, when advertised.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_status: Option<TlvDescription>,
    /// `01/35` failure text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub connect_status_error: Option<String>,
}

/// Reads everything Gadgetbridge reads from service `01`.
///
/// Port of `HuaweiDeviceReader.read(using:capabilities:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`). Product information and battery are
/// always read; `01/31`, `01/3d` and `01/35` only when `01/03` advertised them.
///
/// # Errors
///
/// [`AreaError::Unsupported`] when the watch does not advertise service `0x01`, or a channel
/// failure. Sub-read failures are recorded in the result instead.
pub async fn read(session: &mut AuthenticatedSession) -> Result<DeviceRead, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    let has_service = capabilities.supports_service(0x01);
    let has_setting_related = capabilities.supports_command(0x01, 0x31);
    let has_wear_status = capabilities.supports_command(0x01, 0x3d);
    let has_connect_status = capabilities.supports_command(0x01, 0x35);
    if !has_service {
        return Err(AreaError::Unsupported("service 0x01".to_owned()));
    }

    let mut result = DeviceRead::default();

    match product_information(session).await {
        Ok(value) => result.product_information = Some(value),
        Err(error) if error.is_resumable() => return Err(error),
        Err(error) => result.product_information_error = Some(error.to_string()),
    }
    match battery(session).await {
        Ok(value) => result.battery = Some(value),
        Err(error) if error.is_resumable() => return Err(error),
        Err(error) => result.battery_error = Some(error.to_string()),
    }
    if has_setting_related {
        match setting_related(session).await {
            Ok(value) => result.setting_related = Some(value),
            Err(error) if error.is_resumable() => return Err(error),
            Err(error) => result.setting_related_error = Some(error.to_string()),
        }
    }
    if has_wear_status {
        match wear_status(session).await {
            Ok(value) => result.wear_status = Some(value),
            Err(error) if error.is_resumable() => return Err(error),
            Err(error) => result.wear_status_error = Some(error.to_string()),
        }
    }
    if has_connect_status {
        match connect_status(session).await {
            Ok(value) => result.connect_status = Some(value),
            Err(error) if error.is_resumable() => return Err(error),
            Err(error) => result.connect_status_error = Some(error.to_string()),
        }
    }
    Ok(result)
}

/// `01/07`: hardware, firmware, serial, model, package, name, region and OTA signature length.
///
/// Port of `HuaweiDeviceReader.productInformation(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`).
///
/// # Errors
///
/// Any channel failure or a reply that is not valid TLV.
pub async fn product_information(
    session: &mut AuthenticatedSession,
) -> Result<ProductInformation, AreaError> {
    let quirks = session.capabilities().quirks;
    let reply = session
        .request(read_request(
            quirks,
            device::SERVICE,
            device::PRODUCT_INFORMATION_COMMAND,
            &device::product_information_request_payload(),
        ))
        .await?;
    Ok(device::parse_product_information(&reply.payload)?)
}

/// `01/08`: battery level and per-component levels/status.
///
/// Port of `HuaweiDeviceReader.battery(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`).
///
/// # Errors
///
/// Any channel failure or a reply that is not valid TLV.
pub async fn battery(session: &mut AuthenticatedSession) -> Result<Battery, AreaError> {
    let quirks = session.capabilities().quirks;
    let reply = session
        .request(read_request(
            quirks,
            device::SERVICE,
            device::BATTERY_COMMAND,
            &device::battery_request_payload(),
        ))
        .await?;
    Ok(device::parse_battery(&reply.payload)?)
}

/// Builds a `01/07` or `01/08` request for the profile's documented device-read behaviour.
///
/// `device_reads_must_be_encrypted` is the Fit 4's deviation from Gadgetbridge; an unverified
/// model keeps Gadgetbridge's plaintext request. Every other device command always uses
/// [`exchange`], which seals regardless of the flag.
fn read_request<'a>(
    quirks: Quirks,
    service: u8,
    command: u8,
    payload: &'a [u8],
) -> EncryptedRequest<'a> {
    let request = EncryptedRequest::new(service, command, payload);
    if quirks.device_reads_must_be_encrypted {
        // Force the envelope even on a model whose transactions are normally plaintext: the Fit 4
        // refuses a clear `01/07`/`01/08` whatever its own transaction setting is.
        request.force_encryption()
    } else {
        request.plaintext()
    }
}

/// `01/31`: the new-sync flags the files area uses to pick `2C` or `0A`.
///
/// Port of `HuaweiDeviceReader.settingRelated(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`).
///
/// # Errors
///
/// Any channel failure or a `0x7f` rejection.
pub async fn setting_related(
    session: &mut AuthenticatedSession,
) -> Result<SettingRelated, AreaError> {
    let payload = exchange(
        session,
        device::SERVICE,
        device::SETTING_RELATED_COMMAND,
        &device::setting_related_request_payload(),
    )
    .await?;
    Ok(device::parse_setting_related(&payload)?)
}

/// `01/3d`: wear status, reported as a tag list because Gadgetbridge does not decode it.
///
/// Port of `HuaweiDeviceReader.wearStatus(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`).
///
/// # Errors
///
/// Any channel failure or a reply that is not valid TLV.
pub async fn wear_status(session: &mut AuthenticatedSession) -> Result<TlvDescription, AreaError> {
    let payload = exchange(
        session,
        device::SERVICE,
        device::WEAR_STATUS_COMMAND,
        &device::wear_status_request_payload(),
    )
    .await?;
    Ok(device::parse_wear_status(&payload)?)
}

/// `01/35`: connect status, reported as a tag list.
///
/// Port of `HuaweiDeviceReader.connectStatus(using:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`).
///
/// # Errors
///
/// Any channel failure or a reply that is not valid TLV.
pub async fn connect_status(
    session: &mut AuthenticatedSession,
) -> Result<TlvDescription, AreaError> {
    let payload = exchange(
        session,
        device::SERVICE,
        device::CONNECT_STATUS_COMMAND,
        &device::connect_status_request_payload(),
    )
    .await?;
    Ok(device::parse_connect_status(&payload)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit4_seals_product_info_and_battery_but_gadgetbridge_defaults_stay_plaintext() {
        let payload = device::product_information_request_payload();
        let fit4 = read_request(
            Quirks::WATCH_FIT_4,
            device::SERVICE,
            device::PRODUCT_INFORMATION_COMMAND,
            &payload,
        );
        assert!(fit4.is_encrypted());
        let battery = read_request(
            Quirks::WATCH_FIT_4,
            device::SERVICE,
            device::BATTERY_COMMAND,
            &payload,
        );
        assert!(battery.is_encrypted());

        let plain = read_request(
            Quirks::NONE,
            device::SERVICE,
            device::PRODUCT_INFORMATION_COMMAND,
            &payload,
        );
        assert!(!plain.is_encrypted());
    }
}
