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
}
