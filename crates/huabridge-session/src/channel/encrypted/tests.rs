use super::super::test_support::{CaptureTransport, flattened};
use super::*;
use huabridge_proto::crypto::random::SeededRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::policy::Intent;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_transport::Transport;
use huabridge_transport::memory::MemoryLink;

/// A session with the cipher set, for the rules that only apply after the key exists.
fn encrypted_pair_channel(transport: MemoryLink) -> EncryptedChannel {
    let wire = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    EncryptedChannel::new(
        wire,
        vec![0x42_u8; 32],
        0x01,
        0x04,
        0,
        Arc::new(SeededRandom::from_u64(7)),
        Duration::from_secs(1),
    )
    .expect("encrypted channel")
}

/// A model whose coordinator returns `isTransactionCrypted() == false` sends post-auth TLVs
/// clear, even though the session key exists.
#[tokio::test]
async fn a_plaintext_transaction_model_sends_and_accepts_clear_payloads() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = encrypted_pair_channel(transport);
    channel.set_transactions_encrypted(false);
    assert!(!channel.transactions_encrypted());

    let responder = async move {
        let bytes = watch.read().await.expect("request");
        let mut decoder = FrameDecoder::new();
        let messages = decoder.push(&bytes).expect("frame");
        assert_eq!((messages[0].service, messages[0].command), (0x01, 0x01));
        assert!(
            !is_encrypted_envelope(&messages[0].payload),
            "the request must be a plaintext TLV"
        );
        assert_eq!(messages[0].payload, Tlv::encode_empty_tags(&[0x01, 0x02]));
        let reply = Message::new(0x01, 0x01, Tlv::encode_empty_tags(&[0x01, 0x02]));
        for frame in encode_frames(&reply, 244).expect("encode") {
            watch.write(&frame).await.expect("reply");
        }
    };
    let payload = Tlv::encode_empty_tags(&[0x01, 0x02]);
    let (response, ()) = tokio::join!(
        channel.request(EncryptedRequest::new(0x01, 0x01, &payload)),
        responder
    );
    let response = response.expect("plaintext reply");
    assert_eq!(response.payload, payload);
}

#[tokio::test]
async fn other_unexpected_messages_stop_the_session_after_the_key_exists() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = encrypted_pair_channel(transport);
    let responder = async move {
        let _ = watch.read().await.expect("request");
        let stray = Message::new(0x01, 0x77, Vec::new());
        for frame in encode_frames(&stray, 244).expect("encode") {
            watch.write(&frame).await.expect("stray");
        }
    };
    let (response, ()) = tokio::join!(
        channel.request(EncryptedRequest::new(0x01, 0x01, &[])),
        responder
    );
    assert_eq!(
        response,
        Err(ChannelError::UnexpectedMessage {
            service: 0x01,
            command: 0x77
        })
    );
    assert!(channel.wire().is_closed());
}

/// The bytes a watch-side DataSync config request carries.
fn config_request(source: &str, destination: &str, id: i32, action: u8, data: &[u8]) -> Vec<u8> {
    let item = Tlv::encode(&[
        TlvField::new(0x05, id.to_be_bytes().to_vec()),
        TlvField::new(0x06, vec![action]),
        TlvField::new(0x07, data.to_vec()),
    ]);
    Tlv::encode(&[
        TlvField::new(0x01, source.as_bytes().to_vec()),
        TlvField::new(0x02, destination.as_bytes().to_vec()),
        TlvField::new(0x83, Tlv::encode(&[TlvField::new(0x84, item)])),
    ])
}

/// A sealed DataSync batch and the cipher that seals it.
fn sealed_batch(key: &[u8], messages: &[Message]) -> Vec<u8> {
    let mut cipher = EnvelopeCipher::new(key.to_vec(), 0x01, 0x04, 0).expect("cipher");
    let mut bytes = Vec::new();
    for message in messages {
        let sealed = cipher
            .seal(&message.payload, &SeededRandom::from_u64(11))
            .expect("seal");
        for frame in encode_frames(&Message::new(message.service, message.command, sealed), 244)
            .expect("encode")
        {
            bytes.extend_from_slice(&frame);
        }
    }
    bytes
}

fn encrypted_device_channel(transport: MemoryLink) -> (EncryptedChannel, Vec<u8>) {
    let key = vec![0x42_u8; 32];
    let mut wire = Channel::new(
        transport,
        Duration::from_secs(1),
        Intent::Fetch(huabridge_proto::policy::Area::Device),
    );
    wire.set_ignores_unhandled_pushes(true);
    let channel = EncryptedChannel::new(
        wire,
        key.clone(),
        0x01,
        0x04,
        0,
        Arc::new(SeededRandom::from_u64(7)),
        Duration::from_secs(1),
    )
    .expect("encrypted channel");
    (channel, key)
}

