//! File download init/info/block/complete for `2C` and `0A`. Lane C3.
//!
//! The new-sync (`0x2C`) messages and the old-sync (`0x0A`) messages are ports of
//! `HuaweiFileDownloader` (`macos/Sources/HuaweiWatchData/HuaweiFileDownloader.swift`) and the
//! packet classes in `devices/huawei/packets/FileDownloadService2C.java` /
//! `FileDownloadService0A.java`. The transfer loops live in the session layer; this module only
//! builds requests, parses replies and reassembles pushed blocks.
//!
//! Everything here is sans-IO: a caller sends the [`Message`] built here and feeds the reply
//! payload or pushed body back into the matching parser.

use thiserror::Error;

use crate::codec::encoding::{self, EncodingError};
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

/// Service id of the new-sync file download (`FileDownloadService2C.id`).
pub const SERVICE_NEW_SYNC: u8 = 0x2c;

/// Service id of the old-sync file download (`FileDownloadService0A.id`).
pub const SERVICE_OLD_SYNC: u8 = 0x0a;

/// `2C/01` / `0A/01`: file download init.
pub const COMMAND_INIT: u8 = 0x01;
/// `0A/02`: file parameters (old sync only).
pub const COMMAND_PARAMS: u8 = 0x02;
/// `2C/03` / `0A/03`: file info.
pub const COMMAND_INFO: u8 = 0x03;
/// `2C/04` / `0A/04`: block request.
pub const COMMAND_BLOCK: u8 = 0x04;
/// `2C/05` / `0A/05`: pushed data block.
pub const COMMAND_DATA: u8 = 0x05;
/// `2C/06` / `0A/06`: file complete.
pub const COMMAND_COMPLETE: u8 = 0x06;

/// Dictionary id repeated in every `sequence_data` block request (Fit 4 quirk 2).
pub const SEQUENCE_DATA_DICTIONARY_ID: u32 = 700_013;

/// Size the Swift downloader assumes when `2C/03` omits the block size.
const DEFAULT_MAX_BLOCK_SIZE: u32 = 4096;

/// Timeout the Swift downloader assumes when `2C/03` omits it.
const DEFAULT_TIMEOUT_SECONDS: u64 = 5;

/// Shortest timeout the Swift downloader accepts.
const MINIMUM_TIMEOUT_SECONDS: u64 = 3;

/// Number of accepted pushes the reassembly allows before giving up.
const MAXIMUM_BLOCKS: usize = 10_000;

/// File types shared by both download services.
///
/// Port of `HuaweiFileType` (`HuaweiFileDownloader.swift`) and `FileDownloadService2C.FileType`
/// (`devices/huawei/packets/FileDownloadService2C.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FileType {
    /// `sleep_state.bin`.
    SleepState = 0x0e,
    /// `sleep_data.bin`.
    SleepData = 0x0f,
    /// `rrisqi_data.bin`.
    Rri = 0x10,
    /// `<n>_gps.bin`.
    Gps = 0x11,
    /// `<n>_pdr.bin`.
    Pdr = 0x12,
    /// The TruSleep dictionary (`sequence_data`).
    SequenceData = 0x16,
    /// `ecg_analysis_data.bin`.
    Ecg = 0x18,
}

impl FileType {
    /// Maps a wire file type to its enum case; unknown bytes stay unknown.
    ///
    /// Port of `FileDownloadService2C.FileType.byteToFileType`
    /// (`devices/huawei/packets/FileDownloadService2C.java`).
    #[must_use]
    pub fn from_id(id: u8) -> Option<Self> {
        match id {
            0x0e => Some(Self::SleepState),
            0x0f => Some(Self::SleepData),
            0x10 => Some(Self::Rri),
            0x11 => Some(Self::Gps),
            0x12 => Some(Self::Pdr),
            0x16 => Some(Self::SequenceData),
            0x18 => Some(Self::Ecg),
            _ => None,
        }
    }

    /// The one-byte wire id.
    ///
    /// Port of `FileDownloadService2C.FileType.fileTypeToByte`
    /// (`devices/huawei/packets/FileDownloadService2C.java`).
    #[must_use]
    pub fn id(self) -> u8 {
        self as u8
    }

    /// True for the file whose block requests repeat the dictionary id.
    #[must_use]
    pub fn is_sequence_data(self) -> bool {
        self == Self::SequenceData
    }
}

