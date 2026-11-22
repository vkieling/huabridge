//! Device-area responder. Lane S2a.
//!
//! Port of `HuaweiDeviceReader` (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` (`ProductInfo`, `BatteryLevel`, `SettingRelated`,
//! `WearStatus`, `ConnectStatus`) and `docs/data/device.md`.
//!
//! Fit 4 quirk 1 (`docs/data/fit4-observed.md`): `01/07` and `01/08` must be sent with the
//! transaction envelope; plaintext requests get `0x000186AA`. The other device reads are not
//! gated, matching the Swift reader.

use std::sync::Arc;

use huawei_proto::message::Message;
use huawei_proto::tlv::{Tlv, TlvField};

use super::{RESULT_NEEDS_ENCRYPTION, be16, error_reply, session_too_long};
use crate::dataset::SimDataset;
use crate::{Responder, SimContext};

/// Commands the device responder owns inside service `0x01`.
const COMMANDS: [u8; 5] = [0x07, 0x08, 0x31, 0x35, 0x3d];

/// `01/31` settings bitmap: new TruSleep sync, new RRI sync and new GPS sync.
const SETTING_FLAGS: u8 = 0x02 | 0x04 | 0x08;

/// Answers product information, battery, file-sync flags, wear status and connect status.
pub struct DeviceResponder {
    dataset: Arc<SimDataset>,
}

impl DeviceResponder {
    /// Creates the responder over the shared dataset.
    #[must_use]
    pub fn new(dataset: Arc<SimDataset>) -> Self {
        Self { dataset }
    }
}

impl Responder for DeviceResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if request.service != 0x01 || !COMMANDS.contains(&request.command) {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }

        let reply = match request.command {
            0x07 => self.product_information(request, context.encrypted),
            0x08 => self.battery(request, context.encrypted),
            0x31 => self.setting_related(),
            0x3d => wear_status(),
            0x35 => connect_status(),
            _ => return None,
        };
        Some(vec![reply])
    }
}

impl DeviceResponder {
    /// `01/07`: hardware, firmware, serial, model, package, name, region and OTA signature length.
    fn product_information(&self, request: &Message, encrypted: bool) -> Message {
        if !encrypted {
            return error_reply(request, RESULT_NEEDS_ENCRYPTION);
        }
        let device = &self.dataset.device;
        let payload = Tlv::encode(&[
            TlvField::new(0x03, device.hardware_version.as_bytes().to_vec()),
            TlvField::new(0x07, device.firmware_version.as_bytes().to_vec()),
            TlvField::new(0x09, device.serial_number.as_bytes().to_vec()),
            TlvField::new(0x0a, device.product_model.as_bytes().to_vec()),
            TlvField::new(0x0f, device.package_name.as_bytes().to_vec()),
            TlvField::new(0x11, device.device_name.as_bytes().to_vec()),
            TlvField::new(0x14, be16(device.region_code)),
            TlvField::new(0x27, be16(device.ota_signature_length)),
        ]);
        Message::new(0x01, 0x07, payload)
    }

    /// `01/08`: level, per-component levels and per-component status (1 = charging).
    fn battery(&self, request: &Message, encrypted: bool) -> Message {
        if !encrypted {
            return error_reply(request, RESULT_NEEDS_ENCRYPTION);
        }
        let device = &self.dataset.device;
        let payload = Tlv::encode(&[
            TlvField::new(0x01, [device.battery_level]),
            TlvField::new(0x02, device.component_levels.clone()),
            TlvField::new(0x03, device.component_status.clone()),
        ]);
        Message::new(0x01, 0x08, payload)
    }

    /// `01/31`: file-sync flags and the smartwatch version string.
    fn setting_related(&self) -> Message {
        let payload = Tlv::encode(&[
            TlvField::new(0x02, [SETTING_FLAGS]),
            TlvField::new(
                0x03,
                self.dataset.device.firmware_version.as_bytes().to_vec(),
            ),
        ]);
        Message::new(0x01, 0x31, payload)
    }
}

/// `01/3D`: Gadgetbridge does not decode this reply; the CLI reports the raw TLV.
fn wear_status() -> Message {
    let payload = Tlv::encode(&[
        TlvField::new(0x01, [0x00]),
        TlvField::new(0x02, [0x01, 0x02]),
    ]);
    Message::new(0x01, 0x3d, payload)
}

/// `01/35`: connect status; tag `01` = 1 means connected.
fn connect_status() -> Message {
    Message::new(0x01, 0x35, Tlv::encode(&[TlvField::new(0x01, [0x01])]))
}
