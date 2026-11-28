//! File-transfer responder. Lane S2b.
//!
//! Port of `HuaweiFileDownloader` and `HuaweiFileReader`
//! (`macos/Sources/HuaweiWatchData/`); spec: `HuaweiFileDownloadManager.java`,
//! `devices/huawei/packets/FileDownloadService2C.java`, `FileDownloadService0A.java` and
//! `docs/data/files.md`.
//!
//! Fit 4 behaviour reproduced here:
//!
//! - quirk 2 (`docs/data/fit4-observed.md`): a `2C/04` block request for `sequence_data` must
//!   repeat the dictionary id in tag `04`; without it the watch pushes nothing (file type `0x16`);
//! - quirk 4: `sequence_data` contains only stale nights (the generator owns the values);
//! - quirk 7: the old PDR file answers `2C/01` without a file id, so the client reports
//!   `pdrError` while the GPS file still downloads;
//! - the legacy `0A` path numbers `0A/05` packets from zero per block, exactly as documented in
//!   `files.md`; the Swift client keeps its expected number across blocks, so a second block of
//!   `sleep_state.bin` fails with a packet-number mismatch (the observed fallback failure).
//!
//! Block sizes follow the negotiated slice size: the client may ask for one slice at a time, and
//! each `2C/05` push fits in one frame because it carries six header bytes.

use std::sync::Arc;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{
    RESULT_NO_DATA, RESULT_OK, be_int, be16, be32, error_reply, request_tlv, session_too_long,
};
use crate::dataset::{SimDataset, TRU_SLEEP_DICT_ID, WorkoutTruth};
use crate::generate::files as generate;
use crate::replay::ReplayStore;
use crate::{Responder, SimContext};

/// Slice size the observed Fit 4 negotiates (`docs/fit4-connection-flow.md`, step 1).
pub const DEFAULT_SLICE_SIZE: u16 = 1022;

/// Bytes a `2C/05` push puts in front of the file data: `fileId u8 | offset u32 | unknown u8`.
pub const PUSH_HEADER_LEN: usize = 6;

/// Timeout in seconds the watch reports in `2C/03` (tag `02`) and `0A/02` (tag `05`).
pub const FILE_TIMEOUT_SECONDS: u8 = 5;

/// Block size the old-sync path reports in `0A/02`; the real value was not observed, and 256
/// keeps `sleep_state.bin` (16 bytes per record) to a few blocks.
pub const LEGACY_BLOCK_SIZE: u16 = 256;

/// Bytes per `0A/05` push. Half the block size so every block needs two pushes, which is what
/// exposes the per-block packet numbering.
pub const LEGACY_BURST_SIZE: u16 = 128;

/// Largest `2C/04` request the responder serves; anything above is clamped to the remaining file.
const MAX_REQUESTED_BLOCK: u32 = 1 << 20;

/// File type of the TruSleep dictionary (`docs/data/files.md`).
const SEQUENCE_DATA_TYPE: u16 = 0x16;
/// File type of the stress file.
const STRESS_TYPE: u16 = 0x10;
/// File type of the legacy TruSleep period file.
const SLEEP_STATE_TYPE: u16 = 0x0e;
/// File type of the raw sleep PPG/ACC file.
const SLEEP_DATA_TYPE: u16 = 0x0f;
/// File type of the ECG analysis file.
const ECG_TYPE: u16 = 0x18;
/// File type of a workout GPS track.
const GPS_TYPE: u16 = 0x11;
/// File type of a workout PDR track.
const PDR_TYPE: u16 = 0x12;

/// One acknowledged transfer, recorded when the client sends `2C/06` or `0A/06`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedFile {
    /// File name the transfer used.
    pub name: String,
    /// `2C` file id; `None` for the old-sync path, which has no file id.
    pub file_id: Option<u8>,
    /// Status byte (`02` for `2C/06`, `06` for `0A/06`); 1 means OK.
    pub status: u8,
}

/// A file the client initialised and may still be pulling blocks from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingFile {
    file_id: u8,
    name: String,
    file_type: u16,
    data: Vec<u8>,
}

/// State of one `0A` exchange: the initialised name list.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LegacySession {
    names: Vec<String>,
    current: Option<String>,
}

/// What the dataset can offer for a `2C/01` or `0A/03` request.
enum Content {
    /// The watch has bytes for this request.
    Data(Vec<u8>),
    /// The watch has no file: the reply carries no file id (Fit 4 quirk 7).
    Missing,
    /// The request is not served in this configuration (ECG on the observed Fit 4).
    Unsupported,
}

