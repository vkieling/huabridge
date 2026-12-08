//! Capability discovery: the pairing subset and the full `fetch` probe.
//!
//! Discovery results are paired with the device profile's
//! documented quirks, so callers get one value that says what the watch supports and which
//! deviations apply.

use thiserror::Error;

use huabridge_devices::profile::DeviceProfile;
use huabridge_devices::quirks::Quirks;
use huabridge_proto::codec::account::SERVICE as ACCOUNT_SERVICE;
use huabridge_proto::codec::capabilities::{
    self, Capabilities, CapabilityError, DiscoveredCapabilities, ExpandedCapability,
    KNOWN_SERVICES, known_commands,
};
use huabridge_proto::codec::file_transfer;

use crate::channel::{ChannelError, EncryptedChannel, EncryptedRequest};

/// What the watch advertised, plus the model's documented quirks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionCapabilities {
    /// Services, commands and expanded bits the watch advertised.
    pub capabilities: Capabilities,
    /// The profile's documented per-model deviations.
    pub quirks: Quirks,
    /// Whether `01/37` was advertised and answered.
    pub supports_expanded_capabilities: bool,
    /// Command services that were queried with `01/03`, in request order.
    pub requested_command_services: Vec<u8>,
}

impl SessionCapabilities {
    /// Pairs a discovery result with a profile.
    #[must_use]
    pub fn new(
        profile: &DeviceProfile,
        discovered: DiscoveredCapabilities,
        requested_command_services: Vec<u8>,
    ) -> Self {
        Self {
            capabilities: discovered.capabilities,
            quirks: profile.quirks,
            supports_expanded_capabilities: discovered.supports_expanded_capabilities,
            requested_command_services,
        }
    }

    /// True when the watch gives positive evidence of the new-sync file service (`0x2C`).
    ///
    /// `0x2C` is one of the services the `01/02` query cannot discover
    /// (`docs/data/capabilities.md`), so the files area must not probe it just because the watch
    /// answers some other area. An advertisement of `0x2C` itself counts, and so does expanded bit
    /// 143: the dictionary-sleep file is only delivered over `0x2C`, so a watch that advertises it
    /// has the new-sync download path (`docs/data/files.md`). Without either, the files area skips
    /// itself before sending `2C/01`, whose unanswered wait is what timed out on the Honor
    /// MagicWatch 2.
    #[must_use]
    pub fn supports_new_sync_files(&self) -> bool {
        self.capabilities
            .supports_service(file_transfer::SERVICE_NEW_SYNC)
            || self
                .capabilities
                .has_bit(ExpandedCapability::DICT_SLEEP_SYNC)
    }
}

