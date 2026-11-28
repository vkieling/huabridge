//! Music upload codec: `28/02`–`28/08` and the `25/09` metadata exchange.
//!
//! Spec: `app/src/main/java/nodomain/freeyourgadget/gadgetbridge/` in a Gadgetbridge checkout,
//! `service/devices/huawei/requests/{SendFileUploadInfo,SendFileUploadHash,SendFileUploadAck,`
//! `SendFileUploadChunk,SendFileUploadComplete,SendUploadMusicFileInfoResponse}.java`,
//! `service/devices/huawei/{HuaweiSupportProvider,AsynchronousResponse}.java` and
//! `devices/huawei/packets/{FileUpload,MusicControl}.java`. The sequence and every tag are written
//! out in `docs/data/music-upload.md`.
//!
//! The module is sans-IO. It builds the TLV messages, splits a byte range into the raw chunk
//! payloads `28/06` carries, and parses the watch's requests and replies. The channel owns the
//! transaction envelope (and the inner envelope of `28/06`, which Gadgetbridge applies separately).

use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

/// Service id of the file-upload family (`FileUpload.id`).
pub const SERVICE_UPLOAD: u8 = 0x28;

/// Service id of the music family (`MusicControl.id`).
pub const SERVICE_MUSIC: u8 = 0x25;

/// `28/02`: file info.
pub const COMMAND_FILE_INFO: u8 = 0x02;
/// `28/03`: file hash, and the watch's file-id request.
pub const COMMAND_FILE_HASH: u8 = 0x03;
/// `28/04`: upload consult and the host's acknowledgement.
pub const COMMAND_CONSULT: u8 = 0x04;
/// `28/05`: the watch's next-chunk request.
pub const COMMAND_NEXT_CHUNK: u8 = 0x05;
/// `28/06`: one chunk of file bytes.
pub const COMMAND_CHUNK: u8 = 0x06;
/// `28/07`: completion.
pub const COMMAND_RESULT: u8 = 0x07;
/// `28/08`: the watch's error report.
pub const COMMAND_DEVICE_ERROR: u8 = 0x08;
/// `25/09`: upload track metadata.
pub const COMMAND_MUSIC_FILE_INFO: u8 = 0x09;

/// `FileUpload.Filetype.music`.
pub const FILETYPE_MUSIC: u8 = 0x02;

/// `0x7f` code that means OK (`HuaweiPacket` success value).
pub const SUCCESS: u32 = 0x0001_86a0;

/// `28/06` sub-header length: file id, packet index, and the 32-bit upload offset.
pub const CHUNK_HEADER_LEN: usize = 6;

/// What can go wrong while encoding or parsing an upload.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MusicUploadError {
    /// The reply is not the expected TLV shape.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// The reply is not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
}

impl MusicUploadError {
    /// Stable fixture kind, matching the other codecs.
    #[must_use]
    pub fn kind(&self) -> String {
        match self {
            Self::Malformed(_) | Self::Protocol(_) => "malformed".to_owned(),
        }
    }
}

/// `28/02`: announce one file before the transfer starts.
///
/// Port of `FileUpload.FileInfoSend.Request`, as built by `SendFileUploadInfo.createRequest`
/// (`service/devices/huawei/requests/SendFileUploadInfo.java`). Music sends only tags `01`, `02`
/// and `03`; the `08`–`0c` package/fingerprint fields are watchface and app only.
#[must_use]
pub fn file_info_request(file_name: &str, file_size: u32, file_type: u8) -> Message {
    Message::new(
        SERVICE_UPLOAD,
        COMMAND_FILE_INFO,
        Tlv::encode(&[
            TlvField::new(0x01, file_name.as_bytes().to_vec()),
            TlvField::new(0x02, file_size.to_be_bytes().to_vec()),
            TlvField::new(0x03, vec![file_type]),
        ]),
    )
}

/// `28/03`: the SHA-256 of the file, after the watch has assigned a file id.
///
/// Port of `FileUpload.FileHashSend.Request` and `SendFileUploadHash.createRequest`.
#[must_use]
pub fn file_hash_request(file_id: u8, sha256: &[u8; 32]) -> Message {
    Message::new(
        SERVICE_UPLOAD,
        COMMAND_FILE_HASH,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x03, sha256.to_vec()),
        ]),
    )
}

