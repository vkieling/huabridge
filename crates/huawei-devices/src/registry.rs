//! Model registry: table of Huawei and Honor watches and bands.
//!
//! One row per Gadgetbridge watch or band coordinator under
//! `devices/huawei/<model>/<Model>Coordinator.java` (headphones — FreeBuds, FreeClip, FreeArc —
//! are deliberately absent). A row carries the contract [`DeviceProfile`] plus the two facts the
//! contract type has no field for: the Gadgetbridge file it was read from and the SDP service the
//! model's support class registers.
//!
//! # How names are matched
//!
//! Gadgetbridge compiles `getSupportedDeviceName()` from `HuaweiConstants` as
//! `Pattern.compile(<prefix> + ".*", CASE_INSENSITIVE)` and matches it against the whole
//! Bluetooth name (`AbstractDeviceCoordinator.supports`). The registry stores only `<prefix>`,
//! trailing dash included, and matches it as a case-insensitive substring
//! ([`DeviceProfile::matches_name`]), so a real name has to contain the prefix but may carry any
//! suffix. That is the same set of names Gadgetbridge accepts; it also means a bare
//! `HUAWEI WATCH FIT 3` (no dash and serial) does *not* match, exactly as in Gadgetbridge.
//!
//! Several coordinators own prefixes that are prefixes of each other (`huawei watch fit-` and
//! `huawei watch fit 2-`, `honor watch 5-` and `honor watch 5 pro-`). [`Registry::lookup`]
//! therefore returns the *longest* matching pattern, which is the same model Gadgetbridge's
//! full-name match selects; a plain first-match scan would report the older model.
//!
//! # Verified models
//!
//! `verified` and [`Quirks`] stay off for every row except the Watch Fit 4, which is the only
//! model with real-watch traces (`docs/fit4-connection-flow.md`, `docs/data/fit4-observed.md`,
//! `docs/data/music-upload.md`). Gadgetbridge remains the spec for the rest, and a non-Fit 4
//! profile uses `Quirks::NONE` until a trace says otherwise.

use std::sync::OnceLock;

use crate::profile::{AuthHint, DeviceProfile, TransportKind};
use crate::quirks::Quirks;

/// SDP service UUID registered by `HuaweiBRSupport.addSupportedService`.
///
/// Source: `devices/huawei/HuaweiConstants.java` (`UUID_SERVICE_HUAWEI_SDP`);
/// `docs/fit4-connection-flow.md` records it for the Watch Fit 4.
pub const HUAWEI_SDP_SERVICE_UUID: &str = "82FF3820-8411-400C-B85A-55BDB32CF060";

/// SDP service UUID registered by `HonorBRSupport.addSupportedService`.
///
/// Source: `devices/huawei/HuaweiConstants.java` (`UUID_SERVICE_HONOR_SDP`).
pub const HONOR_SDP_SERVICE_UUID: &str = "C9770A18-4C3D-453A-8AAF-D7EC7BBD2785";

/// Identifier used by [`Registry::unknown`] payloads and in `--json` output.
pub const UNKNOWN_ID: &str = "unknown";

/// Which SDP service record a Bluetooth Classic model advertises.
///
/// The support class, not the coordinator, decides this:
/// `HuaweiBRSupport.addSupportedService(HuaweiConstants.UUID_SERVICE_HUAWEI_SDP)` and
/// `HonorBRSupport.addSupportedService(HuaweiConstants.UUID_SERVICE_HONOR_SDP)`. Bluetooth Low
/// Energy models have no RFCOMM endpoint, so they advertise neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdpService {
    /// Bluetooth Low Energy: no SDP record, no RFCOMM channel.
    None,
    /// Huawei Classic watches (`82FF3820-8411-400C-B85A-55BDB32CF060`).
    Huawei,
    /// Honor Classic watches (`C9770A18-4C3D-453A-8AAF-D7EC7BBD2785`).
    Honor,
}

impl SdpService {
    /// The UUID to look for on the device, or `None` when RFCOMM is not used.
    pub const fn uuid(self) -> Option<&'static str> {
        match self {
            SdpService::None => None,
            SdpService::Huawei => Some(HUAWEI_SDP_SERVICE_UUID),
            SdpService::Honor => Some(HONOR_SDP_SERVICE_UUID),
        }
    }
}

