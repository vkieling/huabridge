//! Named scenarios and their scripted deviations.
//!
//! A scenario changes the watch's behaviour without changing any request/response shape, so the
//! client code under test follows the same path whether the virtual watch is healthy or faulty.
//! The names come from the plan's simulator lane; the faults mirror the synthetic peers plus the
//! live quirks in `docs/fit4-connection-flow.md`.
//!
//! Link-level faults live here rather than in the engine so the in-process transport and
//! `huabridge-sim-helper` apply the same chunking and delay.

use std::time::Duration;

use huabridge_transport::memory::MemoryLinkConfig;

use crate::Scenario;
use crate::auth::LinkParametersReply;
use crate::dataset::SimDataset;

/// Every scenario, in the order the plan lists them.
pub const ALL: [Scenario; 18] = [
    Scenario::Default,
    Scenario::FirstBind,
    Scenario::ResumeBind,
    Scenario::ForgottenStep1,
    Scenario::BadProof,
    Scenario::PhoneBusy,
    Scenario::DropMidFile,
    Scenario::SlowLink,
    Scenario::UnknownModel,
    Scenario::HiChainLite,
    Scenario::DropAfterLinkParameters,
    Scenario::DropMidHandshake,
    Scenario::DropAfterFirstRead,
    Scenario::TruncatedReply,
    Scenario::DuplicatedReply,
    Scenario::PushesBeforeReply,
    Scenario::PushesNextBatch,
    Scenario::SessionCut,
];

/// Address every synthetic scenario reports. Obviously fake (privacy rules).
pub const SIM_ADDRESS: &str = "AA:BB:CC:DD:EE:FF";
/// Name a healthy virtual watch advertises, matching a Fit 4.
pub const FIT4_DEVICE_NAME: &str = "HUAWEI WATCH FIT 4";
/// Name the `unknown-model` scenario advertises: matching no device profile.
pub const UNKNOWN_MODEL_DEVICE_NAME: &str = "SIM Unknown Watch";
/// Product model the `unknown-model` scenario reports through `01/07`.
pub const UNKNOWN_MODEL_PRODUCT: &str = "SIM-UNKNOWN-1";

/// Chunk size the slow-link scenario uses for every write.
pub const SLOW_LINK_CHUNK: usize = 64;
/// Delay between two slow-link chunks.
pub const SLOW_LINK_DELAY: Duration = Duration::from_millis(10);

/// Services the `unknown-model` scenario stops advertising.
pub const UNKNOWN_MODEL_MISSING_SERVICES: [u8; 2] = [0x17, 0x25];
/// Expanded-capability bits the `unknown-model` scenario stops setting.
pub const UNKNOWN_MODEL_MISSING_BITS: [u16; 3] = [107, 206, 235];

