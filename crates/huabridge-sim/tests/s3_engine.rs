#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Lane S3: the engine over the in-process transport.
//!
//! Every test starts [`huabridge_sim::transport::SimTransport`] (the real engine and shutdown path)
//! and drives it with the raw-frame client in `s3_client.rs`. The handshake is the Fit 4 sequence
//! from `docs/fit4-connection-flow.md`; the expected replies are the S2 responders' output.

#[path = "s3_client.rs"]
mod client;

use std::time::Duration;

use huabridge_proto::message::Message;
use huabridge_proto::policy::{Area, Intent};
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_sim::dataset::{KNOWN_SERVICES, TRU_SLEEP_DICT_ID};
use huabridge_sim::engine::{
    DEFAULT_PIN, MainDeviceModel, MusicMetadataTiming, MusicStoredName, SimConfig, UploadPushPoint,
    Violation,
};
use huabridge_sim::scenario::UNKNOWN_MODEL_DEVICE_NAME;
use huabridge_sim::transport::{
    SIM_ADDRESS, SIM_RFCOMM_CHANNEL, SimDiscovery, SimTransport, SimWatchHandle,
};
use huabridge_sim::{PeerState, Scenario};
use huabridge_transport::{DeviceKind, Discovery, Transport};

use client::{Client, int};

/// Starts a watch and completes the reconnect handshake it accepts.
async fn reconnected(scenario: Scenario) -> (Client<SimTransport>, SimWatchHandle) {
    let config = SimConfig::for_scenario(scenario);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");
    (client, handle)
}

fn parse(reply: &Message) -> Tlv {
    Tlv::parse(&reply.payload).expect("reply payload is TLV")
}

fn services_flags(reply: &Message) -> Vec<u8> {
    parse(reply).first(0x02).expect("service flags").to_vec()
}

fn commands_bitmap(reply: &Message, service: u8) -> Option<Vec<u8>> {
    let outer = parse(reply);
    for entry in outer.all(0x81) {
        let entry = Tlv::parse(entry).expect("command entry");
        let mut current = None;
        for field in entry.fields() {
            match field.tag {
                0x02 if field.value.len() == 1 => current = Some(field.value[0]),
                0x04 if current == Some(service) => return Some(field.value.to_vec()),
                _ => {}
            }
        }
    }
    None
}

fn expanded_bits(reply: &Message) -> Vec<u16> {
    let bitmap = parse(reply).first(0x01).expect("expanded bitmap").to_vec();
    let mut bits = Vec::new();
    for (byte_index, byte) in bitmap.iter().enumerate() {
        for bit in 0..8 {
            if byte & (1 << bit) != 0 {
                bits.push(u16::try_from(byte_index * 8 + bit).expect("bit index"));
            }
        }
    }
    bits
}

