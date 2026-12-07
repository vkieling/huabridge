use super::super::test_support::{CaptureTransport, flattened};
use super::*;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_transport::TransportError;
use huabridge_transport::memory::MemoryLink;

fn link_request() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04])
}

#[tokio::test]
async fn a_refused_command_never_reaches_the_transport() {
    let (transport, watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Probe);
    let error = channel
        .request(Request::new(0x01, 0x05, &[]))
        .await
        .expect_err("set-time is denied");
    assert!(matches!(
        error,
        ChannelError::Refused {
            service: 0x01,
            command: 0x05,
            ..
        }
    ));
    assert!(channel.is_closed());
    drop(watch);
}

#[tokio::test]
async fn set_time_is_denied_for_every_connecting_intent_except_pair() {
    for intent in [
        Intent::Probe,
        Intent::UploadMusic,
        Intent::MusicManage,
        Intent::WatchfaceManage,
        Intent::AlarmManage,
        Intent::Fetch(huabridge_proto::policy::Area::Device),
    ] {
        let (transport, watch) = MemoryLink::pair();
        let mut channel = Channel::new(transport, Duration::from_secs(1), intent);
        let error = channel
            .request(Request::new(0x01, 0x05, &[]))
            .await
            .expect_err("set-time stays denied outside pair");
        assert!(
            matches!(
                error,
                ChannelError::Refused {
                    service: 0x01,
                    command: 0x05,
                    ..
                }
            ),
            "intent {intent:?} allowed set-time"
        );
        drop(watch);
    }
}

/// The one approved time write: a legacy `pair` sets the clock once (`huabridge_proto::policy`).
#[tokio::test]
async fn pair_may_send_the_one_set_time() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    let payload = Tlv::encode(&[TlvField::new(
        0x01,
        1_700_000_000_u32.to_be_bytes().to_vec(),
    )]);
    let responder = async move {
        let _ = watch.read().await.expect("request");
        let reply = Message::new(
            0x01,
            0x05,
            Tlv::encode(&[TlvField::new(0x01, vec![0x65, 0x53, 0xf1, 0x00])]),
        );
        for frame in encode_frames(&reply, 244).expect("encode") {
            watch.write(&frame).await.expect("reply");
        }
    };
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x05, &payload)),
        responder
    );
    assert_eq!(
        response.expect("pair may set the time").command,
        0x05,
        "the set-time reaches the watch"
    );
}

#[tokio::test]
async fn a_repeated_request_key_is_refused_after_the_first_success() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    let payload = link_request();
    let responder = async move {
        let bytes = watch.read().await.expect("request");
        let mut decoder = FrameDecoder::new();
        let messages = decoder.push(&bytes).expect("frame");
        assert_eq!(messages[0].command, 0x01);
        let reply = Message::new(0x01, 0x01, payload.clone());
        for frame in encode_frames(&reply, 244).expect("encode") {
            watch.write(&frame).await.expect("reply");
        }
    };
    let payload = link_request();
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x01, &payload)),
        responder
    );
    let response = response.expect("first request answers");
    assert_eq!(response.command, 0x01);
    assert_eq!(
        channel
            .request(Request::new(0x01, 0x01, &link_request()))
            .await
            .map(|_| ()),
        Err(ChannelError::AmbiguousResponseCorrelation {
            service: 0x01,
            command: 0x01
        })
    );
}

#[tokio::test]
async fn an_ignorable_push_in_the_reply_batch_is_skipped() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    let responder = async move {
        let _ = watch.read().await.expect("request");
        let mut bytes = Vec::new();
        let wear = Message::new(0x01, 0x3d, vec![0x01, 0x01, 0x00]);
        let reply = Message::new(0x01, 0x01, vec![0x01, 0x01, 0x02]);
        for frame in encode_frames(&wear, 244)
            .expect("wear")
            .into_iter()
            .chain(encode_frames(&reply, 244).expect("reply"))
        {
            bytes.extend_from_slice(&frame);
        }
        watch.write(&bytes).await.expect("batch");
    };
    let payload = link_request();
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x01, &payload)),
        responder
    );
    assert_eq!(response.expect("reply").payload, vec![0x01, 0x01, 0x02]);
}