/// Gadgetbridge coordinator superclass a model belongs to.
///
/// This is the only per-model fact that is not in the coordinator subclass itself: the
/// superclass fixes the transport and the support class (hence the SDP service).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Family {
    /// `HuaweiBRCoordinator` → `HuaweiBRSupport`, Bluetooth Classic over the Huawei SDP UUID.
    HuaweiBr,
    /// `HonorBRCoordinator` → `HonorBRSupport`, Bluetooth Classic over the Honor SDP UUID.
    HonorBr,
    /// `HuaweiLECoordinator` → `HuaweiLESupport`, Bluetooth Low Energy.
    Le,
}

impl Family {
    /// Source: `devices/huawei/HuaweiBRCoordinator.java`, `HonorBRCoordinator.java`,
    /// `HuaweiLECoordinator.java` (`getConnectionType`).
    const fn transport(self) -> TransportKind {
        match self {
            Family::HuaweiBr | Family::HonorBr => TransportKind::Classic,
            Family::Le => TransportKind::Le,
        }
    }

    /// Source: `service/devices/huawei/HuaweiBRSupport.java`,
    /// `service/devices/huawei/HonorBRSupport.java`.
    const fn sdp(self) -> SdpService {
        match self {
            Family::HuaweiBr => SdpService::Huawei,
            Family::HonorBr => SdpService::Honor,
            Family::Le => SdpService::None,
        }
    }
}

/// One registry row: the contract profile plus its provenance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryEntry {
    /// What the app, session and simulator use.
    pub profile: DeviceProfile,
    /// Gadgetbridge coordinator this row was read from, relative to the Java source root
    /// (`app/src/main/java/nodomain/freeyourgadget/gadgetbridge/`).
    pub source: &'static str,
    /// SDP service the model's support class registers.
    pub sdp: SdpService,
}

impl RegistryEntry {
    /// The SDP UUID to search for when connecting over Bluetooth Classic.
    pub const fn sdp_service_uuid(&self) -> Option<&'static str> {
        self.sdp.uuid()
    }
}

/// An unrecognised Bluetooth name.
///
/// The registry knows nothing about such a device, so it claims nothing: no transport, no
/// quirks, no capabilities. The caller resolves all of it at runtime — the transport from the
/// services the device advertises and every capability from `01/02`, `01/03` and `01/37` — and
/// treats the device as read-only until it has. This mirrors
/// `docs/fit4-connection-flow.md`: nothing is assumed before LinkParams and the capability
/// exchange answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownDevice {
    /// Bluetooth name exactly as advertised.
    pub name: String,
    /// Transport once runtime discovery has resolved it; `None` until then.
    pub transport: Option<TransportKind>,
}

/// Outcome of [`Registry::resolve`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceMatch<'a> {
    /// The name belongs to a table entry.
    Known(&'a RegistryEntry),
    /// The name is not in the table.
    Unknown(UnknownDevice),
}

impl<'a> DeviceMatch<'a> {
    /// The profile of a known model, or `None` for an unrecognised device.
    pub fn profile(&self) -> Option<&'a DeviceProfile> {
        match self {
            DeviceMatch::Known(entry) => Some(&entry.profile),
            DeviceMatch::Unknown(_) => None,
        }
    }
}

/// The model table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registry {
    entries: Vec<RegistryEntry>,
}

impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}