/// Capability discovery failed.
///
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum DiscoveryError {
    /// The channel or the transport failed.
    #[error(transparent)]
    Channel(#[from] ChannelError),
    /// A reply was not a valid capability response.
    #[error(transparent)]
    Capabilities(#[from] CapabilityError),
}

/// The discovery `pair` performs: services, the commands of `0x01` and `0x1a`, expanded bits.
///
/// Every reply is required, the
/// account service must be advertised, and the expanded query runs when the watch advertises it.
/// `connect` uses [`discover_all`] instead; this entry point serves the desktop pairing flow and
/// its tests.
///
/// # Errors
///
/// [`DiscoveryError`] for a refused/malformed reply or a channel failure.
pub async fn discover_for_pairing(
    channel: &mut EncryptedChannel,
    profile: &DeviceProfile,
) -> Result<SessionCapabilities, DiscoveryError> {
    let services = request_supported_services(channel).await?;
    if !services.contains(&ACCOUNT_SERVICE) {
        return Err(CapabilityError::ServiceNotAdvertised(ACCOUNT_SERVICE).into());
    }

    let requested = vec![0x01, ACCOUNT_SERVICE];
    let commands = request_supported_commands(channel, &requested).await?;

    let mut expanded = std::collections::BTreeSet::new();
    let mut supports_expanded = false;
    if commands
        .get(&0x01)
        .is_some_and(|service| service.contains(&capabilities::EXPANDED_CAPABILITIES_COMMAND))
    {
        let reply = channel
            .request(EncryptedRequest::new(
                0x01,
                capabilities::EXPANDED_CAPABILITIES_COMMAND,
                &capabilities::expanded_capabilities_request_payload(),
            ))
            .await?;
        expanded = capabilities::parse_expanded_capabilities(&reply.payload)?;
        supports_expanded = true;
    }

    Ok(SessionCapabilities::new(
        profile,
        DiscoveredCapabilities {
            capabilities: Capabilities::new(services, commands, expanded),
            supports_expanded_capabilities: supports_expanded,
        },
        requested,
    ))
}

/// The discovery `fetch` performs: every known service, then the expanded bits when offered.
///
/// Services the watch does not advertise are skipped,
/// unknown answers are tolerated, and a failed expanded query falls back to no bits. The requested
/// list is `[0x01]` followed by every advertised known service, in table order, exactly like the
/// Swift expression (`0x01` is not part of the known-service table, so it appears once).
///
/// # Errors
///
/// [`DiscoveryError`] for a malformed service/command reply or a channel failure.
pub async fn discover_all(
    channel: &mut EncryptedChannel,
    profile: &DeviceProfile,
) -> Result<SessionCapabilities, DiscoveryError> {
    let services = request_supported_services(channel).await?;

    let mut requested = Vec::with_capacity(KNOWN_SERVICES.len() + 1);
    requested.push(0x01);
    for service in KNOWN_SERVICES {
        if services.contains(&service) && !requested.contains(&service) {
            requested.push(service);
        }
    }
    let command_services: Vec<u8> = requested
        .iter()
        .copied()
        .filter(|service| known_commands(*service).is_some())
        .collect();
    let commands = request_supported_commands(channel, &command_services).await?;

    let mut expanded = std::collections::BTreeSet::new();
    let mut supports_expanded = false;
    if commands
        .get(&0x01)
        .is_some_and(|service| service.contains(&capabilities::EXPANDED_CAPABILITIES_COMMAND))
    {
        supports_expanded = true;
        let reply = channel
            .request(EncryptedRequest::new(
                0x01,
                capabilities::EXPANDED_CAPABILITIES_COMMAND,
                &capabilities::expanded_capabilities_request_payload(),
            ))
            .await;
        match reply {
            Ok(reply) => match capabilities::parse_expanded_capabilities(&reply.payload) {
                Ok(bits) => expanded = bits,
                Err(_) => supports_expanded = false,
            },
            // A timeout here is not fatal for a read session: Swift drops the bits and keeps the
            // rest. Any other channel failure already closed the session, so it propagates.
            Err(ChannelError::Timeout) => supports_expanded = false,
            Err(error) => return Err(error.into()),
        }
    }

    Ok(SessionCapabilities::new(
        profile,
        DiscoveredCapabilities {
            capabilities: Capabilities::new(services, commands, expanded),
            supports_expanded_capabilities: supports_expanded,
        },
        command_services,
    ))
}

async fn request_supported_services(
    channel: &mut EncryptedChannel,
) -> Result<std::collections::BTreeSet<u8>, DiscoveryError> {
    let reply = channel
        .request(EncryptedRequest::new(
            0x01,
            capabilities::SUPPORTED_SERVICES_COMMAND,
            &capabilities::supported_services_request_payload(),
        ))
        .await?;
    Ok(capabilities::parse_supported_services(&reply.payload)?)
}

async fn request_supported_commands(
    channel: &mut EncryptedChannel,
    services: &[u8],
) -> Result<std::collections::BTreeMap<u8, std::collections::BTreeSet<u8>>, DiscoveryError> {
    let payload = capabilities::supported_commands_request_payload(services)?;
    let reply = channel
        .request(EncryptedRequest::new(
            0x01,
            capabilities::SUPPORTED_COMMANDS_COMMAND,
            &payload,
        ))
        .await?;
    Ok(capabilities::parse_supported_commands(
        &reply.payload,
        services,
        false,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::codec::capabilities::{ExpandedCapability, known_commands};

    fn profile() -> DeviceProfile {
        DeviceProfile::watch_fit_4()
    }

    #[test]
    fn the_requested_service_list_is_device_config_then_every_known_service() {
        // `[0x01] + HuaweiCapabilityTable.knownServices`, filtered by advertisement.
        let services: std::collections::BTreeSet<u8> = KNOWN_SERVICES.iter().copied().collect();
        let mut requested = vec![0x01];
        for service in KNOWN_SERVICES {
            if services.contains(&service) && !requested.contains(&service) {
                requested.push(service);
            }
        }
        assert_eq!(
            requested.iter().filter(|service| **service == 0x01).count(),
            1
        );
        assert_eq!(requested.len(), KNOWN_SERVICES.len() + 1);
        // Services without a command table are never asked about with `01/03`.
        let command_services: Vec<u8> = requested
            .iter()
            .copied()
            .filter(|service| known_commands(*service).is_some())
            .collect();
        assert!(command_services.contains(&0x01));
        assert!(
            command_services
                .iter()
                .all(|service| known_commands(*service).is_some())
        );
        assert!(!command_services.contains(&0x0e));
    }

    #[test]
    fn a_profile_contributes_its_quirks() {
        let discovered = DiscoveredCapabilities {
            capabilities: Capabilities::new([0x01], [(0x01, [0x37_u8])], [ExpandedCapability::ECG]),
            supports_expanded_capabilities: true,
        };
        let result = SessionCapabilities::new(&profile(), discovered, vec![0x01]);
        assert_eq!(result.quirks, Quirks::WATCH_FIT_4);
        assert!(result.supports_expanded_capabilities);
        assert_eq!(result.requested_command_services, vec![0x01]);
        assert!(result.capabilities.has_bit(ExpandedCapability::ECG));
    }
}