/// `28/04`: acknowledge the watch's upload parameters.
///
/// Port of `FileUpload.FileUploadConsultAck.Request` and `SendFileUploadAck.createRequest`.
/// Gadgetbridge passes the watch's `no_encrypt` flag and the file id (its constructor parameter
/// is named `fileType` but the call site passes the id); tag `09` is added only when the watch
/// asked for an unencrypted payload.
#[must_use]
pub fn consult_ack_request(file_id: u8, no_encrypt: bool) -> Message {
    let mut fields = vec![
        TlvField::new(0x7f, SUCCESS.to_be_bytes().to_vec()),
        TlvField::new(0x01, vec![file_id]),
    ];
    if no_encrypt {
        fields.push(TlvField::new(0x09, vec![0x01]));
    }
    Message::new(SERVICE_UPLOAD, COMMAND_CONSULT, Tlv::encode(&fields))
}

/// `28/06`: one raw chunk payload, without the transaction envelope.
///
/// Port of `HuaweiPacket.serializeFileChunk` (`devices/huawei/HuaweiPacket.java`): a one-byte file
/// id, a one-byte packet index, the 32-bit big-endian absolute offset, then the bytes. This is not
/// TLV; `SendFileUploadChunk` hands the array to `serializeFileChunk`, which seals it as a raw
/// envelope when the consult's `no_encrypt` is zero.
#[must_use]
pub fn chunk_payload(file_id: u8, packet_index: u8, offset: u32, data: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(CHUNK_HEADER_LEN + data.len());
    payload.push(file_id);
    payload.push(packet_index);
    payload.extend_from_slice(&offset.to_be_bytes());
    payload.extend_from_slice(data);
    payload
}

/// Splits one watch-requested range into `28/06` payloads of at most `unit_size` bytes.
///
/// Port of the packet loop in `HuaweiPacket.serializeFileChunk`: `unit_size` comes from the
/// consult's tag `05`, the packet index starts at zero for every watch request, and the offset is
/// absolute. A zero `unit_size` would loop forever in Java; this port rejects it.
///
/// # Errors
///
/// [`MusicUploadError::Malformed`] when `unit_size` is zero or the range does not fit in `u32`.
pub fn chunk_payloads(
    file_id: u8,
    upload_position: u32,
    unit_size: u32,
    data: &[u8],
) -> Result<Vec<Vec<u8>>, MusicUploadError> {
    if unit_size == 0 {
        return Err(MusicUploadError::Malformed(
            "the watch's upload unit size is zero".to_owned(),
        ));
    }
    let mut payloads = Vec::new();
    let mut cursor = 0_usize;
    let mut index = 0_u8;
    while cursor < data.len() {
        let end = (cursor + unit_size as usize).min(data.len());
        let offset = u32::try_from(upload_position as usize + cursor).map_err(|_| {
            MusicUploadError::Malformed("the upload offset does not fit in 32 bits".to_owned())
        })?;
        payloads.push(chunk_payload(file_id, index, offset, &data[cursor..end]));
        cursor = end;
        index = index.wrapping_add(1);
    }
    Ok(payloads)
}

/// `28/07`: acknowledge the watch's completion request.
///
/// Port of `FileUpload.FileUploadResult.Request` and `SendFileUploadComplete.createRequest`.
#[must_use]
pub fn result_ack_request(file_id: u8) -> Message {
    Message::new(
        SERVICE_UPLOAD,
        COMMAND_RESULT,
        Tlv::encode(&[
            TlvField::new(0x7f, SUCCESS.to_be_bytes().to_vec()),
            TlvField::new(0x01, vec![file_id]),
        ]),
    )
}

/// `25/09`: title and artist for the track the watch is uploading.
///
/// Port of `MusicControl.UploadMusicFileInfo.UploadMusicFileInfoResponse`, sent by
/// `HuaweiMusicManager.uploadMusicInfo` (`service/devices/huawei/HuaweiMusicManager.java`). The
/// watch supplies the song index; the host adds tag `03` (title) and `04` (artist).
#[must_use]
pub fn music_metadata_response(song_index: u16, title: &str, artist: &str) -> Message {
    Message::new(
        SERVICE_MUSIC,
        COMMAND_MUSIC_FILE_INFO,
        Tlv::encode(&[
            TlvField::new(0x01, song_index.to_be_bytes().to_vec()),
            TlvField::new(0x03, title.as_bytes().to_vec()),
            TlvField::new(0x04, artist.as_bytes().to_vec()),
        ]),
    )
}

/// The `0x7f` result code of a `28/02`, `28/04` or `28/07` message.
///
/// Port of `FileInfoSend.Response.parseTlv`
/// (`devices/huawei/packets/FileUpload.java`) and the success test in
/// `AsynchronousResponse.handleFileUpload`.
///
/// # Errors
///
/// [`MusicUploadError`] when the payload is not TLV or has no valid `0x7f` integer.
pub fn parse_result(payload: &[u8]) -> Result<u32, MusicUploadError> {
    let tlv = Tlv::parse(payload)?;
    tlv.first(0x7f)
        .and_then(value_u32)
        .ok_or_else(|| MusicUploadError::Malformed("missing 0x7f result".to_owned()))
}