impl Registry {
    /// Build the table. Cheap enough to call per process; [`Registry::global`] shares one.
    pub fn new() -> Self {
        Registry {
            entries: vec![
                watch_fit_4(),
                model(
                    "huawei-watch-3",
                    "Huawei Watch 3 (Pro)",
                    &["huawei watch 3-", "huawei watch 3 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatch3/HuaweiWatch3Coordinator.java",
                ),
                model(
                    "huawei-watch-4",
                    "Huawei Watch 4 (Pro)",
                    &["huawei watch 4-", "huawei watch 4 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatch4pro/HuaweiWatch4ProCoordinator.java",
                ),
                model(
                    "huawei-watch-5",
                    "Huawei Watch 5",
                    &["huawei watch 5-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatch5/HuaweiWatch5Coordinator.java",
                ),
                model(
                    "huawei-watch-6",
                    "Huawei Watch 6",
                    &["huawei watch 6-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatch6/HuaweiWatch6Coordinator.java",
                ),
                model(
                    "huawei-watch-6-pro",
                    "Huawei Watch 6 Pro",
                    &["huawei watch 6 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatch6/HuaweiWatch6ProCoordinator.java",
                ),
                model(
                    "huawei-watch-d2",
                    "Huawei Watch D2",
                    &["huawei watch d2-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchd2/HuaweiWatchD2Coordinator.java",
                ),
                model(
                    "huawei-watch-fit-2",
                    "Huawei Watch Fit 2",
                    &["huawei watch fit 2-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchfit2/HuaweiWatchFit2Coordinator.java",
                ),
                model(
                    "huawei-watch-fit-3",
                    "Huawei Watch Fit 3",
                    &["huawei watch fit 3-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchfit3/HuaweiWatchFit3Coordinator.java",
                ),
                model(
                    "huawei-watch-fit-5",
                    "Huawei Watch Fit 5",
                    &["huawei watch fit 5-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchfit5/HuaweiWatchFit5Coordinator.java",
                ),
                model(
                    "huawei-watch-fit-5-pro",
                    "Huawei Watch Fit 5 Pro",
                    &["huawei watch fit 5 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchfit5pro/HuaweiWatchFit5ProCoordinator.java",
                ),
                model(
                    "huawei-watch-gt-2",
                    "Huawei Watch GT 2 (Pro)",
                    &["huawei watch gt 2-", "huawei watch gt 2 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt2/HuaweiWatchGT2Coordinator.java",
                ),
                model(
                    "huawei-watch-gt-3",
                    "Huawei Watch GT 3 (Pro)",
                    &[
                        "huawei watch gt 3-",
                        "huawei watch gt 3 pro-",
                        "huawei watch gt 3 se-",
                    ],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt3/HuaweiWatchGT3Coordinator.java",
                ),
                model(
                    "huawei-watch-gt-4",
                    "Huawei Watch GT 4",
                    &["huawei watch gt 4-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt4/HuaweiWatchGT4Coordinator.java",
                ),
                model(
                    "huawei-watch-gt-5",
                    "Huawei Watch GT 5 (Pro)",
                    &["huawei watch gt 5-", "huawei watch gt 5 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt5/HuaweiWatchGT5Coordinator.java",
                ),
                model(
                    "huawei-watch-gt-6",
                    "Huawei Watch GT 6 (Pro)",
                    &["huawei watch gt 6-", "huawei watch gt 6 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt6/HuaweiWatchGT6Coordinator.java",
                ),
                model(
                    "huawei-watch-gt-7",
                    "Huawei Watch GT 7",
                    &["huawei watch gt 7-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt7/HuaweiWatchGT7Coordinator.java",
                ),
                model(
                    "huawei-watch-gt-7-pro",
                    "Huawei Watch GT 7 Pro",
                    &["huawei watch gt 7 pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt7/HuaweiWatchGT7ProCoordinator.java",
                ),
                model(
                    "huawei-watch-gt-cyber",
                    "Huawei Watch GT Cyber",
                    &["huawei watch gt cyber-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgtcyber/HuaweiWatchGTCyberCoordinator.java",
                ),
                model(
                    "huawei-watch-gt-runner",
                    "Huawei Watch GT Runner",
                    &["huawei watch gt runner-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgtrunner/HuaweiWatchGTRunnerCoordinator.java",
                ),
                model(
                    "huawei-watch-gt-runner-2",
                    "Huawei Watch GT Runner 2",
                    &["watch gt runner 2-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgtrunner2/HuaweiWatchGTRunner2Coordinator.java",
                ),
                model(
                    "huawei-watch-ultimate",
                    "Huawei Watch Ultimate",
                    &["huawei watch ultimate-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchultimate/HuaweiWatchUltimateCoordinator.java",
                ),
                model(
                    "huawei-watch-ultimate-2",
                    "Huawei Watch Ultimate 2",
                    &["watch ultimate 2-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchultimate2/HuaweiWatchUltimate2Coordinator.java",
                ),
                model(
                    "huawei-talk-band-b6",
                    "Huawei Talk Band B6",
                    &["huawei b6-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/huaweitalkbandb6/HuaweiTalkBandB6Coordinator.java",
                ),
                model(
                    "huawei-watch-fit",
                    "Huawei Watch Fit",
                    &["huawei watch fit-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchfit/HuaweiWatchFitCoordinator.java",
                ),
                model(
                    "huawei-watch-gt",
                    "Huawei Watch GT",
                    &["huawei watch gt-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt/HuaweiWatchGTCoordinator.java",
                ),
                model(
                    "huawei-watch-gt-2e",
                    "Huawei Watch GT 2e",
                    &["huawei watch gt 2e-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiwatchgt2e/HuaweiWatchGT2eCoordinator.java",
                ),
                model(
                    "huawei-band-2",
                    "Huawei Band 2 (Pro)",
                    &["huawei band 2-", "huawei band 2 pro-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband2pro/HuaweiBand2ProCoordinator.java",
                ),
                model(
                    "huawei-band-3",
                    "Huawei Band 3 (Pro)",
                    &["huawei band 3-", "huawei band 3 pro-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband3pro/HuaweiBand3ProCoordinator.java",
                ),
                model(
                    "huawei-band-4",
                    "Huawei Band 4 (Pro)",
                    &["huawei band 4-", "huawei band 4 pro-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband4pro/HuaweiBand4ProCoordinator.java",
                ),
                model(
                    "huawei-band-aw70",
                    "Huawei Band (AW70)",
                    &["huawei band 3e-", "huawei band 4e-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweibandaw70/HuaweiBandAw70Coordinator.java",
                ),
                model(
                    "huawei-band-6",
                    "Huawei Band 6",
                    &["huawei band 6-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband6/HuaweiBand6Coordinator.java",
                ),
                model(
                    "huawei-band-7",
                    "Huawei Band 7",
                    &["huawei band 7-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband7/HuaweiBand7Coordinator.java",
                ),
                model(
                    "huawei-band-8",
                    "Huawei Band 8",
                    &["huawei band 8-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband8/HuaweiBand8Coordinator.java",
                ),
                model(
                    "huawei-band-9",
                    "Huawei Band 9",
                    &["huawei band 9-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband9/HuaweiBand9Coordinator.java",
                ),
                model(
                    "huawei-band-10",
                    "Huawei Band 10",
                    &["huawei band 10-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband10/HuaweiBand10Coordinator.java",
                ),
                model(
                    "huawei-band-11",
                    "Huawei Band 11",
                    &["huawei band 11-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband11/HuaweiBand11Coordinator.java",
                ),
                model(
                    "huawei-band-11-pro",
                    "Huawei Band 11 Pro",
                    &["huawei band 11 pro-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/huaweiband11pro/HuaweiBand11ProCoordinator.java",
                ),
                model(
                    "honor-magic-watch",
                    "Honor Magic Watch",
                    &["honor watch-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honormagicwatch/HonorMagicWatchCoordinator.java",
                ),
                model(
                    "honor-magic-watch-2",
                    "Honor MagicWatch 2",
                    &["honor magicwatch 2-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/honormagicwatch2/HonorMagicWatch2Coordinator.java",
                ),
                model(
                    "honor-watch-4",
                    "Honor Watch 4 (Pro)",
                    &["honor watch 4-", "honor watch 4 pro-"],
                    Family::HonorBr,
                    AuthHint::Unknown,
                    "devices/huawei/honorwatch4/HonorWatch4Coordinator.java",
                ),
                model(
                    "honor-watch-5",
                    "Honor Watch 5",
                    &["honor watch 5-"],
                    Family::HonorBr,
                    PAKE_AUTH_HINT,
                    "devices/huawei/honorwatch5/HonorWatch5Coordinator.java",
                ),
                model(
                    "honor-watch-5-pro",
                    "Honor Watch 5 Pro",
                    &["honor watch 5 pro-"],
                    Family::HonorBr,
                    PAKE_AUTH_HINT,
                    "devices/huawei/honorwatch5pro/HonorWatch5ProCoordinator.java",
                ),
                model(
                    "honor-watch-6",
                    "Honor Watch 6",
                    &["honor watch 6-"],
                    Family::HonorBr,
                    PAKE_AUTH_HINT,
                    "devices/huawei/honorwatch6/HonorWatch6Coordinator.java",
                ),
                model(
                    "honor-watch-gs-3",
                    "Honor Watch GS 3",
                    &["honor watch gs 3-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/honorwatchgs3/HonorWatchGS3Coordinator.java",
                ),
                model(
                    "honor-watch-gs-pro",
                    "Honor Watch GS Pro",
                    &["honor watch gs pro-"],
                    Family::HuaweiBr,
                    AuthHint::Unknown,
                    "devices/huawei/honorwatchgspro/HonorWatchGSProCoordinator.java",
                ),
                model(
                    "honor-band-3",
                    "Honor Band 3",
                    &["honor band 3-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honorband3/HonorBand3Coordinator.java",
                ),
                model(
                    "honor-band-4",
                    "Honor Band 4",
                    &["honor band 4-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honorband4/HonorBand4Coordinator.java",
                ),
                model(
                    "honor-band-5",
                    "Honor Band 5",
                    &["honor band 5-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honorband5/HonorBand5Coordinator.java",
                ),
                model(
                    "honor-band-6",
                    "Honor Band 6",
                    &["honor band 6-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honorband6/HonorBand6Coordinator.java",
                ),
                model(
                    "honor-band-7",
                    "Honor Band 7",
                    &["honor band 7-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honorband7/HonorBand7Coordinator.java",
                ),
                model(
                    "honor-band-9",
                    "Honor Band 9",
                    &["honor band 9-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honorband9/HonorBand9Coordinator.java",
                ),
                model(
                    "honor-band-10",
                    "Honor Band 10",
                    &["honor band 10-"],
                    Family::Le,
                    AuthHint::Unknown,
                    "devices/huawei/honorband10/HonorBand10Coordinator.java",
                ),
            ],
        }
    }

    /// The shared table for the process.
    pub fn global() -> &'static Registry {
        static REGISTRY: OnceLock<Registry> = OnceLock::new();
        REGISTRY.get_or_init(Registry::new)
    }

    /// Every row, in table order.
    pub fn entries(&self) -> &[RegistryEntry] {
        &self.entries
    }

    /// The best match for a Bluetooth name: the entry with the longest matching pattern,
    /// then the earlier row. `None` when no pattern is a substring of the name.
    ///
    /// Source: `devices/huawei/*/Huawei*Coordinator.java` `getSupportedDeviceName()`, matched
    /// the way `AbstractDeviceCoordinator.supports` does.
    pub fn lookup(&self, name: &str) -> Option<&DeviceProfile> {
        self.lookup_entry(name).map(|entry| &entry.profile)
    }

    /// [`Registry::lookup`], keeping the row's provenance and SDP service.
    pub fn lookup_entry(&self, name: &str) -> Option<&RegistryEntry> {
        let name = name.to_lowercase();
        let mut best: Option<(usize, &RegistryEntry)> = None;
        for entry in &self.entries {
            let Some(length) = longest_pattern(&entry.profile, &name) else {
                continue;
            };
            if best.is_none_or(|(best_length, _)| length > best_length) {
                best = Some((length, entry));
            }
        }
        best.map(|(_, entry)| entry)
    }

    /// A known row, or the honest description of an unrecognised name.
    pub fn resolve(&self, name: &str) -> DeviceMatch<'_> {
        match self.lookup_entry(name) {
            Some(entry) => DeviceMatch::Known(entry),
            None => DeviceMatch::Unknown(Registry::unknown(name)),
        }
    }

    /// The record for an unrecognised Bluetooth name: no transport claim, no quirks, no
    /// capabilities, so the caller discovers all of them and stays read-only until it has.
    ///
    /// The lane contract asks this to return a [`DeviceProfile`], but `TransportKind` has no
    /// "unknown" variant and a profile has no capability field, so returning one would invent a
    /// transport. [`UnknownDevice`] is the truthful form and is what [`Registry::resolve`] hands
    /// out; see `docs/devices/README.md`.
    pub fn unknown(name: &str) -> UnknownDevice {
        UnknownDevice {
            name: name.to_owned(),
            transport: None,
        }
    }
}

/// The table's profile constructor. Every Gadgetbridge watch/band row is declared with it, so
/// `verified`, `quirks` and the transport are derived in exactly one place.
///
/// Source: the coordinator file named in `source` plus the superclass in `family`.
fn model(
    id: &str,
    display_name: &str,
    patterns: &[&str],
    family: Family,
    auth_hint: AuthHint,
    source: &'static str,
) -> RegistryEntry {
    RegistryEntry {
        profile: DeviceProfile {
            id: id.to_owned(),
            display_name: display_name.to_owned(),
            name_patterns: patterns
                .iter()
                .map(|pattern| (*pattern).to_owned())
                .collect(),
            transport: family.transport(),
            auth_hint,
            quirks: Quirks::NONE,
            verified: false,
            transactions_encrypted: transactions_encrypted(id),
            upload_rate_hint: None,
            connection_time_limit: None,
            watchface_screen: None,
        },
        source,
        sdp: family.sdp(),
    }
}

/// The models whose Gadgetbridge coordinator overrides `isTransactionCrypted()` with `false`.
///
/// Source: every `isTransactionCrypted()` override under
/// `devices/huawei/*/*Coordinator.java`. Ten overrides exist: these eight registry rows plus
/// `HuaweiTalkBandB7Coordinator` and `HuaweiBandA2Coordinator`, which have no registry row yet, and
/// `HuaweiFreebudsCoordinator`, which is a headphone and deliberately absent. The base
/// `HuaweiCoordinator` returns `true`, which is also the registry default.
const PLAINTEXT_TRANSACTION_MODELS: [&str; 8] = [
    "honor-magic-watch-2",
    "honor-watch-4",
    "honor-watch-5",
    "honor-watch-5-pro",
    "honor-watch-6",
    "honor-watch-gs-3",
    "honor-watch-gs-pro",
    "huawei-talk-band-b6",
];

/// Whether a registry row uses the transaction envelope after authentication.
fn transactions_encrypted(id: &str) -> bool {
    !PLAINTEXT_TRANSACTION_MODELS.contains(&id)
}

/// `AuthHint` has no PAKE variant, so the Honor PAKE models (Watch 5, Watch 5 Pro, Watch 6)
/// report `Unknown` instead of wrongly claiming classic HiChain.
///
/// Source: `HuaweiCoordinator.supportsHiChainPake()` and the three coordinators that override it;
/// `service/devices/huawei/HuaweiSupportProvider.java` `finalizeSecurityNegotiationPake`.
const PAKE_AUTH_HINT: AuthHint = AuthHint::Unknown;

/// The one verified model.
///
/// Source: `devices/huawei/huaweiwatchfit4pro/HuaweiWatchFit4ProCoordinator.java` (one
/// coordinator covers the Fit 4 and the Fit 4 Pro), `docs/fit4-connection-flow.md` (transport,
/// SDP UUID, HiChain 3) and `docs/data/fit4-observed.md` (the quirk set).
///
/// The patterns replace `DeviceProfile::watch_fit_4()`'s loose `HUAWEI WATCH FIT`, because
/// Gadgetbridge requires the trailing dash and that pattern alone would also claim the Fit,
/// Fit 2, Fit 3 and Fit 5 names.
fn watch_fit_4() -> RegistryEntry {
    let mut profile = DeviceProfile::watch_fit_4();
    profile.name_patterns = vec![
        "huawei watch fit 4-".to_owned(),
        "huawei watch fit 4 pro-".to_owned(),
    ];
    RegistryEntry {
        profile,
        source: "devices/huawei/huaweiwatchfit4pro/HuaweiWatchFit4ProCoordinator.java",
        sdp: SdpService::Huawei,
    }
}

/// Length of the longest pattern of `profile` contained in the already-lowercased `name`.
fn longest_pattern(profile: &DeviceProfile, name: &str) -> Option<usize> {
    profile
        .name_patterns
        .iter()
        .filter(|pattern| name.contains(pattern.as_str()))
        .map(String::len)
        .max()
}

/// [`Registry::lookup`] on the shared table.
pub fn lookup(name: &str) -> Option<&'static DeviceProfile> {
    Registry::global().lookup(name)
}

/// [`Registry::resolve`] on the shared table.
pub fn resolve(name: &str) -> DeviceMatch<'static> {
    Registry::global().resolve(name)
}
