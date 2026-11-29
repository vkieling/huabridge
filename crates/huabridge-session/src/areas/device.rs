//! Device area (`01`): product information, battery, file-sync flags and wear/connect status.
//!
//! The layout is in `docs/data/device.md`.
//!
//! Every request here goes through [`EncryptedRequest`], so the channel seals `01/07` and `01/08`
//! whenever the profile's `transactions_encrypted` is true and sends them clear only on a plaintext
//! model such as the MagicWatch 2. A plaintext `01/07`/`01/08` gets `7F = 0x000186AA` from the
//! Fit 4 (`docs/data/fit4-observed.md` quirk 1). A failing sub-read becomes a `<name>Error` key and
//! does not abort the area.

use serde::Serialize;

use huabridge_proto::codec::device::{
    self, Battery, ProductInformation, SettingRelated, TlvDescription,
};

use super::{AreaError, exchange};
use crate::channel::EncryptedRequest;
use crate::connect::AuthenticatedSession;

/// Result of the device area.
///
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

/// Reads everything service `01` offers.
///
/// Product information and battery are always read; `01/31`, `01/3d` and `01/35` only when
/// `01/03` advertised them.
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
/// # Errors
///
/// Any channel failure or a reply that is not valid TLV.
pub async fn product_information(
    session: &mut AuthenticatedSession,
) -> Result<ProductInformation, AreaError> {
    let reply = session
        .request(EncryptedRequest::new(
            device::SERVICE,
            device::PRODUCT_INFORMATION_COMMAND,
            &device::product_information_request_payload(),
        ))
        .await?;
    Ok(device::parse_product_information(&reply.payload)?)
}

/// `01/08`: battery level and per-component levels/status.
///
/// # Errors
///
/// Any channel failure or a reply that is not valid TLV.
pub async fn battery(session: &mut AuthenticatedSession) -> Result<Battery, AreaError> {
    let reply = session
        .request(EncryptedRequest::new(
            device::SERVICE,
            device::BATTERY_COMMAND,
            &device::battery_request_payload(),
        ))
        .await?;
    Ok(device::parse_battery(&reply.payload)?)
}

/// `01/31`: the new-sync flags the files area uses to pick `2C` or `0A`.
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

/// `01/3d`: wear status, reported as a tag list because the reply is not decoded.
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
