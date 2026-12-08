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
//! says: the observed link-parameters reply (tags `01`–`05` only, so the client defaults the
//! support type to `0x00` and takes the legacy `01/13` digest), plaintext post-auth traffic, no
//! account command, no Fit 4 pushes, and the live service map (which does include music and
//! watchface management, but not the Fit-4-only `0x14`, `0x1b`, `0x30`, `0x34` or `0x35`).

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

/// Starts one model and completes the reconnect handshake it accepts: legacy for the MagicWatch 2,
/// classic HiChain for the Fit family.
async fn reconnected(
    model: SimModel,
    scenario: Scenario,
) -> (Client<SimTransport>, SimWatchHandle) {
    let config = SimConfig::for_scenario(scenario).with_model(model);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    if model == SimModel::MagicWatch2 {
        client
            .reconnect_legacy()
            .await
            .expect("legacy reconnect handshake");
    } else {
        client
            .reconnect_classic(&token)
            .await
            .expect("classic reconnect handshake");
    }
    (client, handle)
}

fn is_envelope(payload: &[u8]) -> bool {
    huabridge_proto::crypto::envelope::is_encrypted_envelope(payload)
}

#[tokio::test]
async fn magicwatch2_reconnects_legacy_with_plaintext_traffic() {
    let (mut client, watch) = reconnected(SimModel::MagicWatch2, Scenario::Default).await;

    assert_eq!(watch.model(), SimModel::MagicWatch2);
    // The digest verified; no bond was exchanged, so the watch holds no credential of its own and
    // its peer stays between the two states (`PeerState` documents `Bound` as "session key
    // available").
    assert_eq!(watch.state(), PeerState::Binding);
    assert!(
        !watch.is_encrypted(),
        "a plaintext-transaction model must not open the envelope"
    );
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

    // The watch advertises neither account command, so nothing can submit the account id.
    assert!(!watch.account_submitted());
    assert_eq!(watch.account_pushes_sent(), 0);
    assert!(!watch.sealed_on_plaintext_model());
}

#[tokio::test]
async fn magicwatch2_flags_a_sealed_request_and_closes_the_link() {
    let (mut client, watch) = reconnected(SimModel::MagicWatch2, Scenario::Default).await;
    assert!(!watch.is_encrypted());

    // The model never opens an envelope, so the test builds the marker by hand: a real client on
    // this model would have none.
    let sealed = Tlv::encode(&[
        huabridge_proto::tlv::TlvField::new(0x7c, vec![0x01]),
        huabridge_proto::tlv::TlvField::new(0x7d, vec![0x00; 12]),
        huabridge_proto::tlv::TlvField::new(0x7e, vec![0x11; 16]),
    ]);
    client
        .send_message(&Message::new(0x01, 0x02, sealed))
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
async fn magicwatch2_advertises_the_live_service_map() {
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
    let expected: std::collections::BTreeSet<u8> = [
        0x01, 0x02, 0x04, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0f, 0x16, 0x17, 0x18, 0x19, 0x1a,
        0x20, 0x25, 0x27, 0x2a, 0x2b, 0x2e, 0x32,
    ]
    .into_iter()
    .collect();
    let advertised: std::collections::BTreeSet<u8> = std::iter::once(0x01)
        .chain(
            huabridge_sim::dataset::KNOWN_SERVICES
                .iter()
                .enumerate()
                .filter(|(index, _)| flags.get(*index) == Some(&1))
                .map(|(_, service)| *service),
        )
        .collect();
    assert_eq!(
        advertised, expected,
        "the model must advertise the live MagicWatch 2 service map"
    );

    // The account service survives, but neither `1a/05` nor `1a/06` is advertised: the live watch
    // answered this way, and `pair` must skip the account command because of it.
    let reply = client
        .batch(&Message::new(
            0x01,
            0x03,
            Tlv::encode(&[huabridge_proto::tlv::TlvField::new(
                0x81,
                Tlv::encode(&[
                    huabridge_proto::tlv::TlvField::new(0x02, vec![0x1a]),
                    huabridge_proto::tlv::TlvField::new(0x03, vec![0x05, 0x06]),
                ]),
            )]),
        ))
        .await
        .expect("supported account commands")
        .into_iter()
        .find(|message| message.service == 0x01 && message.command == 0x03)
        .expect("01/03 reply");
    let tlv = Tlv::parse(&reply.payload).expect("commands TLV");
    let entries = tlv.first(0x81).expect("commands container");
    let inner = Tlv::parse(entries).expect("command entry TLV");
    assert_eq!(inner.first(0x02), Some([0x1a].as_slice()));
    assert_eq!(
        inner.first(0x04),
        Some([0x00, 0x00].as_slice()),
        "neither account command is advertised"
    );
    assert!(watch.violations().is_empty());
}