/// Before the session key exists, every asynchronous message is skipped, whatever its
/// service/command: nothing is parsed, decrypted or answered while the secret key is absent. The Fit 4 sends `37/01`/`37/02` between HiChain steps once
/// it treats this host as its phone (2026-11-23).
#[tokio::test]
async fn asynchronous_messages_before_the_session_key_are_skipped_and_counted() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    let responder = async move {
        let _ = watch.read().await.expect("request");
        let mut bytes = Vec::new();
        // A DataSync event, a DataSync config push (both sent by the Fit 4 at connect time)
        // and a message no intent lists: all are ignored while no key exists.
        for (service, command) in [(0x37, 0x02), (0x37, 0x01), (0x01, 0x77)] {
            let push = Message::new(service, command, vec![0x7c, 0x01, 0x01]);
            for frame in encode_frames(&push, 244).expect("encode push") {
                bytes.extend_from_slice(&frame);
            }
        }
        let reply = Message::new(0x01, 0x01, vec![0x01, 0x01, 0x02]);
        for frame in encode_frames(&reply, 244).expect("encode reply") {
            bytes.extend_from_slice(&frame);
        }
        watch.write(&bytes).await.expect("batch");
    };
    let payload = link_request();
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x01, &payload)),
        responder
    );
    assert_eq!(
        response.expect("the awaited reply").payload,
        vec![0x01, 0x01, 0x02]
    );
    assert_eq!(
        channel.ignored_pushes(),
        &[(0x37, 0x02), (0x37, 0x01), (0x01, 0x77)]
    );
    assert!(
        !channel.is_closed(),
        "auth-time pushes never fail the stage"
    );
}

/// The skip limit still stops a watch that floods pushes before the key exists.
#[tokio::test]
async fn the_skip_limit_applies_before_the_session_key() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    let responder = async move {
        let _ = watch.read().await.expect("request");
        // Two batches keep each read under `MAX_MESSAGES_PER_READ`, so the per-request skip
        // limit is what stops the channel.
        for _ in 0..2 {
            let mut bytes = Vec::new();
            for _ in 0..40 {
                for frame in
                    encode_frames(&Message::new(0x37, 0x02, vec![0x00]), 244).expect("encode push")
                {
                    bytes.extend_from_slice(&frame);
                }
            }
            watch.write(&bytes).await.expect("flood batch");
        }
    };
    let payload = link_request();
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x01, &payload)),
        responder
    );
    assert_eq!(
        response.map(|_| ()),
        Err(ChannelError::TooManyUnmatchedMessages)
    );
    assert_eq!(channel.ignored_pushes().len(), MAX_UNMATCHED_MESSAGES);
}

/// A frame that does not decode before the key exists is dropped, and the awaited reply still
/// arrives.
#[tokio::test]
async fn an_undecodable_frame_before_the_session_key_does_not_fail_the_stage() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    let responder = async move {
        let _ = watch.read().await.expect("request");
        // A frame with a bad CRC, then the awaited reply in the next write.
        let mut broken = link_request();
        let last = broken.len() - 1;
        broken[last] ^= 0xff;
        watch.write(&broken).await.expect("broken frame");
        let reply = Message::new(0x01, 0x01, vec![0x01, 0x01, 0x02]);
        let mut bytes = Vec::new();
        for frame in encode_frames(&reply, 244).expect("encode reply") {
            bytes.extend_from_slice(&frame);
        }
        watch.write(&bytes).await.expect("reply");
    };
    let payload = link_request();
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x01, &payload)),
        responder
    );
    assert_eq!(
        response.expect("the awaited reply").payload,
        vec![0x01, 0x01, 0x02]
    );
    assert_eq!(channel.ignored_undecodable(), 1);
    assert!(channel.ignored_pushes().is_empty());
}

/// A link whose peer accepts the write and then ends without answering.
struct EndingLink;

impl Transport for EndingLink {
    async fn write(&mut self, _bytes: &[u8]) -> Result<(), TransportError> {
        Ok(())
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        None
    }

    async fn close(&mut self) {}
}