#[tokio::test]
async fn default_reconnect_sets_the_session_key_and_serves_capabilities() {
    let (mut client, handle) = reconnected(Scenario::Default).await;

    assert_eq!(handle.state(), PeerState::Bound);
    assert_eq!(
        handle.session_key_len(),
        Some(32),
        "classic HiChain uses the 32-byte op-2 return key"
    );
    assert!(client.has_session());

    // The op-2 result frame arrives with the WearStatus push in the same batch.
    let extras = client.take_extras();
    assert!(
        extras
            .iter()
            .any(|message| message.service == 0x01 && message.command == 0x3d),
        "WearStatus push missing from the op-2 batch: {extras:?}"
    );

    let reply = client
        .encrypted(
            0x01,
            0x02,
            Tlv::encode(&[TlvField::new(0x01, KNOWN_SERVICES.to_vec())]),
        )
        .await
        .expect("supported services");
    assert_eq!(reply.len(), 1);
    let flags = services_flags(&reply[0]);
    assert_eq!(flags.len(), KNOWN_SERVICES.len());
    let supported = |service: u8| {
        let index = KNOWN_SERVICES
            .iter()
            .position(|known| *known == service)
            .expect("known service");
        flags[index] == 1
    };
    assert!(supported(0x07), "activity service");
    assert!(supported(0x17), "workouts service");
    assert!(supported(0x34), "p2p service");
    assert!(
        !supported(0x03),
        "the observed Fit 4 has no contacts service"
    );

    let reply = client
        .encrypted(
            0x01,
            0x03,
            Tlv::encode(&[
                TlvField::new(
                    0x81,
                    Tlv::encode(&[
                        TlvField::new(0x02, vec![0x01]),
                        TlvField::new(
                            0x03,
                            huabridge_sim::dataset::known_commands(0x01)
                                .expect("service 01 commands")
                                .to_vec(),
                        ),
                    ]),
                ),
                TlvField::new(
                    0x81,
                    Tlv::encode(&[
                        TlvField::new(0x02, vec![0x1a]),
                        TlvField::new(0x03, vec![0x01, 0x05, 0x06]),
                    ]),
                ),
            ]),
        )
        .await
        .expect("supported commands");
    assert_eq!(reply.len(), 1);
    let account = commands_bitmap(&reply[0], 0x1a).expect("account bitmap");
    assert_eq!(account, vec![0, 1, 1], "account admits only 05 and 06");

    let reply = client
        .encrypted(0x01, 0x37, Tlv::encode_empty_tags(&[0x01]))
        .await
        .expect("expanded capabilities");
    let bits = expanded_bits(&reply[0]);
    for bit in [107, 143, 199, 206, 235] {
        assert!(bits.contains(&bit), "expanded bit {bit} missing: {bits:?}");
    }
    for bit in [29, 106] {
        assert!(!bits.contains(&bit), "expanded bit {bit} must be absent");
    }

    // The account reply and the two documented pushes share one batch.
    let replies = client
        .encrypted(
            0x1a,
            0x05,
            Tlv::encode(&[TlvField::new(0x01, b"12345678901234567890".to_vec())]),
        )
        .await
        .expect("account submission");
    let pairs: Vec<(u8, u8)> = replies
        .iter()
        .map(|message| (message.service, message.command))
        .collect();
    assert_eq!(pairs, vec![(0x1a, 0x05), (0x37, 0x04), (0x0f, 0x04)]);

    assert!(handle.violations().is_empty(), "{:?}", handle.violations());
    assert!(!handle.is_closed());
}

/// The main-device model: bits 109/182, the two commands answered and recorded, and the policy row
/// only when the model is armed.
#[tokio::test]
async fn the_main_device_model_gates_the_two_declarations() {
    let config = SimConfig::for_scenario(Scenario::Default).with_main_device(MainDeviceModel::FIT4);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");

    let reply = client
        .encrypted(0x01, 0x37, Tlv::encode_empty_tags(&[0x01]))
        .await
        .expect("expanded capabilities");
    let bits = expanded_bits(&reply[0]);
    assert!(
        bits.contains(&109) && bits.contains(&182),
        "the model advertises both gates: {bits:?}"
    );

    let declared = Tlv::encode(&[
        TlvField::new(0x01, vec![1]),
        TlvField::new(0x02, b"SIM WATCH FIT 4".to_vec()),
        TlvField::new(0x03, vec![0]),
    ]);
    let reply = client
        .encrypted(
            0x01,
            0x3f,
            Tlv::encode(&[TlvField::new(
                0x01,
                vec![0xfd, 0xf7, 0x33, 0xfa, 0x29, 0x37],
            )]),
        )
        .await
        .expect("reverse capabilities");
    assert_eq!(parse(&reply[0]).first(0x7f).map(int), Some(100_000));

    let reply = client
        .encrypted(0x01, 0x3e, declared)
        .await
        .expect("set-up device status");
    assert_eq!(parse(&reply[0]).first(0x7f).map(int), Some(100_000));
    let declaration = handle
        .main_device_declaration()
        .expect("the declaration is recorded");
    assert_eq!(declaration.relationship, 1);
    assert_eq!(declaration.name, "SIM WATCH FIT 4");
    assert!(
        handle.served_commands().contains(&(0x01, 0x3f)),
        "{:?}",
        handle.served_commands()
    );
    assert!(handle.violations().is_empty(), "{:?}", handle.violations());

    // A watch without the model refuses both commands as policy violations.
    let config = SimConfig::for_scenario(Scenario::Default);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");
    let reply = client
        .encrypted(0x01, 0x37, Tlv::encode_empty_tags(&[0x01]))
        .await
        .expect("expanded capabilities");
    let bits = expanded_bits(&reply[0]);
    assert!(
        !bits.contains(&109) && !bits.contains(&182),
        "the default watch does not advertise the gates: {bits:?}"
    );
    assert!(
        client
            .encrypted(0x01, 0x3f, Tlv::encode_empty_tags(&[0x01]))
            .await
            .is_err(),
        "01/3f is refused without the model"
    );
    assert_eq!(handle.violations(), [Violation::new(0x01, 0x3f)]);
}

