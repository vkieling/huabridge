//! Device identity, capability tables and the observed service/command map.

use std::collections::{BTreeMap, BTreeSet};

/// Expanded-capability bits the observed Fit 4 sets (`docs/data/fit4-observed.md`).
///
/// Bits 29 (skin temperature) and 106 (ECG) are deliberately absent; the other documented bits are
/// present exactly as observed.
pub const EXPANDED_CAPABILITIES: [u16; 8] = [107, 113, 143, 168, 199, 206, 235, 255];

/// Services the observed Fit 4 advertises, `0x01` included (`docs/data/fit4-observed.md`).
pub const OBSERVED_SERVICES: [u8; 27] = [
    0x01, 0x02, 0x04, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0f, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1a,
    0x1b, 0x20, 0x25, 0x27, 0x2a, 0x2b, 0x2e, 0x30, 0x32, 0x34, 0x35,
];

/// The 43 service ids `01/02` asks about, in their fixed order. `0x01` is implicit.
pub const KNOWN_SERVICES: [u8; 43] = [
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11,
    0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1d, 0x20, 0x22, 0x23, 0x24, 0x25,
    0x26, 0x27, 0x2a, 0x2b, 0x2d, 0x2e, 0x30, 0x32, 0x33, 0x34, 0x35,
];

/// Fake device identity. Every value is obviously synthetic; no real serial or name appears here.
pub const SIM_PRODUCT_MODEL: &str = "Watch Fit 4 SIM";
/// Fake hardware revision.
pub const SIM_HARDWARE_VERSION: &str = "SIM-HW-FIT4";
/// Fake firmware version.
pub const SIM_FIRMWARE_VERSION: &str = "SIM-1.0.0.1";
/// Fake serial number (`SIM` prefix plus ten digits).
pub const SIM_SERIAL_NUMBER: &str = "SIM0000000001";
/// Fake device name.
pub const SIM_DEVICE_NAME: &str = "SIM Fit 4";
/// Package name the observed watch reports (`docs/data/device.md`).
pub const SIM_PACKAGE_NAME: &str = "com.huawei.health";
/// Region code the observed watch reports.
pub const SIM_REGION_CODE: u16 = 1;
/// OTA signature length the observed watch reports.
pub const SIM_OTA_SIGNATURE_LENGTH: u16 = 512;
/// Synthetic battery percentage, deliberately not a reading from a real watch.
pub const SIM_BATTERY_PERCENT: u8 = 76;

/// Fake Bluetooth name of the virtual Honor MagicWatch 2.
///
/// Matches the `honor magicwatch 2-` prefix (case-insensitive) with an obviously fake suffix.
pub const MAGICWATCH2_DEVICE_NAME: &str = "HONOR MagicWatch 2-XX11";
/// Fake `01/07` name of the virtual Honor MagicWatch 2.
pub const MAGICWATCH2_SIM_DEVICE_NAME: &str = "SIM MagicWatch 2";
/// Fake MagicWatch 2 product model.
pub const MAGICWATCH2_PRODUCT_MODEL: &str = "MagicWatch 2 SIM";
/// Fake MagicWatch 2 hardware revision.
pub const MAGICWATCH2_HARDWARE_VERSION: &str = "SIM-HW-MW2";
/// Fake MagicWatch 2 firmware version.
pub const MAGICWATCH2_FIRMWARE_VERSION: &str = "SIM-9.0.0.2";
/// Fake MagicWatch 2 serial number (`SIM` prefix plus ten digits).
pub const MAGICWATCH2_SERIAL_NUMBER: &str = "SIM0000000002";
/// Battery percentage the virtual MagicWatch 2 reports.
pub const MAGICWATCH2_BATTERY_PERCENT: u8 = 71;

/// Fake Bluetooth name of the virtual Watch Fit 3.
///
/// Matches the `huawei watch fit 3-` prefix (case-insensitive) with an obviously fake suffix.
pub const FIT3_DEVICE_NAME: &str = "HUAWEI WATCH FIT 3-XX31";
/// Fake `01/07` name of the virtual Watch Fit 3.
pub const FIT3_SIM_DEVICE_NAME: &str = "SIM Fit 3";
/// Fake Watch Fit 3 product model.
pub const FIT3_PRODUCT_MODEL: &str = "Watch Fit 3 SIM";
/// Fake Watch Fit 3 hardware revision.
pub const FIT3_HARDWARE_VERSION: &str = "SIM-HW-FIT3";
/// Fake Watch Fit 3 firmware version.
pub const FIT3_FIRMWARE_VERSION: &str = "SIM-1.0.0.3";
/// Fake Watch Fit 3 serial number (`SIM` prefix plus ten digits).
pub const FIT3_SERIAL_NUMBER: &str = "SIM0000000003";
/// Battery percentage the virtual Watch Fit 3 reports.
pub const FIT3_BATTERY_PERCENT: u8 = 88;