#[tokio::test]
async fn a_link_that_ends_without_answering_is_a_timeout() {
    let mut channel = Channel::new(EndingLink, Duration::from_millis(50), Intent::Probe);
    let payload = link_request();
    assert_eq!(
        channel
            .request(Request::new(0x01, 0x01, &payload))
            .await
            .map(|_| ()),
        Err(ChannelError::Timeout)
    );
    assert!(channel.is_closed());
}

#[tokio::test]
async fn a_step_that_times_out_keeps_the_channel_open_for_the_next_command() {
    // A short diagnostic step moves on after a timeout; it must not close the link the way
    // an ordinary request does.
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_millis(50), Intent::Pair);
    let payload = link_request();
    assert_eq!(
        channel
            .try_request(Request::new(0x01, 0x02, &payload))
            .await
            .map(|_| ()),
        Err(ChannelError::Timeout)
    );
    assert!(!channel.is_closed(), "a timed-out step leaves the link up");

    // The next command still works (and a late reply to the first is skipped as a push).
    let responder = async move {
        let _ = watch.read().await.expect("second request");
        let reply = Message::new(0x01, 0x37, vec![0x01, 0x01, 0x01]);
        for frame in encode_frames(&reply, 244).expect("encode") {
            watch.write(&frame).await.expect("reply");
        }
    };
    let (response, ()) = tokio::join!(
        channel.try_request(Request::new(0x01, 0x37, &payload)),
        responder
    );
    assert_eq!(response.expect("second reply").command, 0x37);
    assert!(!channel.is_closed());
}

#[tokio::test]
async fn a_request_timeout_outlasts_the_channel_timeout() {
    // The legacy bond waits for a person to accept the on-watch prompt; a reply slower than the
    // channel timeout must still be accepted. The real wait is the behaviour under test.
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_millis(50), Intent::Pair);
    let payload = link_request();
    let responder = async move {
        let _ = watch.read().await.expect("request");
        tokio::time::sleep(Duration::from_millis(200)).await;
        let reply = Message::new(0x01, 0x0e, vec![0x01, 0x00]);
        for frame in encode_frames(&reply, 244).expect("encode") {
            watch.write(&frame).await.expect("reply");
        }
    };
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x0e, &payload).with_timeout(Duration::from_secs(5))),
        responder
    );
    assert_eq!(response.expect("the slow reply arrives").command, 0x0e);
}

#[tokio::test]
async fn a_write_to_a_closed_link_reports_the_transport_error() {
    let (transport, watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_millis(50), Intent::Probe);
    drop(watch);
    let payload = link_request();
    assert_eq!(
        channel
            .request(Request::new(0x01, 0x01, &payload))
            .await
            .map(|_| ()),
        Err(ChannelError::Transport(TransportError::Closed))
    );
}

#[tokio::test]
async fn a_response_matcher_drops_a_stale_step() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(transport, Duration::from_secs(1), Intent::Pair);
    let matcher = |message: &Message| Ok(message.payload == [0x01, 0x01, 0x02]);
    let responder = async move {
        let _ = watch.read().await.expect("request");
        let stale = Message::new(0x01, 0x28, vec![0x01, 0x01, 0x01]);
        let reply = Message::new(0x01, 0x28, vec![0x01, 0x01, 0x02]);
        for frame in encode_frames(&stale, 244)
            .expect("stale")
            .into_iter()
            .chain(encode_frames(&reply, 244).expect("reply"))
        {
            watch.write(&frame).await.expect("batch");
        }
    };
    let payload = link_request();
    let (response, ()) = tokio::join!(
        channel.request(Request::new(0x01, 0x28, &payload).with_matcher(&matcher)),
        responder
    );
    assert_eq!(
        response.expect("matched reply").payload,
        vec![0x01, 0x01, 0x02]
    );
}

