//! Capability-discovery responder. Lane S2a.
//!
//! Port of `HuaweiCapabilityDiscovery` request/response shapes
//! (`macos/Sources/HuaweiWatchCore/HuaweiCapabilityDiscovery.swift`); spec:
//! `devices/huawei/packets/DeviceConfig.java` (`SupportedServices`, `SupportedCommands`,
//! `ExpandCapabilities`) and `docs/data/capabilities.md`.
//!
//! The observations themselves come from `docs/data/fit4-observed.md`: 27 services, every known
//! command for them except the account service (only `05` and `06`), and eight expanded bits.

use std::sync::Arc;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{container, request_tlv, session_too_long};
use crate::dataset::SimDataset;
use crate::{Responder, SimContext};

/// Commands the capability responder owns inside service `0x01`.
const COMMANDS: [u8; 3] = [0x02, 0x03, 0x37];

/// Answers `01/02` (supported services), `01/03` (supported commands) and `01/37` (expanded bits).
pub struct CapabilitiesResponder {
    dataset: Arc<SimDataset>,
}

impl CapabilitiesResponder {
    /// Creates the responder over the shared dataset.
    #[must_use]
    pub fn new(dataset: Arc<SimDataset>) -> Self {
        Self { dataset }
    }
}

impl Responder for CapabilitiesResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if request.service != 0x01 || !COMMANDS.contains(&request.command) {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }

        let reply = match request.command {
            0x02 => supported_services(request, &self.dataset),
            0x03 => supported_commands(request, &self.dataset),
            0x37 => Some(expanded_capabilities(&self.dataset)),
            _ => return None,
        };
        Some(reply.into_iter().collect())
    }
}

/// `01/02`: one flag per requested service, in request order.
///
/// The request carries the 43 known ids in tag `01`; the reply carries one `0`/`1` byte per id in
/// tag `02`. `0x01` is not part of the request list because the client treats `DeviceConfig` as
/// implicit (`HuaweiCapabilityDiscovery.parseSupportedServices`).
fn supported_services(request: &Message, dataset: &SimDataset) -> Option<Message> {
    let tlv = request_tlv(request)?;
    let requested = tlv.first(0x01)?;
    let flags = requested
        .iter()
        .map(|&service| u8::from(dataset.capabilities.supports_service(service)))
        .collect::<Vec<_>>();
    Some(Message::new(
        0x01,
        0x02,
        Tlv::encode(&[TlvField::new(0x02, flags)]),
    ))
}

/// `01/03`: for every requested service, a bitmap in the same order as the requested ids.
///
/// A service the dataset does not advertise is omitted, which the CLI records as absent instead of
/// failing the whole chain (`docs/data/capabilities.md`).
fn supported_commands(request: &Message, dataset: &SimDataset) -> Option<Message> {
    let tlv = request_tlv(request)?;
    let mut entries = Vec::new();

    for value in tlv.all(0x81) {
        let Ok(inner) = Tlv::parse(value) else {
            continue;
        };
        let mut service = None;
        for field in inner.fields() {
            match field.tag {
                0x02 if field.value.len() == 1 => service = Some(field.value[0]),
                0x03 => {
                    if let Some(service) = service.take()
                        && let Some(supported) = dataset.capabilities.commands.get(&service)
                    {
                        entries.push(TlvField::new(0x02, [service]));
                        let bitmap = field
                            .value
                            .iter()
                            .map(|&command| u8::from(supported.contains(&command)))
                            .collect::<Vec<_>>();
                        entries.push(TlvField::new(0x04, bitmap));
                    }
                }
                _ => {}
            }
        }
    }

    Some(Message::new(
        0x01,
        0x03,
        Tlv::encode(&[container(0x81, &entries)]),
    ))
}

/// `01/37`: the expanded-capability bitfield, bit *n* = `bytes[n / 8] & (1 << (n % 8))`.
fn expanded_capabilities(dataset: &SimDataset) -> Message {
    let highest = dataset
        .capabilities
        .expanded
        .iter()
        .copied()
        .max()
        .unwrap_or(0);
    let mut bitmap = vec![0_u8; usize::from(highest) / 8 + 1];
    for &bit in &dataset.capabilities.expanded {
        bitmap[usize::from(bit) / 8] |= 1 << (bit % 8);
    }
    Message::new(0x01, 0x37, Tlv::encode(&[TlvField::new(0x01, bitmap)]))
}