/// After `01/3e` the model asks for phone information and ends the connection if the host never
/// answers it, which is what the live watch did to a host it had accepted as its phone.
#[tokio::test]
async fn an_unanswered_phone_info_request_ends_the_connection() {
    let config = SimConfig::for_scenario(Scenario::Default).with_main_device(MainDeviceModel::FIT4);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");

    let declared = Tlv::encode(&[
        TlvField::new(0x01, vec![1]),
        TlvField::new(0x02, b"SIM WATCH FIT 4".to_vec()),
        TlvField::new(0x03, vec![0]),
    ]);
    let replies = client
        .encrypted(0x01, 0x3e, declared)
        .await
        .expect("declaration");
    let pairs: Vec<(u8, u8)> = replies
        .iter()
        .map(|message| (message.service, message.command))
        .collect();
    assert_eq!(
        pairs,
        vec![(0x01, 0x3e), (0x37, 0x01), (0x01, 0x10), (0x37, 0x02)],
        "the declaration's reply, the doc'd push, the request and the event"
    );
    let request = replies
        .iter()
        .find(|message| (message.service, message.command) == (0x01, 0x10))
        .expect("the phone-info request");
    let tags: Vec<u8> = Tlv::parse(&request.payload)
        .expect("request TLV")
        .fields()
        .iter()
        .map(|field| field.tag)
        .collect();
    assert_eq!(tags, huabridge_sim::engine::PHONE_INFO_TAGS.to_vec());

    // The command already in flight is tolerated; the next host message must be the answer.
    client
        .encrypted(0x01, 0x07, Tlv::encode_empty_tags(&[0x01]))
        .await
        .expect("first message after the declaration");
    assert!(handle.phone_info_answer().is_none());
    assert!(
        client
            .encrypted(0x01, 0x08, Tlv::encode_empty_tags(&[0x01]))
            .await
            .is_err(),
        "the watch ends the connection when the answer never comes"
    );
    assert!(handle.is_closed());
    assert!(handle.phone_info_answer().is_none());
    assert!(handle.violations().is_empty(), "{:?}", handle.violations());
}

/// An ack-only `01/10` asks for nothing: the host may stay silent and the session continues.
#[tokio::test]
async fn an_ack_only_phone_info_does_not_end_the_connection() {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_main_device(MainDeviceModel::FIT4.with_phone_info_ack());
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");
    let declared = Tlv::encode(&[
        TlvField::new(0x01, vec![1]),
        TlvField::new(0x02, b"SIM WATCH FIT 4".to_vec()),
        TlvField::new(0x03, vec![0]),
    ]);
    let replies = client
        .encrypted(0x01, 0x3e, declared)
        .await
        .expect("declaration");
    assert!(
        replies
            .iter()
            .any(|message| (message.service, message.command) == (0x01, 0x10))
    );
    for command in [0x07_u8, 0x08] {
        client
            .encrypted(0x01, command, Tlv::encode_empty_tags(&[0x01]))
            .await
            .expect("the session continues without an answer");
    }
    assert!(!handle.is_closed());
    assert!(handle.phone_info_answer().is_none());
}