#[tokio::test]
async fn an_undecryptable_datasync_push_is_skipped_after_the_key_exists() {
    let (transport, mut watch) = MemoryLink::pair();
    let (mut channel, key) = encrypted_device_channel(transport);
    let responder = async move {
        let _ = watch.read().await.expect("host request");
        // Sealed with another key, so the session cipher fails to open it.
        let foreign = {
            let mut cipher =
                EnvelopeCipher::new(vec![0x24_u8; 32], 0x01, 0x04, 0).expect("foreign cipher");
            cipher
                .seal(
                    &config_request("example.source", "example.sink", 900_000_001, 2, &[]),
                    &SeededRandom::from_u64(3),
                )
                .expect("seal foreign push")
        };
        let mut bytes = Vec::new();
        for frame in encode_frames(&Message::new(0x37, 0x01, foreign), 244).expect("encode") {
            bytes.extend_from_slice(&frame);
        }
        // The awaited reply, sealed with the session key.
        let mut cipher = EnvelopeCipher::new(key, 0x01, 0x04, 0).expect("session cipher");
        let sealed = cipher
            .seal(&[0x03, 0x01, 0xaa], &SeededRandom::from_u64(11))
            .expect("seal reply");
        for frame in encode_frames(&Message::new(0x01, 0x07, sealed), 244).expect("encode") {
            bytes.extend_from_slice(&frame);
        }
        watch.write(&bytes).await.expect("batch");
    };
    let (response, ()) = tokio::join!(
        channel.request(EncryptedRequest::new(0x01, 0x07, &[])),
        responder
    );
    assert_eq!(
        response.expect("the awaited reply").payload,
        vec![0x03, 0x01, 0xaa]
    );
    assert!(!channel.wire().is_closed(), "the push is never fatal");
    // The push was skipped, not answered: no `37/01` reply reached the watch.
    assert_eq!(channel.wire().datasync_request_copies(), Vec::<u32>::new());
}

/// A config push is decoded and counted for the trace, but the host never answers it.
#[tokio::test]
async fn a_datasync_config_request_is_traced_but_not_answered() {
    let (transport, mut watch) = MemoryLink::pair();
    let (mut channel, key) = encrypted_device_channel(transport);

    let responder = async move {
        let _request = watch.read().await.expect("host request");
        let request = Message::new(
            0x37,
            0x01,
            config_request("example.source", "example.sink", 900_000_001, 2, &[]),
        );
        let reply = Message::new(0x01, 0x07, vec![0x03, 0x01, 0xaa]);
        watch
            .write(&sealed_batch(&key, &[request, reply]))
            .await
            .expect("batch");
        assert!(
            tokio::time::timeout(Duration::from_millis(50), watch.read())
                .await
                .is_err(),
            "the host must not answer 37/01"
        );
    };
    let (response, ()) = tokio::join!(
        channel.request(EncryptedRequest::new(0x01, 0x07, &[])),
        responder
    );
    assert_eq!(
        response.expect("the awaited reply").payload,
        vec![0x03, 0x01, 0xaa]
    );
    // Decoding and counting still happen: the trace is read-only.
    assert_eq!(channel.wire().datasync_request_copies(), vec![1]);
}

/// The encrypted batch seals each payload independently, with the same wire bytes and order.
#[tokio::test]
async fn an_encrypted_batch_matches_sequential_encrypted_sends() {
    let messages: Vec<(u8, u8, Vec<u8>)> = vec![
        (0x28, 0x06, vec![0x01, 0x00, 0x11, 0x12]),
        (0x28, 0x06, vec![0x01, 0x01, 0x21]),
        (0x28, 0x06, vec![0x01, 0x02, 0x31, 0x32, 0x33]),
    ];

    let sequential = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let wire = Channel::new(
        CaptureTransport::new(sequential.clone()),
        Duration::from_secs(1),
        Intent::UploadMusic,
    );
    let mut channel = EncryptedChannel::new(
        wire,
        vec![0x42_u8; 32],
        0x01,
        0x04,
        0,
        Arc::new(SeededRandom::from_u64(7)),
        Duration::from_secs(1),
    )
    .expect("encrypted channel");
    for (service, command, payload) in &messages {
        channel
            .send(*service, *command, payload, true)
            .await
            .expect("send");
    }
    let sequential_writes = sequential.lock().expect("capture lock").clone();

    let batched = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let wire = Channel::new(
        CaptureTransport::new(batched.clone()),
        Duration::from_secs(1),
        Intent::UploadMusic,
    );
    let mut channel = EncryptedChannel::new(
        wire,
        vec![0x42_u8; 32],
        0x01,
        0x04,
        0,
        Arc::new(SeededRandom::from_u64(7)),
        Duration::from_secs(1),
    )
    .expect("encrypted channel");
    let view: Vec<(u8, u8, &[u8])> = messages
        .iter()
        .map(|(service, command, payload)| (*service, *command, payload.as_slice()))
        .collect();
    channel.send_batch(&view, true).await.expect("batch");
    let batched_writes = batched.lock().expect("capture lock").clone();

    assert_eq!(sequential_writes.len(), 3);
    assert_eq!(batched_writes.len(), 1);
    assert_eq!(
        flattened(&sequential_writes),
        flattened(&batched_writes),
        "seal counter, frames and order are unchanged"
    );
}

/// A refused tail is caught before sealing, so the envelope counter does not move.
#[tokio::test]
async fn a_refused_encrypted_batch_seals_nothing_and_keeps_the_counter() {
    let writes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let wire = Channel::new(
        CaptureTransport::new(writes.clone()),
        Duration::from_secs(1),
        Intent::UploadMusic,
    );
    let mut channel = EncryptedChannel::new(
        wire,
        vec![0x42_u8; 32],
        0x01,
        0x04,
        0,
        Arc::new(SeededRandom::from_u64(7)),
        Duration::from_secs(1),
    )
    .expect("encrypted channel");
    let before = channel.counter();
    let payload = [0x01_u8, 0x00, 0xaa];
    let error = channel
        .send_batch(&[(0x28, 0x06, &payload), (0x01, 0x05, &[])], true)
        .await
        .expect_err("set-time is denied");
    assert!(matches!(error, ChannelError::Refused { .. }));
    assert_eq!(channel.counter(), before, "nothing was sealed");
    assert!(writes.lock().expect("capture lock").is_empty());
    assert!(channel.wire().is_closed());
}