/// File-transfer failure.
///
/// Port of `HuaweiFileDownloadError` (`HuaweiFileDownloader.swift`), with the malformed-payload
/// cases from `HuaweiDataError` (`HuaweiWatchData.swift`) and the packet-number mismatch that
/// Swift reports as `fileMismatch` split into its own variant.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum FileTransferError {
    /// The watch rejected the request with a `0x7f` result code other than success.
    ///
    /// The Fit 4 answers the first request after its per-connection limit with
    /// `7f = 0x000186A4` instead of the documented reply (`docs/data/fit4-observed.md`,
    /// `docs/data/files.md`).
    #[error("The watch rejected {request} (0x{code:08x}).")]
    WatchError {
        /// The raw `0x7f` value.
        code: u32,
        /// Request label used by the reference (`2C/01`, `0A/03`, …).
        request: String,
    },
    /// `2C/01` reply without tag `03` (Fit 4 quirk 7, a historical old-workout PDR observation;
    /// not reproduced after 2026-11-22 and likely the session limit misread).
    #[error("2C/01 response has no file id")]
    MissingFileId,
    /// `2C/01` reply without tag `04`.
    #[error("2C/01 response has no file size")]
    MissingFileSize,
    /// A reply payload does not have the documented TLV shape.
    #[error("malformed {service:02x}/{command:02x} response: {reason}")]
    Malformed {
        /// Service id of the offending reply.
        service: u8,
        /// Command id of the offending reply.
        command: u8,
        /// Short description of the violated rule.
        reason: &'static str,
    },
    /// The watch reported a zero-length file.
    #[error("The watch reported an empty file.")]
    NoData,
    /// The watch reported a size that cannot be a real file (0xFFFFFFFF on the watch side).
    #[error("The watch reported an invalid file size ({0}).")]
    InvalidSize(u32),
    /// The transfer ended before the announced size arrived.
    #[error("The file transfer stopped early ({received} of {expected} bytes).")]
    Incomplete {
        /// Bytes the watch announced in `2C/01`.
        expected: usize,
        /// Bytes actually collected.
        received: usize,
    },
    /// A `2C/05` push carried a different file id.
    #[error("The watch sent data for a different file id.")]
    FileMismatch,
    /// A `2C/05` push starts after a gap.
    #[error("The watch sent a block at offset {offset}, expected offset {expected}.")]
    OffsetMismatch {
        /// Offset the reassembly expected.
        expected: usize,
        /// Offset in the push.
        offset: usize,
    },
    /// A `2C/05` push repeats bytes that are already collected.
    #[error(
        "The watch repeated the block at offset {offset} ({received} of {expected} bytes already received)."
    )]
    DuplicateBlock {
        /// Offset in the push.
        offset: usize,
        /// Bytes already collected.
        received: usize,
        /// Announced file size.
        expected: usize,
    },
    /// A `2C/05` payload is too short to hold the file id, offset and unknown byte.
    #[error("2C/05 block is too short")]
    BlockTooShort,
    /// `2C/03` announced a zero block size.
    #[error("2C/03 reported a zero block size")]
    ZeroBlockSize,
    /// A `0A/05` packet number does not follow the previous one (the Fit 4 `sleep_state.bin`
    /// failure).
    #[error("The watch sent packet {received}, expected {expected}.")]
    PacketNumberMismatch {
        /// Packet number the reassembly expected.
        expected: u8,
        /// Packet number in the push.
        received: u8,
    },
    /// Old sync has no request shape for this file type.
    #[error("legacy download is not supported for file type {0:?}")]
    UnsupportedLegacyFileType(FileType),
    /// The state machine already handed the file back once.
    #[error("the file transfer is already complete")]
    AlreadyComplete,
}

/// Decoded `2C/01` reply.
///
/// Port of `FileDownloadService2C.FileDownloadInit.Response`
/// (`devices/huawei/packets/FileDownloadService2C.java`) and the init guard in
/// `HuaweiFileDownloader.download` (`HuaweiFileDownloader.swift`). A reply without a file id is
/// Fit 4 quirk 7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitResponse {
    /// Tag `01`: file name as echoed by the watch.
    pub name: Option<String>,
    /// Tag `02`: file type id, kept raw because the watch may send an unknown value.
    pub file_type_id: u8,
    /// Tag `02` decoded when it is a documented type.
    pub file_type: Option<FileType>,
    /// Tag `03`: per-transfer file id used by every later command.
    pub file_id: u8,
    /// Tag `04`: announced file size.
    pub size: u32,
}

/// Builds the `2C/01` init request.
///
/// Port of `HuaweiFileDownloader.download` init fields (`HuaweiFileDownloader.swift`); spec:
/// `FileDownloadService2C.FileDownloadInit.Request`
/// (`devices/huawei/packets/FileDownloadService2C.java`).
pub fn init_request(
    name: &str,
    file_type: FileType,
    since: u32,
    until: u32,
    dictionary_id: u32,
) -> Message {
    let mut fields = vec![
        TlvField::new(0x01, name.as_bytes().to_vec()),
        TlvField::new(0x02, vec![file_type.id()]),
        TlvField::new(0x05, big_endian(u64::from(since), 4)),
        TlvField::new(0x06, big_endian(u64::from(until), 4)),
    ];
    if dictionary_id > 0 && file_type.is_sequence_data() {
        fields.push(TlvField::new(0x0c, big_endian(u64::from(dictionary_id), 4)));
    }
    Message::new(SERVICE_NEW_SYNC, COMMAND_INIT, Tlv::encode(&fields))
}

