//! Capability summary for the `capabilities` area.
//!
//! No request is sent: the session
//! already discovered the map in `crate::capabilities::discover_all`, and this area only shapes it
//! the way `fetch capabilities --json` prints it. Keys and formatting match the Swift output.

use std::collections::BTreeMap;

use serde::Serialize;

use huabridge_proto::codec::capabilities::{ExpandedCapability, service_name};
use huabridge_proto::policy::Area;

use crate::capabilities::SessionCapabilities;

/// One advertised service with its commands, as `describe` prints it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ServiceSummary {
    /// `id` as `0xNN`.
    pub id: String,
    /// Human name from the capability table, or `unknown`.
    pub name: String,
    /// Advertised commands as `0xNN`, sorted.
    pub commands: Vec<String>,
}

/// Why an area is (un)available, from `availability`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AreaAvailability {
    /// True when the gate is satisfied.
    pub supported: bool,
    /// The gate itself (`service 0x07`, …).
    pub reason: String,
}

/// Machine-readable capability summary (`fetch capabilities`).
///
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitiesSummary {
    /// Every advertised service, sorted by id.
    pub services: Vec<ServiceSummary>,
    /// Number of expanded-capability bits the watch set.
    pub expanded_capability_count: usize,
    /// The expanded bits the readers care about, by Swift name.
    pub expanded_capabilities: BTreeMap<String, bool>,
    /// Area availability by area name.
    pub areas: BTreeMap<String, AreaAvailability>,
}

/// Builds the summary from the session's discovered capabilities.
///
#[must_use]
pub fn summarize(capabilities: &SessionCapabilities) -> CapabilitiesSummary {
    let map = &capabilities.capabilities;
    let services = map
        .supported_services
        .iter()
        .map(|&service| ServiceSummary {
            id: format!("0x{service:02x}"),
            name: service_name(service).unwrap_or("unknown").to_owned(),
            commands: map
                .supported_commands_by_service
                .get(&service)
                .map(|commands| commands.iter().map(|c| format!("0x{c:02x}")).collect())
                .unwrap_or_default(),
        })
        .collect();

    let mut expanded = BTreeMap::new();
    for (name, bit) in [
        ("dualSocket", ExpandedCapability::DUAL_SOCKET),
        ("temperature", ExpandedCapability::TEMPERATURE),
        ("ecg", ExpandedCapability::ECG),
        ("sleepApnea", ExpandedCapability::SLEEP_APNEA),
        ("dictSleepSync", ExpandedCapability::DICT_SLEEP_SYNC),
        ("bedTime", ExpandedCapability::BED_TIME),
        ("emotion", ExpandedCapability::EMOTION),
        ("hrv", ExpandedCapability::HRV),
        ("multiDevice", ExpandedCapability::MULTI_DEVICE),
        (
            "reverseCapabilities",
            ExpandedCapability::REVERSE_CAPABILITIES,
        ),
    ] {
        expanded.insert(name.to_owned(), map.has_bit(bit));
    }
    expanded.insert(
        "arrhythmia".to_owned(),
        ExpandedCapability::ARRHYTHMIA
            .iter()
            .all(|bit| map.has_bit(*bit)),
    );

    let mut areas = BTreeMap::new();
    for area in Area::ALL {
        if area == Area::Capabilities {
            continue;
        }
        areas.insert(area.name().to_owned(), availability(area, capabilities));
    }

    CapabilitiesSummary {
        services,
        expanded_capability_count: map.expanded_capability_ids.len(),
        expanded_capabilities: expanded,
        areas,
    }
}

/// The capability gate one area depends on.
///
/// `files` needs evidence of the new-sync service: `0x2C` itself when advertised, or expanded bit
/// 143 (the dictionary-sleep file is only delivered over `0x2C`). The sync settings still decide
/// new versus old sync at read time for a watch that passes the gate.
#[must_use]
pub fn availability(area: Area, capabilities: &SessionCapabilities) -> AreaAvailability {
    let map = &capabilities.capabilities;
    let result = |supported: bool, reason: &str| AreaAvailability {
        supported,
        reason: reason.to_owned(),
    };
    match area {
        Area::Capabilities => result(true, "always"),
        Area::Device => result(map.supports_service(0x01), "service 0x01"),
        Area::Activity | Area::Sleep => result(map.supports_service(0x07), "service 0x07"),
        Area::Workouts => result(map.supports_service(0x17), "service 0x17"),
        Area::Alarms => result(map.supports_service(0x08), "service 0x08"),
        Area::Watchfaces => result(
            map.supports_service(0x27) || map.supports_service(0x0f),
            "service 0x27/0x0f",
        ),
        Area::Apps => result(
            map.supports_service(0x2a) || map.supports_service(0x0d),
            "service 0x2a/0x0d",
        ),
        Area::Music => result(
            map.supports_service(0x25) || map.supports_service(0x10),
            "service 0x25/0x10",
        ),
        Area::Contacts => result(map.supports_service(0x03), "service 0x03"),
        Area::Files => result(capabilities.supports_new_sync_files(), "service 0x2c"),
        Area::P2p => result(map.supports_service(0x34), "service 0x34"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::codec::capabilities::Capabilities;

    fn capabilities(services: [u8; 2], expanded: [u16; 1]) -> SessionCapabilities {
        SessionCapabilities {
            capabilities: Capabilities::new(services, [(0x01, [0x02_u8, 0x03])], expanded),
            quirks: huabridge_devices::quirks::Quirks::WATCH_FIT_4,
            supports_expanded_capabilities: true,
            requested_command_services: vec![0x01],
        }
    }

    #[test]
    fn the_summary_keeps_the_documented_keys_and_gates() {
        // The summary mirrors the availability gates.
        let summary = summarize(&capabilities([0x01, 0x07], [ExpandedCapability::ECG]));
        assert_eq!(summary.expanded_capability_count, 1);
        assert_eq!(summary.expanded_capabilities.get("ecg"), Some(&true));
        assert_eq!(
            summary.expanded_capabilities.get("temperature"),
            Some(&false)
        );
        assert_eq!(
            summary.expanded_capabilities.get("arrhythmia"),
            Some(&false)
        );
        assert!(summary.areas["activity"].supported);
        assert_eq!(summary.areas["activity"].reason, "service 0x07");
        assert!(!summary.areas["contacts"].supported);
        assert_eq!(summary.areas["contacts"].reason, "service 0x03");
        // No `0x2C` and no dictionary-sleep bit: the files area must not be probed.
        assert!(!summary.areas["files"].supported);
        assert_eq!(summary.areas["files"].reason, "service 0x2c");
        assert_eq!(summary.services[0].id, "0x01");
        assert_eq!(summary.services[0].commands, vec!["0x02", "0x03"]);
        assert_eq!(summary.services[1].id, "0x07");
        assert!(summary.services[1].commands.is_empty());
        assert!(!summary.areas.contains_key("capabilities"));
    }

    #[test]
    fn dictionary_sleep_evidence_keeps_the_files_area_available() {
        // The Fit 4 does not list `0x2C` in `01/02`; bit 143 is the evidence that its download
        // path exists, so the gate must accept it instead of skipping the Fit 4's files.
        let summary = summarize(&capabilities(
            [0x01, 0x07],
            [ExpandedCapability::DICT_SLEEP_SYNC],
        ));
        assert!(summary.areas["files"].supported);
        assert_eq!(summary.areas["files"].reason, "service 0x2c");
    }
}