/// Serves new-sync (`0x2C`) and old-sync (`0x0A`) file transfers from the dataset.
pub struct FilesResponder {
    dataset: Arc<SimDataset>,
    replay: Option<Arc<ReplayStore>>,
    slice_size: u16,
    ecg_enabled: bool,
    next_file_id: u8,
    pending: Option<PendingFile>,
    legacy: Option<LegacySession>,
    completed: Vec<CompletedFile>,
}

impl FilesResponder {
    /// Creates the responder over the shared dataset at the negotiated slice size.
    ///
    /// `slice_size` is the link's slice from `01/01` (1022 on the Fit 4, 256 in the simulator's
    /// small-frame tests); it sets the `2C/03` block size and the push size.
    #[must_use]
    pub fn new(dataset: Arc<SimDataset>, slice_size: u16) -> Self {
        Self {
            dataset,
            replay: None,
            slice_size: slice_size.max(u16::try_from(PUSH_HEADER_LEN).unwrap_or(6) + 1),
            ecg_enabled: false,
            next_file_id: 1,
            pending: None,
            legacy: None,
            completed: Vec::new(),
        }
    }

    /// Enables or disables the ECG file.
    ///
    /// The observed Fit 4 has no ECG service and no bit 106, so a request is normally refused.
    /// A scenario that advertises ECG calls this with `true`.
    #[must_use]
    pub fn with_ecg(mut self, enabled: bool) -> Self {
        self.ecg_enabled = enabled;
        self
    }

    /// Serves the user's raw files for the names replay holds, and the generated dataset for the
    /// rest (lane R, [`ReplayStore`]).
    ///
    /// Replay matches by request name. A replayed `ecg_analysis_data.bin` is served even when the
    /// capability map does not advertise ECG: the captured run proves the watch had the file.
    #[must_use]
    pub fn with_replay(mut self, replay: Arc<ReplayStore>) -> Self {
        self.replay = Some(replay);
        self
    }

    /// Transfers the client acknowledged with `2C/06` or `0A/06`, in order.
    #[must_use]
    pub fn completed(&self) -> &[CompletedFile] {
        &self.completed
    }

    /// Largest block a client may request in `2C/04`.
    #[must_use]
    pub fn max_block_size(&self) -> u32 {
        u32::from(self.slice_size)
    }

    /// Bytes per `2C/05` push: one slice minus the push header, so a push is one frame.
    #[must_use]
    pub fn burst_size(&self) -> u16 {
        self.slice_size
            .saturating_sub(u16::try_from(PUSH_HEADER_LEN).unwrap_or(6))
            .max(1)
    }

    /// New-sync handler for service `0x2C`.
    fn new_sync(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if !(0x01..=0x06).contains(&request.command) {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }
        Some(match request.command {
            0x01 => vec![self.init(request)],
            0x03 => vec![self.info(request)],
            0x04 => self.block(request),
            0x06 => {
                self.complete(request);
                Vec::new()
            }
            // 2C/02 and 2C/07 are hash and watch-initiated uploads, which the CLI never sends.
            _ => vec![error_reply(request, RESULT_NO_DATA)],
        })
    }

    /// `2C/01`: name, type, `05`/`06` window and optional `0C` dictionary id in; file id and
    /// size out.
    fn init(&mut self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(name) = request_string(&tlv, 0x01) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(file_type) = tlv.first(0x02).and_then(be_int) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let file_type = u16::try_from(file_type).unwrap_or(0xffff);

        match self.content(&name, file_type) {
            Content::Data(data) => {
                let file_id = self.take_file_id();
                let size = u32::try_from(data.len()).unwrap_or(u32::MAX);
                self.pending = Some(PendingFile {
                    file_id,
                    name: name.clone(),
                    file_type,
                    data,
                });
                Message::new(
                    0x2c,
                    0x01,
                    Tlv::encode(&[
                        TlvField::new(0x01, name.into_bytes()),
                        TlvField::new(0x02, [u8::try_from(file_type).unwrap_or(0)]),
                        TlvField::new(0x03, [file_id]),
                        TlvField::new(0x04, be32(size)),
                    ]),
                )
            }
            Content::Missing => {
                // Fit 4 quirk 7: the reply stops after the type, so the client cannot send a
                // block request and reports the error for this file only.
                self.pending = None;
                Message::new(
                    0x2c,
                    0x01,
                    Tlv::encode(&[
                        TlvField::new(0x01, name.into_bytes()),
                        TlvField::new(0x02, [u8::try_from(file_type).unwrap_or(0)]),
                    ]),
                )
            }
            Content::Unsupported => error_reply(request, RESULT_NO_DATA),
        }
    }