#[tokio::test]
async fn first_bind_decrypts_the_pin_and_binds() {
    let config = SimConfig::for_scenario(Scenario::FirstBind);
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);

    let pin = client.first_bind().await.expect("first bind");
    assert_eq!(pin, DEFAULT_PIN, "the client read the PIN off the watch");
    assert_eq!(handle.state(), PeerState::Bound);
    assert_eq!(handle.session_key_len(), Some(32));
    assert!(client.has_session());

    let extras = client.take_extras();
    assert!(
        extras
            .iter()
            .any(|message| message.service == 0x01 && message.command == 0x3d),
        "WearStatus push missing from the op-2 batch"
    );
    assert!(handle.violations().is_empty());
}

#[tokio::test]
async fn resume_bind_uses_the_pending_token() {
    let config = SimConfig::for_scenario(Scenario::ResumeBind);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);

    client.resume(&token).await.expect("resume bind");
    assert_eq!(handle.state(), PeerState::Bound);
    assert_eq!(handle.session_key_len(), Some(32));
    assert!(handle.violations().is_empty());
}

#[tokio::test]
async fn bad_proof_stops_before_a_session_key_exists() {
    let config = SimConfig::for_scenario(Scenario::BadProof);
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);

    let error = client
        .first_bind()
        .await
        .expect_err("the peer proof is bad");
    assert!(
        error.contains("proof"),
        "expected a proof failure, got {error}"
    );
    assert_eq!(handle.session_key_len(), None);
    assert_ne!(handle.state(), PeerState::Bound);
    assert!(handle.violations().is_empty());
}

#[tokio::test]
async fn phone_busy_closes_without_answering_link_parameters() {
    let config = SimConfig::for_scenario(Scenario::PhoneBusy);
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);

    let error = client
        .batch(&Message::new(
            0x01,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        ))
        .await
        .expect_err("the busy watch answers nothing");
    assert!(error.contains("closed"), "unexpected error: {error}");
    assert!(handle.is_closed());
    assert_eq!(handle.session_key_len(), None, "nothing authenticated");
    assert_eq!(handle.commands_served(), 0);
    assert!(handle.violations().is_empty());
}

#[tokio::test]
async fn a_forbidden_command_is_refused_and_the_link_closes() {
    let (mut client, handle) = reconnected(Scenario::Default).await;

    let error = client
        .plain(0x01, 0x05, Tlv::encode(&[TlvField::new(0x01, vec![0x00])]))
        .await
        .expect_err("set time must be refused");
    assert!(error.contains("closed"), "unexpected error: {error}");
    assert_eq!(handle.violations(), vec![Violation::new(0x01, 0x05)]);
    assert!(handle.is_closed());
}

#[tokio::test]
async fn a_narrow_intent_refuses_another_area() {
    let config =
        SimConfig::for_scenario(Scenario::Default).with_intent(Intent::Fetch(Area::Capabilities));
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect");

    // Capabilities are allowed under this intent.
    let reply = client
        .encrypted(
            0x01,
            0x02,
            Tlv::encode(&[TlvField::new(0x01, KNOWN_SERVICES.to_vec())]),
        )
        .await
        .expect("capabilities are part of every fetch");
    assert_eq!(reply.len(), 1);

    // Activity is another area; the policy refuses it and the link closes.
    let error = client
        .encrypted(0x07, 0x03, Tlv::encode_empty_tags(&[0x01]))
        .await
        .expect_err("activity must be refused");
    assert!(error.contains("closed"), "unexpected error: {error}");
    assert_eq!(handle.violations(), vec![Violation::new(0x07, 0x03)]);
}

#[tokio::test]
async fn slow_link_chunks_every_write() {
    let config = SimConfig::for_scenario(Scenario::SlowLink);
    let (transport, _handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);

    client
        .send_message(&Message::new(
            0x01,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
        ))
        .await
        .expect("write link parameters");
    let chunk = client
        .link_mut()
        .read()
        .await
        .expect("the watch answers before the delay");
    assert!(!chunk.is_empty());
    assert!(
        chunk.len() <= huabridge_sim::scenario::SLOW_LINK_CHUNK,
        "slow-link chunk has {} bytes",
        chunk.len()
    );
}

