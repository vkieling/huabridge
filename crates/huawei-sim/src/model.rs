//! The watch models the simulator can play.
//!
//! [`SimModel::WatchFit4`] is the verified development watch and keeps the exported dataset,
//! quirks and encrypted transaction envelope unchanged. [`SimModel::MagicWatch2`] is the first
//! second model: a Classic Honor watch whose Gadgetbridge coordinator
//! (`devices/huawei/honormagicwatch2/HonorMagicWatch2Coordinator.java`) reports plaintext
//! transactions, with no Fit 4 quirks and a smaller capability set.
//!
//! The four Fit family variants — [`SimModel::WatchFit3`], [`SimModel::WatchFit4Pro`],
//! [`SimModel::WatchFit5`] and [`SimModel::WatchFit5Pro`] — are experimental, best-effort models.
//! Gadgetbridge's `HuaweiWatchFit3Coordinator`, `HuaweiWatchFit4ProCoordinator` (shared with the
//! Fit 4) and `HuaweiWatchFit5(Pro)Coordinator` only extend `HuaweiBRCoordinator` and change the
//! name prefix (`HuaweiConstants.HUAWEI_WATCH_FIT_{3,4,4_PRO,5,5_PRO}_NAME`); no coordinator
//! override changes the transaction envelope, the authentication path or the capability set. The
//! variants therefore reuse the Fit 4's protocol behaviour exactly and differ only in identity and
//! the published screen resolution. Nothing about them is verified against a real watch.
//!
//! Model selection is *not* a scenario: a scenario scripts a fault on a healthy watch, while a
//! model changes the identity, authentication parameters, capability map, dataset and transaction
//! envelope. The engine still shares one responder set, so every model exercises the same client
//! code paths without a second copy of the simulator.

use crate::Scenario;
use crate::auth::LinkParametersReply;
use crate::dataset::{
    DeviceTruth, FIT3_BATTERY_PERCENT, FIT3_DEVICE_NAME, FIT3_FIRMWARE_VERSION,
    FIT3_HARDWARE_VERSION, FIT3_PRODUCT_MODEL, FIT3_SERIAL_NUMBER, FIT3_SIM_DEVICE_NAME,
    FIT4PRO_BATTERY_PERCENT, FIT4PRO_DEVICE_NAME, FIT4PRO_FIRMWARE_VERSION,
    FIT4PRO_HARDWARE_VERSION, FIT4PRO_PRODUCT_MODEL, FIT4PRO_SERIAL_NUMBER,
    FIT4PRO_SIM_DEVICE_NAME, FIT5_BATTERY_PERCENT, FIT5_DEVICE_NAME, FIT5_FIRMWARE_VERSION,
    FIT5_HARDWARE_VERSION, FIT5_PRODUCT_MODEL, FIT5_SERIAL_NUMBER, FIT5_SIM_DEVICE_NAME,
    FIT5PRO_BATTERY_PERCENT, FIT5PRO_DEVICE_NAME, FIT5PRO_FIRMWARE_VERSION,
    FIT5PRO_HARDWARE_VERSION, FIT5PRO_PRODUCT_MODEL, FIT5PRO_SERIAL_NUMBER,
    FIT5PRO_SIM_DEVICE_NAME, MAGICWATCH2_BATTERY_PERCENT, MAGICWATCH2_DEVICE_NAME,
    MAGICWATCH2_FIRMWARE_VERSION, MAGICWATCH2_HARDWARE_VERSION, MAGICWATCH2_PRODUCT_MODEL,
    MAGICWATCH2_SERIAL_NUMBER, MAGICWATCH2_SIM_DEVICE_NAME, SIM_PRODUCT_MODEL, SimDataset,
};

/// One watch model the simulator can play.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SimModel {
    /// The verified Huawei Watch Fit 4: support type 4, HiChain classic, AES-GCM transaction
    /// envelope and the full observed dataset.
    #[default]
    WatchFit4,
    /// Experimental: Huawei Watch Fit 3, the Fit 4 protocol under the Fit 3 identity.
    WatchFit3,
    /// Experimental: Huawei Watch Fit 4 Pro, the Fit 4 protocol under the Pro identity.
    WatchFit4Pro,
    /// Experimental: Huawei Watch Fit 5, the Fit 4 protocol under the Fit 5 identity.
    WatchFit5,
    /// Experimental: Huawei Watch Fit 5 Pro, the Fit 4 protocol under the Fit 5 Pro identity.
    WatchFit5Pro,
    /// The Honor MagicWatch 2: Classic transport, plaintext post-auth transactions, no Fit 4
    /// quirks and a smaller LiteOS-era capability set.
    MagicWatch2,
}

