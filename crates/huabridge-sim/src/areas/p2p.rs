//! P2P data-dictionary responder. Lane S2b.
//!
//! Port of `HuaweiP2PReader` (`macos/Sources/HuaweiWatchData/HuaweiP2PReader.swift`); spec:
//! `service/devices/huawei/p2p/HuaweiP2PDataDictionarySyncService.java`,
//! `devices/huawei/packets/P2P.java` and `docs/data/p2p.md`.
//!
//! Fit 4 quirk 6 (`docs/data/fit4-observed.md`): the watch answers a dictionary request with
//! `cmd 3` code `0xCF` and no data, so HRV, emotion and sleep apnea all read as `empty`. Skin
//! temperature is never requested because expanded bit 29 is not advertised (the capabilities
//! responder owns that map).

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{be_int, be32, request_tlv, session_too_long};
use crate::{Responder, SimContext};

/// Frame command: ping.
pub const COMMAND_PING: u8 = 0x01;
/// Frame command: data (the client's dictionary request also uses it).
pub const COMMAND_DATA: u8 = 0x02;
/// Frame command: acknowledgement / response.
pub const COMMAND_ACK: u8 = 0x03;
/// Frame command: get version (defined by `P2P.java`, never sent by the CLI).
pub const COMMAND_VERSION: u8 = 0x04;

/// Code the watch must return for the ping (`docs/data/p2p.md` step 1).
pub const PING_CODE: u32 = 0xca;
/// Code that acknowledges a packet (`docs/data/p2p.md` step 3).
pub const ACK_CODE: u32 = 0xcf;

/// Source package of the ping and of every acknowledgement.
pub const PING_PACKAGE: &str = "com.huawei.health";
/// Destination package of the ping.
pub const FILESYNC_PACKAGE: &str = "hw.watch.health.filesync";
/// Source package of a dictionary request.
pub const DICTIONARY_MODULE: &str = "hw.unitedevice.datadictionarysync";

/// Dictionary classes from `docs/data/p2p.md`; none has data on the observed Fit 4.
pub const DICTIONARY_CLASSES: [u32; 4] = [400_012, 500_044, 500_031, 500_002];

/// Skin-temperature class; its expanded bit (29) is not advertised, so it is never requested.
pub const SKIN_TEMPERATURE_CLASS: u32 = 400_012;
/// HRV class (bit 235).
pub const HRV_CLASS: u32 = 500_044;
/// Emotion class (bit 206).
pub const EMOTION_CLASS: u32 = 500_031;
/// Sleep-apnea class (bit 107).
pub const SLEEP_APNEA_CLASS: u32 = 500_002;

/// One decoded P2P frame header.
struct Frame<'a> {
    command: u8,
    sequence: &'a [u8],
    source: &'a [u8],
    destination: &'a [u8],
}

impl<'a> Frame<'a> {
    /// Parses the tags every frame must carry (`P2P.java`).
    fn parse(tlv: &'a Tlv) -> Option<Self> {
        Some(Self {
            command: u8::try_from(tlv.first(0x01).and_then(be_int)?).ok()?,
            sequence: tlv.first(0x02)?,
            source: tlv.first(0x03)?,
            destination: tlv.first(0x04)?,
        })
    }

    /// Builds the reply frame: command 3, the same sequence, source and destination swapped.
    fn reply(&self, code: u32) -> Message {
        Message::new(
            0x34,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x01, [COMMAND_ACK]),
                TlvField::new(0x02, self.sequence.to_vec()),
                TlvField::new(0x03, self.destination.to_vec()),
                TlvField::new(0x04, self.source.to_vec()),
                TlvField::new(0x08, be32(code)),
            ]),
        )
    }
}

/// Answers the P2P ping and acknowledges dictionary requests with no data.
#[derive(Debug, Default)]
pub struct P2pResponder;

impl P2pResponder {
    /// Creates the responder. The P2P area needs no dataset values: the watch has none to send.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Responder for P2pResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if request.service != 0x34 || request.command != 0x01 {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }
        let Some(tlv) = request_tlv(request) else {
            // A frame the watch cannot parse is dropped, exactly like a bad TLV.
            return Some(Vec::new());
        };
        let Some(frame) = Frame::parse(&tlv) else {
            return Some(Vec::new());
        };
        Some(match frame.command {
            COMMAND_PING => vec![frame.reply(PING_CODE)],
            // Every class is acknowledged; an ack without data means "nothing for this window".
            COMMAND_DATA => vec![frame.reply(ACK_CODE)],
            // The CLI never asks for the version, so there is no recorded reply to reproduce.
            _ => Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dictionary_classes_match_the_documented_map() {
        assert_eq!(SKIN_TEMPERATURE_CLASS, 400_012);
        assert_eq!(HRV_CLASS, 500_044);
        assert_eq!(EMOTION_CLASS, 500_031);
        assert_eq!(SLEEP_APNEA_CLASS, 500_002);
        assert_eq!(DICTIONARY_CLASSES.len(), 4);
    }
}
