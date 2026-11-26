//! Device profile record used by discovery, authentication and capability gating.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::quirks::Quirks;

/// A model's expected watchface screen, when a source states it.
///
/// The live value always comes from the watch's own `27/01` reply
/// (`docs/data/watchfaces.md`); this is only an optional expectation a front end may compare
/// against. It is never a substitute for the reply, and an unverified model keeps `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenResolution {
    /// Screen width in pixels (`27/01` tag `02`).
    pub width: u16,
    /// Screen height in pixels (`27/01` tag `03`).
    pub height: u16,
}

impl ScreenResolution {
    /// The `height*width` string Gadgetbridge's resolution table keys on.
    #[must_use]
    pub fn resolution_key(&self) -> String {
        format!("{}*{}", self.height, self.width)
    }

    /// The `HWHD` code for this resolution, from `docs/data/watchfaces.md`'s table.
    ///
    /// The table is a fixed, documented mapping; a resolution outside it has no code.
    #[must_use]
    pub fn hw_hd_code(&self) -> Option<&'static str> {
        const CODES: &[(&str, &str)] = &[
            ("390*390", "HWHD01"),
            ("454*454", "HWHD02"),
            ("240*120", "HWHD03"),
            ("160*80", "HWHD04"),
            ("460*188", "HWHD05"),
            ("456*280", "HWHD06"),
            ("368*194", "HWHD07"),
            ("320*320", "HWHD08"),
            ("466*466", "HWHD09"),
            ("360*320", "HWHD10"),
            ("480*336", "HWHD11"),
            ("240*240", "HWHD12"),
            ("480*408", "HWHD13"),
            ("482*286", "HWHD14"),
        ];
        let key = self.resolution_key();
        CODES
            .iter()
            .find(|(resolution, _)| *resolution == key)
            .map(|(_, code)| *code)
    }
}

/// Product line whose members are expected to share protocol behaviour.
///
/// Source: Gadgetbridge's coordinator hierarchy and the shared coordinator files under
/// `devices/huawei/huaweiwatchfit*/`. The HarmonyOS Watch Fit coordinators
/// (`HuaweiWatchFit3Coordinator`, `HuaweiWatchFit4ProCoordinator`, `HuaweiWatchFit5Coordinator`,
/// `HuaweiWatchFit5ProCoordinator`) extend `HuaweiBRCoordinator` and override only presentation
/// hooks (`isExperimental`, the name pattern, the name resource, emoji support and
/// `DeviceKind`); no auth or capability behaviour is per-model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelFamily {
    /// No shared-behaviour family is claimed.
    Other,
    /// The HarmonyOS Watch Fit line: Fit 3, Fit 4, Fit 4 Pro, Fit 5 and Fit 5 Pro.
    HarmonyFit,
}

impl ModelFamily {
    /// The JSON/UI spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            ModelFamily::Other => "other",
            ModelFamily::HarmonyFit => "harmonyFit",
        }
    }
}

/// How far this model's profile has been confirmed.
///
/// - [`Support::Verified`]: real hardware confirmed the profile end to end
///   (`docs/devices/verification.md` §8). Every watch write is allowed.
/// - [`Support::Experimental`]: Gadgetbridge ships the model as experimental and its coordinator
///   is identical to a verified model's except for presentation. The row borrows that model's
///   behaviour ([`QuirksSource::InheritedFrom`]) but has no trace of its own. Writes need an
///   explicit per-operation warning confirmation in every front end.
/// - [`Support::Unverified`]: no source states the model's protocol behaviour. Read-only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Support {
    /// Real hardware confirmed the profile end to end.
    Verified,
    /// Shipped by Gadgetbridge as experimental and modelled on a verified family member.
    Experimental,
    /// No source states the model's behaviour; watch writes stay blocked.
    Unverified,
}

impl Support {
    /// True only for [`Support::Verified`].
    #[must_use]
    pub const fn verified(self) -> bool {
        matches!(self, Support::Verified)
    }