/// The identity strings and battery level that make a Fit family variant its own model.
struct FamilyIdentity {
    device_name: &'static str,
    product_model: &'static str,
    hardware_version: &'static str,
    firmware_version: &'static str,
    serial_number: &'static str,
    battery_level: u8,
}

impl SimModel {
    /// Every model, in the order the front ends list them.
    pub const ALL: [Self; 6] = [
        Self::WatchFit4,
        Self::WatchFit3,
        Self::WatchFit4Pro,
        Self::WatchFit5,
        Self::WatchFit5Pro,
        Self::MagicWatch2,
    ];

    /// CLI, helper and desktop spelling.
    ///
    /// The Fit 4 keeps the long verified spelling; the experimental variants use the compact
    /// names the simulator was asked to expose (`fit3`, `fit4pro`, `fit5`, `fit5pro`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::WatchFit4 => "watch-fit-4",
            Self::WatchFit3 => "fit3",
            Self::WatchFit4Pro => "fit4pro",
            Self::WatchFit5 => "fit5",
            Self::WatchFit5Pro => "fit5pro",
            Self::MagicWatch2 => "magicwatch2",
        }
    }

    /// Parses a `--sim-model` value.
    ///
    /// The Fit 4 also answers to `fit4`, and every Fit family variant answers to its registry
    /// id (`watch-fit-3`, `watch-fit-4-pro`, …), which keeps the flag forgiving while the
    /// canonical spellings stay the ones in [`SimModel::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "watch-fit-4" | "fit4" => Some(Self::WatchFit4),
            "fit3" | "watch-fit-3" => Some(Self::WatchFit3),
            "fit4pro" | "watch-fit-4-pro" => Some(Self::WatchFit4Pro),
            "fit5" | "watch-fit-5" => Some(Self::WatchFit5),
            "fit5pro" | "watch-fit-5-pro" => Some(Self::WatchFit5Pro),
            "magicwatch2" | "magic-watch-2" => Some(Self::MagicWatch2),
            _ => None,
        }
    }

    /// True for the Fit family variants that reuse the Fit 4 protocol.
    ///
    /// The verified Fit 4 is included: every protocol behaviour the family shares is defined by
    /// the Fit 4, and the MagicWatch 2 is the one model that deliberately differs.
    #[must_use]
    pub const fn is_fit_family(self) -> bool {
        !matches!(self, Self::MagicWatch2)
    }

    /// Bluetooth name and `01/07` identity the virtual watch advertises.
    ///
    /// Each experimental variant carries the lower-cased Gadgetbridge
    /// `HuaweiConstants.HUAWEI_WATCH_FIT_*_NAME` prefix with an obviously fake suffix. The
    /// MagicWatch 2 suffix matches `HuaweiConstants.HO_MAGICWATCH2_NAME`
    /// (`HONOR MagicWatch 2-`, case-insensitive).
    #[must_use]
    pub const fn device_name(self) -> &'static str {
        match self {
            Self::WatchFit4 => crate::scenario::FIT4_DEVICE_NAME,
            Self::WatchFit3 => FIT3_DEVICE_NAME,
            Self::WatchFit4Pro => FIT4PRO_DEVICE_NAME,
            Self::WatchFit5 => FIT5_DEVICE_NAME,
            Self::WatchFit5Pro => FIT5PRO_DEVICE_NAME,
            Self::MagicWatch2 => MAGICWATCH2_DEVICE_NAME,
        }
    }

    /// Model string shown in the desktop demo list and in `01/07` tag `0a`.
    #[must_use]
    pub const fn product_model(self) -> &'static str {
        match self {
            Self::WatchFit4 => SIM_PRODUCT_MODEL,
            Self::WatchFit3 => FIT3_PRODUCT_MODEL,
            Self::WatchFit4Pro => FIT4PRO_PRODUCT_MODEL,
            Self::WatchFit5 => FIT5_PRODUCT_MODEL,
            Self::WatchFit5Pro => FIT5PRO_PRODUCT_MODEL,
            Self::MagicWatch2 => MAGICWATCH2_PRODUCT_MODEL,
        }
    }

    /// Link-parameters reply the watch returns from `01/01`.
    ///
    /// The Fit family keeps the Fit 4's support type `0x04`, so the same HiChain 3 negotiation
    /// and AES-GCM envelope run for every variant. The MagicWatch 2 reports support type `0x01`.
    /// Gadgetbridge's `HuaweiSupportProvider.isHiChain()` treats `1 || 3` as HiChain and, because
    /// the type is not `4`, sends auth mode `2`; the watch's `01/33` reply then carries tag
    /// `01 = 01`, which `DeviceConfig.SecurityNegotiation.Response` maps to `0x0186a0`, i.e.
    /// classic HiChain. This is the older-LiteOS path best supported by the Gadgetbridge source;
    /// no MagicWatch 2 trace exists in the workspace, so `docs/sim.md` records it as an
    /// assumption and the first live `diagnose --report` is what confirms it.
    #[must_use]
    pub fn link_parameters(self) -> LinkParametersReply {
        match self {
            Self::MagicWatch2 => LinkParametersReply::magicwatch2(),
            _ => LinkParametersReply::fit4(),
        }
    }

    /// Whether post-authentication requests and replies use the transaction envelope.
    ///
    /// Source: `HuaweiCoordinator.isTransactionCrypted()`; the MagicWatch 2 coordinator overrides
    /// it to `false`, and `docs/devices/README.md` records that row. The Fit family coordinators
    /// do not override it.
    #[must_use]
    pub const fn transactions_encrypted(self) -> bool {
        self.is_fit_family()
    }

    /// Whether `01/07` and `01/08` must be sealed (the Fit 4's first documented quirk).
    ///
    /// A plaintext-transaction model reads them in the clear, like every other device read.
    #[must_use]
    pub const fn device_reads_require_encryption(self) -> bool {
        self.transactions_encrypted()
    }

    /// Whether the `1a/05` reply batch carries the Fit 4's DataSync and Weather pushes.
    ///
    /// The two pushes were observed on the Watch Fit 4 (`docs/fit4-connection-flow.md`); nothing
    /// says a LiteOS watch sends them, so the MagicWatch 2 gets a clean account reply. The Fit
    /// family reuses the Fit 4 behaviour.
    #[must_use]
    pub const fn account_pushes(self) -> bool {
        self.is_fit_family()
    }

    /// Screen width and height the `27/01` watchface parameters report.
    ///
    /// The Fit 4 keeps the historical synthetic `390 × 450` the exports and fixtures carry. The
    /// Fit family reports the published panel resolution: Huawei lists `480 × 408` pixels for the
    /// Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro (all portrait `408` wide by `480` high; the Fit 5
    /// Pro's larger 1.92-inch panel keeps the same pixel count). See `docs/sim.md`, "Fit family".
    #[must_use]
    pub const fn watchface_screen(self) -> (u16, u16) {
        match self {
            Self::WatchFit4 | Self::MagicWatch2 => (SIM_WATCHFACE_WIDTH, SIM_WATCHFACE_HEIGHT),
            Self::WatchFit3 | Self::WatchFit4Pro | Self::WatchFit5 | Self::WatchFit5Pro => {
                (FIT_FAMILY_WATCHFACE_WIDTH, FIT_FAMILY_WATCHFACE_HEIGHT)
            }
        }
    }

    /// Seed XOR value that gives each variant its own deterministic dataset.
    ///
    /// The Fit 4 and the MagicWatch 2 keep `0`, so their exported fixtures stay byte-identical.
    #[must_use]
    pub const fn dataset_seed_offset(self) -> u64 {
        match self {
            Self::WatchFit4 | Self::MagicWatch2 => 0,
            Self::WatchFit3 => 0x0000_0000_0000_0033,
            Self::WatchFit4Pro => 0x0000_0000_0000_0044,
            Self::WatchFit5 => 0x0000_0000_0000_0055,
            Self::WatchFit5Pro => 0x0000_0000_0000_0066,
        }
    }

    /// The identity a Fit family variant replaces in the generated dataset.
    const fn family_identity(self) -> Option<FamilyIdentity> {
        match self {
            Self::WatchFit4 | Self::MagicWatch2 => None,
            Self::WatchFit3 => Some(FamilyIdentity {
                device_name: FIT3_SIM_DEVICE_NAME,
                product_model: FIT3_PRODUCT_MODEL,
                hardware_version: FIT3_HARDWARE_VERSION,
                firmware_version: FIT3_FIRMWARE_VERSION,
                serial_number: FIT3_SERIAL_NUMBER,
                battery_level: FIT3_BATTERY_PERCENT,
            }),
            Self::WatchFit4Pro => Some(FamilyIdentity {
                device_name: FIT4PRO_SIM_DEVICE_NAME,
                product_model: FIT4PRO_PRODUCT_MODEL,
                hardware_version: FIT4PRO_HARDWARE_VERSION,
                firmware_version: FIT4PRO_FIRMWARE_VERSION,
                serial_number: FIT4PRO_SERIAL_NUMBER,
                battery_level: FIT4PRO_BATTERY_PERCENT,
            }),
            Self::WatchFit5 => Some(FamilyIdentity {
                device_name: FIT5_SIM_DEVICE_NAME,
                product_model: FIT5_PRODUCT_MODEL,
                hardware_version: FIT5_HARDWARE_VERSION,
                firmware_version: FIT5_FIRMWARE_VERSION,
                serial_number: FIT5_SERIAL_NUMBER,
                battery_level: FIT5_BATTERY_PERCENT,
            }),
            Self::WatchFit5Pro => Some(FamilyIdentity {
                device_name: FIT5PRO_SIM_DEVICE_NAME,
                product_model: FIT5PRO_PRODUCT_MODEL,
                hardware_version: FIT5PRO_HARDWARE_VERSION,
                firmware_version: FIT5PRO_FIRMWARE_VERSION,
                serial_number: FIT5PRO_SERIAL_NUMBER,
                battery_level: FIT5PRO_BATTERY_PERCENT,
            }),
        }
    }

    /// Applies this model's identity, capability map and dataset size.
    ///
    /// Called before the scenario's own deviations, so `unknown-model` still wins for the product
    /// identity. The Fit family changes only the identity strings, battery and (through
    /// [`SimModel::dataset_seed_offset`]) the generated values: its capabilities, history length
    /// and TruSleep file stay the Fit 4's, because its coordinator does. The MagicWatch 2 keeps
    /// the generated health values realistic for a LiteOS watch but drops music (`0x25`),
    /// watchface management (`0x27`) and most expanded bits, and trims the 30-day history to a
    /// week.
    pub fn apply_to_dataset(self, dataset: &mut SimDataset) {
        if let Some(identity) = self.family_identity() {
            dataset.device = DeviceTruth {
                product_model: identity.product_model.to_owned(),
                hardware_version: identity.hardware_version.to_owned(),
                firmware_version: identity.firmware_version.to_owned(),
                serial_number: identity.serial_number.to_owned(),
                device_name: identity.device_name.to_owned(),
                package_name: crate::dataset::SIM_PACKAGE_NAME.to_owned(),
                region_code: crate::dataset::SIM_REGION_CODE,
                ota_signature_length: crate::dataset::SIM_OTA_SIGNATURE_LENGTH,
                battery_level: identity.battery_level,
                component_levels: vec![identity.battery_level, 100],
                component_status: vec![0, 0],
            };
            return;
        }
        if self == Self::WatchFit4 {
            return;
        }
        dataset.device = DeviceTruth {
            product_model: MAGICWATCH2_PRODUCT_MODEL.to_owned(),
            hardware_version: MAGICWATCH2_HARDWARE_VERSION.to_owned(),
            firmware_version: MAGICWATCH2_FIRMWARE_VERSION.to_owned(),
            serial_number: MAGICWATCH2_SERIAL_NUMBER.to_owned(),
            device_name: MAGICWATCH2_SIM_DEVICE_NAME.to_owned(),
            package_name: crate::dataset::SIM_PACKAGE_NAME.to_owned(),
            region_code: crate::dataset::SIM_REGION_CODE,
            ota_signature_length: crate::dataset::SIM_OTA_SIGNATURE_LENGTH,
            battery_level: MAGICWATCH2_BATTERY_PERCENT,
            component_levels: vec![MAGICWATCH2_BATTERY_PERCENT, 100],
            component_status: vec![0, 0],
        };
        // Music (0x25), watchface management (0x27 and the legacy 0x0f gate) are not part of the
        // MagicWatch 2 coordinator's documented feature set, so both readers report `Unsupported`
        // from the watch's own capability answer.
        for service in [0x0f, 0x25, 0x27] {
            dataset.capabilities.services.remove(&service);
            dataset.capabilities.commands.remove(&service);
        }
        dataset.capabilities.expanded = [107_u16].into_iter().collect();
        dataset.trim_history(MAGICWATCH2_HISTORY_DAYS);
        dataset.tru_sleep.records.clear();
    }

    /// The Bluetooth name this model advertises under `scenario`.
    ///
    /// `unknown-model` keeps its own fake name for every model; it is the one scenario that
    /// replaces the identity.
    #[must_use]
    pub fn device_name_for(self, scenario: Scenario) -> &'static str {
        if scenario == Scenario::UnknownModel {
            crate::scenario::UNKNOWN_MODEL_DEVICE_NAME
        } else {
            self.device_name()
        }
    }
}