/// Parses a `2C/01` reply.
///
/// Port of the init-response guards in `HuaweiFileDownloader.download`
/// (`HuaweiFileDownloader.swift`); spec: `FileDownloadService2C.FileDownloadInit.Response`
/// (`devices/huawei/packets/FileDownloadService2C.java`).
///
/// # Errors
///
/// [`FileTransferError::WatchError`] when the reply carries a non-OK `7f` code (the Fit 4's
/// `0x000186A4` refusal of a `2C/01` after its connection limit), [`FileTransferError::MissingFileId`]
/// when tag `03` is absent (Fit 4 quirk 7), [`FileTransferError::MissingFileSize`] when tag `04` is
/// absent, and [`FileTransferError::Malformed`] when a value does not fit its type.
pub fn parse_init_response(payload: &[u8]) -> Result<InitResponse, FileTransferError> {
    let tlv = parse_tlv(SERVICE_NEW_SYNC, COMMAND_INIT, payload)?;
    check_error(&tlv, "2C/01")?;
    let file_id = tlv
        .first(0x03)
        .and_then(parse_int)
        .ok_or(FileTransferError::MissingFileId)?;
    let file_id = u8::try_from(file_id).map_err(|_| FileTransferError::Malformed {
        service: SERVICE_NEW_SYNC,
        command: COMMAND_INIT,
        reason: "file id does not fit one byte",
    })?;
    let size = tlv
        .first(0x04)
        .and_then(parse_int)
        .ok_or(FileTransferError::MissingFileSize)?;
    let size = u32::try_from(size).map_err(|_| FileTransferError::Malformed {
        service: SERVICE_NEW_SYNC,
        command: COMMAND_INIT,
        reason: "file size does not fit four bytes",
    })?;
    let file_type_id = tlv
        .first(0x02)
        .and_then(parse_int)
        .map_or(0, |value| value as u8);
    Ok(InitResponse {
        name: tlv.first(0x01).and_then(parse_string),
        file_type_id,
        file_type: FileType::from_id(file_type_id),
        file_id,
        size,
    })
}

/// Builds the `2C/03` info request: the file id plus empty tags `02`–`05`.
///
/// Port of `HuaweiFileDownloader.download` info fields (`HuaweiFileDownloader.swift`); spec:
/// `FileDownloadService2C.FileInfo.Request`
/// (`devices/huawei/packets/FileDownloadService2C.java`).
pub fn info_request(file_id: u8) -> Message {
    Message::new(
        SERVICE_NEW_SYNC,
        COMMAND_INFO,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x02, Vec::new()),
            TlvField::new(0x03, Vec::new()),
            TlvField::new(0x04, Vec::new()),
            TlvField::new(0x05, Vec::new()),
        ]),
    )
}

/// Decoded `2C/03` reply, with the defaults and minimums the Swift downloader applies.
///
/// Port of the info block of `HuaweiFileDownloader.download` (`HuaweiFileDownloader.swift`);
/// spec: `FileDownloadService2C.FileInfo.Response`
/// (`devices/huawei/packets/FileDownloadService2C.java`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoResponse {
    /// Tag `01`: file id echoed by the watch.
    pub file_id: u8,
    /// Tag `02`: inactivity timeout in seconds, at least three.
    pub timeout_seconds: u64,
    /// Tag `03`: size of each `2C/05` push.
    pub burst_size: u16,
    /// Tag `04`: largest block a single `2C/04` may ask for.
    pub max_block_size: u32,
    /// Tag `05`: the block request and pushes are plaintext when true.
    pub no_encrypt: bool,
}

/// Parses a `2C/03` reply.
///
/// Port of the info block of `HuaweiFileDownloader.download` (`HuaweiFileDownloader.swift`).
///
/// # Errors
///
/// [`FileTransferError::WatchError`] when the reply carries a non-OK `7f` code,
/// [`FileTransferError::ZeroBlockSize`] when the watch announces no usable block size, and
/// [`FileTransferError::Malformed`] when a value does not fit its type.
pub fn parse_info_response(payload: &[u8]) -> Result<InfoResponse, FileTransferError> {
    let tlv = parse_tlv(SERVICE_NEW_SYNC, COMMAND_INFO, payload)?;
    check_error(&tlv, "2C/03")?;
    let file_id = tlv
        .first(0x01)
        .and_then(parse_int)
        .map_or(0, |value| value as u8);
    let timeout = tlv
        .first(0x02)
        .and_then(parse_int)
        .unwrap_or(DEFAULT_TIMEOUT_SECONDS)
        .max(MINIMUM_TIMEOUT_SECONDS);
    let burst_size = tlv
        .first(0x03)
        .and_then(parse_int)
        .map_or(0, |value| value as u16);
    let max_block_size = tlv
        .first(0x04)
        .and_then(parse_int)
        .map_or(DEFAULT_MAX_BLOCK_SIZE, |value| value as u32);
    if max_block_size == 0 {
        return Err(FileTransferError::ZeroBlockSize);
    }
    Ok(InfoResponse {
        file_id,
        timeout_seconds: timeout,
        burst_size,
        max_block_size,
        no_encrypt: tlv
            .first(0x05)
            .is_some_and(|value| parse_int(value) != Some(0)),
    })
}

