#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Lane DC: the virtual watch's repeated `37/01` DataSync config request.
//!
//! The Fit 4 sends the same 214-byte `37/01` config request three times during a long session and
//! ends the connection when no copy is answered (`docs/data/fit4-observed.md` quirk 13). These
//! tests use the raw-frame client from `s3_client.rs` and a synthetic request: the live body was
//! never captured, so only its size class, the `83`/`84` config item and the retry shape are
//! modelled.

#[path = "s3_client.rs"]
mod client;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_sim::Scenario;
use huabridge_sim::dataset::KNOWN_SERVICES;
use huabridge_sim::engine::{DataSyncConfigModel, SimConfig, Violation};
use huabridge_sim::transport::{SimTransport, SimWatchHandle};

use client::Client;

/// Starts a watch whose three copies go out after one, two and three served commands, and which
/// closes the link one served command after the third unanswered copy.
async fn watch() -> (Client<SimTransport>, SimWatchHandle, Vec<Message>) {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_datasync_config(DataSyncConfigModel::at([1, 2, 3], 1));
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");
    // Copies the watch already injected in a handshake reply batch.
    let extras = client.take_extras();
    (client, handle, extras)
}

/// One `01/02` supported-services query, the command that advances the connection clock here.
fn services_query() -> Vec<u8> {
    Tlv::encode(&[TlvField::new(0x01, KNOWN_SERVICES.to_vec())])
}

/// The `37/01` messages in a batch.
fn copies(batch: &[Message]) -> Vec<Message> {
    batch
        .iter()
        .filter(|message| message.service == 0x37 && message.command == 0x01)
        .cloned()
        .collect()
}

/// Serves `01/02` queries until `wanted` config copies were seen, returning them.
async fn collect_copies(
    client: &mut Client<SimTransport>,
    pending: &mut Vec<Message>,
    wanted: usize,
) -> Vec<Message> {
    let mut found = copies(&std::mem::take(pending));
    while found.len() < wanted {
        let batch = client
            .encrypted(0x01, 0x02, services_query())
            .await
            .expect("services reply");
        found.extend(copies(&batch));
    }
    found
}

/// The `37/01` answer a host sends: swapped packages and the success code, no config items.
fn answer(message: &Message) -> Vec<u8> {
    let request = Tlv::parse(&message.payload).expect("request TLV");
    Tlv::encode(&[
        TlvField::new(0x01, request.first(0x02).expect("destination").to_vec()),
        TlvField::new(0x02, request.first(0x01).expect("source").to_vec()),
        TlvField::new(0x7f, 100_000_u32.to_be_bytes().to_vec()),
    ])
}

#[tokio::test]
async fn the_virtual_watch_sends_three_214_byte_copies_then_cuts() {
    let (mut client, handle, mut pending) = watch().await;

    let sent = collect_copies(&mut client, &mut pending, 3).await;
    assert_eq!(sent.len(), 3);
    for request in &sent {
        assert_eq!(
            request.payload.len(),
            214,
            "the request models the live request's size class"
        );
        let tlv = Tlv::parse(&request.payload).expect("config TLV");
        assert_eq!(tlv.first(0x01), Some(b"hw.example.datasync".as_slice()));
        assert_eq!(tlv.first(0x02), Some(b"hw.example.watch".as_slice()));
        let list = Tlv::parse(tlv.first(0x83).expect("config list")).expect("list TLV");
        let item = Tlv::parse(list.first(0x84).expect("config item")).expect("item TLV");
        assert_eq!(
            item.first(0x05).and_then(|value| {
                let bytes: [u8; 4] = value.try_into().ok()?;
                Some(i32::from_be_bytes(bytes))
            }),
            Some(900_000_001)
        );
        assert_eq!(item.first(0x06), Some([0x02].as_slice()));
        assert_eq!(item.first(0x07).map(<[u8]>::len), Some(157));
    }
    assert_eq!(
        sent[0].payload, sent[1].payload,
        "the retries are identical"
    );
    assert_eq!(sent[1].payload, sent[2].payload);

    // The next served command finds the third copy unanswered: the watch closes the link.
    let _ = client.encrypted(0x01, 0x02, services_query()).await;
    assert!(
        handle.is_closed(),
        "an unanswered request ends the connection (served={})",
        handle.commands_served()
    );
    assert!(handle.is_closed());
    assert!(
        handle.datasync_answers().is_empty(),
        "the host never answered"
    );
}

#[tokio::test]
async fn answering_the_first_copy_stops_the_retries() {
    let (mut client, handle, mut pending) = watch().await;

    let first = collect_copies(&mut client, &mut pending, 1).await;
    assert_eq!(first.len(), 1);
    client
        .encrypted_send(0x37, 0x01, answer(&first[0]))
        .await
        .expect("send the config answer");

    // Three more served commands: no repeat, and the connection stays open. The first batch also
    // proves the watch processed the answer.
    for _ in 0..3 {
        let batch = client
            .encrypted(0x01, 0x02, services_query())
            .await
            .expect("services reply");
        assert!(copies(&batch).is_empty(), "no copy after the answer");
    }
    assert!(!handle.is_closed());
    // The watch records exactly that answer and says nothing back.
    let recorded = handle.datasync_answers();
    assert_eq!(recorded.len(), 1);
    let recorded = Tlv::parse(&recorded[0].payload).expect("recorded answer TLV");
    assert_eq!(recorded.first(0x01), Some(b"hw.example.watch".as_slice()));
    assert_eq!(
        recorded.first(0x02),
        Some(b"hw.example.datasync".as_slice())
    );
    assert_eq!(
        recorded.first(0x7f),
        Some(100_000_u32.to_be_bytes().as_slice())
    );
}

#[tokio::test]
async fn a_watch_without_the_model_sends_no_config_request() {
    // The exported default: nothing is injected, so a client that skips `37/01` is unchanged.
    let config = SimConfig::for_scenario(Scenario::Default);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");
    let mut pending = client.take_extras();

    for _ in 0..4 {
        let batch = client
            .encrypted(0x01, 0x02, services_query())
            .await
            .expect("services reply");
        pending.extend(batch);
    }
    assert!(copies(&pending).is_empty());
    assert!(!handle.is_closed());
    assert!(handle.datasync_answers().is_empty());
}

#[tokio::test]
async fn the_model_only_adds_the_reply_policy_row() {
    // A host answer to a watch that never asked is still a DataSync command, and only the model's
    // policy row accepts it; without the model the engine records a violation and closes.
    let config = SimConfig::for_scenario(Scenario::Default);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");
    client
        .encrypted_send(
            0x37,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x01, b"hw.example.watch".to_vec()),
                TlvField::new(0x02, b"hw.example.datasync".to_vec()),
                TlvField::new(0x7f, 100_000_u32.to_be_bytes().to_vec()),
            ]),
        )
        .await
        .expect("send");
    // The watch answers neither a refusal nor a config answer; one more request proves it processed
    // the write (the reply arrives, or the link is already closed).
    let _ = client.encrypted(0x01, 0x02, services_query()).await;
    assert_eq!(
        handle.violations(),
        vec![Violation::new(0x37, 0x01)],
        "without the model a 37/01 answer is outside the default policy"
    );
}
