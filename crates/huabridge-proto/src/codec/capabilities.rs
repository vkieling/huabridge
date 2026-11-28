//! Capability discovery (`01/02`, `01/03`, `01/37`) and the service/command table. Lane A.
//!
//! Port of `HuaweiCapabilities`, `HuaweiCapabilityTable`, `HuaweiCapabilityDiscovery` and
//! `HuaweiExpandedCapability` (`macos/Sources/HuaweiWatchCore/HuaweiCapabilityTable.swift`,
//! `HuaweiCapabilityDiscovery.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` (`SupportedServices.knownSupportedServices`,
//! `SupportedCommands.commandsPerService`, `ExpandCapability`) and the request classes
//! `requests/{GetSupportedServicesRequest,GetSupportedCommandsRequest,GetExpandCapabilityRequest}.java`.

use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use crate::error::ProtoError;
use crate::tlv::{Tlv, TlvField};

use super::account::{JUDGMENT_COMMAND, SERVICE as ACCOUNT_SERVICE, SWITCH_COMMAND};
use super::encoding::container;

/// Command id of the supported-services query (`01/02`).
pub const SUPPORTED_SERVICES_COMMAND: u8 = 0x02;

/// Command id of the supported-commands query (`01/03`).
pub const SUPPORTED_COMMANDS_COMMAND: u8 = 0x03;

/// Command id of the expanded-capabilities query (`01/37`).
pub const EXPANDED_CAPABILITIES_COMMAND: u8 = 0x37;

/// Container tag wrapped around the service/command pairs in `01/03`.
pub const COMMAND_CONTAINER_TAG: u8 = 0x81;

/// Services Gadgetbridge asks about, in its fixed order.
///
/// Port of `HuaweiCapabilityTable.knownServices`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCapabilityTable.swift`); spec:
/// `devices/huawei/packets/DeviceConfig.java` (`SupportedServices.knownSupportedServices`).
/// `0x01` is implicit; services mentioned only in comments there (`0x28`, `0x2c`, `0x31`) cannot be
/// discovered this way.
pub const KNOWN_SERVICES: [u8; 43] = [
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11,
    0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1d, 0x20, 0x22, 0x23, 0x24, 0x25,
    0x26, 0x27, 0x2a, 0x2b, 0x2d, 0x2e, 0x30, 0x32, 0x33, 0x34, 0x35,
];