    /// `2C/03`: file id in; timeout, burst size, max block size and the plaintext flag out.
    fn info(&mut self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(file_id) = tlv.first(0x01).and_then(be_int) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(pending) = self
            .pending
            .as_ref()
            .filter(|pending| u32::from(pending.file_id) == file_id)
        else {
            return error_reply(request, RESULT_NO_DATA);
        };
        Message::new(
            0x2c,
            0x03,
            Tlv::encode(&[
                TlvField::new(0x01, [pending.file_id]),
                TlvField::new(0x02, [FILE_TIMEOUT_SECONDS]),
                TlvField::new(0x03, be16(self.burst_size())),
                TlvField::new(0x04, be32(self.max_block_size())),
                // The block request may be encrypted; the observed value was not recorded.
                TlvField::new(0x05, [0x00]),
            ]),
        )
    }

    /// `2C/04`: no direct reply; the answer is a burst of `2C/05` pushes.
    fn block(&mut self, request: &Message) -> Vec<Message> {
        let Some(tlv) = request_tlv(request) else {
            return Vec::new();
        };
        let Some(file_id) = tlv.first(0x01).and_then(be_int) else {
            return Vec::new();
        };
        let Some(offset) = tlv.first(0x02).and_then(be_int) else {
            return Vec::new();
        };
        let Some(size) = tlv.first(0x03).and_then(be_int) else {
            return Vec::new();
        };
        let Some(pending) = self
            .pending
            .as_ref()
            .filter(|pending| u32::from(pending.file_id) == file_id)
        else {
            return Vec::new();
        };
        if pending.file_type == SEQUENCE_DATA_TYPE {
            // Fit 4 quirk 2: the dictionary id is required on every block request.
            if tlv.first(0x04).and_then(be_int) != Some(TRU_SLEEP_DICT_ID) {
                return Vec::new();
            }
        }
        if size == 0 || size == u32::MAX || offset == u32::MAX {
            return Vec::new();
        }

        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        if start >= pending.data.len() {
            return Vec::new();
        }
        let requested = usize::try_from(size.min(MAX_REQUESTED_BLOCK)).unwrap_or(0);
        let length = requested.min(pending.data.len() - start);
        let burst = usize::from(self.burst_size());
        let mut pushes = Vec::new();
        let mut sent = 0;
        while sent < length {
            let chunk_len = (length - sent).min(burst);
            let chunk_start = start + sent;
            let mut payload = Vec::with_capacity(PUSH_HEADER_LEN + chunk_len);
            payload.push(pending.file_id);
            payload.extend_from_slice(&be32(u32::try_from(chunk_start).unwrap_or(0)));
            payload.push(0);
            payload.extend_from_slice(&pending.data[chunk_start..chunk_start + chunk_len]);
            pushes.push(Message::new(0x2c, 0x05, payload));
            sent += chunk_len;
        }
        pushes
    }

    /// `2C/06`: file id and status; the client has finished this transfer.
    fn complete(&mut self, request: &Message) {
        let Some(tlv) = request_tlv(request) else {
            return;
        };
        let Some(file_id) = tlv.first(0x01).and_then(be_int) else {
            return;
        };
        let Some(name) = self
            .pending
            .as_ref()
            .filter(|pending| u32::from(pending.file_id) == file_id)
            .map(|pending| pending.name.clone())
        else {
            return;
        };
        let status = tlv.first(0x02).and_then(be_int).unwrap_or(0);
        self.completed.push(CompletedFile {
            name,
            file_id: u8::try_from(file_id).ok(),
            status: u8::try_from(status).unwrap_or(0),
        });
        self.pending = None;
    }

    /// Old-sync handler for service `0x0A`.
    fn old_sync(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        if !(0x01..=0x06).contains(&request.command) {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }
        Some(match request.command {
            0x01 => vec![self.legacy_init(request)],
            0x02 => vec![self.legacy_parameters()],
            0x03 => vec![self.legacy_info(request)],
            0x04 => self.legacy_block(request),
            0x06 => {
                self.legacy_complete();
                Vec::new()
            }
            _ => vec![error_reply(request, RESULT_NO_DATA)],
        })
    }

    /// `0A/01`: sleep (`02 = 1`) or RRI (`02 = 4`) in; the `;`-separated name list out.
    fn legacy_init(&mut self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let kind = tlv.first(0x02).and_then(be_int).unwrap_or(0);
        let names: &[&str] = match kind {
            0x01 => &["sleep_state.bin", "sleep_data.bin"],
            0x04 => &["rrisqi_data.bin"],
            _ => return error_reply(request, RESULT_NO_DATA),
        };
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        self.legacy = Some(LegacySession {
            current: names.first().cloned(),
            names,
        });
        Message::new(
            0x0a,
            0x01,
            Tlv::encode(&[TlvField::new(0x01, self.legacy_names().into_bytes())]),
        )
    }

