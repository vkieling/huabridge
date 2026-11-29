#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! The second simulator model over the in-process transport.
//!
//! These tests drive [`huabridge_sim::transport::SimTransport`] with the raw-frame client in
//! `s3_client.rs` and prove the MagicWatch 2 differs from the Fit 4 exactly where the profile
//! says: support type 1 with a classic HiChain handshake, plaintext post-auth traffic, no Fit 4
//! pushes, and a capability map without music or watchface management.

#[path = "s3_client.rs"]
mod client;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::Tlv;
use huabridge_sim::SimModel;
use huabridge_sim::areas::RESULT_NEEDS_ENCRYPTION;
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SimTransport, SimWatchHandle};
use huabridge_sim::{PeerState, Scenario};

use client::{Client, int};

/// Starts one model and completes the classic reconnect handshake it accepts.
async fn reconnected(
    model: SimModel,
    scenario: Scenario,
) -> (Client<SimTransport>, SimWatchHandle) {
    let config = SimConfig::for_scenario(scenario).with_model(model);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client
        .reconnect_classic(&token)
        .await
        .expect("classic reconnect handshake");
    (client, handle)
}

fn is_envelope(payload: &[u8]) -> bool {
    huabridge_proto::crypto::envelope::is_encrypted_envelope(payload)
}

#[tokio::test]
async fn magicwatch2_reconnects_with_support_type_one_and_plaintext_traffic() {
    let (mut client, watch) = reconnected(SimModel::MagicWatch2, Scenario::Default).await;

    assert_eq!(watch.model(), SimModel::MagicWatch2);
    assert_eq!(watch.state(), PeerState::Bound);
    assert!(
        !watch.is_encrypted(),
        "a plaintext-transaction model must not open the envelope"
    );
    // The raw test client opens a cipher at op 2 unconditionally; only the watch side matters
    // here, and it never does.
    assert!(watch.violations().is_empty());

    // `01/07` is a device read. The Fit 4 refuses it in plaintext; the MagicWatch 2 answers it.
    let reply = client
        .batch(&Message::new(0x01, 0x07, Vec::new()))
        .await
        .expect("plaintext product information")
        .into_iter()
        .find(|message| message.service == 0x01 && message.command == 0x07)
        .expect("01/07 reply");
    assert!(
        !is_envelope(&reply.payload),
        "the MagicWatch 2 replies in plaintext"
    );
    let tlv = Tlv::parse(&reply.payload).expect("product information TLV");
    assert_eq!(
        tlv.first(0x0a).map(<[u8]>::to_vec),
        Some(b"MagicWatch 2 SIM".to_vec())
    );

    // The account reply is not followed by the Fit 4's DataSync/Weather pushes.
    let _account = client
        .batch(&Message::new(0x1a, 0x05, Vec::new()))
        .await
        .expect("plaintext account submission");
    assert!(watch.account_submitted());
    assert_eq!(watch.account_pushes_sent(), 0);
    assert!(!watch.sealed_on_plaintext_model());
}

#[tokio::test]
async fn magicwatch2_flags_a_sealed_request_and_closes_the_link() {
    let (mut client, watch) = reconnected(SimModel::MagicWatch2, Scenario::Default).await;
    assert!(!watch.is_encrypted());

    client
        .encrypted_send(0x01, 0x02, Vec::new())
        .await
        .expect("send a sealed request");

    // The engine closes the link on the fault; give the transport task a chance to run, then read
    // until the link reports closed.
    for _ in 0..8 {
        if watch.is_closed() {
            break;
        }
        if client.read_batch().await.is_err() {
            break;
        }
    }
    assert!(watch.sealed_on_plaintext_model());
    assert!(watch.is_closed());
}

#[tokio::test]
async fn watch_fit_4_still_requires_the_envelope_for_device_reads() {
    let (mut client, watch) = reconnected(SimModel::WatchFit4, Scenario::Default).await;
    assert!(watch.is_encrypted());
    assert!(client.has_session());

    let reply = client
        .batch(&Message::new(0x01, 0x07, Vec::new()))
        .await
        .expect("plaintext product information")
        .into_iter()
        .find(|message| message.service == 0x01 && message.command == 0x07)
        .expect("01/07 reply");
    assert!(!is_envelope(&reply.payload));
    let tlv = Tlv::parse(&reply.payload).expect("error TLV");
    assert_eq!(tlv.first(0x7f).map(int), Some(RESULT_NEEDS_ENCRYPTION));
    assert!(!watch.sealed_on_plaintext_model());

    let replies = client
        .encrypted(0x01, 0x07, Vec::new())
        .await
        .expect("sealed product information");
    let product = replies
        .iter()
        .find(|message| message.service == 0x01 && message.command == 0x07)
        .expect("01/07 reply");
    assert_eq!(
        Tlv::parse(&product.payload)
            .expect("product information TLV")
            .first(0x0a)
            .map(<[u8]>::to_vec),
        Some(
            huabridge_sim::dataset::SIM_PRODUCT_MODEL
                .as_bytes()
                .to_vec()
        )
    );
}

#[tokio::test]
async fn magicwatch2_advertises_no_music_or_watchface_capability() {
    let (mut client, watch) = reconnected(SimModel::MagicWatch2, Scenario::Default).await;

    let reply = client
        .batch(&Message::new(
            0x01,
            0x02,
            Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                0x01,
                huabridge_sim::dataset::KNOWN_SERVICES.to_vec(),
            )]),
        ))
        .await
        .expect("supported services")
        .into_iter()
        .find(|message| message.service == 0x01 && message.command == 0x02)
        .expect("01/02 reply");
    let tlv = Tlv::parse(&reply.payload).expect("services TLV");
    let flags = tlv.first(0x02).expect("service flags");
    for (index, service) in huabridge_sim::dataset::KNOWN_SERVICES.iter().enumerate() {
        if matches!(*service, 0x0f | 0x25 | 0x27) {
            assert_eq!(flags.get(index), Some(&0), "service 0x{service:02x}");
        }
    }
    assert!(watch.violations().is_empty());
}