    /// True when the tier may write after its own confirmation step.
    #[must_use]
    pub const fn can_write(self) -> bool {
        !matches!(self, Support::Unverified)
    }

    /// The JSON/UI spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Support::Verified => "verified",
            Support::Experimental => "experimental",
            Support::Unverified => "unverified",
        }
    }
}

impl Default for Support {
    fn default() -> Self {
        Support::Unverified
    }
}

/// Where a profile's quirk set came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QuirksSource {
    /// The quirks were observed on this model itself; `Quirks::NONE` means none were documented.
    Observed,
    /// The quirks belong to another verified model and are assumed to apply here.
    ///
    /// Experimental HarmonyOS Watch Fit models inherit `Quirks::WATCH_FIT_4` this way.
    InheritedFrom(String),
}

impl QuirksSource {
    /// The model id the quirks were borrowed from, when inherited.
    #[must_use]
    pub fn inherited_from(&self) -> Option<&str> {
        match self {
            QuirksSource::Observed => None,
            QuirksSource::InheritedFrom(id) => Some(id),
        }
    }

    /// The JSON/UI spelling.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            QuirksSource::Observed => "observed",
            QuirksSource::InheritedFrom(_) => "inherited",
        }
    }
}

/// How a model is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransportKind {
    /// Bluetooth Classic RFCOMM (the Fit 4 path).
    Classic,
    /// Bluetooth Low Energy (later models).
    Le,
}

/// Authentication family the model is expected to use.
///
/// Source: `docs/fit4-connection-flow.md` steps 3–6 and Gadgetbridge's
/// `HuaweiSupportProvider.isHiChain` (negotiated per connection from LinkParams).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AuthHint {
    /// The model's authentication mode was never observed.
    Unknown,
    /// Legacy `01/13` digest challenge.
    Legacy,
    /// HiChain Lite (support type 1).
    HiChainLite,
    /// HiChain 3 classic (`01/28` JSON steps, support type 4).
    HiChainClassic,
}

/// Everything the app knows about one watch model.
///
/// Mirrors the information Gadgetbridge's `HuaweiCoordinator` keeps per device type: transport,
/// authentication path, capability and quirk flags. `support` records how far the profile was
/// confirmed; [`DeviceProfile::verified`] is the compatibility helper for the common check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfile {
    /// Stable identifier, used in configuration and the store.
    pub id: String,
    /// Marketing name shown to the user.
    pub display_name: String,
    /// Case-insensitive substrings matched against Bluetooth device names.
    pub name_patterns: Vec<String>,
    /// Product line whose members share behaviour, when one is known.
    pub family: ModelFamily,
    /// Transport the model speaks.
    pub transport: TransportKind,
    /// Expected authentication family.
    pub auth_hint: AuthHint,
    /// Documented per-model protocol deviations.
    pub quirks: Quirks,
    /// Where the quirk set came from: observed on this model, or inherited from another.
    pub quirks_source: QuirksSource,
    /// Verification tier for this row.
    pub support: Support,

    // --- Protocol behaviour that Gadgetbridge keys off the coordinator, not LinkParams ----------
    /// Whether post-authentication request payloads use the transaction envelope
    /// (`7c`/`7d`/`7e`).
    ///
    /// Source: `HuaweiCoordinator.isTransactionCrypted()` defaults to `true`; the coordinators that
    /// override it return `false` (see the registry rows). Gadgetbridge applies it to every
    /// encrypted packet (`HuaweiPacket.serialize`/`attemptDecrypt`) once the secret key exists.
    /// `Quirks::device_reads_must_be_encrypted` still forces the sealed envelope for `01/07` and
    /// `01/08` on a model that advertises it.
    pub transactions_encrypted: bool,
    /// Planning rate for the music upload, in bytes per second, when a live run measured one.
    ///
    /// Source: the Fit 4's 71.0 KiB/s observed in desktop upload progress
    /// (`docs/data/music-upload.md`); the UI rounds it down. `None` means the model has no
    /// measured rate and the UI must say its estimate is generic.
    pub upload_rate_hint: Option<u32>,
    /// How long one connection may stay open before the watch ends it, when the model documents
    /// such a limit.
    ///
    /// The Fit 4's historical ~26 s cut was the missing `1a/05` account submission and is fixed
    /// by submitting the account on every connection (`docs/data/music-upload.md`, "Resolved
    /// 2026-11-23"), so the verified Fit 4 carries `None`. A future model whose limit is real
    /// carries `Some`; the session uses it as a per-connection upload budget.
    pub connection_time_limit: Option<Duration>,
    /// The watchface resolution a source documents for this model, when it does.
    ///
    /// The live value comes from `27/01` (`docs/data/watchfaces.md`); this is an optional
    /// expectation, not an assumption. See [`ScreenResolution`].
    pub watchface_screen: Option<ScreenResolution>,
}