/// Commands Gadgetbridge asks about for one service, in bitmap order.
///
/// Port of `HuaweiCapabilityTable.knownCommandsByService`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCapabilityTable.swift`); spec:
/// `devices/huawei/packets/DeviceConfig.java` (`SupportedCommands.commandsPerService`). The order is
/// significant: bit `n` of the reply corresponds to element `n` here. Missing services are the
/// documented gaps (`0x1c`, `0x1e`, `0x1f`, `0x21`, `0x28`, `0x29`, `0x2c`, `0x2f`, `0x31`) and
/// `0x0e`, which appears in the service list without a command table.
///
/// `0x25` asks only for `02`, `04` and `0e`, exactly like Gadgetbridge; `0x08`
/// (`MusicOperation`) is deliberately absent because discovery is not where Gadgetbridge learns
/// about music management. Its music-management UI is gated on `25/04`
/// (`HuaweiState.supportsMusicUploading`) plus the music info parameters being read
/// (`HuaweiCoordinator`), and this build's delete follows the same gate
/// (`docs/data/other.md`, "Music operations"). Asking an extra command would change the `01/03`
/// request on every authenticated connection.
#[must_use]
pub fn known_commands(service: u8) -> Option<&'static [u8]> {
    match service {
        0x01 => Some(&[
            0x04, 0x07, 0x08, 0x09, 0x0a, 0x0d, 0x0e, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1b, 0x1a,
            0x1d, 0x21, 0x22, 0x23, 0x24, 0x29, 0x2a, 0x2b, 0x32, 0x2e, 0x31, 0x30, 0x35, 0x36,
            0x37, 0x2f,
        ]),
        0x02 => Some(&[0x01, 0x04, 0x05, 0x06, 0x07, 0x08]),
        0x03 => Some(&[0x01, 0x03, 0x04]),
        0x04 => Some(&[0x01]),
        0x05 => Some(&[0x01]),
        0x06 => Some(&[0x01]),
        0x07 => Some(&[
            0x01, 0x03, 0x05, 0x07, 0x08, 0x09, 0x0a, 0x0e, 0x10, 0x13, 0x16, 0x15, 0x17, 0x18,
            0x1b, 0x1c, 0x1d, 0x1e, 0x21, 0x22, 0x23, 0x24, 0x25, 0x28, 0x29, 0x06, 0x1f,
        ]),
        0x08 => Some(&[0x01, 0x02, 0x03]),
        0x09 => Some(&[0x01, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f]),
        0x0a => Some(&[0x01, 0x09, 0x0a]),
        0x0b => Some(&[0x01, 0x03]),
        0x0c => Some(&[0x01]),
        0x0d => Some(&[0x01]),
        0x0f => Some(&[0x01, 0x03, 0x05, 0x06, 0x07, 0x08, 0x0a, 0x0b, 0x0c]),
        0x10 => Some(&[0x01]),
        0x11 => Some(&[0x01]),
        0x12 => Some(&[0x01]),
        0x13 => Some(&[0x01]),
        0x14 => Some(&[0x01]),
        0x15 => Some(&[0x01]),
        0x16 => Some(&[0x01, 0x03, 0x07]),
        0x17 => Some(&[0x01, 0x04, 0x06, 0x07, 0x0b, 0x0c, 0x10, 0x12, 0x15, 0x17]),
        0x18 => Some(&[0x01, 0x02, 0x04, 0x05, 0x06, 0x09]),
        0x19 => Some(&[0x01, 0x04]),
        0x1a => Some(&[0x01, 0x03, 0x07, 0x05, 0x06]),
        0x1b => Some(&[0x01, 0x0f, 0x19, 0x1a]),
        0x1d => Some(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a]),
        0x20 => Some(&[0x01, 0x02, 0x03, 0x04, 0x09, 0x0a]),
        0x22 => Some(&[0x01]),
        0x23 => Some(&[0x02, 0x0b]),
        0x24 => Some(&[
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
        ]),
        0x25 => Some(&[0x02, 0x04, 0x0e]),
        0x26 => Some(&[0x02, 0x03]),
        0x27 => Some(&[0x01, 0x0e]),
        0x2a => Some(&[0x01, 0x06]),
        0x2b => Some(&[0x12]),
        0x2d => Some(&[0x01]),
        0x2e => Some(&[0x01, 0x02, 0x03]),
        0x30 => Some(&[0x01]),
        0x32 => Some(&[0x01]),
        0x33 => Some(&[0x01, 0x02]),
        0x34 => Some(&[0x01]),
        0x35 => Some(&[0x03, 0x04]),
        _ => None,
    }
}

/// Human-readable service names, for diagnostics only.
///
/// Port of `HuaweiCapabilityTable.serviceNames`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCapabilityTable.swift`).
#[must_use]
pub fn service_name(service: u8) -> Option<&'static str> {
    match service {
        0x01 => Some("deviceConfig"),
        0x02 => Some("notifications"),
        0x03 => Some("contacts"),
        0x04 => Some("calls"),
        0x05 => Some("camera"),
        0x06 => Some("fileTransfer"),
        0x07 => Some("fitness"),
        0x08 => Some("alarms"),
        0x09 => Some("ota"),
        0x0a => Some("fileDownload"),
        0x0b => Some("messages"),
        0x0c => Some("locale"),
        0x0d => Some("app"),
        0x0e => Some("weather"),
        0x0f => Some("watchface"),
        0x10 => Some("music"),
        0x11 => Some("calendar"),
        0x12 => Some("gps"),
        0x13 => Some("ota2"),
        0x14 => Some("ota3"),
        0x15 => Some("ota4"),
        0x16 => Some("log"),
        0x17 => Some("workout"),
        0x18 => Some("gps2"),
        0x19 => Some("hrrri"),
        0x1a => Some("account"),
        0x1b => Some("phoneInfo"),
        0x1d => Some("dnd"),
        0x20 => Some("stress"),
        0x22 => Some("menstrual"),
        0x23 => Some("ecg"),
        0x24 => Some("notification2"),
        0x25 => Some("music2"),
        0x26 => Some("weather2"),
        0x27 => Some("watchface2"),
        0x28 => Some("fileTransfer2"),
        0x2a => Some("app2"),
        0x2b => Some("phoneInfo2"),
        0x2c => Some("fileDownload2"),
        0x2d => Some("sleepBreath"),
        0x2e => Some("p2p"),
        0x30 => Some("dualChannel"),
        0x31 => Some("fileTransfer3"),
        0x32 => Some("extendedMusic"),
        0x33 => Some("musicControl"),
        0x34 => Some("p2pData"),
        0x35 => Some("connectStatus"),
        _ => None,
    }
}

