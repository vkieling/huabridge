//! Frame encoding, CRC validation and fragment reassembly for the Huawei link.

use crate::crc::crc16;
use crate::error::ProtoError;
use crate::message::Message;

/// Frame magic byte (`0x5a`).
const MAGIC: u8 = 0x5a;

/// Largest single frame the decoder accepts.
const MAXIMUM_FRAME_LENGTH: usize = 1_048_576;

/// Largest reassembled message the decoder accepts.
const MAXIMUM_MESSAGE_LENGTH: usize = 1_048_576;

/// Marker for an unfragmented frame.
const MARKER_UNFRAGMENTED: u8 = 0x00;

/// Markers for the first, middle and last fragment of a message.
const MARKER_FIRST: u8 = 0x01;
const MARKER_MIDDLE: u8 = 0x02;
const MARKER_LAST: u8 = 0x03;

/// Largest number of fragments one message may use.
const MAXIMUM_FRAGMENTS: usize = 256;

/// Encodes one message into one or more wire frames.
///
/// Port of `HuaweiFrameEncoder.encode(serviceID:commandID:payload:sliceSize:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`); spec:
/// `devices/huawei/HuaweiPacket.java` (`serialize`).
///
/// The body (`service`, `command`, payload) becomes one frame when it fits `slice_size`;
/// otherwise it is split into fragments flagged `0x01`, `0x02`…, `0x03`.
pub fn encode(message: &Message, slice_size: u16) -> Result<Vec<Vec<u8>>, ProtoError> {
    if slice_size == 0 {
        return Err(ProtoError::Malformed(
            "slice size must be positive".to_owned(),
        ));
    }

    let mut content = Vec::with_capacity(2 + message.payload.len());
    content.push(message.service);
    content.push(message.command);
    content.extend_from_slice(&message.payload);

    let slice_size = usize::from(slice_size);
    if content.len() <= slice_size {
        return Ok(vec![frame(MARKER_UNFRAGMENTED, None, &content)?]);
    }

    let chunk_size = slice_size.min(usize::from(u16::MAX) - 2);
    let chunk_count = content.len().div_ceil(chunk_size);
    if !(2..=MAXIMUM_FRAGMENTS).contains(&chunk_count) {
        return Err(ProtoError::Unsupported(
            "message requires more than 256 fragments".to_owned(),
        ));
    }

    let mut frames = Vec::with_capacity(chunk_count);
    for index in 0..chunk_count {
        let lower = index * chunk_size;
        let upper = content.len().min(lower + chunk_size);
        let marker = if index == 0 {
            MARKER_FIRST
        } else if index == chunk_count - 1 {
            MARKER_LAST
        } else {
            MARKER_MIDDLE
        };
        let flag = (index as u16 & 0xff) as u8;
        frames.push(frame(marker, Some(flag), &content[lower..upper])?);
    }
    Ok(frames)
}

/// Builds one frame and appends its CRC16.
///
/// Port of `HuaweiFrameEncoder.frame(marker:flag:content:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
fn frame(marker: u8, flag: Option<u8>, content: &[u8]) -> Result<Vec<u8>, ProtoError> {
    let declared_length = 1 + usize::from(flag.is_some()) + content.len();
    if declared_length > usize::from(u16::MAX) {
        return Err(ProtoError::Unsupported(
            "Huawei frame exceeds its 16-bit length field".to_owned(),
        ));
    }

    let mut frame = Vec::with_capacity(declared_length + 5);
    frame.push(MAGIC);
    frame.push(((declared_length >> 8) & 0xff) as u8);
    frame.push((declared_length & 0xff) as u8);
    frame.push(marker);
    if let Some(flag) = flag {
        frame.push(flag);
    }
    frame.extend_from_slice(content);
    let crc = crc16(&frame);
    frame.push((crc >> 8) as u8);
    frame.push((crc & 0xff) as u8);
    Ok(frame)
}

/// Streaming frame decoder that reassembles fragmented messages.
///
/// Port of `HuaweiFrameDecoder` (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift'`);
/// spec: `devices/huawei/HuaweiPacket.java` (frame parsing).
#[derive(Debug, Default)]
pub struct FrameDecoder {
    input: Vec<u8>,
    fragment_payload: Option<Vec<u8>>,
    next_fragment_flag: u8,
}