/// Builds a `2C/04` block request.
///
/// For `sequence_data` the dictionary id is repeated as tag `04`; without it the Fit 4 sends
/// nothing (quirk 2). The decision is made on the requested [`FileType`], like
/// `HuaweiFileDownloader.download`, not on the per-transfer file id the watch allocated in
/// `2C/01`. Plain files never carry the tag.
///
/// Port of the block-request fields in `HuaweiFileDownloader.download`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileDownloader.swift`); spec:
/// `FileDownloadService2C.RequestBlock` (`devices/huawei/packets/FileDownloadService2C.java`).
pub fn block_request(
    file_id: u8,
    file_type: FileType,
    offset: u32,
    size: u32,
    dictionary_id: u32,
) -> Message {
    let mut fields = vec![
        TlvField::new(0x01, vec![file_id]),
        TlvField::new(0x02, big_endian(u64::from(offset), 4)),
        TlvField::new(0x03, big_endian(u64::from(size), 4)),
    ];
    if file_type.is_sequence_data() && dictionary_id > 0 {
        fields.push(TlvField::new(0x04, big_endian(u64::from(dictionary_id), 4)));
    }
    Message::new(SERVICE_NEW_SYNC, COMMAND_BLOCK, Tlv::encode(&fields))
}

/// One `2C/05` pushed block.
///
/// The payload layout is `[fileId u8][offset u32][unknown u8][data…]`.
/// Port of `FileDownloadService2C.BlockResponse.parseTlv`
/// (`devices/huawei/packets/FileDownloadService2C.java`) as read by
/// `HuaweiFileDownloader.download` (`HuaweiFileDownloader.swift`). A `7C 01 01` encrypted
/// envelope must already be unwrapped by the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataBlock {
    /// File id of the file this block belongs to.
    pub file_id: u8,
    /// Offset of the block inside the file.
    pub offset: u32,
    /// Undecoded byte the watch sends between the offset and the data.
    pub unknown: u8,
    /// Payload bytes.
    pub data: Vec<u8>,
}

impl DataBlock {
    /// Body length before the first data byte.
    pub const HEADER_LENGTH: usize = 6;
}

/// Parses one `2C/05` pushed block.
///
/// # Errors
///
/// [`FileTransferError::WatchError`] when a `7f` refusal arrives instead of a block, and
/// [`FileTransferError::BlockTooShort`] when the body cannot hold the six-byte header.
pub fn parse_data_block(payload: &[u8]) -> Result<DataBlock, FileTransferError> {
    // A rejected block request can arrive in place of the pushed body; it starts with the `7f`
    // result tag, while a genuine push starts with the (small) allocated file id.
    if payload.first() == Some(&encoding::RESULT_TAG) {
        check_reply_error(payload, "2C/05")?;
    }
    if payload.len() < DataBlock::HEADER_LENGTH {
        return Err(FileTransferError::BlockTooShort);
    }
    Ok(DataBlock {
        file_id: payload[0],
        offset: u32::from_be_bytes([payload[1], payload[2], payload[3], payload[4]]),
        unknown: payload[5],
        data: payload[DataBlock::HEADER_LENGTH..].to_vec(),
    })
}

/// Builds the `2C/06` file-complete acknowledgement.
///
/// Port of the completion `send` in `HuaweiFileDownloader.download`
/// (`HuaweiFileDownloader.swift`); spec: `FileDownloadService2C.FileDownloadCompleteRequest`
/// (`devices/huawei/packets/FileDownloadService2C.java`).
pub fn complete_request(file_id: u8) -> Message {
    Message::new(
        SERVICE_NEW_SYNC,
        COMMAND_COMPLETE,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x02, vec![0x01]),
        ]),
    )
}

/// Progress of a pushed block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReassemblyProgress {
    /// More blocks are needed.
    Progress,
    /// The last expected byte arrived; carries the complete file.
    Complete(Vec<u8>),
}

/// Sans-IO reassembly for a `2C` transfer.
///
/// Port of the block loop in `HuaweiFileDownloader.download` (`HuaweiFileDownloader.swift`) and
/// the file-id guard in `HuaweiFileDownloadManager.handleFileData`
/// (`service/devices/huawei/HuaweiFileDownloadManager.java`).
///
/// The Swift loop reads pushes one at a time, so it never sees a gap or a duplicate. This type
/// is fed blocks from any order and therefore also checks the declared offset: a block that
/// repeats already-collected bytes is a duplicate and a block after a gap is an offset mismatch.
#[derive(Debug, Clone)]
pub struct Reassembly {
    file_id: u8,
    expected_size: usize,
    data: Vec<u8>,
    blocks: usize,
    completed: bool,
}

impl Reassembly {
    /// Starts a transfer for the file id and size from `2C/01`.
    ///
    /// # Errors
    ///
    /// [`FileTransferError::NoData`] for a zero size and [`FileTransferError::InvalidSize`] for a
    /// size above `i32::MAX` (the watch reports `0xFFFFFFFF` for a file it has no data for).
    pub fn new(file_id: u8, size: u32) -> Result<Self, FileTransferError> {
        if size == 0 {
            return Err(FileTransferError::NoData);
        }
        if size > i32::MAX as u32 {
            return Err(FileTransferError::InvalidSize(size));
        }
        Ok(Self {
            file_id,
            expected_size: size as usize,
            data: Vec::new(),
            blocks: 0,
            completed: false,
        })
    }