/// Expanded-capability bit numbers used by the data readers.
///
/// Port of `HuaweiExpandedCapability` (`HuaweiCapabilityTable.swift`), named after Gadgetbridge's
/// `HuaweiState`/`HuaweiDeviceStateManager` gates and the table in `docs/data/capabilities.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExpandedCapability;

impl ExpandedCapability {
    /// Bit 29: skin temperature (`p2p`).
    pub const TEMPERATURE: u16 = 29;
    /// Bit 56: dual RFCOMM socket.
    pub const DUAL_SOCKET: u16 = 56;
    /// Bit 52: OTA changelog support (`HuaweiState.supportsOTAChangelog`, the gate for `09/15`).
    pub const OTA_CHANGELOG: u16 = 52;
    /// Bit 142: richer dual-channel "extend" format (tags `03`/`04` of `01/3c`).
    pub const EXTEND_SOCKET: u16 = 142;
    /// Bit 106: ECG (`files`).
    pub const ECG: u16 = 106;
    /// Bit 107: sleep apnea (`p2p`).
    pub const SLEEP_APNEA: u16 = 107;
    /// Bit 122: "more music" (the music list is capped at 250).
    pub const MORE_MUSIC: u16 = 122;
    /// Bit 143: dictionary sleep sync (`sequence_data`, dictionary 700013).
    pub const DICT_SLEEP_SYNC: u16 = 143;
    /// Bit 199: bed-time support (sleep stage start).
    pub const BED_TIME: u16 = 199;
    /// Bit 206: emotion (`p2p`).
    pub const EMOTION: u16 = 206;
    /// Bit 235: HRV (`p2p`).
    pub const HRV: u16 = 235;
    /// Bit 109: multi-device; Gadgetbridge then sends `01/3e` set-up device status
    /// (`HuaweiState.supportsMultiDevice`). This host sends it only in the main-device experiment
    /// (`docs/fit4-connection-flow.md`).
    pub const MULTI_DEVICE: u16 = 109;
    /// Bit 182: reverse capabilities; Gadgetbridge then sends `01/3f`
    /// (`HuaweiState.supportsReverseCapabilities`). This host sends it only in the main-device
    /// experiment (`docs/fit4-connection-flow.md`).
    pub const REVERSE_CAPABILITIES: u16 = 182;
    /// Bits 113, 168 and 255: the three arrhythmia gates.
    pub const ARRHYTHMIA: [u16; 3] = [113, 168, 255];
}

/// Everything the watch advertised during capability discovery.
///
/// Port of `HuaweiCapabilities` (`HuaweiCapabilityTable.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Services advertised by `01/02`; `0x01` is always present.
    pub supported_services: BTreeSet<u8>,
    /// Commands advertised by `01/03`, per service.
    pub supported_commands_by_service: BTreeMap<u8, BTreeSet<u8>>,
    /// Bit numbers set in the `01/37` bitfield.
    pub expanded_capability_ids: BTreeSet<u16>,
}

impl Capabilities {
    /// Builds a capability set from discovered values.
    pub fn new<I, S, C, E>(
        supported_services: I,
        supported_commands_by_service: C,
        expanded_capability_ids: E,
    ) -> Self
    where
        I: IntoIterator<Item = u8>,
        C: IntoIterator<Item = (u8, S)>,
        S: IntoIterator<Item = u8>,
        E: IntoIterator<Item = u16>,
    {
        Self {
            supported_services: supported_services.into_iter().collect(),
            supported_commands_by_service: supported_commands_by_service
                .into_iter()
                .map(|(service, commands)| (service, commands.into_iter().collect()))
                .collect(),
            expanded_capability_ids: expanded_capability_ids.into_iter().collect(),
        }
    }