impl FrameDecoder {
    /// Creates an empty decoder.
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends received bytes and returns every message that completed.
    ///
    /// Port of `HuaweiFrameDecoder.append(_:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`). Partial frames stay buffered;
    /// a malformed frame or a bad CRC drops the buffered stream and returns an error.
    pub fn push(&mut self, incoming: &[u8]) -> Result<Vec<Message>, ProtoError> {
        if self.input.len() + incoming.len() > MAXIMUM_FRAME_LENGTH * 2 {
            return Err(ProtoError::Malformed(
                "receive buffer exceeded the configured limit".to_owned(),
            ));
        }
        self.input.extend_from_slice(incoming);

        let mut messages = Vec::new();
        while self.input.len() >= 3 {
            if self.input[0] != MAGIC {
                return Err(ProtoError::Malformed(format!(
                    "unexpected magic byte 0x{:02x}",
                    self.input[0]
                )));
            }
            let declared_length = (usize::from(self.input[1]) << 8) | usize::from(self.input[2]);
            if declared_length < 2 {
                return Err(ProtoError::Malformed(
                    "declared frame length is too small".to_owned(),
                ));
            }
            if declared_length > MAXIMUM_FRAME_LENGTH {
                return Err(ProtoError::Malformed(
                    "declared frame length exceeds the configured limit".to_owned(),
                ));
            }
            let frame_length = declared_length + 5;
            if self.input.len() < frame_length {
                break;
            }
            let frame: Vec<u8> = self.input.drain(..frame_length).collect();
            messages.extend(self.decode_frame(&frame)?);
        }
        Ok(messages)
    }

    /// Decodes one complete frame, updating fragment state.
    ///
    /// Port of `HuaweiFrameDecoder.decodeFrame(_:)`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    fn decode_frame(&mut self, frame: &[u8]) -> Result<Vec<Message>, ProtoError> {
        if frame.len() < 7 {
            return Err(ProtoError::Malformed(
                "frame is shorter than the minimum Huawei message".to_owned(),
            ));
        }

        let expected_crc =
            (u16::from(frame[frame.len() - 2]) << 8) | u16::from(frame[frame.len() - 1]);
        let actual_crc = crc16(&frame[..frame.len() - 2]);
        if expected_crc != actual_crc {
            return Err(ProtoError::Checksum {
                expected: expected_crc,
                actual: actual_crc,
            });
        }

        let marker = frame[3];
        if marker == MARKER_UNFRAGMENTED {
            if frame.len() < 8 {
                return Err(ProtoError::Malformed(
                    "unfragmented frame is missing service or command IDs".to_owned(),
                ));
            }
            if self.fragment_payload.is_some() {
                return Err(ProtoError::Malformed(
                    "received an unfragmented message during fragment reassembly".to_owned(),
                ));
            }
            return Ok(vec![make_message(&frame[4..frame.len() - 2])?]);
        }

        if !matches!(marker, MARKER_FIRST | MARKER_MIDDLE | MARKER_LAST) {
            return Err(ProtoError::Unsupported(format!(
                "fragment marker 0x{marker:02x}"
            )));
        }
        if frame.len() < 7 {
            return Err(ProtoError::Malformed(
                "fragment is missing its sequence flag".to_owned(),
            ));
        }
        let flag = frame[4];
        let content = &frame[5..frame.len() - 2];

        match marker {
            MARKER_FIRST => {
                if self.fragment_payload.is_some() || flag != 0 {
                    return Err(ProtoError::Malformed(
                        "unexpected start-fragment sequence".to_owned(),
                    ));
                }
                self.fragment_payload = Some(content.to_vec());
                self.next_fragment_flag = 1;
                self.check_fragment_limit()?;
                Ok(Vec::new())
            }
            MARKER_MIDDLE | MARKER_LAST => {
                let mut payload = match self.fragment_payload.take() {
                    Some(payload) if flag == self.next_fragment_flag => payload,
                    Some(payload) => {
                        self.fragment_payload = Some(payload);
                        return Err(ProtoError::Malformed(
                            "fragment sequence is missing, duplicated, or out of order".to_owned(),
                        ));
                    }
                    None => {
                        return Err(ProtoError::Malformed(
                            "fragment sequence is missing, duplicated, or out of order".to_owned(),
                        ));
                    }
                };
                payload.extend_from_slice(content);
                self.fragment_payload = Some(payload);
                self.next_fragment_flag = self.next_fragment_flag.wrapping_add(1);
                self.check_fragment_limit()?;
                if marker == MARKER_MIDDLE {
                    return Ok(Vec::new());
                }

                let complete = self.fragment_payload.take().unwrap_or_default();
                self.next_fragment_flag = 0;
                Ok(vec![make_message(&complete)?])
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Enforces the reassembled-message size limit, dropping the partial message on failure.
    ///
    /// Port of `HuaweiFrameDecoder.checkFragmentLimit()`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
    fn check_fragment_limit(&mut self) -> Result<(), ProtoError> {
        let too_large = self
            .fragment_payload
            .as_ref()
            .is_some_and(|payload| payload.len() > MAXIMUM_MESSAGE_LENGTH);
        if too_large {
            self.fragment_payload = None;
            return Err(ProtoError::Malformed(
                "fragmented message exceeded the configured limit".to_owned(),
            ));
        }
        Ok(())
    }
}

/// Splits a frame/content body into a message.
///
/// Port of `HuaweiFrameDecoder.makeMessage(content:wireData:)`
/// (`macos/Sources/HuaweiWatchCore/HuaweiProtocol.swift`).
fn make_message(content: &[u8]) -> Result<Message, ProtoError> {
    if content.len() < 2 {
        return Err(ProtoError::Malformed(
            "message is missing its service or command ID".to_owned(),
        ));
    }
    Ok(Message::new(content[0], content[1], content[2..].to_vec()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The LinkParams request frame, byte for byte.
    ///
    /// ProtocolTests.testLinkParametersRequestMatchesGadgetbridgeFrameLayout.
    fn link_parameters_request() -> Vec<u8> {
        encode(
            &Message::new(
                0x01,
                0x01,
                crate::tlv::Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04]),
            ),
            244,
        )
        .expect("encodes")
        .into_iter()
        .next()
        .expect("one frame")
    }

    fn make_fragment(marker: u8, flag: u8, content: &[u8]) -> Vec<u8> {
        let declared_length = content.len() + 2;
        let mut frame = vec![
            MAGIC,
            ((declared_length >> 8) & 0xff) as u8,
            (declared_length & 0xff) as u8,
            marker,
            flag,
        ];
        frame.extend_from_slice(content);
        let crc = crc16(&frame);
        frame.push((crc >> 8) as u8);
        frame.push((crc & 0xff) as u8);
        frame
    }

    #[test]
    fn link_parameters_request_matches_gadgetbridge_frame_layout() {
        assert_eq!(
            link_parameters_request(),
            vec![
                0x5a, 0x00, 0x0b, 0x00, 0x01, 0x01, 0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00,
                0xf1, 0x3b,
            ]
        );
    }

    #[test]
    fn decoder_accepts_partial_reads_and_validates_crc() {
        // ProtocolTests.testDecoderAcceptsPartialReadsAndValidatesCRC.
        let request = link_parameters_request();
        let mut decoder = FrameDecoder::new();

        assert!(
            decoder
                .push(&request[..3])
                .expect("partial frame is fine")
                .is_empty()
        );
        assert!(
            decoder
                .push(&request[3..7])
                .expect("partial frame is fine")
                .is_empty()
        );
        let messages = decoder.push(&request[7..]).expect("complete frame");

        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].service, 0x01);
        assert_eq!(messages[0].command, 0x01);
        assert_eq!(
            messages[0].payload,
            vec![0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00]
        );
    }