    /// Feeds one raw `2C/05` payload.
    ///
    /// # Errors
    ///
    /// [`FileTransferError::BlockTooShort`] for a payload without the six-byte header,
    /// [`FileTransferError::FileMismatch`] for another file id,
    /// [`FileTransferError::DuplicateBlock`] for an offset below the collected length,
    /// [`FileTransferError::OffsetMismatch`] for a gap, and
    /// [`FileTransferError::AlreadyComplete`] after the file was handed back once.
    pub fn push(&mut self, payload: &[u8]) -> Result<ReassemblyProgress, FileTransferError> {
        if self.completed {
            return Err(FileTransferError::AlreadyComplete);
        }
        let block = parse_data_block(payload)?;
        if block.file_id != self.file_id {
            return Err(FileTransferError::FileMismatch);
        }
        let offset = block.offset as usize;
        if offset > self.data.len() {
            return Err(FileTransferError::OffsetMismatch {
                expected: self.data.len(),
                offset,
            });
        }
        if offset < self.data.len() {
            return Err(FileTransferError::DuplicateBlock {
                offset,
                received: self.data.len(),
                expected: self.expected_size,
            });
        }
        self.blocks += 1;
        if self.blocks > MAXIMUM_BLOCKS {
            return Err(FileTransferError::Incomplete {
                expected: self.expected_size,
                received: self.data.len(),
            });
        }
        let remaining = self.expected_size - self.data.len();
        let allowed = block.data.len().min(remaining);
        self.data.extend_from_slice(&block.data[..allowed]);
        if self.data.len() == self.expected_size {
            self.completed = true;
            return Ok(ReassemblyProgress::Complete(self.data.clone()));
        }
        Ok(ReassemblyProgress::Progress)
    }

    /// Returns the collected file, or [`FileTransferError::Incomplete`] when the driver stopped
    /// early.
    ///
    /// Port of the completeness guard in `HuaweiFileDownloader.download`
    /// (`HuaweiFileDownloader.swift`).
    ///
    /// # Errors
    ///
    /// [`FileTransferError::Incomplete`] while fewer than the announced bytes arrived.
    pub fn finish(&self) -> Result<&[u8], FileTransferError> {
        if self.data.len() == self.expected_size {
            Ok(&self.data)
        } else {
            Err(FileTransferError::Incomplete {
                expected: self.expected_size,
                received: self.data.len(),
            })
        }
    }

    /// File id from `2C/01`.
    #[must_use]
    pub fn file_id(&self) -> u8 {
        self.file_id
    }

    /// Size announced by `2C/01`.
    #[must_use]
    pub fn expected_size(&self) -> usize {
        self.expected_size
    }

    /// Bytes collected so far.
    #[must_use]
    pub fn received(&self) -> usize {
        self.data.len()
    }

    /// Bytes still missing.
    #[must_use]
    pub fn remaining(&self) -> usize {
        self.expected_size.saturating_sub(self.data.len())
    }

    /// True once every announced byte arrived.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.data.len() == self.expected_size
    }

    /// Number of accepted pushes.
    #[must_use]
    pub fn blocks(&self) -> usize {
        self.blocks
    }

    /// Collected bytes without consuming the state machine.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
}

/// File kind for the `0A/02` parameters request.
///
/// Port of the `fileType` byte in `FileDownloadService0A.FileParameters.Request`
/// (`devices/huawei/packets/FileDownloadService0A.java`) and the row in `docs/data/files.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum LegacyFileKind {
    /// Sleep files (kind `1`).
    Sleep = 0x01,
    /// GPS files (kind `2`; the request also carries `07 = 3`).
    Gps = 0x02,
    /// RRI/stress files (kind `4`).
    Rri = 0x04,
}

impl LegacyFileKind {
    /// The one-byte wire id.
    #[must_use]
    pub fn id(self) -> u8 {
        self as u8
    }
}

/// Builds the `0A/01` old-sync init request for the sleep and RRI files.
///
/// Port of `HuaweiFileDownloader.downloadLegacy` init fields (`HuaweiFileDownloader.swift`);
/// spec: `FileDownloadService0A.FileDownloadInit.SleepFilesRequest` and `RriFileRequest`
/// (`devices/huawei/packets/FileDownloadService0A.java`).
///
/// # Errors
///
/// [`FileTransferError::UnsupportedLegacyFileType`] for file types the Swift CLI does not request
/// through old sync (GPS has a separate workout-id request that the CLI never uses).
pub fn legacy_init_request(
    file_type: FileType,
    since: u32,
    until: u32,
) -> Result<Message, FileTransferError> {
    let fields = match file_type {
        FileType::SleepState | FileType::SleepData => vec![
            TlvField::new(0x02, vec![0x01]),
            TlvField::new(
                0x83,
                Tlv::encode(&[
                    TlvField::new(0x04, big_endian(u64::from(since), 4)),
                    TlvField::new(0x05, big_endian(u64::from(until), 4)),
                ]),
            ),
        ],
        FileType::Rri => vec![
            TlvField::new(0x02, vec![0x04]),
            TlvField::new(
                0x8f,
                Tlv::encode(&[
                    TlvField::new(0x10, big_endian(u64::from(since), 4)),
                    TlvField::new(0x11, big_endian(u64::from(until), 4)),
                ]),
            ),
        ],
        other => return Err(FileTransferError::UnsupportedLegacyFileType(other)),
    };
    Ok(Message::new(
        SERVICE_OLD_SYNC,
        COMMAND_INIT,
        Tlv::encode(&fields),
    ))
}