/// The file id in the watch's `28/03` request.
///
/// Port of `FileUpload.FileHashSend.Response.parseTlv`.
///
/// # Errors
///
/// [`MusicUploadError`] when the payload is not TLV or has no one-byte `01` tag.
pub fn parse_file_id(payload: &[u8]) -> Result<u8, MusicUploadError> {
    let tlv = Tlv::parse(payload)?;
    tlv.first(0x01)
        .and_then(|value| value.first().copied())
        .ok_or_else(|| MusicUploadError::Malformed("missing file id".to_owned()))
}

/// Parameters the watch sends in `28/04`.
///
/// Port of `FileUpload.FileUploadConsultAck.Response.parseTlv`
/// (`devices/huawei/packets/FileUpload.java`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UploadParams {
    /// Tag `01`: file id.
    pub file_id: u8,
    /// Tag `02`: protocol version string.
    pub protocol_version: String,
    /// Tag `03`: application wait time.
    pub app_wait_time: u32,
    /// Tag `04`: bitmap enable.
    pub bitmap_enable: u32,
    /// Tag `05`: size of one `28/06` sub-packet.
    pub unit_size: u32,
    /// Tag `06`: maximum apply data size.
    pub max_apply_data_size: u32,
    /// Tag `07`: interval.
    pub interval: u32,
    /// Tag `08`: bytes the watch already has.
    pub received_file_size: u32,
    /// Tag `09`: when set to one, `28/06` payloads stay unencrypted. Optional on older watches.
    pub no_encrypt: bool,
}

/// Parses the watch's `28/04` consult.
///
/// # Errors
///
/// [`MusicUploadError`] when the payload is not TLV.
pub fn parse_upload_params(payload: &[u8]) -> Result<UploadParams, MusicUploadError> {
    let tlv = Tlv::parse(payload)?;
    Ok(UploadParams {
        file_id: tlv
            .first(0x01)
            .and_then(|value| value.first().copied())
            .unwrap_or(0),
        protocol_version: tlv
            .first(0x02)
            .and_then(|value| std::str::from_utf8(value).ok())
            .unwrap_or_default()
            .to_owned(),
        app_wait_time: tlv.first(0x03).and_then(value_u32).unwrap_or(0),
        bitmap_enable: tlv.first(0x04).and_then(value_u32).unwrap_or(0),
        unit_size: tlv.first(0x05).and_then(value_u32).unwrap_or(0),
        max_apply_data_size: tlv.first(0x06).and_then(value_u32).unwrap_or(0),
        interval: tlv.first(0x07).and_then(value_u32).unwrap_or(0),
        received_file_size: tlv.first(0x08).and_then(value_u32).unwrap_or(0),
        no_encrypt: tlv
            .first(0x09)
            .and_then(|value| value.first().copied())
            .is_some_and(|value| value == 1),
    })
}

/// The watch's `28/05` next-chunk request.
///
/// Port of `FileUpload.FileNextChunkParams.parseTlv`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NextChunkRequest {
    /// Tag `02`: bytes the watch has accepted so far.
    pub bytes_uploaded: u32,
    /// Tag `03`: how many bytes the host should send next.
    pub next_chunk_size: u32,
}

/// Parses the watch's `28/05` chunk request.
///
/// # Errors
///
/// [`MusicUploadError`] when the payload is not TLV.
pub fn parse_next_chunk_request(payload: &[u8]) -> Result<NextChunkRequest, MusicUploadError> {
    let tlv = Tlv::parse(payload)?;
    Ok(NextChunkRequest {
        bytes_uploaded: tlv.first(0x02).and_then(value_u32).unwrap_or(0),
        next_chunk_size: tlv.first(0x03).and_then(value_u32).unwrap_or(0),
    })
}

/// The watch's `25/09` metadata request.
///
/// Port of `MusicControl.UploadMusicFileInfo.UploadMusicFileInfoRequest.parseTlv`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MusicFileInfoRequest {
    /// Tag `01`: song index the watch assigned.
    pub song_index: u16,
    /// Tag `02`: file name the watch is storing.
    pub file_name: String,
}