/// Fake Bluetooth name of the virtual Watch Fit 4 Pro.
///
/// Matches the `huawei watch fit 4 pro-` prefix (case-insensitive) with an obviously fake
/// suffix.
pub const FIT4PRO_DEVICE_NAME: &str = "HUAWEI WATCH FIT 4 Pro-XX41";
/// Fake `01/07` name of the virtual Watch Fit 4 Pro.
pub const FIT4PRO_SIM_DEVICE_NAME: &str = "SIM Fit 4 Pro";
/// Fake Watch Fit 4 Pro product model.
pub const FIT4PRO_PRODUCT_MODEL: &str = "Watch Fit 4 Pro SIM";
/// Fake Watch Fit 4 Pro hardware revision.
pub const FIT4PRO_HARDWARE_VERSION: &str = "SIM-HW-FIT4P";
/// Fake Watch Fit 4 Pro firmware version.
pub const FIT4PRO_FIRMWARE_VERSION: &str = "SIM-1.0.0.4";
/// Fake Watch Fit 4 Pro serial number (`SIM` prefix plus ten digits).
pub const FIT4PRO_SERIAL_NUMBER: &str = "SIM0000000004";
/// Battery percentage the virtual Watch Fit 4 Pro reports.
pub const FIT4PRO_BATTERY_PERCENT: u8 = 90;

/// Fake Bluetooth name of the virtual Watch Fit 5.
///
/// Matches the `huawei watch fit 5-` prefix (case-insensitive) with an obviously fake suffix.
pub const FIT5_DEVICE_NAME: &str = "HUAWEI WATCH FIT 5-XX51";
/// Fake `01/07` name of the virtual Watch Fit 5.
pub const FIT5_SIM_DEVICE_NAME: &str = "SIM Fit 5";
/// Fake Watch Fit 5 product model.
pub const FIT5_PRODUCT_MODEL: &str = "Watch Fit 5 SIM";
/// Fake Watch Fit 5 hardware revision.
pub const FIT5_HARDWARE_VERSION: &str = "SIM-HW-FIT5";
/// Fake Watch Fit 5 firmware version.
pub const FIT5_FIRMWARE_VERSION: &str = "SIM-1.0.0.5";
/// Fake Watch Fit 5 serial number (`SIM` prefix plus ten digits).
pub const FIT5_SERIAL_NUMBER: &str = "SIM0000000005";
/// Battery percentage the virtual Watch Fit 5 reports.
pub const FIT5_BATTERY_PERCENT: u8 = 86;

/// Fake Bluetooth name of the virtual Watch Fit 5 Pro.
///
/// Matches the `huawei watch fit 5 pro-` prefix (case-insensitive) with an obviously fake
/// suffix.
pub const FIT5PRO_DEVICE_NAME: &str = "HUAWEI WATCH FIT 5 Pro-XX52";
/// Fake `01/07` name of the virtual Watch Fit 5 Pro.
pub const FIT5PRO_SIM_DEVICE_NAME: &str = "SIM Fit 5 Pro";
/// Fake Watch Fit 5 Pro product model.
pub const FIT5PRO_PRODUCT_MODEL: &str = "Watch Fit 5 Pro SIM";
/// Fake Watch Fit 5 Pro hardware revision.
pub const FIT5PRO_HARDWARE_VERSION: &str = "SIM-HW-FIT5P";
/// Fake Watch Fit 5 Pro firmware version.
pub const FIT5PRO_FIRMWARE_VERSION: &str = "SIM-1.0.0.6";
/// Fake Watch Fit 5 Pro serial number (`SIM` prefix plus ten digits).
pub const FIT5PRO_SERIAL_NUMBER: &str = "SIM0000000006";
/// Battery percentage the virtual Watch Fit 5 Pro reports.
pub const FIT5PRO_BATTERY_PERCENT: u8 = 84;

/// Product information and battery the device-area responder reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceTruth {
    /// Model string (`01/07` tag `0A`).
    pub product_model: String,
    /// Hardware revision (`01/07` tag `03`).
    pub hardware_version: String,
    /// Firmware version (`01/07` tag `07`).
    pub firmware_version: String,
    /// Serial number (`01/07` tag `09`); fake on purpose.
    pub serial_number: String,
    /// Bluetooth name (`01/07` tag `11`); fake on purpose.
    pub device_name: String,
    /// Companion package name (`01/07` tag `0F`).
    pub package_name: String,
    /// Region code (`01/07` tag `14`).
    pub region_code: u16,
    /// OTA signature length (`01/07` tag `27`).
    pub ota_signature_length: u16,
    /// Battery percentage (`01/08` tag `01`).
    pub battery_level: u8,
    /// Per-component levels (`01/08` tag `02`).
    pub component_levels: Vec<u8>,
    /// Per-component status; 1 means charging (`01/08` tag `03`).
    pub component_status: Vec<u8>,
}