    /// True when the watch advertised `service`.
    ///
    /// Port of `HuaweiCapabilities.supportsService(_:)` (`HuaweiCapabilityTable.swift`).
    #[must_use]
    pub fn supports_service(&self, service: u8) -> bool {
        self.supported_services.contains(&service)
    }

    /// True when the watch advertised `command` in `service`.
    ///
    /// Port of `HuaweiCapabilities.supports(_:in:)` (`HuaweiCapabilityTable.swift`). Command `0x01`
    /// is the service's own presence query, so it follows [`Self::supports_service`].
    #[must_use]
    pub fn supports_command(&self, service: u8, command: u8) -> bool {
        if command == 0x01 {
            return self.supports_service(service);
        }
        self.supported_commands_by_service
            .get(&service)
            .is_some_and(|commands| commands.contains(&command))
    }

    /// True when expanded capability `bit` was set.
    ///
    /// Port of `HuaweiCapabilities.hasExpandedCapability(_:)` (`HuaweiCapabilityTable.swift`).
    #[must_use]
    pub fn has_bit(&self, bit: u16) -> bool {
        self.expanded_capability_ids.contains(&bit)
    }

    fn has_account_command(&self, command: u8) -> bool {
        self.supports_service(ACCOUNT_SERVICE)
            && self
                .supported_commands_by_service
                .get(&ACCOUNT_SERVICE)
                .is_some_and(|commands| commands.contains(&command))
    }

    /// True when the watch advertises `1a/05`.
    ///
    /// Port of `HuaweiCapabilities.supportsAccountJudgment` (`HuaweiCapabilityTable.swift`).
    #[must_use]
    pub fn supports_account_judgment(&self) -> bool {
        self.has_account_command(JUDGMENT_COMMAND)
    }

    /// True when the watch advertises `1a/06`.
    ///
    /// Port of `HuaweiCapabilities.supportsAccountSwitch` (`HuaweiCapabilityTable.swift`).
    #[must_use]
    pub fn supports_account_switch(&self) -> bool {
        self.has_account_command(SWITCH_COMMAND)
    }

    /// True when expanded capability `0xac` is set.
    ///
    /// Port of `HuaweiCapabilities.supportsDiffAccountPairingOptimization`
    /// (`HuaweiCapabilityTable.swift`).
    #[must_use]
    pub fn supports_diff_account_pairing_optimization(&self) -> bool {
        self.expanded_capability_ids
            .contains(&super::account::DIFF_ACCOUNT_PAIRING_OPTIMIZATION_BIT)
    }

    /// True when both account commands are advertised.
    ///
    /// Port of `HuaweiCapabilities.supportsSameAccountPairing` (`HuaweiCapabilityTable.swift`).
    #[must_use]
    pub fn supports_same_account_pairing(&self) -> bool {
        self.supports_account_judgment() && self.supports_account_switch()
    }
}

/// The result of the three-way capability discovery.
///
/// Port of `HuaweiDiscoveredCapabilities` (`HuaweiCapabilityDiscovery.swift`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredCapabilities {
    /// Services, commands and expanded bits the watch advertised.
    pub capabilities: Capabilities,
    /// Whether `01/37` was advertised and therefore the expanded query may be sent.
    pub supports_expanded_capabilities: bool,
}

/// Error produced by capability discovery.
///
/// Port of `HuaweiCapabilityError` (`HuaweiCapabilityDiscovery.swift`).
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum CapabilityError {
    /// The underlying TLV was malformed.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
    /// No `02` bitmap was present in the `01/02` reply.
    #[error("The watch did not return its supported-service list.")]
    MissingServiceList,
    /// The `02` bitmap did not match the requested service list.
    #[error("The watch returned an invalid supported-service list.")]
    MalformedServiceList,
    /// The account service was not advertised.
    #[error("The watch did not advertise Huawei service 0x{0:02x}.")]
    ServiceNotAdvertised(u8),
    /// The `01/03` reply was malformed; the string names the failed invariant.
    #[error("Malformed Huawei supported-commands response: {0}")]
    MalformedCommandList(String),
    /// A requested service had no command bitmap in the reply.
    #[error("No command advertisement was returned for service 0x{0:02x}.")]
    CommandListMissingService(u8),
    /// No non-empty `01` bitmap was present in the `01/37` reply.
    #[error("The watch did not return expanded Huawei capabilities.")]
    ExpandedCapabilitiesUnavailable,
    /// The expanded bitmap was longer than the documented limit.
    #[error("The watch returned malformed expanded Huawei capabilities.")]
    MalformedExpandedCapabilities,
}