impl DeviceProfile {
    /// True when the Bluetooth name looks like this model.
    pub fn matches_name(&self, name: &str) -> bool {
        let name = name.to_uppercase();
        self.name_patterns
            .iter()
            .any(|pattern| name.contains(&pattern.to_uppercase()))
    }

    /// True only when real hardware confirmed the profile end to end.
    ///
    /// Compatibility helper for callers that only need the verified/not split; the full tier is
    /// [`DeviceProfile::support`].
    #[must_use]
    pub const fn verified(&self) -> bool {
        self.support.verified()
    }

    /// The development Watch Fit 4 profile.
    ///
    /// The Fit 4 Pro has its own registry row (`huawei-watch-fit-4-pro`) even though Gadgetbridge
    /// serves both names from `HuaweiWatchFit4ProCoordinator`; this profile therefore claims only
    /// the Fit 4's own name.
    ///
    /// Source: `docs/data/fit4-observed.md`, `docs/fit4-connection-flow.md` and
    /// Gadgetbridge's `HuaweiWatchFit4ProCoordinator`.
    pub fn watch_fit_4() -> DeviceProfile {
        DeviceProfile {
            id: "watch-fit-4".to_owned(),
            display_name: "HUAWEI WATCH FIT 4".to_owned(),
            name_patterns: vec!["huawei watch fit 4-".to_owned()],
            family: ModelFamily::HarmonyFit,
            transport: TransportKind::Classic,
            auth_hint: AuthHint::HiChainClassic,
            quirks: Quirks::WATCH_FIT_4,
            quirks_source: QuirksSource::Observed,
            support: Support::Verified,
            transactions_encrypted: true,
            // 71.0 KiB/s observed live, rounded down.
            upload_rate_hint: Some(70 * 1024),
            // The ~26 s cut was the missing `1a/05` submission; every connection sends it now.
            connection_time_limit: None,
            watchface_screen: Some(ScreenResolution {
                width: 408,
                height: 480,
            }),
        }
    }