#[tokio::test]
async fn slow_link_handshake_reassembles_fragmented_replies() {
    let config = SimConfig::for_scenario(Scenario::SlowLink);
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);

    client
        .reconnect(&token)
        .await
        .expect("reconnect over a slow link");
    assert_eq!(handle.state(), PeerState::Bound);
    assert_eq!(handle.session_key_len(), Some(32));
    assert!(handle.violations().is_empty());
}

#[tokio::test]
async fn drop_mid_file_closes_after_half_of_the_first_file() {
    let (mut client, handle) = reconnected(Scenario::DropMidFile).await;

    let since = 1_700_000_000_u32;
    let init = Tlv::encode(&[
        TlvField::new(0x01, b"sequence_data".to_vec()),
        TlvField::new(0x02, vec![0x16]),
        TlvField::new(0x05, since.to_be_bytes()),
        TlvField::new(0x06, since.saturating_add(3_600).to_be_bytes()),
        TlvField::new(0x0c, TRU_SLEEP_DICT_ID.to_be_bytes()),
    ]);
    let replies = client.encrypted(0x2c, 0x01, init).await.expect("file init");
    let reply = Tlv::parse(&replies[0].payload).expect("init reply");
    let file_id = u8::try_from(int(reply.first(0x03).expect("file id"))).expect("one-byte id");
    let size = int(reply.first(0x04).expect("file size"));
    assert!(size > 64, "the dictionary file is larger than one push");

    let info = client
        .encrypted(
            0x2c,
            0x03,
            Tlv::encode(&[TlvField::new(0x01, vec![file_id])]),
        )
        .await
        .expect("file info");
    assert_eq!(
        int(Tlv::parse(&info[0].payload)
            .expect("info")
            .first(0x04)
            .expect("max block")),
        1022
    );

    let block = Tlv::encode(&[
        TlvField::new(0x01, vec![file_id]),
        TlvField::new(0x02, 0_u32.to_be_bytes()),
        TlvField::new(0x03, size.to_be_bytes()),
        TlvField::new(0x04, TRU_SLEEP_DICT_ID.to_be_bytes()),
    ]);
    let pushes = client
        .encrypted(0x2c, 0x04, block)
        .await
        .expect("first block");
    let delivered: usize = pushes
        .iter()
        .filter(|message| message.service == 0x2c && message.command == 0x05)
        .map(|message| message.payload.len().saturating_sub(6))
        .sum();
    let size = usize::try_from(size).expect("file size");
    assert!(delivered > 0);
    assert!(
        delivered >= size / 2 && delivered < size,
        "delivered {delivered} of {size} bytes, expected about half"
    );

    // The watch vanished: the next read sees the closed link.
    assert!(client.link_mut().read().await.is_none());
    assert!(handle.is_closed());
    assert!(handle.violations().is_empty());
}

/// Runs the first four upload steps and returns each reply batch.
async fn upload_batches(config: SimConfig) -> Vec<Vec<Message>> {
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");

    // `28/02`: a 200-byte track, so the first `28/06` never completes the transfer.
    let info = Tlv::encode(&[
        TlvField::new(0x01, b"glass_harbour.mp3".to_vec()),
        TlvField::new(0x02, 200_u32.to_be_bytes()),
        TlvField::new(0x03, vec![0x02]),
    ]);
    let mut batches = vec![client.encrypted(0x28, 0x02, info).await.expect("file info")];

    // `28/03`: the file id the watch assigned and a 32-byte hash.
    let hash = Tlv::encode(&[
        TlvField::new(0x01, vec![1]),
        TlvField::new(0x03, vec![0x33; 32]),
    ]);
    batches.push(client.encrypted(0x28, 0x03, hash).await.expect("file hash"));

    // `28/04`: the consult acknowledgement.
    let ack = Tlv::encode(&[
        TlvField::new(0x7f, 0x0001_86a0_u32.to_be_bytes()),
        TlvField::new(0x01, vec![1]),
    ]);
    batches.push(
        client
            .encrypted(0x28, 0x04, ack)
            .await
            .expect("consult ack"),
    );

    // `28/06`: four raw bytes at offset zero: id, index, offset, data.
    let chunk = vec![1, 0, 0, 0, 0, 0, b'a', b'b', b'c', b'd'];
    batches.push(client.encrypted(0x28, 0x06, chunk).await.expect("chunk"));

    assert!(handle.violations().is_empty(), "{:?}", handle.violations());
    batches
}