/// Builds the `01/02` request payload.
///
/// Port of `HuaweiCapabilityDiscovery.supportedServicesRequestPayload()`
/// (`HuaweiCapabilityDiscovery.swift`); spec:
/// `service/devices/huawei/requests/GetSupportedServicesRequest.java`.
#[must_use]
pub fn supported_services_request_payload() -> Vec<u8> {
    Tlv::encode(&[TlvField::new(0x01, KNOWN_SERVICES.to_vec())])
}

/// Parses the `01/02` reply into the advertised service set.
///
/// Port of `HuaweiCapabilityDiscovery.parseSupportedServices(_:)`
/// (`HuaweiCapabilityDiscovery.swift`); spec: `DeviceConfig.SupportedServices.Response`.
/// Service `0x01` is implicit, as Gadgetbridge treats DeviceConfig as always present.
pub fn parse_supported_services(payload: &[u8]) -> Result<BTreeSet<u8>, CapabilityError> {
    let tlv = Tlv::parse(payload)?;
    let mut values = tlv.all(0x02);
    let bitmap = match (values.next(), values.next()) {
        (Some(bitmap), None) => bitmap,
        _ => return Err(CapabilityError::MissingServiceList),
    };
    if bitmap.len() != KNOWN_SERVICES.len() || bitmap.iter().any(|flag| *flag > 1) {
        return Err(CapabilityError::MalformedServiceList);
    }
    let mut supported = BTreeSet::from([0x01]);
    for (service, flag) in KNOWN_SERVICES.iter().zip(bitmap) {
        if *flag == 1 {
            supported.insert(*service);
        }
    }
    Ok(supported)
}

/// Builds the `01/03` request payload for the given services.
///
/// Port of `HuaweiCapabilityDiscovery.supportedCommandsRequestPayload(for:)`
/// (`HuaweiCapabilityDiscovery.swift`); spec:
/// `service/devices/huawei/requests/GetSupportedCommandsRequest.java` and
/// `DeviceConfig.SupportedCommands.Request`. Each service contributes a `02` service tag followed
/// by a `03` list of command ids, all inside one `81` container.
pub fn supported_commands_request_payload(services: &[u8]) -> Result<Vec<u8>, CapabilityError> {
    if services.is_empty() {
        return Err(CapabilityError::MalformedCommandList(
            "no services were requested".to_owned(),
        ));
    }
    let mut entries = Vec::new();
    for service in services {
        let Some(commands) = known_commands(*service) else {
            return Err(CapabilityError::MalformedCommandList(format!(
                "unknown requested service 0x{service:02x}"
            )));
        };
        entries.push(TlvField::new(0x02, [*service]));
        entries.push(TlvField::new(0x03, commands.to_vec()));
    }
    Ok(container(COMMAND_CONTAINER_TAG, &entries))
}