/// Parses the watch's `25/09` metadata request.
///
/// # Errors
///
/// [`MusicUploadError`] when the payload is not TLV.
pub fn parse_music_file_info_request(
    payload: &[u8],
) -> Result<MusicFileInfoRequest, MusicUploadError> {
    let tlv = Tlv::parse(payload)?;
    Ok(MusicFileInfoRequest {
        song_index: tlv
            .first(0x01)
            .and_then(value_u32)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or(0),
        file_name: tlv
            .first(0x02)
            .and_then(|value| std::str::from_utf8(value).ok())
            .unwrap_or_default()
            .to_owned(),
    })
}

/// The watch's `28/08` error report.
///
/// Port of `FileUpload.FileUploadDeviceResponse.Response.parseTlv`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeviceError {
    /// Tag `01`: file id.
    pub file_id: u8,
    /// Tag `7f`: the watch's error code.
    pub code: u32,
}

/// Parses the watch's `28/08` error report.
///
/// # Errors
///
/// [`MusicUploadError`] when the payload is not TLV.
pub fn parse_device_error(payload: &[u8]) -> Result<DeviceError, MusicUploadError> {
    let tlv = Tlv::parse(payload)?;
    Ok(DeviceError {
        file_id: tlv
            .first(0x01)
            .and_then(|value| value.first().copied())
            .unwrap_or(0),
        code: tlv.first(0x7f).and_then(value_u32).unwrap_or(0),
    })
}

/// One decoded `28/06` payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadChunk {
    /// File id.
    pub file_id: u8,
    /// Packet index inside the watch's request.
    pub packet_index: u8,
    /// Absolute offset of `data`.
    pub offset: u32,
    /// File bytes.
    pub data: Vec<u8>,
}

/// Decodes a `28/06` payload.
///
/// # Errors
///
/// [`MusicUploadError`] when the payload is shorter than [`CHUNK_HEADER_LEN`].
pub fn parse_chunk_payload(payload: &[u8]) -> Result<UploadChunk, MusicUploadError> {
    if payload.len() < CHUNK_HEADER_LEN {
        return Err(MusicUploadError::Malformed(
            "the upload chunk is shorter than its header".to_owned(),
        ));
    }
    let offset = u32::from_be_bytes([payload[2], payload[3], payload[4], payload[5]]);
    Ok(UploadChunk {
        file_id: payload[0],
        packet_index: payload[1],
        offset,
        data: payload[CHUNK_HEADER_LEN..].to_vec(),
    })
}