impl Scenario {
    /// CLI and `--scenario` spelling.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::FirstBind => "first-bind",
            Self::ResumeBind => "resume-bind",
            Self::ForgottenStep1 => "forgotten-step1",
            Self::BadProof => "bad-proof",
            Self::PhoneBusy => "phone-busy",
            Self::DropMidFile => "drop-mid-file",
            Self::SlowLink => "slow-link",
            Self::UnknownModel => "unknown-model",
            Self::HiChainLite => "hichain-lite",
            Self::DropAfterLinkParameters => "drop-after-link-parameters",
            Self::DropMidHandshake => "drop-mid-handshake",
            Self::DropAfterFirstRead => "drop-after-first-read",
            Self::TruncatedReply => "truncated-reply",
            Self::DuplicatedReply => "duplicated-reply",
            Self::PushesBeforeReply => "pushes-before-reply",
            Self::PushesNextBatch => "pushes-next-batch",
            Self::SessionCut => "session-cut",
        }
    }

    /// Parses a `--scenario` value.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        ALL.into_iter().find(|scenario| scenario.name() == name)
    }

    /// One sentence describing the fault, for `--help` and `docs/sim.md`.
    #[must_use]
    pub fn description(self) -> &'static str {
        match self {
            Self::Default => "a bound Fit 4 that reconnects with the stored authToken",
            Self::FirstBind => "nothing stored: PIN, HiChain op 1, then op 2",
            Self::ResumeBind => "a pending authToken only: HiChain op 2, then promotion",
            Self::ForgottenStep1 => {
                "a bound watch that forgot this Mac's token and refuses the first op-2 step"
            }
            Self::BadProof => "the watch's first HiChain proof is corrupted",
            Self::PhoneBusy => "the watch never answers link parameters and closes the link",
            Self::DropMidFile => "the link vanishes after half of the first file",
            Self::SlowLink => "every write arrives in 64-byte chunks with a delay",
            Self::UnknownModel => "a different device name and fewer capabilities",
            Self::HiChainLite => {
                "a HiChain Lite watch: PIN, 01/13 challenge, bond parameters and bond"
            }
            Self::DropAfterLinkParameters => {
                "the link closes right after the link-parameters reply"
            }
            Self::DropMidHandshake => "the link closes 700 bytes into the handshake",
            Self::DropAfterFirstRead => {
                "the link closes after the first post-authentication command"
            }
            Self::TruncatedReply => "the first reply frame is cut short and the link stays open",
            Self::DuplicatedReply => "the watch repeats its first reply",
            Self::PushesBeforeReply => "an unsolicited push precedes every session reply",
            Self::PushesNextBatch => "an unsolicited push arrives with the next reply batch",
            Self::SessionCut => {
                "the account-judgment cut (about 26 s) after 12 commands unless 1a/05 arrives"
            }
        }
    }

    /// Bluetooth name advertised for this scenario.
    #[must_use]
    pub fn device_name(self) -> &'static str {
        match self {
            Self::UnknownModel => UNKNOWN_MODEL_DEVICE_NAME,
            _ => FIT4_DEVICE_NAME,
        }
    }

    /// Link shape the in-process transport and the helper apply.
    #[must_use]
    pub fn link_config(self) -> MemoryLinkConfig {
        match self {
            Self::SlowLink => MemoryLinkConfig {
                chunk_size: Some(SLOW_LINK_CHUNK),
                chunk_delay: SLOW_LINK_DELAY,
                drop_after: None,
            },
            _ => MemoryLinkConfig::default(),
        }
    }

    /// Chunk size and delay for helper `data` events; only the slow-link scenario splits them.
    #[must_use]
    pub fn helper_chunks(self) -> Option<(usize, Duration)> {
        match self {
            Self::SlowLink => Some((SLOW_LINK_CHUNK, SLOW_LINK_DELAY)),
            _ => None,
        }
    }

    /// Link-parameters reply this scenario negotiates.
    ///
    /// Only `hichain-lite` changes it: support type `0x02` makes the client send auth mode `0x02`
    /// and dispatch the HiChain Lite peer (`docs/sim.md`, "HiChain Lite"). Every other scenario
    /// keeps the model's own reply, so the Fit 4 fixtures stay unchanged.
    #[must_use]
    pub fn apply_to_link_parameters(self, reply: LinkParametersReply) -> LinkParametersReply {
        match self {
            Self::HiChainLite => LinkParametersReply {
                support_type: Some(0x02),
                ..reply
            },
            _ => reply,
        }
    }

    /// Applies the dataset deviations of this scenario.
    ///
    /// Only `unknown-model` changes the dataset: the observed Fit 4 map is ground truth for every
    /// other scenario (`docs/data/fit4-observed.md`).
    pub fn apply_to_dataset(self, dataset: &mut SimDataset) {
        if self != Self::UnknownModel {
            return;
        }
        dataset.device.device_name = UNKNOWN_MODEL_DEVICE_NAME.to_owned();
        dataset.device.product_model = UNKNOWN_MODEL_PRODUCT.to_owned();
        for service in UNKNOWN_MODEL_MISSING_SERVICES {
            dataset.capabilities.services.remove(&service);
            dataset.capabilities.commands.remove(&service);
        }
        for bit in UNKNOWN_MODEL_MISSING_BITS {
            dataset.capabilities.expanded.remove(&bit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dataset() -> SimDataset {
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("fixed clock");
        SimDataset::generate(1, now)
    }

    #[test]
    fn every_scenario_has_a_unique_round_tripping_name() {
        for scenario in ALL {
            assert_eq!(Scenario::from_name(scenario.name()), Some(scenario));
            assert!(!scenario.description().is_empty());
        }
        assert_eq!(Scenario::from_name("nope"), None);
    }

    #[test]
    fn only_the_slow_link_scenario_chunks_writes() {
        for scenario in ALL {
            let config = scenario.link_config();
            if scenario == Scenario::SlowLink {
                assert_eq!(config.chunk_size, Some(SLOW_LINK_CHUNK));
                assert_eq!(config.chunk_delay, SLOW_LINK_DELAY);
                assert_eq!(
                    scenario.helper_chunks(),
                    Some((SLOW_LINK_CHUNK, SLOW_LINK_DELAY))
                );
            } else {
                assert_eq!(config, MemoryLinkConfig::default());
                assert_eq!(scenario.helper_chunks(), None);
            }
        }
    }

    #[test]
    fn only_the_hichain_lite_scenario_changes_the_link_reply() {
        let base = LinkParametersReply::fit4();
        assert_eq!(
            Scenario::HiChainLite
                .apply_to_link_parameters(base)
                .support_type,
            Some(0x02)
        );
        for scenario in ALL {
            let reply = scenario.apply_to_link_parameters(base);
            if scenario == Scenario::HiChainLite {
                assert_eq!(reply.support_type, Some(0x02));
            } else {
                assert_eq!(reply, base, "{scenario:?} changed the link reply");
            }
        }
    }

    #[test]
    fn unknown_model_drops_workouts_music_and_three_bits() {
        let mut dataset = dataset();
        assert!(dataset.capabilities.supports_service(0x17));
        Scenario::UnknownModel.apply_to_dataset(&mut dataset);
        assert_eq!(dataset.device.device_name, UNKNOWN_MODEL_DEVICE_NAME);
        assert_eq!(dataset.device.product_model, UNKNOWN_MODEL_PRODUCT);
        for service in UNKNOWN_MODEL_MISSING_SERVICES {
            assert!(!dataset.capabilities.supports_service(service));
        }
        for bit in UNKNOWN_MODEL_MISSING_BITS {
            assert!(!dataset.capabilities.expanded.contains(&bit));
        }
        // The default map is untouched by every other scenario.
        let mut healthy = super::tests::dataset();
        Scenario::Default.apply_to_dataset(&mut healthy);
        assert!(healthy.capabilities.supports_service(0x17));
        assert_eq!(healthy.device.device_name, crate::dataset::SIM_DEVICE_NAME);
    }
}