    /// `0A/02`: packet size, block size and timeout; the request's file kind is accepted as sent.
    fn legacy_parameters(&self) -> Message {
        Message::new(
            0x0a,
            0x02,
            Tlv::encode(&[
                TlvField::new(0x01, b"1.0".to_vec()),
                TlvField::new(0x02, [0x00]),
                TlvField::new(0x03, be16(LEGACY_BURST_SIZE)),
                TlvField::new(0x04, be16(LEGACY_BLOCK_SIZE)),
                TlvField::new(0x05, be16(u16::from(FILE_TIMEOUT_SECONDS))),
            ]),
        )
    }

    /// `0A/03`: file name in; the file length out.
    fn legacy_info(&mut self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let Some(name) = request_string(&tlv, 0x01) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        if !self.legacy_has(&name) {
            return error_reply(request, RESULT_NO_DATA);
        }
        let data = match self.content(&name, legacy_type(&name)) {
            Content::Data(data) => data,
            _ => return error_reply(request, RESULT_NO_DATA),
        };
        if let Some(legacy) = self.legacy.as_mut() {
            legacy.current = Some(name);
        }
        Message::new(
            0x0a,
            0x03,
            Tlv::encode(&[TlvField::new(
                0x02,
                be32(u32::try_from(data.len()).unwrap_or(u32::MAX)),
            )]),
        )
    }

    /// `0A/04`: `7F` OK (no direct data), then `0A/05` pushes numbered from zero per block.
    fn legacy_block(&mut self, request: &Message) -> Vec<Message> {
        let Some(tlv) = request_tlv(request) else {
            return Vec::new();
        };
        let Some(name) = request_string(&tlv, 0x01) else {
            return Vec::new();
        };
        if !self.legacy_has(&name) {
            return Vec::new();
        }
        let Some(offset) = tlv.first(0x02).and_then(be_int) else {
            return Vec::new();
        };
        let Some(size) = tlv.first(0x03).and_then(be_int) else {
            return Vec::new();
        };
        if size == 0 || size == u32::MAX || offset == u32::MAX {
            return Vec::new();
        }
        let data = match self.content(&name, legacy_type(&name)) {
            Content::Data(data) => data,
            _ => return Vec::new(),
        };
        let start = usize::try_from(offset).unwrap_or(usize::MAX);
        if start >= data.len() {
            return Vec::new();
        }
        let requested = usize::try_from(size.min(MAX_REQUESTED_BLOCK)).unwrap_or(0);
        let length = requested.min(data.len() - start);
        let burst = usize::from(LEGACY_BURST_SIZE);

        let mut replies = vec![Message::new(
            0x0a,
            0x04,
            Tlv::encode(&[TlvField::new(0x7f, be32(RESULT_OK))]),
        )];
        let mut sent = 0;
        let mut number = 0_u8;
        while sent < length {
            let chunk_len = (length - sent).min(burst);
            let chunk_start = start + sent;
            let mut payload = Vec::with_capacity(1 + chunk_len);
            payload.push(number);
            payload.extend_from_slice(&data[chunk_start..chunk_start + chunk_len]);
            replies.push(Message::new(0x0a, 0x05, payload));
            sent += chunk_len;
            number = number.wrapping_add(1);
        }
        replies
    }

    /// `0A/06`: the client finished the current old-sync file.
    fn legacy_complete(&mut self) {
        let Some(legacy) = self.legacy.as_ref() else {
            return;
        };
        let Some(name) = legacy.current.clone() else {
            return;
        };
        self.completed.push(CompletedFile {
            name,
            file_id: None,
            status: 1,
        });
    }

    /// The name list of the current old-sync session, joined with `;`.
    fn legacy_names(&self) -> String {
        self.legacy
            .as_ref()
            .map(|legacy| legacy.names.join(";"))
            .unwrap_or_default()
    }

    /// True when the current old-sync session offered `name`.
    fn legacy_has(&self, name: &str) -> bool {
        self.legacy
            .as_ref()
            .is_some_and(|legacy| legacy.names.iter().any(|entry| entry == name))
    }