    #[test]
    fn decoder_accepts_multiple_frames_in_one_read() {
        // ProtocolTests.testDecoderAcceptsMultipleFramesInOneRead.
        let request = link_parameters_request();
        let mut bytes = request.clone();
        bytes.extend_from_slice(&request);
        let mut decoder = FrameDecoder::new();
        assert_eq!(decoder.push(&bytes).expect("two frames").len(), 2);
    }

    #[test]
    fn decoder_rejects_bad_crc() {
        // ProtocolTests.testDecoderRejectsBadCRC.
        let mut bytes = link_parameters_request();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        let mut decoder = FrameDecoder::new();
        assert!(matches!(
            decoder.push(&bytes),
            Err(ProtoError::Checksum { .. })
        ));
    }

    #[test]
    fn decoder_reassembles_fragments_in_sequence() {
        // ProtocolTests.testDecoderReassemblesFragmentsInSequence.
        let content = [0x01, 0x01, 0xaa, 0xbb, 0xcc];
        let first = make_fragment(MARKER_FIRST, 0, &content[..3]);
        let last = make_fragment(MARKER_LAST, 1, &content[3..]);
        let mut decoder = FrameDecoder::new();

        assert!(decoder.push(&first).expect("start fragment").is_empty());
        let messages = decoder.push(&last).expect("final fragment");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0].service, 0x01);
        assert_eq!(messages[0].command, 0x01);
        assert_eq!(messages[0].payload, vec![0xaa, 0xbb, 0xcc]);
    }

    #[test]
    fn decoder_rejects_out_of_order_fragments() {
        // ProtocolTests.testDecoderRejectsOutOfOrderFragments.
        let first = make_fragment(MARKER_FIRST, 0, &[0x01, 0x01]);
        let out_of_order_final = make_fragment(MARKER_LAST, 2, &[0xaa]);
        let mut decoder = FrameDecoder::new();

        decoder.push(&first).expect("start fragment");
        assert!(decoder.push(&out_of_order_final).is_err());
    }

    #[test]
    fn decoder_rejects_a_zero_slice_size() {
        let message = Message::new(0x01, 0x01, Vec::new());
        assert!(encode(&message, 0).is_err());
    }

    #[test]
    fn encoder_splits_large_messages_into_ordered_fragments() {
        let payload = vec![0x42; 10];
        let message = Message::new(0x07, 0x0b, payload.clone());
        let frames = encode(&message, 4).expect("encodes");
        assert_eq!(frames.len(), 3);

        let mut decoder = FrameDecoder::new();
        let mut messages = Vec::new();
        for frame in frames {
            messages.extend(decoder.push(&frame).expect("fragment decodes"));
        }
        assert_eq!(messages, vec![message]);
    }

    #[test]
    fn decoder_rejects_a_non_magic_byte() {
        let mut decoder = FrameDecoder::new();
        assert!(decoder.push(&[0x00, 0x00, 0x01]).is_err());
    }
}
