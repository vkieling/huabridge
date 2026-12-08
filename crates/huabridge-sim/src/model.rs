//! The watch models the simulator can play.
//!
//! [`SimModel::WatchFit4`] is the verified development watch and keeps the exported dataset,
//! quirks and encrypted transaction envelope unchanged. [`SimModel::MagicWatch2`] is a Classic
//! Honor watch with plaintext transactions, no Fit 4 quirks, a smaller capability set and the
//! legacy `01/13` digest handshake a live watch answered (its `01/01` reply omits the support
//! type, which the client defaults to `0x00`).
//!
//! The four Fit family variants — [`SimModel::WatchFit3`], [`SimModel::WatchFit4Pro`],
//! [`SimModel::WatchFit5`] and [`SimModel::WatchFit5Pro`] — are experimental, best-effort models.
//! Those variants differ from the Fit 4 only in the name prefix; no override changes the
//! transaction envelope, the authentication path or the capability set. The variants therefore
//! reuse the Fit 4's protocol behaviour exactly and differ only in identity and
//! the published screen resolution. Nothing about them is verified against a real watch.
//!
//! Model selection is *not* a scenario: a scenario scripts a fault on a healthy watch, while a
//! model changes the identity, authentication parameters, capability map, dataset and transaction
//! envelope. The engine still shares one responder set, so every model exercises the same client
//! code paths without a second copy of the simulator.
//!
//! Adding a model is adding one row to [`SPECS`]; every accessor below reads that row.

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
    MAGICWATCH2_SERIAL_NUMBER, MAGICWATCH2_SIM_DEVICE_NAME, SIM_FIRMWARE_VERSION,
    SIM_PRODUCT_MODEL, SimDataset,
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
    /// The Honor MagicWatch 2: Classic transport, the legacy `01/13` digest handshake, plaintext
    /// post-auth transactions, no Fit 4 quirks and a smaller LiteOS-era capability set.
    MagicWatch2,
}

/// How the model answers `01/01` (link parameters).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkParametersKind {
    /// Support type `0x04`: HiChain 3 and the AES-GCM transaction envelope.
    Fit4,
    /// The observed Honor MagicWatch 2 reply: tags `01`–`05` only, so the client defaults the
    /// absent support type to `0x00` and takes the legacy `01/13` digest path.
    MagicWatch2,
}

impl LinkParametersKind {
    /// The reply the model returns from `01/01`.
    #[must_use]
    fn reply(self) -> LinkParametersReply {
        match self {
            Self::Fit4 => LinkParametersReply::fit4(),
            Self::MagicWatch2 => LinkParametersReply::magicwatch2(),
        }
    }
}

/// The fake identity a model writes into the generated dataset.
#[derive(Debug, Clone, Copy)]
pub struct DatasetIdentity {
    /// `01/07` name; fake on purpose.
    pub device_name: &'static str,
    /// `01/07` hardware revision; fake on purpose.
    pub hardware_version: &'static str,
    /// `01/07` firmware version; fake on purpose.
    pub firmware_version: &'static str,
    /// `01/07` serial number; fake on purpose.
    pub serial_number: &'static str,
    /// `01/08` battery percentage; synthetic on purpose.
    pub battery_level: u8,
}

/// The capability and history trim a model applies to the generated dataset.
#[derive(Debug, Clone, Copy)]
pub struct DatasetTrim {
    /// Services removed from `01/02` and `01/03`.
    pub services: &'static [u8],
    /// Individual commands removed from `01/03`, as `(service, command)`.
    pub commands: &'static [(u8, u8)],
    /// Expanded-capability bit numbers the model advertises.
    pub expanded: &'static [u16],
    /// Days of history the dataset keeps.
    pub history_days: u32,
    /// Whether the TruSleep dictionary file is cleared.
    pub clear_tru_sleep: bool,
}