    /// Bytes the dataset holds for a request, if any.
    ///
    /// A raw file from replay wins over the generated one; the replay store only answers names
    /// the run captured, so every other request keeps the dataset.
    fn content(&self, name: &str, file_type: u16) -> Content {
        if let Some(data) = self.replay.as_ref().and_then(|replay| replay.file(name)) {
            return Content::Data(data.to_vec());
        }
        match (file_type, name) {
            (SEQUENCE_DATA_TYPE, "sequence_data") => {
                Content::Data(generate::sequence_data(&self.dataset))
            }
            (STRESS_TYPE, "rrisqi_data.bin") => Content::Data(generate::stress(&self.dataset)),
            (SLEEP_STATE_TYPE, "sleep_state.bin") => {
                Content::Data(generate::sleep_state(&self.dataset))
            }
            (SLEEP_DATA_TYPE, "sleep_data.bin") => {
                Content::Data(generate::sleep_data(&self.dataset))
            }
            (ECG_TYPE, "ecg_analysis_data.bin") if self.ecg_enabled => {
                Content::Data(generate::ecg(&self.dataset))
            }
            (ECG_TYPE, "ecg_analysis_data.bin") => Content::Unsupported,
            (GPS_TYPE, _) => workout_file(name, "_gps.bin", &self.dataset, generate::gps),
            (PDR_TYPE, _) => self.pdr_file(name),
            _ => Content::Unsupported,
        }
    }

    /// PDR files honour the observed missing-file quirk before generating any bytes.
    fn pdr_file(&self, name: &str) -> Content {
        let Some(workout) = workout_from_name(name, "_pdr.bin", &self.dataset) else {
            return Content::Unsupported;
        };
        if workout.pdr_file_missing {
            return Content::Missing;
        }
        let data = generate::pdr(workout);
        if data.is_empty() {
            Content::Missing
        } else {
            Content::Data(data)
        }
    }

    /// Allocates the next file id, skipping zero.
    fn take_file_id(&mut self) -> u8 {
        let file_id = self.next_file_id;
        let next = self.next_file_id.wrapping_add(1);
        self.next_file_id = if next == 0 { 1 } else { next };
        file_id
    }
}

impl Responder for FilesResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        match request.service {
            0x2c => self.new_sync(request, context),
            0x0a => self.old_sync(request, context),
            _ => None,
        }
    }
}

/// Looks a `<number>_gps.bin` name up and encodes it, if the workout has a track.
fn workout_file(
    name: &str,
    suffix: &str,
    dataset: &SimDataset,
    encode: fn(&WorkoutTruth) -> Vec<u8>,
) -> Content {
    let Some(workout) = workout_from_name(name, suffix, dataset) else {
        return Content::Unsupported;
    };
    let data = encode(workout);
    if data.is_empty() {
        Content::Missing
    } else {
        Content::Data(data)
    }
}

/// Splits `<number><suffix>` and looks the workout up by number.
fn workout_from_name<'a>(
    name: &str,
    suffix: &str,
    dataset: &'a SimDataset,
) -> Option<&'a WorkoutTruth> {
    let number = name.strip_suffix(suffix)?;
    let number = u16::try_from(number.parse::<u32>().ok()?).ok()?;
    dataset.workout(number)
}

/// Reads a UTF-8 string tag.
fn request_string(tlv: &Tlv, tag: u8) -> Option<String> {
    tlv.first(tag)
        .and_then(|value| std::str::from_utf8(value).ok())
        .map(str::to_owned)
}

/// File type the old-sync path uses for a name.
fn legacy_type(name: &str) -> u16 {
    match name {
        "sleep_state.bin" => SLEEP_STATE_TYPE,
        "sleep_data.bin" => SLEEP_DATA_TYPE,
        "rrisqi_data.bin" => STRESS_TYPE,
        _ => 0xffff,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fixed dataset clock so the unit tests never depend on the wall clock.
    fn dataset() -> Arc<SimDataset> {
        let now = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap_or_default();
        Arc::new(SimDataset::generate(1, now))
    }

    #[test]
    fn burst_size_leaves_room_for_the_push_header() {
        let responder = FilesResponder::new(dataset(), 1022);
        assert_eq!(responder.max_block_size(), 1022);
        assert_eq!(responder.burst_size(), 1016);
        let small = FilesResponder::new(dataset(), 256);
        assert_eq!(small.max_block_size(), 256);
        assert_eq!(small.burst_size(), 250);
    }

    #[test]
    fn legacy_type_covers_the_old_sync_names() {
        assert_eq!(legacy_type("sleep_state.bin"), 0x0e);
        assert_eq!(legacy_type("sleep_data.bin"), 0x0f);
        assert_eq!(legacy_type("rrisqi_data.bin"), 0x10);
    }
}