fn pairs(batch: &[Message]) -> Vec<(u8, u8)> {
    batch
        .iter()
        .map(|message| (message.service, message.command))
        .collect()
}

#[tokio::test]
async fn upload_push_fault_injects_37_01_at_every_documented_point() {
    // While the host waits for the `28/02` reply.
    let batches = upload_batches(
        SimConfig::for_scenario(Scenario::Default)
            .with_upload_pushes(UploadPushPoint::BeforeFileInfoAck),
    )
    .await;
    assert_eq!(
        pairs(&batches[0]),
        vec![(0x37, 0x01), (0x28, 0x02), (0x28, 0x03)]
    );
    assert_eq!(batches[0][0].payload, vec![0x01, 0x00], "dummy push body");

    // After the file info, in the same batch as the `28/03` request.
    let batches = upload_batches(
        SimConfig::for_scenario(Scenario::Default)
            .with_upload_pushes(UploadPushPoint::AfterFileInfo),
    )
    .await;
    assert_eq!(
        pairs(&batches[0]),
        vec![(0x28, 0x02), (0x28, 0x03), (0x37, 0x01)]
    );

    // Immediately before `25/09`, with the metadata asked for before the consult.
    let batches = upload_batches(
        SimConfig::for_scenario(Scenario::Default)
            .with_music_metadata_timing(MusicMetadataTiming::BeforeCompletion)
            .with_upload_pushes(UploadPushPoint::BeforeMetadata),
    )
    .await;
    assert_eq!(
        pairs(&batches[1]),
        vec![(0x37, 0x01), (0x25, 0x09), (0x28, 0x04)]
    );

    // Between two chunks; the consult acknowledgement itself stays clean.
    let batches = upload_batches(
        SimConfig::for_scenario(Scenario::Default)
            .with_upload_pushes(UploadPushPoint::BetweenChunks),
    )
    .await;
    assert_eq!(pairs(&batches[2]), vec![(0x28, 0x05)]);
    assert_eq!(pairs(&batches[3]), vec![(0x37, 0x01), (0x28, 0x05)]);

    // The count is honoured, which is what the client's skip-limit test relies on.
    let batches = upload_batches(
        SimConfig::for_scenario(Scenario::Default)
            .with_upload_push_flood(UploadPushPoint::BetweenChunks, 3),
    )
    .await;
    assert_eq!(
        pairs(&batches[3]),
        vec![(0x37, 0x01), (0x37, 0x01), (0x37, 0x01), (0x28, 0x05)]
    );

    // Without the option nothing is injected.
    for batch in upload_batches(SimConfig::for_scenario(Scenario::Default)).await {
        assert!(
            !pairs(&batch).contains(&(0x37, 0x01)),
            "unexpected push without the option: {:?}",
            pairs(&batch)
        );
    }
}