/// Parses the `0A/01` reply into the `;`-separated file-name list.
///
/// Port of the init-response branch of `HuaweiFileDownloader.downloadLegacy`
/// (`HuaweiFileDownloader.swift`); spec: `FileDownloadService0A.FileDownloadInit.Response`
/// (`devices/huawei/packets/FileDownloadService0A.java`).
pub fn parse_legacy_init_response(payload: &[u8]) -> Result<Vec<String>, FileTransferError> {
    let tlv = parse_tlv(SERVICE_OLD_SYNC, COMMAND_INIT, payload)?;
    check_error(&tlv, "0A/01")?;
    let names = tlv.first(0x01).and_then(parse_string).unwrap_or_default();
    Ok(names
        .split(';')
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect())
}

/// Builds the `0A/02` file-parameters request.
///
/// Port of `HuaweiFileDownloader.downloadLegacy` params fields (`HuaweiFileDownloader.swift`);
/// spec: `FileDownloadService0A.FileParameters.Request`
/// (`devices/huawei/packets/FileDownloadService0A.java`). GPS adds `07 = 3` as documented in
/// `docs/data/files.md`.
pub fn legacy_params_request(kind: LegacyFileKind) -> Message {
    let mut fields = vec![TlvField::new(0x06, vec![kind.id()])];
    if kind == LegacyFileKind::Gps {
        fields.push(TlvField::new(0x07, vec![0x03]));
    }
    Message::new(SERVICE_OLD_SYNC, COMMAND_PARAMS, Tlv::encode(&fields))
}

/// Decoded `0A/02` reply, with the Swift defaults and minimum.
///
/// Port of the params block of `HuaweiFileDownloader.downloadLegacy`
/// (`HuaweiFileDownloader.swift`); spec: `FileDownloadService0A.FileParameters.Response`
/// (`devices/huawei/packets/FileDownloadService0A.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyParams {
    /// Tag `04`: largest block per `0A/04`.
    pub max_block_size: u32,
    /// Tag `05`: inactivity timeout in seconds, at least three.
    pub timeout_seconds: u64,
}

/// Parses a `0A/02` reply.
///
/// Port of the params block of `HuaweiFileDownloader.downloadLegacy`
/// (`HuaweiFileDownloader.swift`).
pub fn parse_legacy_params_response(payload: &[u8]) -> Result<LegacyParams, FileTransferError> {
    let tlv = parse_tlv(SERVICE_OLD_SYNC, COMMAND_PARAMS, payload)?;
    check_error(&tlv, "0A/02")?;
    Ok(LegacyParams {
        max_block_size: tlv
            .first(0x04)
            .and_then(parse_int)
            .map_or(DEFAULT_MAX_BLOCK_SIZE, |value| value as u32),
        timeout_seconds: tlv
            .first(0x05)
            .and_then(parse_int)
            .unwrap_or(DEFAULT_TIMEOUT_SECONDS)
            .max(MINIMUM_TIMEOUT_SECONDS),
    })
}

/// Builds the `0A/03` file-info request.
///
/// Port of `HuaweiFileDownloader.downloadLegacy` info fields (`HuaweiFileDownloader.swift`);
/// spec: `FileDownloadService0A.FileInfo.Request`
/// (`devices/huawei/packets/FileDownloadService0A.java`).
pub fn legacy_info_request(name: &str) -> Message {
    Message::new(
        SERVICE_OLD_SYNC,
        COMMAND_INFO,
        Tlv::encode(&[TlvField::new(0x01, name.as_bytes().to_vec())]),
    )
}

/// Parses the `0A/03` reply into the announced file length (tag `02`, zero when absent).
///
/// Port of the info branch of `HuaweiFileDownloader.downloadLegacy`
/// (`HuaweiFileDownloader.swift`).
pub fn parse_legacy_info_response(payload: &[u8]) -> Result<u32, FileTransferError> {
    let tlv = parse_tlv(SERVICE_OLD_SYNC, COMMAND_INFO, payload)?;
    check_error(&tlv, "0A/03")?;
    Ok(tlv
        .first(0x02)
        .and_then(parse_int)
        .map_or(0, |value| value as u32))
}

