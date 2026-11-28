//! Device-area responder. Lane S2a.
//!
//! Port of `HuaweiDeviceReader` (`macos/Sources/HuaweiWatchData/HuaweiDeviceReader.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` (`ProductInfo`, `BatteryLevel`, `SettingRelated`,
//! `WearStatus`, `ConnectStatus`) and `docs/data/device.md`.
//!
//! Fit 4 quirk 1 (`docs/data/fit4-observed.md`): `01/07` and `01/08` must be sent with the
//! transaction envelope; plaintext requests get `0x000186AA`. The other device reads are not
//! gated, matching the Swift reader. A plaintext-transaction model (the MagicWatch 2) reads both
//! in the clear, so the gate comes from [`SimContext::model`], not from the request alone.

use std::sync::Arc;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{RESULT_NEEDS_ENCRYPTION, RESULT_OK, be16, error_reply, session_too_long};
use crate::dataset::SimDataset;
use crate::{Responder, SimContext};

/// Commands the device responder owns inside service `0x01`.
///
/// `0x05` is the experiment-only set-time write
/// (`docs/fit4-connection-flow.md`, "Post-auth configure experiment"); `0x3e` and `0x3f` are the
/// main-device experiment's set-up device status and reverse capabilities ("Main-device
/// declaration (experiment, user-approved 2026-11-23)"). The engine's policy gate decides whether
/// they may arrive at all.
const COMMANDS: [u8; 12] = [
    0x05, 0x07, 0x08, 0x12, 0x1d, 0x21, 0x30, 0x31, 0x35, 0x3d, 0x3e, 0x3f,
];

/// `01/31` settings bitmap: new TruSleep sync, new RRI sync and new GPS sync.
const SETTING_FLAGS: u8 = 0x02 | 0x04 | 0x08;

/// Answers product information, battery, file-sync flags, wear status and connect status.
///
/// It also answers the experiment-only `01/05` set-time with the instant it stored, which is what
/// `DeviceConfig.TimeRequest.Response` parses (tag `01`, seconds).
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
            0x05 => set_time(request, context),
            0x07 => self.product_information(
                request,
                context.encrypted || !context.model.device_reads_require_encryption(),
            ),
            0x08 => self.battery(
                request,
                context.encrypted || !context.model.device_reads_require_encryption(),
            ),
            0x31 => self.setting_related(),
            0x3d => wear_status(),
            0x35 => connect_status(),
            // Gadgetbridge's init-queue reads and the agreement write. The real watch's replies
            // are not decoded by Gadgetbridge either, so the virtual watch answers minimally:
            // a generic OK for the activity type, the default switch and the agreement, and the
            // two-byte DND/lift type the response parser reads.
            0x12 | 0x21 | 0x30 => error_reply(request, RESULT_OK),
            0x1d => Message::new(
                0x01,
                0x1d,
                Tlv::encode(&[TlvField::new(0x01, [0x00, 0x00])]),
            ),
            // The main-device experiment's two declarations: the live watch's reply was never
            // captured, so the virtual watch answers the generic OK and the client only logs it.
            0x3e | 0x3f => error_reply(request, RESULT_OK),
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

/// `01/05`: the experiment-only set-time write.
///
/// `DeviceConfig.TimeRequest.Request` carries tag `01` (Unix seconds) and tag `02` (zone bytes).
/// The reply is the instant the virtual watch now holds, tag `01`, which is all
/// `DeviceConfig.TimeRequest.Response` reads. A malformed body is accepted as-is: the experiment
/// asks whether the step changes the session limit, not what the watch does with a bad clock.
fn set_time(request: &Message, context: &SimContext) -> Message {
    let stored = Tlv::parse(&request.payload)
        .ok()
        .and_then(|tlv| {
            tlv.first(0x01)
                .and_then(|value| <[u8; 4]>::try_from(value).ok())
        })
        .map(u32::from_be_bytes)
        .unwrap_or_else(|| u32::try_from(context.now.timestamp()).unwrap_or(0));
    Message::new(
        0x01,
        0x05,
        Tlv::encode(&[TlvField::new(0x01, stored.to_be_bytes())]),
    )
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