/// Everything that makes one model its own model.
///
/// A new model is a new row in [`SPECS`] only.
#[derive(Debug, Clone, Copy)]
pub struct SimModelSpec {
    /// CLI, helper and desktop spelling; unique across the table.
    pub name: &'static str,
    /// Additional accepted spellings (registry ids); never a [`SimModelSpec::name`].
    pub aliases: &'static [&'static str],
    /// Short label the desktop demo list shows.
    pub label: &'static str,
    /// Name the demo list and shell show, so the UI is labelled as a simulator.
    pub demo_name: &'static str,
    /// Firmware the demo list shows; the simulator reports the same value.
    pub demo_firmware: &'static str,
    /// Bluetooth name and `01/07` identity the virtual watch advertises.
    pub device_name: &'static str,
    /// Model string in `01/07` tag `0a` and the demo list.
    pub product_model: &'static str,
    /// Shape of the `01/01` reply.
    pub link_parameters: LinkParametersKind,
    /// Whether post-authentication requests and replies use the transaction envelope.
    pub transactions_encrypted: bool,
    /// Whether the `1a/05` reply batch carries the two observed pushes.
    pub account_pushes: bool,
    /// Screen width and height the `27/01` watchface parameters report.
    pub watchface_screen: (u16, u16),
    /// Seed XOR that gives each variant its own deterministic dataset.
    pub dataset_seed_offset: u64,
    /// Identity written over the generated dataset; `None` keeps the Fit 4 default.
    pub identity: Option<DatasetIdentity>,
    /// Capability and history trim applied after the identity; `None` keeps the Fit 4 map.
    pub trim: Option<DatasetTrim>,
}