/// Drives one complete upload to its `28/07` ack and returns the ack's reply batch.
///
/// The track is four bytes (`abcd`), so one `28/06` completes it and the hash check passes.
/// `expect_reply` is false for a watch that never asks for metadata: its completion ack is answered
/// with nothing at all, and waiting for a batch would block.
async fn upload_to_completion(
    config: SimConfig,
    expect_reply: bool,
) -> (Client<SimTransport>, SimWatchHandle, Vec<Message>) {
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");

    let content = b"abcd";
    let info = Tlv::encode(&[
        TlvField::new(0x01, b"glass_harbour.mp3".to_vec()),
        TlvField::new(
            0x02,
            u32::try_from(content.len()).unwrap().to_be_bytes().to_vec(),
        ),
        TlvField::new(0x03, vec![0x02]),
    ]);
    client.encrypted(0x28, 0x02, info).await.expect("file info");

    let hash = Tlv::encode(&[
        TlvField::new(0x01, vec![1]),
        TlvField::new(
            0x03,
            huabridge_proto::crypto::primitives::sha256(content).to_vec(),
        ),
    ]);
    client.encrypted(0x28, 0x03, hash).await.expect("file hash");

    let ack = Tlv::encode(&[
        TlvField::new(0x7f, 0x0001_86a0_u32.to_be_bytes().to_vec()),
        TlvField::new(0x01, vec![1]),
    ]);
    client
        .encrypted(0x28, 0x04, ack)
        .await
        .expect("consult ack");

    let mut chunk = vec![1, 0, 0, 0, 0, 0];
    chunk.extend_from_slice(content);
    let completion = client.encrypted(0x28, 0x06, chunk).await.expect("chunk");
    assert_eq!(
        pairs(&completion),
        vec![(0x28, 0x07)],
        "the file is complete"
    );

    let batches = if expect_reply {
        client
            .encrypted(0x28, 0x07, Tlv::encode(&[]))
            .await
            .expect("completion ack")
    } else {
        client
            .encrypted_send(0x28, 0x07, Tlv::encode(&[]))
            .await
            .expect("completion ack");
        Vec::new()
    };
    (client, handle, batches)
}

/// A read that forces the engine to have processed every earlier write.
///
/// A message the watch answers with nothing (`25/09`) is written without a reply, so the state it
/// changes is only visible once the engine task has served it; the `25/04` music parameters read is
/// the cheap round trip that establishes that order.
async fn settle(client: &mut Client<SimTransport>) {
    let reply = client
        .encrypted(0x25, 0x04, Vec::new())
        .await
        .expect("music parameters");
    assert_eq!(pairs(&reply), vec![(0x25, 0x04)]);
}

#[tokio::test]
async fn the_metadata_request_follows_the_28_07_ack_with_the_watchs_own_name() {
    // The 2026-11-23 live order: the watch stored the file under a UUID name and asked for the
    // title and artist only after the transfer completed.
    let (mut client, handle, batches) =
        upload_to_completion(SimConfig::for_scenario(Scenario::Default), true).await;
    assert_eq!(pairs(&batches), vec![(0x25, 0x09)]);
    let request = parse(&batches[0]);
    assert_eq!(
        request.first(0x02),
        Some(huabridge_sim::areas::other::UPLOAD_STORED_NAME.as_bytes())
    );
    assert_eq!(
        request.first(0x01),
        Some(
            huabridge_sim::areas::other::UPLOAD_SONG_INDEX
                .to_be_bytes()
                .as_slice()
        )
    );

    let answer = Tlv::encode(&[
        TlvField::new(
            0x01,
            huabridge_sim::areas::other::UPLOAD_SONG_INDEX
                .to_be_bytes()
                .to_vec(),
        ),
        TlvField::new(0x03, b"Glass Harbour".to_vec()),
        TlvField::new(0x04, b"Neon Ferry".to_vec()),
    ]);
    // The watch answers a metadata request with nothing at all.
    client
        .encrypted_send(0x25, 0x09, answer)
        .await
        .expect("metadata answer");

    settle(&mut client).await;
    let uploaded = handle.uploaded_music().expect("the watch stored the track");
    assert_eq!(uploaded.file_name, "glass_harbour.mp3");
    assert_eq!(
        uploaded.stored_name,
        huabridge_sim::areas::other::UPLOAD_STORED_NAME
    );
    assert_eq!(uploaded.title, "Glass Harbour");
    assert_eq!(uploaded.artist, "Neon Ferry");
    assert_eq!(
        uploaded.song_index,
        Some(huabridge_sim::areas::other::UPLOAD_SONG_INDEX)
    );
    assert_eq!(uploaded.bytes, b"abcd");
    assert!(handle.violations().is_empty());
}

