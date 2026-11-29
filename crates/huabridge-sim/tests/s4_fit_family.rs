#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! The experimental Fit family models over the in-process transport.
//!
//! The Fit 3, Fit 4 Pro and Fit 5/5 Pro profiles only extend the shared Fit family behaviour
//! and change the advertised name prefix; no override changes the transaction envelope, the
//! authentication path or the capability set. These tests prove the simulator plays exactly the
//! Fit 4 protocol for each variant and differs only in identity, screen and generated values.

#[path = "s3_client.rs"]
mod client;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;
use huabridge_sim::SimModel;
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SimTransport, SimWatchHandle};
use huabridge_sim::{PeerState, Scenario};

use client::Client;

/// The four experimental variants, in table order.
const FAMILY: [SimModel; 4] = [
    SimModel::WatchFit3,
    SimModel::WatchFit4Pro,
    SimModel::WatchFit5,
    SimModel::WatchFit5Pro,
];

/// Starts one model and completes the classic reconnect handshake it accepts.
async fn reconnected(model: SimModel) -> (Client<SimTransport>, SimWatchHandle) {
    let config = SimConfig::for_scenario(Scenario::Default).with_model(model);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client
        .reconnect_classic(&token)
        .await
        .expect("classic reconnect handshake");
    (client, handle)
}

fn reply_model(reply: &Message) -> Option<String> {
    Tlv::parse(&reply.payload)
        .ok()?
        .first(0x0a)
        .map(|value| String::from_utf8_lossy(value).trim().to_owned())
}

fn be16(value: &[u8]) -> Option<u16> {
    Some(u16::from_be_bytes([*value.first()?, *value.get(1)?]))
}

#[tokio::test]
async fn every_fit_family_variant_plays_the_fit4_protocol_and_its_own_identity() {
    for model in FAMILY {
        let (mut client, watch) = reconnected(model).await;
        assert_eq!(watch.model(), model);
        assert_eq!(watch.device_name(), model.device_name());
        assert_eq!(watch.state(), PeerState::Bound);
        assert!(
            watch.is_encrypted(),
            "{model:?} must open the transaction envelope"
        );
        assert!(!watch.sealed_on_plaintext_model());
        assert!(watch.violations().is_empty(), "{:?}", watch.violations());

        // `01/07` is sealed exactly as on the Fit 4, and reports this variant's fake identity.
        let replies = client
            .encrypted(0x01, 0x07, Vec::new())
            .await
            .expect("sealed product information");
        let reply = replies
            .iter()
            .find(|message| message.service == 0x01 && message.command == 0x07)
            .expect("01/07 reply");
        assert_eq!(reply_model(reply).as_deref(), Some(model.product_model()));

        // The account submission is followed by the Fit 4's two pushes.
        let _account = client
            .encrypted(0x1a, 0x05, Vec::new())
            .await
            .expect("sealed account submission");
        assert!(watch.account_submitted());
        assert_eq!(watch.account_pushes_sent(), 2, "{model:?}");
        assert!(watch.violations().is_empty());
    }
}

#[tokio::test]
async fn every_fit_family_variant_reports_its_published_screen_in_the_watchface_parameters() {
    for model in FAMILY {
        let (mut client, watch) = reconnected(model).await;
        let replies = client
            .encrypted(0x27, 0x01, Vec::new())
            .await
            .expect("sealed watchface parameters");
        let reply = replies
            .iter()
            .find(|message| message.service == 0x27 && message.command == 0x01)
            .expect("27/01 reply");
        let tlv = Tlv::parse(&reply.payload).expect("watchface parameters TLV");
        assert_eq!(tlv.first(0x02).and_then(be16), Some(408), "{model:?} width");
        assert_eq!(
            tlv.first(0x03).and_then(be16),
            Some(480),
            "{model:?} height"
        );
        assert!(watch.violations().is_empty());
    }
}

#[tokio::test]
async fn a_fit_family_variant_keeps_the_fit4_capability_map() {
    for model in FAMILY {
        let (mut client, watch) = reconnected(model).await;
        let reply = client
            .encrypted(
                0x01,
                0x02,
                Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                    0x01,
                    huabridge_sim::dataset::KNOWN_SERVICES.to_vec(),
                )]),
            )
            .await
            .expect("supported services")
            .into_iter()
            .find(|message| message.service == 0x01 && message.command == 0x02)
            .expect("01/02 reply");
        let flags = Tlv::parse(&reply.payload)
            .expect("services TLV")
            .first(0x02)
            .expect("service flags")
            .to_vec();
        for (index, service) in huabridge_sim::dataset::KNOWN_SERVICES.iter().enumerate() {
            let expected = huabridge_sim::dataset::OBSERVED_SERVICES.contains(service);
            assert_eq!(
                flags.get(index) != Some(&0),
                expected,
                "{model:?} service 0x{service:02x}"
            );
        }
        assert!(watch.violations().is_empty());
    }
}

#[test]
fn every_fit_family_variant_has_a_distinct_name_and_product_model() {
    let mut names: Vec<&str> = FAMILY.iter().map(|model| model.device_name()).collect();
    let mut models: Vec<&str> = FAMILY.iter().map(|model| model.product_model()).collect();
    names.sort_unstable();
    names.dedup();
    models.sort_unstable();
    models.dedup();
    assert_eq!(names.len(), FAMILY.len());
    assert_eq!(models.len(), FAMILY.len());
    for model in FAMILY {
        assert!(
            model
                .device_name()
                .to_lowercase()
                .contains("huawei watch fit"),
            "{model:?}: {}",
            model.device_name()
        );
        assert!(model.device_name().contains("-XX"));
        assert!(model.product_model().ends_with(" SIM"));
    }
}