/// Every model, in [`SimModel::ALL`] order, so [`SimModel::spec`] can index it.
const SPECS: [SimModelSpec; 6] = [
    // WatchFit4.
    SimModelSpec {
        name: "watch-fit-4",
        aliases: &["fit4"],
        label: "Fit 4",
        demo_name: "SIM Fit 4 (demo)",
        demo_firmware: SIM_FIRMWARE_VERSION,
        device_name: crate::scenario::FIT4_DEVICE_NAME,
        product_model: SIM_PRODUCT_MODEL,
        link_parameters: LinkParametersKind::Fit4,
        transactions_encrypted: true,
        account_pushes: true,
        watchface_screen: (SIM_WATCHFACE_WIDTH, SIM_WATCHFACE_HEIGHT),
        dataset_seed_offset: 0,
        identity: None,
        trim: None,
    },
    // WatchFit3.
    SimModelSpec {
        name: "fit3",
        aliases: &["watch-fit-3"],
        label: "Fit 3",
        demo_name: "SIM Fit 3 (demo)",
        demo_firmware: FIT3_FIRMWARE_VERSION,
        device_name: FIT3_DEVICE_NAME,
        product_model: FIT3_PRODUCT_MODEL,
        link_parameters: LinkParametersKind::Fit4,
        transactions_encrypted: true,
        account_pushes: true,
        watchface_screen: (FIT_FAMILY_WATCHFACE_WIDTH, FIT_FAMILY_WATCHFACE_HEIGHT),
        dataset_seed_offset: 0x0000_0000_0000_0033,
        identity: Some(DatasetIdentity {
            device_name: FIT3_SIM_DEVICE_NAME,
            hardware_version: FIT3_HARDWARE_VERSION,
            firmware_version: FIT3_FIRMWARE_VERSION,
            serial_number: FIT3_SERIAL_NUMBER,
            battery_level: FIT3_BATTERY_PERCENT,
        }),
        trim: None,
    },
    // WatchFit4Pro.
    SimModelSpec {
        name: "fit4pro",
        aliases: &["watch-fit-4-pro"],
        label: "Fit 4 Pro",
        demo_name: "SIM Fit 4 Pro (demo)",
        demo_firmware: FIT4PRO_FIRMWARE_VERSION,
        device_name: FIT4PRO_DEVICE_NAME,
        product_model: FIT4PRO_PRODUCT_MODEL,
        link_parameters: LinkParametersKind::Fit4,
        transactions_encrypted: true,
        account_pushes: true,
        watchface_screen: (FIT_FAMILY_WATCHFACE_WIDTH, FIT_FAMILY_WATCHFACE_HEIGHT),
        dataset_seed_offset: 0x0000_0000_0000_0044,
        identity: Some(DatasetIdentity {
            device_name: FIT4PRO_SIM_DEVICE_NAME,
            hardware_version: FIT4PRO_HARDWARE_VERSION,
            firmware_version: FIT4PRO_FIRMWARE_VERSION,
            serial_number: FIT4PRO_SERIAL_NUMBER,
            battery_level: FIT4PRO_BATTERY_PERCENT,
        }),
        trim: None,
    },
    // WatchFit5.
    SimModelSpec {
        name: "fit5",
        aliases: &["watch-fit-5"],
        label: "Fit 5",
        demo_name: "SIM Fit 5 (demo)",
        demo_firmware: FIT5_FIRMWARE_VERSION,
        device_name: FIT5_DEVICE_NAME,
        product_model: FIT5_PRODUCT_MODEL,
        link_parameters: LinkParametersKind::Fit4,
        transactions_encrypted: true,
        account_pushes: true,
        watchface_screen: (FIT_FAMILY_WATCHFACE_WIDTH, FIT_FAMILY_WATCHFACE_HEIGHT),
        dataset_seed_offset: 0x0000_0000_0000_0055,
        identity: Some(DatasetIdentity {
            device_name: FIT5_SIM_DEVICE_NAME,
            hardware_version: FIT5_HARDWARE_VERSION,
            firmware_version: FIT5_FIRMWARE_VERSION,
            serial_number: FIT5_SERIAL_NUMBER,
            battery_level: FIT5_BATTERY_PERCENT,
        }),
        trim: None,
    },
    // WatchFit5Pro.
    SimModelSpec {
        name: "fit5pro",
        aliases: &["watch-fit-5-pro"],
        label: "Fit 5 Pro",
        demo_name: "SIM Fit 5 Pro (demo)",
        demo_firmware: FIT5PRO_FIRMWARE_VERSION,
        device_name: FIT5PRO_DEVICE_NAME,
        product_model: FIT5PRO_PRODUCT_MODEL,
        link_parameters: LinkParametersKind::Fit4,
        transactions_encrypted: true,
        account_pushes: true,
        watchface_screen: (FIT_FAMILY_WATCHFACE_WIDTH, FIT_FAMILY_WATCHFACE_HEIGHT),
        dataset_seed_offset: 0x0000_0000_0000_0066,
        identity: Some(DatasetIdentity {
            device_name: FIT5PRO_SIM_DEVICE_NAME,
            hardware_version: FIT5PRO_HARDWARE_VERSION,
            firmware_version: FIT5PRO_FIRMWARE_VERSION,
            serial_number: FIT5PRO_SERIAL_NUMBER,
            battery_level: FIT5PRO_BATTERY_PERCENT,
        }),
        trim: None,
    },
    // MagicWatch2.
    SimModelSpec {
        name: "magicwatch2",
        aliases: &["magic-watch-2"],
        label: "MagicWatch 2",
        demo_name: "SIM MagicWatch 2 (demo)",
        demo_firmware: MAGICWATCH2_FIRMWARE_VERSION,
        device_name: MAGICWATCH2_DEVICE_NAME,
        product_model: MAGICWATCH2_PRODUCT_MODEL,
        link_parameters: LinkParametersKind::MagicWatch2,
        transactions_encrypted: false,
        account_pushes: false,
        watchface_screen: (SIM_WATCHFACE_WIDTH, SIM_WATCHFACE_HEIGHT),
        dataset_seed_offset: 0,
        identity: Some(DatasetIdentity {
            device_name: MAGICWATCH2_SIM_DEVICE_NAME,
            hardware_version: MAGICWATCH2_HARDWARE_VERSION,
            firmware_version: MAGICWATCH2_FIRMWARE_VERSION,
            serial_number: MAGICWATCH2_SERIAL_NUMBER,
            battery_level: MAGICWATCH2_BATTERY_PERCENT,
        }),
        // The live `01/02` answer advertised exactly these services:
        // `01 02 04 07 08 09 0a 0b 0c 0f 16 17 18 19 1a 20 25 27 2a 2b 2e 32`.
        // The Fit 4's `14`, `1b`, `30`, `34` and `35` are therefore removed. Music (`0x25`) and
        // watchfaces (`0x27`, plus the legacy `0x0f` gate) stay advertised, but with the live
        // command sets (`25` = `02 04`, `27` = `01`) rather than the Fit 4's extra command.
        // The account service survives but advertises neither `1a/05` nor `1a/06`, as the live
        // watch did, so `pair` skips the account command. Bit 143 (TruSleep) is not advertised,
        // and neither is `0x2C`, so the files area skips itself instead of probing new sync.
        trim: Some(DatasetTrim {
            services: &[0x14, 0x1b, 0x30, 0x34, 0x35],
            commands: &[(0x1a, 0x05), (0x1a, 0x06), (0x25, 0x0e), (0x27, 0x0e)],
            expanded: &[107],
            history_days: MAGICWATCH2_HISTORY_DAYS,
            clear_tru_sleep: true,
        }),
    },
];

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

    /// This model's row in [`SPECS`].
    #[must_use]
    pub const fn spec(self) -> &'static SimModelSpec {
        &SPECS[self as usize]
    }

    /// CLI, helper and desktop spelling; unique across the table.
    ///
    /// The Fit 4 keeps the long verified spelling; the experimental variants use the compact
    /// names the simulator was asked to expose (`fit3`, `fit4pro`, `fit5`, `fit5pro`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        self.spec().name
    }

    /// Parses a `--sim-model` value.
    ///
    /// Every [`SimModelSpec::name`] and [`SimModelSpec::aliases`] entry is accepted. The Fit 4
    /// also answers to `fit4`, and every Fit family variant answers to its registry id
    /// (`watch-fit-3`, `watch-fit-4-pro`, …), which keeps the flag forgiving while the canonical
    /// spellings stay the ones in [`SimModel::name`].
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|model| {
            let spec = model.spec();
            spec.name == name || spec.aliases.contains(&name)
        })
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
    /// Each experimental variant carries the lower-cased `huawei watch fit …` prefix with an
    /// obviously fake suffix. The MagicWatch 2 suffix uses `HONOR MagicWatch 2-`
    /// (case-insensitive).
    #[must_use]
    pub const fn device_name(self) -> &'static str {
        self.spec().device_name
    }

    /// Model string shown in the desktop demo list and in `01/07` tag `0a`.
    #[must_use]
    pub const fn product_model(self) -> &'static str {
        self.spec().product_model
    }

    /// Link-parameters reply the watch returns from `01/01`.
    ///
    /// The Fit family keeps the Fit 4's support type `0x04`, so the same HiChain 3 negotiation
    /// and AES-GCM envelope run for every variant. The MagicWatch 2 omits the support type
    /// altogether, as a live `01/01` did: the client defaults it to `0x00`, sends no `01/33` and
    /// runs legacy `01/13` digest authentication (`docs/sim.md`, "MagicWatch 2: evidence and
    /// uncertainty").
    #[must_use]
    pub fn link_parameters(self) -> LinkParametersReply {
        self.spec().link_parameters.reply()
    }

    /// Whether post-authentication requests and replies use the transaction envelope.
    ///
    /// Source: `HuaweiCoordinator.isTransactionCrypted()`; the MagicWatch 2 coordinator overrides
    /// it to `false`, and `docs/devices/README.md` records that row. The Fit family coordinators
    /// do not override it.
    #[must_use]
    pub const fn transactions_encrypted(self) -> bool {
        self.spec().transactions_encrypted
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
    /// The two pushes were observed on the Watch Fit 4 (`docs/fit4-connection-flow.md`). The
    /// MagicWatch 2 does not advertise the account command at all, so no reply and no pushes
    /// follow; the Fit family reuses the Fit 4 behaviour.
    #[must_use]
    pub const fn account_pushes(self) -> bool {
        self.spec().account_pushes
    }

    /// Screen width and height the `27/01` watchface parameters report.
    ///
    /// The Fit 4 keeps the historical synthetic `390 × 450` the exports and fixtures carry. The
    /// Fit family reports the published panel resolution: Huawei lists `480 × 408` pixels for the
    /// Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro (all portrait `408` wide by `480` high; the Fit 5
    /// Pro's larger 1.92-inch panel keeps the same pixel count). See `docs/sim.md`, "Fit family".
    #[must_use]
    pub const fn watchface_screen(self) -> (u16, u16) {
        self.spec().watchface_screen
    }

    /// Seed XOR value that gives each variant its own deterministic dataset.
    ///
    /// The Fit 4 and the MagicWatch 2 keep `0`, so their exported fixtures stay byte-identical.
    #[must_use]
    pub const fn dataset_seed_offset(self) -> u64 {
        self.spec().dataset_seed_offset
    }

    /// Applies this model's identity, capability map and dataset size.
    ///
    /// Called before the scenario's own deviations, so `unknown-model` still wins for the product
    /// identity. The Fit family changes only the identity strings, battery and (through
    /// [`SimModel::dataset_seed_offset`]) the generated values: its capabilities, history length
    /// and TruSleep file stay the Fit 4's, because its coordinator does. The MagicWatch 2 keeps
    /// the generated health values realistic for a LiteOS watch but drops music (`0x25`),
    /// watchface management (`0x27`), the account commands (`1a/05`/`1a/06`) and most expanded
    /// bits, and trims the 30-day history to a week.
    pub fn apply_to_dataset(self, dataset: &mut SimDataset) {
        let spec = self.spec();
        if let Some(identity) = spec.identity {
            dataset.device = DeviceTruth {
                product_model: spec.product_model.to_owned(),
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
        }
        if let Some(trim) = spec.trim {
            for &service in trim.services {
                dataset.capabilities.services.remove(&service);
                dataset.capabilities.commands.remove(&service);
            }
            for &(service, command) in trim.commands {
                if let Some(commands) = dataset.capabilities.commands.get_mut(&service) {
                    commands.remove(&command);
                }
            }
            dataset.capabilities.expanded = trim.expanded.iter().copied().collect();
            dataset.trim_history(trim.history_days);
            if trim.clear_tru_sleep {
                dataset.tru_sleep.records.clear();
            }
        }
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
    fn every_name_and_alias_is_unique_and_round_trips() {
        for model in SimModel::ALL {
            let spec = model.spec();
            assert_eq!(SimModel::from_name(spec.name), Some(model));
            for alias in spec.aliases {
                assert_eq!(SimModel::from_name(alias), Some(model));
                assert_ne!(*alias, spec.name);
            }
        }
        let expected: usize = SimModel::ALL
            .iter()
            .map(|model| 1 + model.spec().aliases.len())
            .sum();
        let mut spellings: Vec<&str> = SimModel::ALL
            .iter()
            .flat_map(|model| model.spec().aliases.iter().copied().chain([model.name()]))
            .collect();
        spellings.sort_unstable();
        spellings.dedup();
        assert_eq!(spellings.len(), expected);
        assert_eq!(SimModel::from_name("nope"), None);
    }
}