#[tokio::test]
async fn a_watch_that_never_asks_for_metadata_keeps_its_own_defaults() {
    let (mut client, handle, batches) = upload_to_completion(
        SimConfig::for_scenario(Scenario::Default)
            .with_music_metadata_timing(MusicMetadataTiming::Never)
            .with_music_stored_name(MusicStoredName::Announced),
        false,
    )
    .await;
    assert!(
        batches.is_empty(),
        "no metadata request after the completion"
    );

    settle(&mut client).await;
    let uploaded = handle.uploaded_music().expect("the watch stored the track");
    assert_eq!(uploaded.file_name, "glass_harbour.mp3");
    assert_eq!(uploaded.stored_name, "glass_harbour.mp3");
    assert_eq!(
        uploaded.title, "glass_harbour",
        "the watch defaults the title to the stored name without its extension"
    );
    assert_eq!(
        uploaded.artist,
        huabridge_sim::areas::other::UPLOAD_UNKNOWN_ARTIST
    );
    assert_eq!(uploaded.song_index, None);

    // Answering out of order changes nothing: the upload is already recorded.
    let stray = Tlv::encode(&[
        TlvField::new(0x01, 1_u16.to_be_bytes().to_vec()),
        TlvField::new(0x03, b"Stray".to_vec()),
        TlvField::new(0x04, b"Stray".to_vec()),
    ]);
    client
        .encrypted_send(0x25, 0x09, stray)
        .await
        .expect("stray metadata");
    settle(&mut client).await;
    assert_eq!(
        handle.uploaded_music().expect("stored track").title,
        "glass_harbour"
    );
}

#[tokio::test]
async fn unknown_model_reports_another_name_and_fewer_capabilities() {
    let (mut client, handle) = reconnected(Scenario::UnknownModel).await;
    assert_eq!(handle.device_name(), UNKNOWN_MODEL_DEVICE_NAME);

    let product = client
        .encrypted(
            0x01,
            0x07,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x07, 0x09, 0x0a, 0x11, 0x0f, 0x14, 0x27]),
        )
        .await
        .expect("product information");
    let product = parse(&product[0]);
    assert_eq!(
        product.first(0x11).expect("device name"),
        UNKNOWN_MODEL_DEVICE_NAME.as_bytes()
    );
    assert_eq!(
        product.first(0x0a).expect("product model"),
        huabridge_sim::scenario::UNKNOWN_MODEL_PRODUCT.as_bytes()
    );

    let reply = client
        .encrypted(
            0x01,
            0x02,
            Tlv::encode(&[TlvField::new(0x01, KNOWN_SERVICES.to_vec())]),
        )
        .await
        .expect("supported services");
    let flags = services_flags(&reply[0]);
    let supported = |service: u8| {
        let index = KNOWN_SERVICES
            .iter()
            .position(|known| *known == service)
            .expect("known service");
        flags[index] == 1
    };
    assert!(supported(0x07));
    assert!(!supported(0x17), "unknown model drops workouts");
    assert!(!supported(0x25), "unknown model drops music");
    assert!(handle.violations().is_empty());
}

#[tokio::test]
async fn discovery_lists_one_synthetic_fit4() {
    let discovery = SimDiscovery::new();
    let devices = discovery.paired_devices().await.expect("paired devices");
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].address, SIM_ADDRESS);
    assert_eq!(devices[0].name.as_deref(), Some("HUAWEI WATCH FIT 4"));
    assert_eq!(devices[0].kind, DeviceKind::Classic);

    let scanned = discovery.scan(Duration::from_secs(1)).await.expect("scan");
    assert_eq!(scanned, devices);

    let services = discovery.services(SIM_ADDRESS).await.expect("services");
    assert_eq!(services.len(), 1);
    assert_eq!(services[0].rfcomm_channel, Some(SIM_RFCOMM_CHANNEL));

    assert!(
        discovery
            .services("00:11:22:33:44:55")
            .await
            .expect("unknown address")
            .is_empty()
    );

    let unknown = SimDiscovery::for_scenario(Scenario::UnknownModel);
    let devices = unknown.paired_devices().await.expect("paired devices");
    assert_eq!(devices[0].name.as_deref(), Some(UNKNOWN_MODEL_DEVICE_NAME));
}