/// Screen width the Fit 4 and the MagicWatch 2 report in `27/01` (the historical synthetic
/// value; the Fit 4's published panel is 408 × 480, but changing the exported dataset is a
/// separate, fixture-affecting decision).
pub const SIM_WATCHFACE_WIDTH: u16 = 390;
/// Screen height the Fit 4 and the MagicWatch 2 report in `27/01`.
pub const SIM_WATCHFACE_HEIGHT: u16 = 450;
/// Published width of every Fit family panel (`480 × 408`, portrait).
pub const FIT_FAMILY_WATCHFACE_WIDTH: u16 = 408;
/// Published height of every Fit family panel.
pub const FIT_FAMILY_WATCHFACE_HEIGHT: u16 = 480;

/// Days of history the MagicWatch 2's smaller dataset keeps.
pub const MAGICWATCH2_HISTORY_DAYS: u32 = 7;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_names_round_trip_and_the_fit4_is_the_default() {
        assert_eq!(SimModel::default(), SimModel::WatchFit4);
        for model in SimModel::ALL {
            assert_eq!(SimModel::from_name(model.name()), Some(model));
        }
        assert_eq!(SimModel::from_name("fit4"), Some(SimModel::WatchFit4));
        assert_eq!(
            SimModel::from_name("watch-fit-3"),
            Some(SimModel::WatchFit3)
        );
        assert_eq!(
            SimModel::from_name("watch-fit-4-pro"),
            Some(SimModel::WatchFit4Pro)
        );
        assert_eq!(
            SimModel::from_name("watch-fit-5"),
            Some(SimModel::WatchFit5)
        );
        assert_eq!(
            SimModel::from_name("watch-fit-5-pro"),
            Some(SimModel::WatchFit5Pro)
        );
        assert_eq!(
            SimModel::from_name("magic-watch-2"),
            Some(SimModel::MagicWatch2)
        );
        assert_eq!(SimModel::from_name("nope"), None);
    }

    #[test]
    fn magicwatch2_is_plaintext_and_keeps_no_fit4_quirks() {
        let model = SimModel::MagicWatch2;
        assert!(!model.transactions_encrypted());
        assert!(!model.device_reads_require_encryption());
        assert!(!model.account_pushes());
        assert_eq!(model.link_parameters().support_type, 0x01);
        assert!(SimModel::WatchFit4.transactions_encrypted());
        assert!(SimModel::WatchFit4.account_pushes());
        assert_eq!(SimModel::WatchFit4.link_parameters().support_type, 0x04);
    }

    #[test]
    fn the_fit_family_reuses_the_fit4_protocol_and_differs_only_in_identity() {
        for model in [
            SimModel::WatchFit3,
            SimModel::WatchFit4Pro,
            SimModel::WatchFit5,
            SimModel::WatchFit5Pro,
        ] {
            assert!(model.is_fit_family());
            assert!(model.transactions_encrypted());
            assert!(model.device_reads_require_encryption());
            assert!(model.account_pushes());
            assert_eq!(model.link_parameters().support_type, 0x04);
            assert_eq!(model.watchface_screen(), (408, 480));
            assert_ne!(model.dataset_seed_offset(), 0);
            assert_ne!(model.device_name(), SimModel::WatchFit4.device_name());
            assert!(model.device_name().contains("HUAWEI WATCH FIT"));
            assert!(model.product_model().contains("SIM"));
        }
        // The Fit 4's own dataset seed and historical screen stay untouched.
        assert_eq!(SimModel::WatchFit4.dataset_seed_offset(), 0);
        assert_eq!(SimModel::WatchFit4.watchface_screen(), (390, 450));
        assert_eq!(SimModel::MagicWatch2.watchface_screen(), (390, 450));
    }

    #[test]
    fn every_fit_family_identity_is_distinct_and_synthetic() {
        let mut names = Vec::new();
        let mut serials = Vec::new();
        for model in [
            SimModel::WatchFit3,
            SimModel::WatchFit4Pro,
            SimModel::WatchFit5,
            SimModel::WatchFit5Pro,
        ] {
            names.push(model.device_name());
            let mut dataset = SimDataset::generate(
                1,
                chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("fixed clock"),
            );
            model.apply_to_dataset(&mut dataset);
            assert!(dataset.device.serial_number.starts_with("SIM"));
            serials.push(dataset.device.serial_number);
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 4);
        serials.sort_unstable();
        serials.dedup();
        assert_eq!(serials.len(), 4);
    }
}