#[tokio::test]
async fn read_message_drains_a_burst_one_message_at_a_time() {
    let (transport, mut watch) = MemoryLink::pair();
    let mut channel = Channel::new(
        transport,
        Duration::from_secs(1),
        Intent::Fetch(huabridge_proto::policy::Area::Files),
    );
    let responder = tokio::spawn(async move {
        let mut bytes = Vec::new();
        for command in [0x05_u8, 0x05, 0x05] {
            for frame in
                encode_frames(&Message::new(0x2c, command, vec![command]), 244).expect("encode")
            {
                bytes.extend_from_slice(&frame);
            }
        }
        watch.write(&bytes).await.expect("burst");
    });
    for _ in 0..3 {
        let message = channel
            .read_message(Duration::from_secs(1))
            .await
            .expect("burst message");
        assert_eq!(message.service, 0x2c);
        assert_eq!(message.payload, vec![0x05]);
    }
    responder.await.expect("responder");
    assert_eq!(
        channel
            .read_message(Duration::from_millis(20))
            .await
            .map(|_| ()),
        Err(ChannelError::Timeout)
    );
}

/// The batch writes exactly the bytes one `send` per message would, in one transport write.
#[tokio::test]
async fn a_batch_writes_the_same_bytes_as_sequential_sends_in_one_write() {
    let messages: Vec<(u8, u8, Vec<u8>)> = vec![
        (0x28, 0x06, vec![0x01, 0x00, 0xaa]),
        (0x28, 0x06, vec![0x01, 0x01, 0xbb, 0xcc]),
        (0x28, 0x06, vec![0x01, 0x02]),
    ];

    let sequential = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut channel = Channel::new(
        CaptureTransport::new(sequential.clone()),
        Duration::from_secs(1),
        Intent::UploadMusic,
    );
    for (service, command, payload) in &messages {
        channel
            .send(*service, *command, payload)
            .await
            .expect("send");
    }
    let sequential_writes = sequential.lock().expect("capture lock").clone();

    let batched = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut channel = Channel::new(
        CaptureTransport::new(batched.clone()),
        Duration::from_secs(1),
        Intent::UploadMusic,
    );
    let view: Vec<(u8, u8, &[u8])> = messages
        .iter()
        .map(|(service, command, payload)| (*service, *command, payload.as_slice()))
        .collect();
    channel.send_batch(&view).await.expect("batch");
    let batched_writes = batched.lock().expect("capture lock").clone();

    assert_eq!(sequential_writes.len(), 3, "one write per command");
    assert_eq!(batched_writes.len(), 1, "one write for the whole batch");
    assert_eq!(
        flattened(&sequential_writes),
        flattened(&batched_writes),
        "the link sees the same frames in the same order"
    );
}

/// Every message is policy-checked before the first byte: a refused tail writes nothing.
#[tokio::test]
async fn a_refused_message_in_a_batch_writes_nothing() {
    let writes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut channel = Channel::new(
        CaptureTransport::new(writes.clone()),
        Duration::from_secs(1),
        Intent::UploadMusic,
    );
    let payload = [0x01_u8, 0x00];
    let error = channel
        .send_batch(&[(0x28, 0x06, &payload), (0x01, 0x05, &[])])
        .await
        .expect_err("set-time is denied");
    assert!(matches!(
        error,
        ChannelError::Refused {
            service: 0x01,
            command: 0x05,
            ..
        }
    ));
    assert!(
        writes.lock().expect("capture lock").is_empty(),
        "no prefix of a refused batch reaches the link"
    );
    assert!(channel.is_closed());
}

/// A failed batch write closes the channel, so the next send cannot continue it.
#[tokio::test]
async fn a_failed_batch_closes_the_channel() {
    let writes = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut channel = Channel::new(
        CaptureTransport::failing(writes.clone(), 0),
        Duration::from_secs(1),
        Intent::UploadMusic,
    );
    let error = channel
        .send_batch(&[(0x28, 0x06, &[0x01, 0x00])])
        .await
        .expect_err("the write failed");
    assert!(matches!(error, ChannelError::Transport(_)));
    assert!(channel.is_closed());
    let later = channel.send(0x28, 0x06, &[0x01, 0x01]).await;
    assert!(matches!(later, Err(ChannelError::Closed)));
    assert_eq!(writes.lock().expect("capture lock").len(), 1);
}

#[test]
fn tlv_link_request_shape_is_unchanged() {
    assert_eq!(
        link_request(),
        vec![0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00]
    );
    let message = Message::new(0x01, 0x01, link_request());
    assert_eq!(
        Tlv::parse(&message.payload).expect("tlv").fields()[0],
        TlvField::new(0x01, Vec::new())
    );
}