/// Capability map the `01/02`, `01/03` and `01/37` responder reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitiesTruth {
    /// Advertised services, `0x01` included.
    pub services: BTreeSet<u8>,
    /// Advertised commands per service.
    pub commands: BTreeMap<u8, BTreeSet<u8>>,
    /// Expanded-capability bit numbers (see [`EXPANDED_CAPABILITIES`]).
    pub expanded: BTreeSet<u16>,
}

impl CapabilitiesTruth {
    /// The observed Fit 4 map: 27 services, every known command for them except the account
    /// service (`0x1a` supports only account judgment `05` and switch `06`), and the eight
    /// expanded bits from [`EXPANDED_CAPABILITIES`].
    #[must_use]
    pub fn observed() -> Self {
        let services: BTreeSet<u8> = OBSERVED_SERVICES.into_iter().collect();
        let mut commands = BTreeMap::new();
        for &service in &services {
            let supported: &[u8] = match service {
                // `supported-commands-response-01-and-1a` advertises only these two, which is
                // what makes same-account pairing work and diff-account optimisation unavailable.
                0x1a => &[0x05, 0x06],
                other => known_commands(other).unwrap_or(&[]),
            };
            if !supported.is_empty() {
                commands.insert(service, supported.iter().copied().collect());
            }
        }
        Self {
            services,
            commands,
            expanded: EXPANDED_CAPABILITIES.into_iter().collect(),
        }
    }

    /// True when `01/02` advertises `service`.
    #[must_use]
    pub fn supports_service(&self, service: u8) -> bool {
        service == 0x01 || self.services.contains(&service)
    }

    /// True when `01/03` advertises `command` for `service`; command `0x01` is implicit in
    /// `supports_service`, exactly as `HuaweiCapabilities.supports(_:in:)` in the Swift reference.
    #[must_use]
    pub fn supports_command(&self, service: u8, command: u8) -> bool {
        if command == 0x01 {
            return self.supports_service(service);
        }
        self.commands
            .get(&service)
            .is_some_and(|commands| commands.contains(&command))
    }
}

/// Commands the `01/03` request asks about for a service, in bitmap order. Duplicated here
/// because the simulator is an independent implementation of the watch side.
#[must_use]
pub fn known_commands(service: u8) -> Option<&'static [u8]> {
    Some(match service {
        0x01 => &[
            0x04, 0x07, 0x08, 0x09, 0x0a, 0x0d, 0x0e, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1b, 0x1a,
            0x1d, 0x21, 0x22, 0x23, 0x24, 0x29, 0x2a, 0x2b, 0x32, 0x2e, 0x31, 0x30, 0x35, 0x36,
            0x37, 0x2f,
        ],
        0x02 => &[0x01, 0x04, 0x05, 0x06, 0x07, 0x08],
        0x03 => &[0x01, 0x03, 0x04],
        0x04..=0x06 => &[0x01],
        0x07 => &[
            0x01, 0x03, 0x05, 0x07, 0x08, 0x09, 0x0a, 0x0e, 0x10, 0x13, 0x16, 0x15, 0x17, 0x18,
            0x1b, 0x1c, 0x1d, 0x1e, 0x21, 0x22, 0x23, 0x24, 0x25, 0x28, 0x29, 0x06, 0x1f,
        ],
        0x08 => &[0x01, 0x02, 0x03],
        0x09 => &[0x01, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f],
        0x0a => &[0x01, 0x09, 0x0a],
        0x0b => &[0x01, 0x03],
        0x0c | 0x0d => &[0x01],
        0x0f => &[0x01, 0x03, 0x05, 0x06, 0x07, 0x08, 0x0a, 0x0b, 0x0c],
        0x10..=0x15 => &[0x01],
        0x16 => &[0x01, 0x03, 0x07],
        0x17 => &[0x01, 0x04, 0x06, 0x07, 0x0b, 0x0c, 0x10, 0x12, 0x15, 0x17],
        0x18 => &[0x01, 0x02, 0x04, 0x05, 0x06, 0x09],
        0x19 => &[0x01, 0x04],
        0x1a => &[0x01, 0x03, 0x07, 0x05, 0x06],
        0x1b => &[0x01, 0x0f, 0x19, 0x1a],
        0x1d => &[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a],
        0x20 => &[0x01, 0x02, 0x03, 0x04, 0x09, 0x0a],
        0x22 => &[0x01],
        0x23 => &[0x02, 0x0b],
        0x24 => &[
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
        ],
        0x25 => &[0x02, 0x04, 0x0e],
        0x26 => &[0x02, 0x03],
        0x27 => &[0x01, 0x0e],
        0x2a => &[0x01, 0x06],
        0x2b => &[0x12],
        0x2d => &[0x01],
        0x2e => &[0x01, 0x02, 0x03],
        0x30 => &[0x01],
        0x32 => &[0x01],
        0x33 => &[0x01, 0x02],
        0x34 => &[0x01],
        0x35 => &[0x03, 0x04],
        _ => return None,
    })
}