/// Parses the `01/03` reply into a service → commands map.
///
/// Port of `HuaweiCapabilityDiscovery.parseSupportedCommands(_:requestedServices:strict:)`
/// (`HuaweiCapabilityDiscovery.swift`); spec: `DeviceConfig.SupportedCommands.Response`.
///
/// `strict` mirrors the Swift flag: when true every requested service must have a bitmap. A service
/// entry without a bitmap, or a stray tag, is always an error. Callers that probe several services
/// pass `false` and record the missing ones as absent (`docs/data/capabilities.md`).
pub fn parse_supported_commands(
    payload: &[u8],
    requested_services: &[u8],
    strict: bool,
) -> Result<BTreeMap<u8, BTreeSet<u8>>, CapabilityError> {
    let outer = Tlv::parse(payload)?;
    let mut containers = outer.all(COMMAND_CONTAINER_TAG);
    let container = match (containers.next(), containers.next()) {
        (Some(container), None) => container,
        _ => {
            return Err(CapabilityError::MalformedCommandList(
                "missing or duplicate 0x81 container".to_owned(),
            ));
        }
    };
    let items = Tlv::parse(container)?;
    let mut result = BTreeMap::new();
    let mut pending_service: Option<u8> = None;

    for item in items.fields() {
        match item.tag {
            0x02 => {
                if item.value.len() != 1 || pending_service.is_some() {
                    return Err(CapabilityError::MalformedCommandList(
                        "invalid or repeated service entry".to_owned(),
                    ));
                }
                pending_service = Some(item.value[0]);
            }
            0x04 => {
                let Some(service) = pending_service else {
                    return Err(CapabilityError::MalformedCommandList(
                        "invalid command bitmap".to_owned(),
                    ));
                };
                let Some(known_commands) = known_commands(service) else {
                    return Err(CapabilityError::MalformedCommandList(
                        "invalid command bitmap".to_owned(),
                    ));
                };
                if item.value.len() != known_commands.len()
                    || item.value.iter().any(|flag| *flag > 1)
                {
                    return Err(CapabilityError::MalformedCommandList(
                        "invalid command bitmap".to_owned(),
                    ));
                }
                if result.contains_key(&service) {
                    return Err(CapabilityError::MalformedCommandList(
                        "duplicate service command bitmap".to_owned(),
                    ));
                }
                result.insert(
                    service,
                    known_commands
                        .iter()
                        .zip(&item.value)
                        .filter(|(_, flag)| **flag == 1)
                        .map(|(command, _)| *command)
                        .collect(),
                );
                pending_service = None;
            }
            other => {
                return Err(CapabilityError::MalformedCommandList(format!(
                    "unexpected nested tag 0x{other:02x}"
                )));
            }
        }
    }
    if pending_service.is_some() {
        return Err(CapabilityError::MalformedCommandList(
            "service entry has no command bitmap".to_owned(),
        ));
    }
    if strict {
        for service in requested_services {
            if !result.contains_key(service) {
                return Err(CapabilityError::CommandListMissingService(*service));
            }
        }
    }
    Ok(result)
}

/// Builds the `01/37` request payload.
///
/// Port of `HuaweiCapabilityDiscovery.expandCapabilitiesRequestPayload()`
/// (`HuaweiCapabilityDiscovery.swift`); spec:
/// `service/devices/huawei/requests/GetExpandCapabilityRequest.java`.
#[must_use]
pub fn expanded_capabilities_request_payload() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Parses the `01/37` little-endian capability bitfield.
///
/// Port of `HuaweiCapabilityDiscovery.parseExpandedCapabilities(_:)`
/// (`HuaweiCapabilityDiscovery.swift`); bit `n` is `bytes[n / 8] & (1 << (n % 8))`, as documented
/// in `docs/data/capabilities.md`.
pub fn parse_expanded_capabilities(payload: &[u8]) -> Result<BTreeSet<u16>, CapabilityError> {
    let tlv = Tlv::parse(payload)?;
    let mut values = tlv.all(0x01);
    let bitmap = match (values.next(), values.next()) {
        (Some(bitmap), None) if !bitmap.is_empty() => bitmap,
        _ => return Err(CapabilityError::ExpandedCapabilitiesUnavailable),
    };
    if bitmap.len() > 8192 {
        return Err(CapabilityError::MalformedExpandedCapabilities);
    }
    let mut result = BTreeSet::new();
    for (byte_index, byte) in bitmap.iter().enumerate() {
        for bit in 0..8 {
            if byte & (1 << bit) != 0 {
                // byte_index < 8192 and bit < 8, so the sum fits u16.
                result.insert(u16::try_from(byte_index * 8 + bit).unwrap_or(u16::MAX));
            }
        }
    }
    Ok(result)
}

