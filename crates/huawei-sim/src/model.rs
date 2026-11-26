//! The watch models the simulator can play.
//!
//! [`SimModel::WatchFit4`] is the verified development watch and keeps the exported dataset,
//! quirks and encrypted transaction envelope unchanged. [`SimModel::MagicWatch2`] is the first
//! second model: a Classic Honor watch whose Gadgetbridge coordinator
//! (`devices/huawei/honormagicwatch2/HonorMagicWatch2Coordinator.java`) reports plaintext
//! transactions, with no Fit 4 quirks and a smaller capability set.
//!
//! Model selection is *not* a scenario: a scenario scripts a fault on a healthy watch, while a
//! model changes the identity, authentication parameters, capability map, dataset and transaction
//! envelope. The engine still shares one responder set, so both models exercise the same client
//! code paths without a second copy of the simulator.

use crate::Scenario;
use crate::auth::LinkParametersReply;
use crate::dataset::{
    DeviceTruth, MAGICWATCH2_BATTERY_PERCENT, MAGICWATCH2_DEVICE_NAME,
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
    /// The Honor MagicWatch 2: Classic transport, plaintext post-auth transactions, no Fit 4
    /// quirks and a smaller LiteOS-era capability set.
    MagicWatch2,
}

impl SimModel {
    /// Every model, in the order the front ends list them.
    pub const ALL: [Self; 2] = [Self::WatchFit4, Self::MagicWatch2];

    /// CLI, helper and desktop spelling.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::WatchFit4 => "watch-fit-4",
            Self::MagicWatch2 => "magicwatch2",
        }
    }

    /// Parses a `--sim-model` value.
    ///
    /// The Fit 4 also answers to `fit4`, which keeps the flag forgiving while `watch-fit-4`
    /// remains the one canonical spelling.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "watch-fit-4" | "fit4" => Some(Self::WatchFit4),
            "magicwatch2" | "magic-watch-2" => Some(Self::MagicWatch2),
            _ => None,
        }
    }

    /// Bluetooth name and `01/07` identity the virtual watch advertises.
    ///
    /// The MagicWatch 2 suffix is obviously fake and matches Gadgetbridge's
    /// `HONOR MagicWatch 2-` name prefix (`HuaweiConstants.HO_MAGICWATCH2_NAME`, case-insensitive).
    #[must_use]
    pub const fn device_name(self) -> &'static str {
        match self {
            Self::WatchFit4 => crate::scenario::FIT4_DEVICE_NAME,
            Self::MagicWatch2 => MAGICWATCH2_DEVICE_NAME,
        }
    }

    /// Model string shown in the desktop demo list and in `01/07` tag `0a`.
    #[must_use]
    pub const fn product_model(self) -> &'static str {
        match self {
            Self::WatchFit4 => SIM_PRODUCT_MODEL,
            Self::MagicWatch2 => MAGICWATCH2_PRODUCT_MODEL,
        }
    }

    /// Link-parameters reply the watch returns from `01/01`.
    ///
    /// The MagicWatch 2 reports support type `0x01`. Gadgetbridge's
    /// `HuaweiSupportProvider.isHiChain()` treats `1 || 3` as HiChain and, because the type is
    /// not `4`, sends auth mode `2`; the watch's `01/33` reply then carries tag `01 = 01`, which
    /// `DeviceConfig.SecurityNegotiation.Response` maps to `0x0186a0`, i.e. classic HiChain.
    /// This is the older-LiteOS path best supported by the Gadgetbridge source; no MagicWatch 2
    /// trace exists in the workspace, so `docs/sim.md` records it as an assumption and the
    /// first live `diagnose --report` is what confirms it.
    #[must_use]
    pub fn link_parameters(self) -> LinkParametersReply {
        match self {
            Self::WatchFit4 => LinkParametersReply::fit4(),
            Self::MagicWatch2 => LinkParametersReply::magicwatch2(),
        }
    }

    /// Whether post-authentication requests and replies use the transaction envelope.
    ///
    /// Source: `HuaweiCoordinator.isTransactionCrypted()`; the MagicWatch 2 coordinator overrides
    /// it to `false`, and `docs/devices/README.md` records that row.
    #[must_use]
    pub const fn transactions_encrypted(self) -> bool {
        match self {
            Self::WatchFit4 => true,
            Self::MagicWatch2 => false,
        }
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
    /// says a LiteOS watch sends them, so the MagicWatch 2 gets a clean account reply.
    #[must_use]
    pub const fn account_pushes(self) -> bool {
        matches!(self, Self::WatchFit4)
    }

    /// Applies this model's identity, capability map and dataset size.
    ///
    /// Called before the scenario's own deviations, so `unknown-model` still wins for the product
    /// identity. The MagicWatch 2 keeps the generated health values realistic for a LiteOS watch
    /// but drops music (`0x25`), watchface management (`0x27`) and most expanded bits, and trims
    /// the 30-day history to a week.
    pub fn apply_to_dataset(self, dataset: &mut SimDataset) {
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
            if model == SimModel::MagicWatch2 {
                assert_eq!(SimModel::from_name("magic-watch-2"), Some(model));
            }
        }
        assert_eq!(SimModel::from_name("fit4"), Some(SimModel::WatchFit4));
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
}