/// Builds an `0A/04` block request.
///
/// Port of `HuaweiFileDownloader.downloadLegacy` block fields (`HuaweiFileDownloader.swift`);
/// spec: `FileDownloadService0A.RequestBlock.Request`
/// (`devices/huawei/packets/FileDownloadService0A.java`).
pub fn legacy_block_request(name: &str, offset: u32, size: u32) -> Message {
    Message::new(
        SERVICE_OLD_SYNC,
        COMMAND_BLOCK,
        Tlv::encode(&[
            TlvField::new(0x01, name.as_bytes().to_vec()),
            TlvField::new(0x02, big_endian(u64::from(offset), 4)),
            TlvField::new(0x03, big_endian(u64::from(size), 4)),
        ]),
    )
}

/// Builds the `0A/06` file-complete acknowledgement (`06 = true`).
///
/// Port of `HuaweiFileDownloader.downloadLegacy` completion send
/// (`HuaweiFileDownloader.swift`); spec: `FileDownloadService0A.FileDownloadCompleteRequest`
/// (`devices/huawei/packets/FileDownloadService0A.java`).
pub fn legacy_complete_request() -> Message {
    Message::new(
        SERVICE_OLD_SYNC,
        COMMAND_COMPLETE,
        Tlv::encode(&[TlvField::new(0x06, vec![0x01])]),
    )
}

/// Sans-IO reassembly for one old-sync file.
///
/// Port of the block loop in `HuaweiFileDownloader.downloadLegacy`
/// (`HuaweiFileDownloader.swift`); spec: the packet-number check in
/// `HuaweiFileDownloadManager.handleFileData` (`service/devices/huawei/HuaweiFileDownloadManager.java`).
///
/// The Swift loop accepts the first `0A/05` packet number as-is (some firmware starts at `1`) and
/// then requires consecutive numbers. Unlike the Gadgetbridge manager it does *not* reset the
/// expectation for every block request; this type keeps the Swift behaviour. The Fit 4
/// `sleep_state.bin` failure is exactly a packet number that does not follow, reported by the
/// development watch as a file-id mismatch in `docs/data/fit4-observed.md`.
#[derive(Debug, Clone)]
pub struct LegacyReassembly {
    name: String,
    expected_size: usize,
    data: Vec<u8>,
    expected_packet: Option<u8>,
    completed: bool,
}

impl LegacyReassembly {
    /// Starts one old-sync file. A zero size is legal: the Swift reader stores an empty file and
    /// moves on.
    ///
    /// # Errors
    ///
    /// [`FileTransferError::InvalidSize`] for a size above `i32::MAX`.
    pub fn new(name: impl Into<String>, size: u32) -> Result<Self, FileTransferError> {
        if size > i32::MAX as u32 {
            return Err(FileTransferError::InvalidSize(size));
        }
        Ok(Self {
            name: name.into(),
            expected_size: size as usize,
            data: Vec::new(),
            expected_packet: None,
            completed: false,
        })
    }

    /// Feeds one `0A/05` payload (`[packetNumber u8][data…]`).
    ///
    /// An empty payload is ignored, as in the Swift loop.
    ///
    /// # Errors
    ///
    /// [`FileTransferError::PacketNumberMismatch`] when a packet number does not follow the
    /// previous one, and [`FileTransferError::AlreadyComplete`] after the file was handed back.
    pub fn push(&mut self, payload: &[u8]) -> Result<ReassemblyProgress, FileTransferError> {
        if self.completed {
            return Err(FileTransferError::AlreadyComplete);
        }
        let Some((&packet, chunk)) = payload.split_first() else {
            return Ok(ReassemblyProgress::Progress);
        };
        if let Some(expected) = self.expected_packet
            && packet != expected
        {
            return Err(FileTransferError::PacketNumberMismatch {
                expected,
                received: packet,
            });
        }
        self.expected_packet = Some(packet.wrapping_add(1));
        let remaining = self.expected_size - self.data.len();
        let allowed = chunk.len().min(remaining);
        self.data.extend_from_slice(&chunk[..allowed]);
        if self.data.len() == self.expected_size {
            self.completed = true;
            return Ok(ReassemblyProgress::Complete(self.data.clone()));
        }
        Ok(ReassemblyProgress::Progress)
    }

    /// File name from the `0A/01` list.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Length announced by `0A/03`.
    #[must_use]
    pub fn expected_size(&self) -> usize {
        self.expected_size
    }

    /// Bytes collected so far.
    #[must_use]
    pub fn received(&self) -> usize {
        self.data.len()
    }

    /// True once every announced byte arrived.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.data.len() == self.expected_size
    }

    /// Collected bytes. Old sync keeps a short file partial rather than failing, like Swift.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
}

/// Checks the unified `0x7f` result tag in a parsed `2C`/`0A` reply.
///
/// Port of `HuaweiDataEncoding.checkError` (`HuaweiDataEncoding.swift`), shared through
/// [`huabridge_proto::codec::encoding::check_error`]; a reply without the tag is not a rejection.
fn check_error(tlv: &Tlv, request: &str) -> Result<(), FileTransferError> {
    encoding::check_error(tlv, request).map_err(|error| match error {
        EncodingError::Watch { code, request } => FileTransferError::WatchError {
            code: code.code(),
            request,
        },
    })
}