/// Combines the three discovery replies.
///
/// Port of `HuaweiCapabilityDiscovery.discover(servicePayload:commandPayload:expandedPayload:)`
/// (`HuaweiCapabilityDiscovery.swift`). The account service must be advertised; commands are parsed
/// strictly for services `0x01` and `0x1a`; expanded capabilities are optional.
pub fn discover(
    service_payload: &[u8],
    command_payload: &[u8],
    expanded_payload: Option<&[u8]>,
) -> Result<DiscoveredCapabilities, CapabilityError> {
    let services = parse_supported_services(service_payload)?;
    if !services.contains(&ACCOUNT_SERVICE) {
        return Err(CapabilityError::ServiceNotAdvertised(ACCOUNT_SERVICE));
    }
    let commands = parse_supported_commands(command_payload, &[0x01, ACCOUNT_SERVICE], true)?;
    let expanded = match expanded_payload {
        Some(payload) => parse_expanded_capabilities(payload)?,
        None => BTreeSet::new(),
    };
    let supports_expanded_capabilities = commands
        .get(&0x01)
        .is_some_and(|service| service.contains(&EXPANDED_CAPABILITIES_COMMAND));
    Ok(DiscoveredCapabilities {
        capabilities: Capabilities::new(services, commands, expanded),
        supports_expanded_capabilities,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_matches_the_swift_and_java_sources() {
        // HuaweiCapabilityTable; DeviceConfig.SupportedServices/SupportedCommands.
        assert_eq!(KNOWN_SERVICES.len(), 43);
        assert_eq!(known_commands(0x01).map(<[u8]>::len), Some(30));
        assert_eq!(
            known_commands(0x1a),
            Some([0x01, 0x03, 0x07, 0x05, 0x06].as_slice())
        );
        assert_eq!(known_commands(0x0e), None);
        assert_eq!(known_commands(0x1c), None);
        // Gadgetbridge's three and no MusicOperation: discovery is unchanged by music delete.
        assert_eq!(known_commands(0x25), Some([0x02, 0x04, 0x0e].as_slice()));
        assert_eq!(service_name(0x35), Some("connectStatus"));
        assert_eq!(service_name(0x00), None);
    }

    #[test]
    fn supported_services_request_is_the_known_list_under_tag_01() {
        // codec.capabilities fixture supported-services-request.
        let expected = vec![
            0x01, 0x2b, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d,
            0x0e, 0x0f, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b,
            0x1d, 0x20, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x2a, 0x2b, 0x2d, 0x2e, 0x30, 0x32,
            0x33, 0x34, 0x35,
        ];
        assert_eq!(supported_services_request_payload(), expected);
    }

    #[test]
    fn the_music_delete_gate_does_not_change_the_discovery_request() {
        // The `0x25` fragment of `01/03` is byte-for-byte Gadgetbridge's three commands; 25/08 is
        // never queried. A watch therefore cannot advertise MusicOperation, and availability
        // follows 25/04 like Gadgetbridge's music-management screen.
        assert_eq!(
            supported_commands_request_payload(&[0x25]).expect("known service"),
            vec![
                0x81, 0x08, // one container, eight bytes
                0x02, 0x01, 0x25, // service 0x25
                0x03, 0x03, 0x02, 0x04, 0x0e, // exactly its three commands
            ]
        );
    }

    #[test]
    fn expanded_bitfield_is_little_endian_per_byte() {
        // HuaweiCapabilityDiscovery.parseExpandedCapabilities.
        let mut bitmap = vec![0_u8; 30];
        for bit in [29_u16, 56, 106, 107, 122, 143, 199, 206, 235] {
            bitmap[usize::from(bit / 8)] |= 1 << (bit % 8);
        }
        let payload = Tlv::encode(&[TlvField::new(0x01, bitmap)]);
        assert_eq!(
            parse_expanded_capabilities(&payload),
            Ok(BTreeSet::from([29, 56, 106, 107, 122, 143, 199, 206, 235]))
        );
    }

    #[test]
    fn command_support_treats_command_one_as_service_presence() {
        let capabilities = Capabilities::new(
            [0x01, 0x07],
            [(0x07, [0x03, 0x05])],
            [ExpandedCapability::HRV],
        );
        assert!(capabilities.supports_command(0x07, 0x01));
        assert!(capabilities.supports_command(0x07, 0x03));
        assert!(!capabilities.supports_command(0x07, 0x02));
        assert!(!capabilities.supports_command(0x1a, 0x01));
        assert!(capabilities.has_bit(235));
    }
}
