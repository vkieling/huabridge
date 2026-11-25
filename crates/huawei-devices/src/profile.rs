//! Device profile record used by discovery, authentication and capability gating.

use serde::{Deserialize, Serialize};

use crate::quirks::Quirks;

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
/// authentication path, capability and quirk flags. `verified` is true only when the profile was
/// confirmed against real hardware.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceProfile {
    /// Stable identifier, used in configuration and the store.
    pub id: String,
    /// Marketing name shown to the user.
    pub display_name: String,
    /// Case-insensitive substrings matched against Bluetooth device names.
    pub name_patterns: Vec<String>,
    /// Transport the model speaks.
    pub transport: TransportKind,
    /// Expected authentication family.
    pub auth_hint: AuthHint,
    /// Documented per-model protocol deviations.
    pub quirks: Quirks,
    /// True when real hardware confirmed the profile end to end.
    pub verified: bool,
}

impl DeviceProfile {
    /// True when the Bluetooth name looks like this model.
    pub fn matches_name(&self, name: &str) -> bool {
        let name = name.to_uppercase();
        self.name_patterns
            .iter()
            .any(|pattern| name.contains(&pattern.to_uppercase()))
    }

    /// The development Watch Fit 4 profile.
    ///
    /// Source: `docs/data/fit4-observed.md`, `docs/fit4-connection-flow.md` and
    /// Gadgetbridge's `HuaweiWatchFit4ProCoordinator`.
    pub fn watch_fit_4() -> DeviceProfile {
        DeviceProfile {
            id: "watch-fit-4".to_owned(),
            display_name: "HUAWEI WATCH FIT 4".to_owned(),
            name_patterns: vec![
                "HUAWEI WATCH FIT 4-".to_owned(),
                "HUAWEI WATCH FIT 4 PRO-".to_owned(),
            ],
            transport: TransportKind::Classic,
            auth_hint: AuthHint::HiChainClassic,
            quirks: Quirks::WATCH_FIT_4,
            verified: true,
        }
    }

    /// A truthful profile for a model the registry does not know.
    ///
    /// The desktop live path can select a watch whose Bluetooth name and stored model match no
    /// registry row (and no documented hardware alias). Returning the verified Fit 4 profile for
    /// that watch would give it Fit 4 quirks and connection assumptions it has not earned. This
    /// profile instead claims nothing the app does not know:
    ///
    /// - `Quirks::NONE` and `verified: false`, so every Fit 4-specific workaround stays off and
    ///   every watch write is refused by the front ends;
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
            transport: TransportKind::Classic,
            auth_hint: AuthHint::Unknown,
            quirks: Quirks::NONE,
            verified: false,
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
        assert_eq!(profile.transport, TransportKind::Classic);
        assert_eq!(profile.auth_hint, AuthHint::HiChainClassic);
        assert!(profile.verified);
    }

    #[test]
    fn an_unverified_profile_claims_no_model_behaviour() {
        let profile = DeviceProfile::unverified("  HONOR MagicWatch 2-C0FF  ");
        assert_eq!(profile.id, "unverified");
        assert_eq!(profile.display_name, "HONOR MagicWatch 2-C0FF");
        assert_eq!(profile.transport, TransportKind::Classic);
        assert_eq!(profile.auth_hint, AuthHint::Unknown);
        assert_eq!(profile.quirks, Quirks::NONE);
        assert!(!profile.verified);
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