/// Checks the unified `0x7f` result tag in a raw `2C`/`0A` reply payload.
///
/// A payload that is not TLV, or a TLV without tag `7f`, is not a rejection: a file block and a
/// malformed reply both fall through to their own guards.
///
/// # Errors
///
/// [`FileTransferError::WatchError`] when tag `7f` carries a code other than `0x000186A0`.
pub fn check_reply_error(payload: &[u8], request: &str) -> Result<(), FileTransferError> {
    match Tlv::parse(payload) {
        Ok(tlv) => check_error(&tlv, request),
        Err(_) => Ok(()),
    }
}

/// Parses a TLV payload, mapping the failure to the service/command that carried it.
fn parse_tlv(service: u8, command: u8, payload: &[u8]) -> Result<Tlv, FileTransferError> {
    Tlv::parse(payload).map_err(|_| FileTransferError::Malformed {
        service,
        command,
        reason: "payload is not valid TLV",
    })
}

/// Reads an unsigned big-endian integer of one to eight bytes, like `HuaweiDataEncoding.int`.
fn parse_int(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    Some(
        bytes
            .iter()
            .fold(0_u64, |value, &byte| (value << 8) | u64::from(byte)),
    )
}

/// Reads a UTF-8 string, returning `None` when the bytes are not valid UTF-8.
fn parse_string(bytes: &[u8]) -> Option<String> {
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

/// Encodes an unsigned value into `width` big-endian bytes (the low `width` bytes are kept,
/// matching `HuaweiDataEncoding.bigEndian(_:width:)`).
fn big_endian(value: u64, width: usize) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    if width >= bytes.len() {
        return bytes.to_vec();
    }
    bytes[bytes.len() - width..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codec::encoding::OK_CODE;

    /// A reply carrying only the `7f` result tag, like the Fit 4's refusal.
    fn rejection(code: u32) -> Vec<u8> {
        Tlv::encode(&[TlvField::new(0x7f, code.to_be_bytes().to_vec())])
    }

    fn watch_error(code: u32, request: &str) -> FileTransferError {
        FileTransferError::WatchError {
            code,
            request: request.to_owned(),
        }
    }

    #[test]
    fn a_refused_init_reports_the_watch_code_before_the_missing_file_id() {
        assert_eq!(
            parse_init_response(&rejection(0x0001_86A4)),
            Err(watch_error(0x0001_86A4, "2C/01"))
        );
    }

    #[test]
    fn an_ok_result_tag_is_not_a_rejection() {
        let reply = Tlv::encode(&[
            TlvField::new(0x7f, OK_CODE.to_be_bytes().to_vec()),
            TlvField::new(0x02, vec![0x10]),
            TlvField::new(0x03, vec![0x05]),
            TlvField::new(0x04, vec![0, 0, 0, 6]),
        ]);
        let init = parse_init_response(&reply).expect("the reply is valid");
        assert_eq!(init.file_id, 5);
        assert_eq!(init.size, 6);
    }

    #[test]
    fn an_init_without_a_result_tag_or_a_file_id_is_still_quirk_7() {
        let reply = Tlv::encode(&[
            TlvField::new(0x02, vec![0x10]),
            TlvField::new(0x04, vec![0, 0, 0, 6]),
        ]);
        assert_eq!(
            parse_init_response(&reply),
            Err(FileTransferError::MissingFileId)
        );
    }

    #[test]
    fn the_legacy_replies_check_the_result_tag_first() {
        assert_eq!(
            parse_legacy_init_response(&rejection(0x0001_86A4)),
            Err(watch_error(0x0001_86A4, "0A/01"))
        );
        assert_eq!(
            parse_legacy_params_response(&rejection(0x0001_86A4)),
            Err(watch_error(0x0001_86A4, "0A/02"))
        );
        assert_eq!(
            parse_legacy_info_response(&rejection(0x0001_86A4)),
            Err(watch_error(0x0001_86A4, "0A/03"))
        );

        // An OK tag leaves the documented defaults and the name list alone.
        let ok = Tlv::encode(&[TlvField::new(0x7f, OK_CODE.to_be_bytes().to_vec())]);
        assert!(parse_legacy_init_response(&ok).expect("ok").is_empty());
        assert_eq!(
            parse_legacy_params_response(&ok).expect("ok"),
            LegacyParams {
                max_block_size: DEFAULT_MAX_BLOCK_SIZE,
                timeout_seconds: DEFAULT_TIMEOUT_SECONDS,
            }
        );
        assert_eq!(parse_legacy_info_response(&ok).expect("ok"), 0);
    }

    #[test]
    fn a_rejected_block_is_not_parsed_as_file_data() {
        assert_eq!(
            parse_data_block(&rejection(0x0001_86A4)),
            Err(watch_error(0x0001_86A4, "2C/05"))
        );
        // A raw push is not TLV and falls through to the documented layout.
        let push = [0x10, 0, 0, 0, 0, 0, 0xaa];
        assert_eq!(parse_data_block(&push).expect("push").file_id, 0x10);
    }
}