/// Big-endian unsigned integer, or `None` when empty or longer than four bytes.
fn value_u32(value: &[u8]) -> Option<u32> {
    if value.is_empty() || value.len() > 4 {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0_u32, |number, byte| (number << 8) | u32::from(*byte)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_info_is_filename_size_and_music_type() {
        let message = file_info_request("song.mp3", 0x1234_5678, FILETYPE_MUSIC);
        assert_eq!((message.service, message.command), (0x28, 0x02));
        let tlv = Tlv::parse(&message.payload).expect("tlv");
        assert_eq!(tlv.first(0x01), Some(b"song.mp3".as_slice()));
        assert_eq!(tlv.first(0x02), Some([0x12, 0x34, 0x56, 0x78].as_slice()));
        assert_eq!(tlv.first(0x03), Some([0x02].as_slice()));
    }

    #[test]
    fn hash_carries_the_id_and_the_32_byte_digest() {
        let digest = [0xab; 32];
        let message = file_hash_request(7, &digest);
        assert_eq!((message.service, message.command), (0x28, 0x03));
        let tlv = Tlv::parse(&message.payload).expect("tlv");
        assert_eq!(tlv.first(0x01), Some([7].as_slice()));
        assert_eq!(tlv.first(0x03), Some(digest.as_slice()));
    }

    #[test]
    fn consult_ack_adds_tag_09_only_for_an_unencrypted_transfer() {
        let encrypted = consult_ack_request(3, false);
        let tlv = Tlv::parse(&encrypted.payload).expect("tlv");
        assert_eq!(tlv.first(0x7f), Some(SUCCESS.to_be_bytes().as_slice()));
        assert_eq!(tlv.first(0x01), Some([3].as_slice()));
        assert_eq!(tlv.first(0x09), None);

        let clear = consult_ack_request(3, true);
        let tlv = Tlv::parse(&clear.payload).expect("tlv");
        assert_eq!(tlv.first(0x09), Some([1].as_slice()));
    }

    #[test]
    fn chunk_payload_is_the_raw_sub_header_and_bytes() {
        let payload = chunk_payload(2, 0, 0x0102_0304, b"abc");
        assert_eq!(payload, vec![2, 0, 1, 2, 3, 4, b'a', b'b', b'c']);
    }

    #[test]
    fn chunk_payloads_split_by_unit_size_and_keep_the_absolute_offset() {
        let data = [1_u8, 2, 3, 4, 5];
        let payloads = chunk_payloads(1, 100, 2, &data).expect("split");
        assert_eq!(payloads.len(), 3);
        assert_eq!(
            parse_chunk_payload(&payloads[0]).expect("first"),
            UploadChunk {
                file_id: 1,
                packet_index: 0,
                offset: 100,
                data: vec![1, 2],
            }
        );
        assert_eq!(
            parse_chunk_payload(&payloads[1]).expect("second"),
            UploadChunk {
                file_id: 1,
                packet_index: 1,
                offset: 102,
                data: vec![3, 4],
            }
        );
        assert_eq!(
            parse_chunk_payload(&payloads[2]).expect("third"),
            UploadChunk {
                file_id: 1,
                packet_index: 2,
                offset: 104,
                data: vec![5],
            }
        );
        assert!(chunk_payloads(1, 0, 0, &data).is_err());
    }

    #[test]
    fn consult_parses_every_documented_tag() {
        let payload = Tlv::encode(&[
            TlvField::new(0x01, vec![9]),
            TlvField::new(0x02, b"1.0".to_vec()),
            TlvField::new(0x03, 10_u32.to_be_bytes().to_vec()),
            TlvField::new(0x04, 1_u32.to_be_bytes().to_vec()),
            TlvField::new(0x05, 4096_u32.to_be_bytes().to_vec()),
            TlvField::new(0x06, 32_768_u32.to_be_bytes().to_vec()),
            TlvField::new(0x07, 5_u32.to_be_bytes().to_vec()),
            TlvField::new(0x08, 512_u32.to_be_bytes().to_vec()),
            TlvField::new(0x09, vec![1]),
        ]);
        assert_eq!(
            parse_upload_params(&payload).expect("params"),
            UploadParams {
                file_id: 9,
                protocol_version: "1.0".to_owned(),
                app_wait_time: 10,
                bitmap_enable: 1,
                unit_size: 4096,
                max_apply_data_size: 32_768,
                interval: 5,
                received_file_size: 512,
                no_encrypt: true,
            }
        );
    }

    #[test]
    fn next_chunk_result_file_id_and_error_parse() {
        let next = Tlv::encode(&[
            TlvField::new(0x02, 4096_u32.to_be_bytes().to_vec()),
            TlvField::new(0x03, 2048_u32.to_be_bytes().to_vec()),
        ]);
        assert_eq!(
            parse_next_chunk_request(&next).expect("next"),
            NextChunkRequest {
                bytes_uploaded: 4096,
                next_chunk_size: 2048,
            }
        );

        let result = Tlv::encode(&[TlvField::new(0x7f, SUCCESS.to_be_bytes().to_vec())]);
        assert_eq!(parse_result(&result).expect("result"), SUCCESS);

        let file_id = Tlv::encode(&[TlvField::new(0x01, vec![4])]);
        assert_eq!(parse_file_id(&file_id).expect("id"), 4);

        let error = Tlv::encode(&[
            TlvField::new(0x01, vec![4]),
            TlvField::new(0x7f, 140_009_u32.to_be_bytes().to_vec()),
        ]);
        assert_eq!(
            parse_device_error(&error).expect("error"),
            DeviceError {
                file_id: 4,
                code: 140_009,
            }
        );
    }

    #[test]
    fn music_metadata_matches_the_music_control_layout() {
        let response = music_metadata_response(12, "Glass Harbour", "Neon Ferry");
        assert_eq!((response.service, response.command), (0x25, 0x09));
        let tlv = Tlv::parse(&response.payload).expect("tlv");
        assert_eq!(tlv.first(0x01), Some([0, 12].as_slice()));
        assert_eq!(tlv.first(0x03), Some(b"Glass Harbour".as_slice()));
        assert_eq!(tlv.first(0x04), Some(b"Neon Ferry".as_slice()));

        let request = Tlv::encode(&[
            TlvField::new(0x01, [0_u8, 12].to_vec()),
            TlvField::new(0x02, b"song.mp3".to_vec()),
        ]);
        assert_eq!(
            parse_music_file_info_request(&request).expect("request"),
            MusicFileInfoRequest {
                song_index: 12,
                file_name: "song.mp3".to_owned(),
            }
        );
    }

    #[test]
    fn malformed_payloads_are_typed_errors() {
        assert!(parse_result(&[]).is_err());
        assert!(parse_file_id(&[]).is_err());
        assert!(parse_chunk_payload(&[1, 2]).is_err());
        assert!(parse_upload_params(&[0x01, 0x05, 0x00]).is_err());
    }
}
