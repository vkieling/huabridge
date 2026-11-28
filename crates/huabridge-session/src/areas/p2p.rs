//! P2P area (`34/01`): the data dictionary for skin temperature, HRV, emotion and sleep apnea.
//!
//! Port of `HuaweiP2PReader.read`
//! (`macos/Sources/HuaweiWatchData/HuaweiP2PReader.swift`); spec:
//! `service/devices/huawei/p2p/HuaweiP2PDataDictionarySyncService.java`,
//! `devices/huawei/packets/P2P.java` and `docs/data/p2p.md`.
//!
//! The sans-IO page loop lives in `huabridge_proto::codec::p2p::P2pReader`; this module only pumps it
//! over the authenticated channel: send every queued `34/01` frame, feed every `34/01` reply back,
//! and report a timeout through the reader so a missing ping fails and a missing page becomes an
//! `empty` class (Fit 4 quirk 6).
//!
//! The only writes are the `cmd 3` acknowledgements the reader queues; they are protocol replies
//! the watch requires (`docs/data/p2p.md`, "Writes made by this area").

use std::time::Duration;

use huabridge_proto::codec::p2p::{self, P2pOutput, P2pReader};

use super::AreaError;
use crate::channel::ChannelError;
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow};

/// Deadline of one P2P exchange, from the `deadline` in `HuaweiP2PReader.exchange`.
pub const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(10);

/// Messages one read may see before it stops, so a chatty peer cannot spin the loop.
const MAXIMUM_MESSAGES: usize = 4_096;

/// Reads the P2P data dictionary for the window.
///
/// Port of `HuaweiP2PReader.read(using:capabilities:options:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiP2PReader.swift`).
///
/// # Errors
///
/// [`AreaError::Unsupported`] when service `0x34` is not advertised, a channel failure, or
/// [`AreaError::P2p`] when the ping does not complete before its deadline.
pub async fn read(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    progress: &mut dyn FetchProgressSink,
) -> Result<P2pOutput, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    if !capabilities.supports_service(p2p::SERVICE) {
        return Err(AreaError::Unsupported("P2P service 0x34".to_owned()));
    }
    let expanded: Vec<u16> = capabilities
        .expanded_capability_ids
        .iter()
        .copied()
        .collect();

    progress.event(FetchEvent::Message("P2P data dictionary".to_owned()));
    let mut reader = P2pReader::new(
        window.since.timestamp_millis(),
        window.until.timestamp_millis(),
        &expanded,
    );

    let mut seen = 0_usize;
    loop {
        while let Some(payload) = reader.poll_send() {
            session
                .channel_mut()
                .send(p2p::SERVICE, p2p::TRANSPORT_COMMAND, &payload, true)
                .await?;
        }
        if reader.is_finished() {
            break;
        }
        seen += 1;
        if seen > MAXIMUM_MESSAGES {
            return Err(AreaError::Malformed(
                "the P2P exchange did not settle".to_owned(),
            ));
        }
        let message = session.channel_mut().read_message(EXCHANGE_TIMEOUT).await;
        match message {
            Ok(message)
                if message.service == p2p::SERVICE && message.command == p2p::TRANSPORT_COMMAND =>
            {
                reader.on_packet(&message.payload);
            }
            // A push from another service is not part of this exchange; the channel already
            // skipped the two always-ignorable ones, so keep waiting for the answer.
            Ok(_) => {}
            Err(ChannelError::Timeout) => reader.on_timeout()?,
            Err(error) => return Err(AreaError::Channel(error)),
        }
    }
    Ok(reader.output())
}