    /// A truthful profile for a model the registry does not know.
    ///
    /// The desktop live path can select a watch whose Bluetooth name and stored model match no
    /// registry row (and no documented hardware alias). Returning the verified Fit 4 profile for
    /// that watch would give it Fit 4 quirks and connection assumptions it has not earned. This
    /// profile instead claims nothing the app does not know:
    ///
    /// - `Quirks::NONE`, `QuirksSource::Observed` and `Support::Unverified`, so every
    ///   Fit 4-specific workaround stays off and every watch write is refused by the front ends;
    /// - `auth_hint: Unknown`, because the watch-side negotiation in `01/01`/`01/33` decides it;
    /// - `transport: Classic`, because the desktop live link is the macOS RFCOMM helper, the only
    ///   transport this path can open today;
    /// - no `name_patterns`, so the profile can never select a different watch by name.
    ///
    /// Pairing, connecting and read-only reads stay available: capability discovery (`01/02`,
    /// `01/03`, `01/37`) still decides what the watch supports. `name` is shown as the model name;
    /// an empty name becomes the neutral `Huawei watch`.
    pub fn unverified(name: &str) -> DeviceProfile {
        let name = name.trim();
        DeviceProfile {
            id: "unverified".to_owned(),
            display_name: if name.is_empty() {
                "Huawei watch".to_owned()
            } else {
                name.to_owned()
            },
            name_patterns: Vec::new(),
            family: ModelFamily::Other,
            transport: TransportKind::Classic,
            auth_hint: AuthHint::Unknown,
            quirks: Quirks::NONE,
            quirks_source: QuirksSource::Observed,
            support: Support::Unverified,
            // Gadgetbridge's default until a trace shows the model does not use the envelope.
            transactions_encrypted: true,
            upload_rate_hint: None,
            connection_time_limit: None,
            watchface_screen: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit4_profile_matches_huawei_device_names() {
        let profile = DeviceProfile::watch_fit_4();
        assert!(profile.matches_name("HUAWEI WATCH FIT 4-A1B"));
        assert!(profile.matches_name("huawei watch fit 4-1A2B"));
        assert!(!profile.matches_name("HUAWEI WATCH GT 2"));
        assert_eq!(profile.family, ModelFamily::HarmonyFit);
        assert_eq!(profile.transport, TransportKind::Classic);
        assert_eq!(profile.auth_hint, AuthHint::HiChainClassic);
        assert_eq!(profile.support, Support::Verified);
        assert!(profile.verified());
        assert_eq!(profile.quirks_source, QuirksSource::Observed);
        assert!(profile.transactions_encrypted);
        assert_eq!(profile.upload_rate_hint, Some(70 * 1024));
        assert_eq!(profile.connection_time_limit, None);
        assert_eq!(
            profile.watchface_screen,
            Some(ScreenResolution {
                width: 408,
                height: 480
            })
        );
    }

    #[test]
    fn the_fit4_screen_is_the_documented_hwhd13_resolution() {
        let screen = DeviceProfile::watch_fit_4()
            .watchface_screen
            .expect("Fit 4 screen");
        assert_eq!(screen.resolution_key(), "480*408");
        assert_eq!(screen.hw_hd_code(), Some("HWHD13"));
        assert_eq!(
            ScreenResolution {
                width: 466,
                height: 466
            }
            .hw_hd_code(),
            Some("HWHD09")
        );
        assert_eq!(
            ScreenResolution {
                width: 409,
                height: 480
            }
            .hw_hd_code(),
            None
        );
    }

    #[test]
    fn an_unverified_profile_claims_no_model_behaviour() {
        let profile = DeviceProfile::unverified("  HONOR MagicWatch 2-C0FF  ");
        assert_eq!(profile.id, "unverified");
        assert_eq!(profile.display_name, "HONOR MagicWatch 2-C0FF");
        assert_eq!(profile.family, ModelFamily::Other);
        assert_eq!(profile.transport, TransportKind::Classic);
        assert_eq!(profile.auth_hint, AuthHint::Unknown);
        assert_eq!(profile.quirks, Quirks::NONE);
        assert_eq!(profile.support, Support::Unverified);
        assert!(!profile.verified());
        // It cannot select another watch by name, and a matched name never selects it.
        assert!(!profile.matches_name("HONOR MagicWatch 2-C0FF"));
        assert!(!profile.matches_name("HUAWEI WATCH FIT 4-A1B"));
    }

    #[test]
    fn an_unverified_profile_without_a_name_is_neutral() {
        assert_eq!(
            DeviceProfile::unverified("   ").display_name,
            "Huawei watch"
        );
        assert_eq!(DeviceProfile::unverified("").display_name, "Huawei watch");
    }
}
