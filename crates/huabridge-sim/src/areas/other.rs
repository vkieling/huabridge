//! Alarms, watchfaces, apps, music and contacts responders.
//!
//! Values keep the documented shape with synthetic counts: no event alarms and no smart alarm,
//! 12 installed watchfaces with display names, 3 applications with platform parameters, no music
//! stored (`frameCount = 0`, one empty playlist) and no contacts service (`0x03` is absent, so
//! `03/02` is left for the engine to refuse).
//!
//! The account pushes the watch emits right after `1a/05` (`37/04` DataSync DictData and `0f/04`
//! Weather) are exposed by [`account_pushes`] for the engine to append to that reply's batch
//! (`docs/fit4-connection-flow.md`, "Unsolicited pushes arrive in the same read batch").

use std::sync::Arc;

use huabridge_proto::crypto::primitives::sha256;
use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use super::{
    RESULT_NO_DATA, RESULT_OK, be_int, be16, be32, container, error_reply, request_tlv,
    session_too_long,
};
use crate::dataset::SimDataset;
use crate::engine::{
    MusicMetadataTiming, MusicStoredName, UploadCutoff, UploadResume, UploadResumeMode, UploadRound,
};
use crate::{Responder, SimContext};

/// Installed watchfaces in the synthetic library.
pub const WATCHFACE_COUNT: usize = 12;
/// Watchface screen width reported by `27/01`.
pub const WATCHFACE_WIDTH: u16 = 390;
/// Watchface screen height reported by `27/01`.
pub const WATCHFACE_HEIGHT: u16 = 450;
/// Watchface `maxVersion` string.
pub const WATCHFACE_MAX_VERSION: &str = "2.0";
/// Watchface `otherVersions` string.
pub const WATCHFACE_OTHER_VERSIONS: &str = "1.0;1.1";
/// Watchface file type reported by `27/01`.
pub const WATCHFACE_FILE_TYPE: u8 = 1;
/// Watchface sort order reported by `27/01`.
pub const WATCHFACE_SORT: u8 = 2;
/// Face version every synthetic face reports.
pub const WATCHFACE_FACE_VERSION: &str = "1.0";

/// Applications in the synthetic library.
pub const APP_COUNT: usize = 3;

/// Platform parameters the observed watch reports through `2A/06`.
pub const APP_PLATFORM_TYPE: u8 = 1;
/// Android API level reported by `2A/06`.
pub const APP_OS_API_LEVEL: u8 = 10;
/// Platform version string.
pub const APP_OS_VERSION: &str = "5.1";
/// Screen shape.
pub const APP_SCREEN_SHAPE: &str = "round";
/// Screen width reported by `2A/06`.
pub const APP_WIDTH: u16 = 390;
/// Screen height reported by `2A/06`.
pub const APP_HEIGHT: u16 = 450;
/// Build level.
pub const APP_BUILD_LEVEL: u8 = 2;
/// Build type.
pub const APP_BUILD_TYPE: &str = "user";

/// Music frames the observed Fit 4 reports: nothing is stored (`docs/data/fit4-observed.md`).
pub const MUSIC_FRAME_COUNT: u16 = 0;
/// Free music space reported by `25/04`, in megabytes.
pub const MUSIC_AVAILABLE_SPACE: u32 = 4_198;
/// Format bits reported by `25/04`: mp3, aac, wav and flac.
pub const MUSIC_FORMAT_BITS: u8 = 0x0f;
/// Music slots reported by `25/04`.
pub const MUSIC_MAX_COUNT: u16 = 100;
/// Stored tracks, matching [`MUSIC_FRAME_COUNT`].
pub const MUSIC_CURRENT_COUNT: u16 = 0;

/// The single empty playlist the observed watch keeps (`docs/data/fit4-observed.md`).
pub const PLAYLIST_ID: u16 = 1;
/// Playlist display name.
pub const PLAYLIST_NAME: &str = "Favourites";

/// One track the virtual watch reports through `25/05`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicTrackModel {
    /// Tag `04`: track index on the watch.
    pub index: u16,
    /// Tag `05`: title.
    pub title: String,
    /// Tag `06`: artist.
    pub artist: String,
    /// Tag `07`: file name on the watch.
    pub file: String,
}

/// One playlist the virtual watch reports through `25/06`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicPlaylistModel {
    /// Tag `03`: playlist id.
    pub id: u16,
    /// Tag `04`: playlist name.
    pub name: String,
    /// Tag `05`: number of frames in the playlist.
    pub frame_count: u16,
}

/// What the virtual watch's music storage reports through `25/04`, `25/05` and `25/06`.
///
/// The default is the observed Fit 4 (`frameCount = 0`, no tracks, one empty playlist). Tests that
/// need a non-empty library set `SimConfig::with_music_library`. The tracks are split evenly across
/// the announced [`frame_count`](Self::frame_count) pages, so a multi-page test gets distinct
/// tracks in wire order and the reader must ask for every page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicLibraryModel {
    /// Tag `01` of `25/04`: number of track pages.
    pub frame_count: u16,
    /// Tag `05` of `25/04`: the count the watch reports (its meaning is not fully understood).
    pub current_music_count: u16,
    /// Tracks returned in the `25/05` page.
    pub tracks: Vec<MusicTrackModel>,
    /// Playlists returned by `25/06`.
    pub playlists: Vec<MusicPlaylistModel>,
}

impl Default for MusicLibraryModel {
    fn default() -> Self {
        Self {
            frame_count: MUSIC_FRAME_COUNT,
            current_music_count: MUSIC_CURRENT_COUNT,
            tracks: Vec::new(),
            playlists: vec![MusicPlaylistModel {
                id: PLAYLIST_ID,
                name: PLAYLIST_NAME.to_owned(),
                frame_count: MUSIC_FRAME_COUNT,
            }],
        }
    }
}

impl MusicLibraryModel {
    /// The tracks on the page whose request carried this `startFrame`.
    ///
    /// The model announces `frame_count` pages, so its tracks are split evenly across them without
    /// losing any: one page serves the whole library, two pages two halves, and so on.
    fn page(&self, start_frame: u16) -> &[MusicTrackModel] {
        if self.tracks.is_empty() || self.frame_count == 0 {
            return &[];
        }
        let page_count = usize::from(self.frame_count);
        let per_page = self.tracks.len().div_ceil(page_count).max(1);
        let offset = usize::from(start_frame).saturating_mul(per_page);
        let end = offset.saturating_add(per_page).min(self.tracks.len());
        self.tracks.get(offset..end).unwrap_or(&[])
    }
}

/// Contact capacity returned by `03/02` on a watch that advertises the service.
///
/// The observed Fit 4 does not (`0x03` is absent), so this branch is unreachable for the default
/// dataset; 100 is the synthetic capacity the fixtures use.
pub const MAX_CONTACTS: u16 = 100;

/// File id the synthetic watch assigns in `28/03`.
pub const UPLOAD_FILE_ID: u8 = 1;
/// `28/04` protocol-version string.
pub const UPLOAD_PROTOCOL_VERSION: &str = "1.0";
/// Size of one `28/06` sub-packet the synthetic watch accepts.
pub const UPLOAD_UNIT_SIZE: u32 = 4_096;
/// `28/04` maximum apply data size.
pub const UPLOAD_MAX_APPLY_DATA_SIZE: u32 = 32_768;
/// `28/04` interval.
pub const UPLOAD_INTERVAL: u32 = 0;
/// Bytes the synthetic watch asks for per `28/05`.
pub const UPLOAD_CHUNK_SIZE: u32 = 4_096;
/// Song index the synthetic watch asks `25/09` for.
pub const UPLOAD_SONG_INDEX: u16 = 1;
/// Error code the synthetic watch reports for an invalid or mismatched upload.
pub const UPLOAD_ERROR_GENERIC: u32 = 140_009;
/// Error code for "file already exists" (`28/08`).
pub const UPLOAD_ERROR_EXISTS: u32 = 140_008;
/// `7f` code in the synthetic cut-off burst.
///
/// The live Fit 4 sent plaintext `28/06` frames carrying only a `7f` value, and the redacted trace
/// prints tags, not values (`docs/data/music-upload.md`). The simulator reuses the documented
/// session-too-long code rather than inventing a private one.
pub const UPLOAD_CUTOFF_CODE: u32 = 0x0001_86a4;
/// Frames in the cut-off burst; the live trace showed 15.
pub const UPLOAD_CUTOFF_FRAMES: usize = 15;

/// UUID name the virtual watch stores an uploaded file under, and reports in `25/09` tag `02`.
///
/// The 2026-11-23 live read listed the uploaded track as `file = <uuid>.mp3` although the host had
/// announced `sample-55s.mp3`, so a watch may report a name the host never sent. Obviously fake and
/// deterministic so tests can compare it.
pub const UPLOAD_STORED_NAME: &str = "3f6c1f9e-0000-4000-8000-000000000001.mp3";
/// Artist the virtual watch keeps for a track it stored without metadata.
///
/// Matches the live read's "unknown" artist; the watch fills its own default when the host never
/// sent `25/09` (`docs/data/music-upload.md`, "Track metadata").
pub const UPLOAD_UNKNOWN_ARTIST: &str = "unknown";

/// `28/06` sub-header: file id, packet index, 32-bit offset.
const CHUNK_HEADER_LEN: usize = 6;

/// Wide flag set of the first synthetic watchface: current, factory and editable.
const FACE_FLAGS_CURRENT: u8 = 0x01 | 0x02 | 0x08;
/// Factory-only flag set.
const FACE_FLAGS_FACTORY: u8 = 0x02;
/// Factory plus photo.
const FACE_FLAGS_PHOTO: u8 = 0x02 | 0x20;
/// Tag `05` bit 0: the face the watch shows.
const FACE_FLAG_CURRENT: u8 = 0x01;
/// Tag `05` bit 1: shipped with the watch; phase 3 never deletes it.
const FACE_FLAG_FACTORY: u8 = 0x02;
/// `27/03` operation `1`: make the named face current.
pub const WATCHFACE_OPERATION_ACTIVE: u32 = 1;
/// `27/03` operation `2`: remove a non-factory face.
pub const WATCHFACE_OPERATION_DELETE: u32 = 2;

/// What a virtual watch answers to `27/03` and whether it applies the operation.
///
/// The default answers `7f = 100000` and applies it. [`Self::CodeZero`] is the Fit 4's observed
/// activation acknowledgement (2026-11-25): `7f = 0` but the face really changes. The remaining
/// variants model a code that disagrees with the list, which the client must decide by re-reading
/// `27/02` instead of trusting the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WatchfaceOperationModel {
    /// `7f = 100000`, operation applied.
    #[default]
    Success,
    /// `7f = 0`, operation applied (the observed Fit 4 activation).
    CodeZero,
    /// A non-success `7f`, operation applied.
    NonSuccessApplied,
    /// `7f = 100000`, operation not applied.
    SuccessNotApplied,
    /// A non-success `7f`, operation not applied.
    NonSuccessNotApplied,
}

impl WatchfaceOperationModel {
    /// The `7f` code this model answers with.
    #[must_use]
    pub const fn code(self) -> u32 {
        match self {
            Self::Success | Self::SuccessNotApplied => RESULT_OK,
            Self::CodeZero => 0,
            Self::NonSuccessApplied | Self::NonSuccessNotApplied => RESULT_NO_DATA,
        }
    }

    /// True when the virtual watch changes its list for the operation.
    #[must_use]
    pub const fn applies(self) -> bool {
        matches!(
            self,
            Self::Success | Self::CodeZero | Self::NonSuccessApplied
        )
    }
}

/// What a virtual watch echoes in a successful `25/08` reply.
///
/// The default is the documented behaviour: the reply carries `7f` and repeats the operation, the
/// playlist id and the music ids. [`Self::ResultCodeOnly`] models a watch that omits the `02`/`04`
/// echo, which the client accepts on the result code alone. [`Self::Different`]
/// names an item the request did not: the client must not report the requested delete.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MusicOperationEcho {
    /// `7f`, `01`, `02` and `04` exactly as requested.
    #[default]
    Requested,
    /// `7f` and `01` only, with no `02`/`04` echo.
    ResultCodeOnly,
    /// `7f` and `01`, but the item echo names something that was not requested.
    Different,
}

/// A `25/05` reply fault the client's page matcher must survive or classify.
///
/// The default answers every page with its echoed ordinal. The other values model a watch that
/// sends an unkeyed error after the first page, or a rejection with the matching ordinal; see
/// `docs/data/other.md`, "Page correlation".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MusicPageFault {
    /// Every page carries its data and matching ordinal.
    #[default]
    None,
    /// Page 0's batch also carries an ordinal-free non-success reply, which the host should skip
    /// on the next request rather than attribute to page 1.
    TrailingError,
    /// Page 1 (and later) carries only a non-success reply with the matching ordinal.
    MatchingError,
}

/// Answers alarms, watchfaces, apps, music, contacts and the music-upload handshake.
pub struct OtherResponder {
    dataset: Arc<SimDataset>,
    upload: Option<UploadState>,
    uploaded: Option<UploadedMusic>,
    /// Where this connection's upload is cut, when the fault is armed.
    cutoff: Option<UploadCutoff>,
    /// What a second `28/02` for a cut upload does, and where the bytes are kept.
    resume: Option<UploadResume>,
    /// `28/04` unit size and `28/05` request size this watch asks for.
    round: UploadRound,
    /// When this watch asks for the track metadata (`25/09`).
    metadata_timing: MusicMetadataTiming,
    /// What this watch calls the file it stored.
    stored_name: MusicStoredName,
    /// What `25/04`, `25/05` and `25/06` report.
    music_library: MusicLibraryModel,
    /// What a successful `25/08` echoes back.
    music_operation_echo: MusicOperationEcho,
    /// A deliberate `25/05` reply fault (see [`MusicPageFault`]).
    music_page_fault: MusicPageFault,
    /// The installed faces this watch reports and mutates through `27/03`.
    faces: Vec<Watchface>,
    /// How this watch answers and whether it applies an otherwise-valid `27/03`.
    watchface_operation: WatchfaceOperationModel,
    /// Make the first `27/02` after a `27/03` malformed, to exercise the re-read failure.
    watchface_reread_fault: bool,
    /// Set when a `27/03` was answered and the next `27/02` must be malformed.
    watchface_reread_pending: bool,
    /// Event alarms this watch reports through `08/03` and replaces through `08/01`.
    event_alarms: Vec<EventAlarmModel>,
    /// What this watch does with a valid `08/01`.
    alarm_write: AlarmWriteModel,
}

/// In-flight `28` upload state.
#[derive(Debug, Clone)]
struct UploadState {
    file_name: String,
    /// What the watch calls the stored file, and reports in `25/09` tag `02`.
    stored_name: String,
    declared_size: u32,
    file_id: u8,
    expected_hash: Option<[u8; 32]>,
    bytes: Vec<u8>,
    title: Option<String>,
    artist: Option<String>,
    song_index: Option<u16>,
    /// When this watch asks for the metadata, and whether it already did.
    timing: MusicMetadataTiming,
    /// Set once the `25/09` request went out after the completion, so the answer records the track.
    awaiting_metadata: bool,
    /// Set once this connection sent its cut-off burst; later `28` requests get no reply.
    stalled: bool,
    /// Bytes already stored when this connection announced the file.
    connection_start: usize,
    /// End offset of the range the last `28/05` asked for.
    ///
    /// The host answers one request with `ceil(request / unit_size)` sub-packets, so the next
    /// request goes out only once this range is stored. With unit 4,096 and a 4,096 request that
    /// is every single chunk; with the Fit 4's 935-byte unit and 7,480-byte range it is every
    /// eighth sub-packet.
    round_end: usize,
}

/// One music file the synthetic watch received, kept for the tests to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadedMusic {
    /// File name from `28/02`.
    pub file_name: String,
    /// File name the watch stored it under, from `25/09` tag `02`.
    pub stored_name: String,
    /// Title from `25/09`, or the watch's own default (the stored name's stem).
    pub title: String,
    /// Artist from `25/09`, or [`UPLOAD_UNKNOWN_ARTIST`].
    pub artist: String,
    /// Size from `28/02`.
    pub declared_size: u32,
    /// SHA-256 from `28/03`.
    pub expected_hash: [u8; 32],
    /// Bytes received in `28/06` payloads.
    pub bytes: Vec<u8>,
    /// Song index from `25/09`, `None` when the watch never asked for metadata.
    pub song_index: Option<u16>,
}

impl OtherResponder {
    /// Creates the responder over the shared dataset.
    #[must_use]
    pub fn new(dataset: Arc<SimDataset>) -> Self {
        Self {
            dataset,
            upload: None,
            uploaded: None,
            cutoff: None,
            resume: None,
            round: UploadRound::default(),
            metadata_timing: MusicMetadataTiming::default(),
            stored_name: MusicStoredName::default(),
            music_library: MusicLibraryModel::default(),
            music_operation_echo: MusicOperationEcho::default(),
            music_page_fault: MusicPageFault::default(),
            faces: watchfaces(),
            watchface_operation: WatchfaceOperationModel::default(),
            watchface_reread_fault: false,
            watchface_reread_pending: false,
            event_alarms: Vec::new(),
            alarm_write: AlarmWriteModel::default(),
        }
    }

    /// Arms the live cut-off and the resume behaviour this watch plays.
    #[must_use]
    pub fn with_upload(
        mut self,
        cutoff: Option<UploadCutoff>,
        resume: Option<UploadResume>,
    ) -> Self {
        self.cutoff = cutoff;
        self.resume = resume;
        self
    }

    /// Sets the `28/04` unit size and `28/05` request size this watch asks for.
    ///
    /// The default is the synthetic 4,096-byte pair; [`UploadRound::FIT_4`] plays the live watch's
    /// eight 935-byte sub-packets per request.
    #[must_use]
    pub const fn with_upload_round(mut self, round: UploadRound) -> Self {
        self.round = round;
        self
    }

    /// Sets when this watch asks for the track metadata and what it calls the stored file
    /// ([`MusicMetadataTiming`], [`MusicStoredName`]).
    #[must_use]
    pub const fn with_music_metadata(
        mut self,
        timing: MusicMetadataTiming,
        stored_name: MusicStoredName,
    ) -> Self {
        self.metadata_timing = timing;
        self.stored_name = stored_name;
        self
    }

    /// Replaces what `25/04`, `25/05` and `25/06` report.
    ///
    /// The default is the observed empty Fit 4 library; a test sets a non-empty model to check the
    /// reader, persistence and view model against tracks that really came over the simulated wire.
    #[must_use]
    pub fn with_music_library(mut self, library: MusicLibraryModel) -> Self {
        self.music_library = library;
        self
    }

    /// Sets what a successful `25/08` echoes back ([`MusicOperationEcho`]).
    #[must_use]
    pub const fn with_music_operation_echo(mut self, echo: MusicOperationEcho) -> Self {
        self.music_operation_echo = echo;
        self
    }

    /// Arms a deliberate `25/05` reply fault ([`MusicPageFault`]).
    #[must_use]
    pub const fn with_music_page_fault(mut self, fault: MusicPageFault) -> Self {
        self.music_page_fault = fault;
        self
    }

    /// Replaces the installed faces `27/02` and `27/06` report and `27/03` mutates.
    ///
    /// The default is the synthetic face list; a test can seed a user face (no factory bit) to
    /// exercise a successful delete, or a different flag mix.
    #[must_use]
    pub fn with_watchfaces(mut self, faces: Vec<Watchface>) -> Self {
        self.faces = faces;
        self
    }

    /// Sets how this watch answers `27/03` and whether it applies it
    /// ([`WatchfaceOperationModel`]).
    #[must_use]
    pub const fn with_watchface_operation(mut self, model: WatchfaceOperationModel) -> Self {
        self.watchface_operation = model;
        self
    }

    /// Makes the first `27/02` after a `27/03` malformed.
    #[must_use]
    pub const fn with_watchface_reread_fault(mut self, fault: bool) -> Self {
        self.watchface_reread_fault = fault;
        self
    }

    /// The installed faces after any `27/03` this connection applied.
    #[must_use]
    pub fn watchfaces(&self) -> &[Watchface] {
        &self.faces
    }

    /// Replaces the event alarms `08/03` reports and `08/01` replaces.
    #[must_use]
    pub fn with_event_alarms(mut self, alarms: Vec<EventAlarmModel>) -> Self {
        self.event_alarms = alarms;
        self
    }

    /// Sets what this watch does with a valid `08/01` ([`AlarmWriteModel`]).
    #[must_use]
    pub const fn with_alarm_write(mut self, model: AlarmWriteModel) -> Self {
        self.alarm_write = model;
        self
    }

    /// The event alarms after any `08/01` this connection applied.
    #[must_use]
    pub fn event_alarms(&self) -> &[EventAlarmModel] {
        &self.event_alarms
    }

    /// Pushes the engine appends to the `1a/05` reply's batch.
    #[must_use]
    pub fn account_pushes(&self) -> Vec<Message> {
        account_pushes()
    }

    /// The last music file the watch accepted, if any.
    #[must_use]
    pub fn uploaded_music(&self) -> Option<&UploadedMusic> {
        self.uploaded.as_ref()
    }

    /// The stored library `25/04`, `25/05` and `25/06` would report after any deletes.
    #[must_use]
    pub fn music_library(&self) -> &MusicLibraryModel {
        &self.music_library
    }
}

/// `37/04` DataSync DictData followed by `0f/04` Weather.
///
/// The two pushes arrive in the same read batch as the `1a/05` reply
/// (`docs/fit4-connection-flow.md`); the CLI lists them as always-ignorable unsolicited messages,
/// so their bodies are not decoded and are left empty here rather than guessed.
#[must_use]
pub fn account_pushes() -> Vec<Message> {
    vec![
        Message::new(0x37, 0x04, Vec::new()),
        Message::new(0x0f, 0x04, Vec::new()),
    ]
}

/// What the virtual watch puts in the `1a/05` reply body.
///
/// The live reply was never captured (`docs/fit4-connection-flow.md`, open points), so
/// [`Self::Empty`] stays the default and models the unknown honestly. [`Self::Synthetic`] exists
/// only so the diagnostic evidence run (`docs/evidence.md`) can prove it records a TLV reply's
/// tags, lengths and value classes end to end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AccountReplyModel {
    /// An empty TLV body, the observed gap.
    #[default]
    Empty,
    /// A synthetic, obviously fake TLV: one empty field, one zero word and the `7f` OK code.
    ///
    /// The bytes are protocol placeholders, never a health value, id or timestamp.
    Synthetic,
}

/// Builds the `1a/05` reply body for a model.
#[must_use]
pub fn account_reply_body(model: AccountReplyModel) -> Vec<u8> {
    match model {
        AccountReplyModel::Empty => Vec::new(),
        AccountReplyModel::Synthetic => Tlv::encode(&[
            TlvField::new(0x01, Vec::new()),
            TlvField::new(0x02, vec![0_u8; 4]),
            TlvField::new(0x7f, 0x0001_86a0_u32.to_be_bytes().to_vec()),
        ]),
    }
}

/// One installed watchface from `27/02`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watchface {
    /// File name (`03`).
    pub file_name: String,
    /// Version string (`04`).
    pub version: String,
    /// Type bit set (`05`): 1 current, 2 factory, 8 editable, 16 video, 32 photo, 64 trial,
    /// 128 kaleidoscope.
    pub type_flags: u8,
    /// Expanded type (`07`).
    pub expanded_type: u8,
    /// Display name returned by `27/06`.
    pub display_name: String,
}

impl Watchface {
    /// Builds the `index`-th synthetic face.
    #[must_use]
    pub fn synthetic(index: usize) -> Self {
        let type_flags = match index {
            0 => FACE_FLAGS_CURRENT,
            2 => FACE_FLAGS_PHOTO,
            _ => FACE_FLAGS_FACTORY,
        };
        Self {
            file_name: format!("face{:03}.hwt", index + 1),
            version: WATCHFACE_FACE_VERSION.to_owned(),
            type_flags,
            expanded_type: 0,
            display_name: format!("Synthetic Face {:02}", index + 1),
        }
    }
}

/// The synthetic installed faces, in listing order.
#[must_use]
pub fn watchfaces() -> Vec<Watchface> {
    (0..WATCHFACE_COUNT).map(Watchface::synthetic).collect()
}

/// One event alarm the virtual watch holds, kept as its ordered TLV fields.
///
/// The simulator stores what a `08/01` write carried rather than a decoded copy, so a test can
/// prove the host preserved an unchanged item byte for byte, including tags the simulator itself
/// does not understand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventAlarmModel {
    /// Item fields, in wire order.
    pub fields: Vec<TlvField>,
}

impl EventAlarmModel {
    /// Builds a canonical `03`/`04`/`05`/`06`/`07` item.
    #[must_use]
    pub fn new(index: u8, enabled: bool, hour: u8, minute: u8, repeat: u8, name: &str) -> Self {
        Self {
            fields: vec![
                TlvField::new(0x03, vec![index]),
                TlvField::new(0x04, vec![u8::from(enabled)]),
                TlvField::new(0x05, vec![hour, minute]),
                TlvField::new(0x06, vec![repeat]),
                TlvField::new(0x07, name.as_bytes().to_vec()),
            ],
        }
    }

    /// Appends one field the client must preserve but not interpret.
    #[must_use]
    pub fn with_extra(mut self, tag: u8, value: impl Into<Vec<u8>>) -> Self {
        self.fields.push(TlvField::new(tag, value));
        self
    }

    /// Tag `03`: alarm slot index.
    #[must_use]
    pub fn index(&self) -> Option<u8> {
        self.fields
            .iter()
            .find(|field| field.tag == 0x03)
            .and_then(|field| field.value.first().copied())
    }

    /// The item's encoded TLV body.
    #[must_use]
    pub fn encode(&self) -> Vec<u8> {
        Tlv::encode(&self.fields)
    }
}

/// What this watch does with a valid `08/01` full-list write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlarmWriteModel {
    /// Apply the list and answer `7f = 100000`.
    #[default]
    Success,
    /// Apply the list but never answer, so the client's write request times out.
    TimeoutApplied,
    /// Answer `7f = 100000` but keep the old list, so the readback disagrees.
    SuccessNotApplied,
    /// Answer `7f = 100000` after dropping the last sibling, so the target matches but a sibling is
    /// missing.
    SuccessSiblingRemoved,
    /// Answer `7f = 100000` after adding an unknown field to the last sibling, so the target
    /// matches but a sibling changed.
    SuccessSiblingChanged,
    /// Answer `7f = 100000` after reversing the list, so index-addressed items are unchanged but
    /// wire order is not.
    SuccessReordered,
    /// Answer a non-success `7f` and keep the old list.
    Refused,
}

impl AlarmWriteModel {
    /// Whether this model applies the list.
    const fn applies(self) -> bool {
        !matches!(self, Self::SuccessNotApplied | Self::Refused)
    }

    /// The reply this model sends, if any.
    fn reply(self, request: &Message) -> Option<Message> {
        match self {
            Self::Success
            | Self::SuccessNotApplied
            | Self::SuccessSiblingRemoved
            | Self::SuccessSiblingChanged
            | Self::SuccessReordered => Some(error_reply(request, RESULT_OK)),
            Self::Refused => Some(error_reply(request, RESULT_NO_DATA)),
            Self::TimeoutApplied => None,
        }
    }
}

/// One installed application from `2A/03`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct App {
    /// Package name (`03`).
    pub package: String,
    /// Version string (`04`).
    pub version: String,
    /// Size in bytes (`05`).
    pub size: u32,
    /// Display name (`06`).
    pub name: String,
    /// Install time as epoch seconds (`07`).
    pub install_time: u32,
    /// Numeric version code (`09`).
    pub version_code: u16,
    /// Package type (`0D`).
    pub package_type: u8,
}

impl App {
    /// The synthetic application library.
    #[must_use]
    pub fn observed(dataset: &SimDataset) -> Vec<Self> {
        let installed = epoch_seconds(dataset).saturating_sub(30 * 24 * 60 * 60);
        vec![
            Self {
                package: "com.example.one".to_owned(),
                version: "1.0.0".to_owned(),
                size: 4_096,
                name: "Synthetic One".to_owned(),
                install_time: installed,
                version_code: 256,
                package_type: 1,
            },
            Self {
                package: "com.example.two".to_owned(),
                version: "2.0.0".to_owned(),
                size: 8_192,
                name: "Synthetic Two".to_owned(),
                install_time: installed.saturating_add(86_400),
                version_code: 512,
                package_type: 1,
            },
            Self {
                package: "com.example.three".to_owned(),
                version: "3.0.0".to_owned(),
                size: 12_288,
                name: "Synthetic Three".to_owned(),
                install_time: installed.saturating_add(2 * 86_400),
                version_code: 768,
                package_type: 1,
            },
        ]
    }
}

impl Responder for OtherResponder {
    fn handle(&mut self, request: &Message, context: &mut SimContext) -> Option<Vec<Message>> {
        let owned = match request.service {
            0x02 => [0x02, 0x05].contains(&request.command),
            0x08 => [0x01, 0x03, 0x04].contains(&request.command),
            0x27 => [0x01, 0x02, 0x03, 0x06].contains(&request.command),
            0x2a => [0x03, 0x06].contains(&request.command),
            0x25 => [0x04, 0x05, 0x06, 0x08, 0x09, 0x0d].contains(&request.command),
            0x28 => [0x02, 0x03, 0x04, 0x06, 0x07].contains(&request.command),
            // Contacts are only readable when the watch advertises the service at all; the
            // observed Fit 4 does not (`docs/data/fit4-observed.md`).
            0x03 => request.command == 0x02 && self.contacts_advertised(),
            _ => false,
        };
        if !owned {
            return None;
        }
        if let Some(replies) = session_too_long(request, context) {
            return Some(replies);
        }

        if request.service == 0x28 {
            return Some(self.upload_step(request));
        }
        if request.service == 0x25 && request.command == 0x09 {
            return Some(self.music_metadata(request));
        }
        if request.service == 0x25 && request.command == 0x08 {
            return Some(self.music_operation(request));
        }
        if request.service == 0x25 && request.command == 0x05 {
            return Some(self.music_page(request));
        }

        let reply = match (request.service, request.command) {
            (0x08, 0x01) => return Some(self.set_event_alarms(request)),
            (0x08, 0x03) => self.event_alarms_reply(),
            (0x08, 0x04) => self.smart_alarm(request),
            (0x27, 0x01) => watchface_parameters(context.model),
            (0x27, 0x02) => self.installed_watchfaces(),
            (0x27, 0x03) => return Some(vec![self.watchface_operation(request)]),
            (0x27, 0x06) => self.watchface_names(request),
            (0x2a, 0x06) => app_parameters(),
            (0x2a, 0x03) => installed_apps(&self.dataset),
            (0x25, 0x04) => self.music_parameters(),
            (0x25, 0x06) => self.playlists(),
            // The extended music parameters are a read; the observed watch answers with its
            // capabilities and this host only logs whether it answered, so the virtual watch
            // sends the generic OK (`docs/fit4-connection-flow.md`, "Init queue experiment").
            (0x25, 0x0d) => error_reply(request, RESULT_OK),
            // Notification capabilities and constraints: reads whose contents this host does not
            // parse yet. The capabilities reply's tag `01` is a bitmap whose bit 1 stays clear,
            // which is the state a host without prompt-push support expects.
            (0x02, 0x05) => Message::new(0x02, 0x05, Tlv::encode(&[TlvField::new(0x01, [0x00])])),
            (0x02, 0x02) => error_reply(request, RESULT_OK),
            (0x03, 0x02) => contact_capacity(),
            _ => return None,
        };
        Some(vec![reply])
    }
}

impl OtherResponder {
    /// True when `01/02`/`01/03` would advertise `03/02`; never on the observed Fit 4.
    fn contacts_advertised(&self) -> bool {
        self.dataset.capabilities.supports_command(0x03, 0x02)
    }

    /// Answers one `28` message from the watch's side, with every follow-up the request triggers.
    ///
    /// The order follows the documented upload: a file info creates the upload and
    /// asks for the hash, the hash reply triggers the consult (and the metadata request when the
    /// armed timing asks for it early), the consult ack triggers the first chunk request, each
    /// chunk triggers the next request until the file is complete, and the completion is followed
    /// by the watch's `28/07`. The metadata request (`25/09`) comes after the host's `28/07` ack by
    /// default, which is what the 2026-11-23 live run showed it needed.
    fn upload_step(&mut self, request: &Message) -> Vec<Message> {
        match request.command {
            0x02 => self.upload_file_info(request),
            0x03 => self.upload_hash(request),
            0x04 => self.upload_consult_ack(request),
            0x06 => self.upload_chunk(request),
            0x07 => self.upload_result(),
            _ => vec![upload_error(0)],
        }
    }

    /// `28/02`: create the upload, acknowledge it and ask the host for the file hash.
    fn upload_file_info(&mut self, request: &Message) -> Vec<Message> {
        let Some(tlv) = request_tlv(request) else {
            return vec![upload_error(0)];
        };
        let file_name = tlv
            .first(0x01)
            .and_then(|value| std::str::from_utf8(value).ok())
            .unwrap_or_default()
            .to_owned();
        let declared_size = tlv.first(0x02).and_then(be_int).unwrap_or(0);
        let file_type = tlv
            .first(0x03)
            .and_then(|value| value.first().copied())
            .unwrap_or(0);
        if file_name.is_empty() || file_type != 0x02 {
            return vec![Message::new(
                0x28,
                0x02,
                Tlv::encode(&[TlvField::new(0x7f, be32(RESULT_NO_DATA))]),
            )];
        }
        // A second announcement for a file an earlier connection left behind: resume it, forget it
        // or refuse it, depending on the armed behaviour. With no behaviour armed the watch has
        // forgotten the partial file, which is what a plain watch does.
        let mut stored = Vec::new();
        if let Some(resume) = self.resume.as_ref()
            && let Some(bytes) = resume.carry.matching(&file_name, declared_size)
        {
            match resume.mode {
                UploadResumeMode::Continue => stored = bytes,
                UploadResumeMode::Restart => resume.carry.clear(),
                UploadResumeMode::Refuse => {
                    return vec![Message::new(
                        0x28,
                        0x02,
                        Tlv::encode(&[TlvField::new(0x7f, be32(UPLOAD_ERROR_EXISTS))]),
                    )];
                }
            }
        }
        let mut bytes = stored;
        bytes.truncate(declared_size as usize);
        let bytes_len = bytes.len();
        let stored_name = match self.stored_name {
            MusicStoredName::Announced => file_name.clone(),
            MusicStoredName::Uuid => UPLOAD_STORED_NAME.to_owned(),
        };
        self.upload = Some(UploadState {
            file_name: file_name.clone(),
            stored_name,
            declared_size,
            file_id: UPLOAD_FILE_ID,
            expected_hash: None,
            bytes,
            title: None,
            artist: None,
            song_index: None,
            timing: self.metadata_timing,
            awaiting_metadata: false,
            stalled: false,
            connection_start: bytes_len,
            round_end: bytes_len,
        });
        vec![
            Message::new(
                0x28,
                0x02,
                Tlv::encode(&[TlvField::new(0x7f, be32(0x0001_86a0))]),
            ),
            Message::new(
                0x28,
                0x03,
                Tlv::encode(&[TlvField::new(0x01, vec![UPLOAD_FILE_ID])]),
            ),
        ]
    }

    /// `28/03`: store the hash, send the consult parameters and, when the armed timing asks before
    /// the completion, the metadata request.
    fn upload_hash(&mut self, request: &Message) -> Vec<Message> {
        let round = self.round;
        let Some(tlv) = request_tlv(request) else {
            return vec![upload_error(0)];
        };
        let Some(hash) = tlv
            .first(0x03)
            .and_then(|value| <[u8; 32]>::try_from(value).ok())
        else {
            return vec![upload_error(UPLOAD_FILE_ID)];
        };
        let Some(upload) = self.upload.as_mut() else {
            return vec![upload_error(0)];
        };
        upload.expected_hash = Some(hash);
        let mut replies = Vec::new();
        if upload.timing == MusicMetadataTiming::BeforeCompletion {
            replies.push(music_metadata_request(&upload.stored_name));
        }
        replies.push(Message::new(
            0x28,
            0x04,
            Tlv::encode(&[
                TlvField::new(0x01, vec![UPLOAD_FILE_ID]),
                TlvField::new(0x02, UPLOAD_PROTOCOL_VERSION.as_bytes().to_vec()),
                TlvField::new(0x03, be32(0)),
                TlvField::new(0x04, be32(0)),
                TlvField::new(0x05, be32(round.unit_size)),
                TlvField::new(0x06, be32(round.chunk_size)),
                TlvField::new(0x07, be32(UPLOAD_INTERVAL)),
                TlvField::new(
                    0x08,
                    be32(u32::try_from(upload.bytes.len()).unwrap_or(u32::MAX)),
                ),
            ]),
        ));
        replies
    }

    /// `28/04`: the host's consult ack; ask for the first chunk.
    fn upload_consult_ack(&mut self, request: &Message) -> Vec<Message> {
        let Some(tlv) = request_tlv(request) else {
            return vec![upload_error(0)];
        };
        if tlv.first(0x7f).and_then(be_int) != Some(0x0001_86a0) {
            return vec![upload_error(UPLOAD_FILE_ID)];
        }
        let Some((stored, stored_len, declared)) = self.upload.as_ref().map(|upload| {
            (
                u32::try_from(upload.bytes.len()).unwrap_or(u32::MAX),
                upload.bytes.len(),
                upload.declared_size,
            )
        }) else {
            return Vec::new();
        };
        if self.cutoff == Some(UploadCutoff::BeforeFirstChunk) {
            return self.cut_off();
        }
        let wanted = declared.saturating_sub(stored).min(self.round.chunk_size);
        if let Some(upload) = self.upload.as_mut() {
            upload.round_end = stored_len + wanted as usize;
        }
        vec![next_chunk_request(
            stored,
            declared.saturating_sub(stored),
            self.round.chunk_size,
        )]
    }

    /// Ends this connection the way the live Fit 4 did: a burst of plaintext `28/06` `7f` frames,
    /// then silence. The partial bytes are kept when a resume behaviour is armed.
    fn cut_off(&mut self) -> Vec<Message> {
        let Some(upload) = self.upload.as_mut() else {
            return Vec::new();
        };
        upload.stalled = true;
        if let Some(resume) = self.resume.as_ref() {
            resume.carry.store(
                &upload.file_name,
                upload.declared_size,
                upload.bytes.clone(),
            );
        }
        cutoff_burst()
    }

    /// Ends the connection at the modelled session window
    /// ([`crate::engine::SimConfig::session_limit`]): the same plaintext burst and silence as the
    /// live cut, and no more answers on this connection.
    pub(crate) fn session_cut(&mut self) -> Vec<Message> {
        self.cut_off()
    }

    /// `28/06`: store one raw chunk and ask for the next, or finish when the size is reached.
    fn upload_chunk(&mut self, request: &Message) -> Vec<Message> {
        let round = self.round;
        let Some(chunk) = decode_chunk(&request.payload) else {
            return vec![upload_error(UPLOAD_FILE_ID)];
        };
        if self.upload.as_ref().is_some_and(|upload| upload.stalled) {
            // The connection was cut: the watch says nothing more on it.
            return Vec::new();
        }
        let Some(upload) = self.upload.as_mut() else {
            return vec![upload_error(chunk.file_id)];
        };
        if chunk.file_id != upload.file_id {
            return vec![upload_error(chunk.file_id)];
        }
        let offset = chunk.offset as usize;
        if offset > upload.declared_size as usize
            || offset.saturating_add(chunk.data.len()) > upload.declared_size as usize
        {
            return vec![upload_error(upload.file_id)];
        }
        if upload.bytes.len() < offset {
            upload.bytes.resize(offset, 0);
        }
        if upload.bytes.len() > offset {
            upload.bytes.truncate(offset);
        }
        upload.bytes.extend_from_slice(&chunk.data);
        // A watch that remembers a partial upload has already stored these bytes, even if the host
        // is the one that ends the connection (the connection-budget path).
        if let Some(resume) = self.resume.as_ref() {
            resume.carry.store(
                &upload.file_name,
                upload.declared_size,
                upload.bytes.clone(),
            );
        }
        if upload.bytes.len() < upload.declared_size as usize {
            let stored = u32::try_from(upload.bytes.len()).unwrap_or(u32::MAX);
            let this_connection = upload.bytes.len().saturating_sub(upload.connection_start);
            if matches!(
                self.cutoff,
                Some(UploadCutoff::AfterBytes(limit))
                    if u32::try_from(this_connection).unwrap_or(u32::MAX) >= limit
            ) {
                return self.cut_off();
            }
            // A round that asked for more than one sub-packet is filled sub-packet by sub-packet
            // before the next request; with unit == chunk (the synthetic default) every chunk
            // completes its round, so this never defers.
            if round.chunk_size > round.unit_size && upload.bytes.len() < upload.round_end {
                return Vec::new();
            }
            let wanted = upload
                .declared_size
                .saturating_sub(stored)
                .min(round.chunk_size);
            upload.round_end = upload.bytes.len() + wanted as usize;
            return vec![next_chunk_request(
                stored,
                upload.declared_size.saturating_sub(stored),
                round.chunk_size,
            )];
        }
        let Some(expected) = upload.expected_hash else {
            return vec![upload_error(upload.file_id)];
        };
        if sha256(&upload.bytes) != expected {
            return vec![upload_error(upload.file_id)];
        }
        if let Some(resume) = self.resume.as_ref() {
            // A finished file is no longer a partial upload.
            resume.carry.clear();
        }
        vec![Message::new(0x28, 0x07, Tlv::encode(&[]))]
    }

    /// `28/07`: the host acknowledged the completed file.
    ///
    /// A watch that asks after completion sends its `25/09` here and keeps the upload state until
    /// the answer arrives; one that asked earlier (or never asks) records the track now.
    fn upload_result(&mut self) -> Vec<Message> {
        let Some(upload) = self.upload.as_mut() else {
            return Vec::new();
        };
        if upload.timing == MusicMetadataTiming::AfterCompletion {
            upload.awaiting_metadata = true;
            return vec![music_metadata_request(&upload.stored_name)];
        }
        self.finish_upload();
        Vec::new()
    }

    /// Records the uploaded track and forgets the in-flight upload.
    ///
    /// A track the host never sent metadata for keeps the watch's own defaults: the stored name
    /// without its extension as title and [`UPLOAD_UNKNOWN_ARTIST`] as artist, which is what the
    /// 2026-11-23 live read showed (`title = <uuid>`, `artist = <unknown>`).
    fn finish_upload(&mut self) {
        let Some(upload) = self.upload.take() else {
            return;
        };
        let title = upload
            .title
            .unwrap_or_else(|| name_without_extension(&upload.stored_name));
        let artist = upload
            .artist
            .unwrap_or_else(|| UPLOAD_UNKNOWN_ARTIST.to_owned());
        self.uploaded = Some(UploadedMusic {
            file_name: upload.file_name,
            stored_name: upload.stored_name,
            title,
            artist,
            declared_size: upload.declared_size,
            expected_hash: upload.expected_hash.unwrap_or_default(),
            bytes: upload.bytes,
            song_index: upload.song_index,
        });
    }

    /// `25/09`: store the title and artist the host sends.
    fn music_metadata(&mut self, request: &Message) -> Vec<Message> {
        let Some(tlv) = request_tlv(request) else {
            return Vec::new();
        };
        let Some(upload) = self.upload.as_mut() else {
            return Vec::new();
        };
        upload.song_index = tlv
            .first(0x01)
            .and_then(be_int)
            .and_then(|value| u16::try_from(value).ok());
        upload.title = tlv
            .first(0x03)
            .and_then(|value| std::str::from_utf8(value).ok())
            .map(str::to_owned);
        upload.artist = tlv
            .first(0x04)
            .and_then(|value| std::str::from_utf8(value).ok())
            .map(str::to_owned);
        if upload.awaiting_metadata {
            self.finish_upload();
        }
        Vec::new()
    }

    /// `08/03`: the event-alarm list this connection holds.
    fn event_alarms_reply(&self) -> Message {
        let items: Vec<TlvField> = self
            .event_alarms
            .iter()
            .map(|alarm| container(0x82, &alarm.fields))
            .collect();
        Message::new(0x08, 0x03, Tlv::encode(&[container(0x81, &items)]))
    }

    /// `08/01`: replace the whole list, then answer according to [`AlarmWriteModel`].
    ///
    /// The simulator keeps every item field it receives, so a client that rewrites an unchanged
    /// item with different bytes is visible to the test.
    fn set_event_alarms(&mut self, request: &Message) -> Vec<Message> {
        if !self.dataset.capabilities.supports_command(0x08, 0x01) {
            return vec![error_reply(request, RESULT_NO_DATA)];
        }
        let Some(body) = request_tlv(request) else {
            return vec![error_reply(request, RESULT_NO_DATA)];
        };
        let Some(container_body) = body.first(0x81) else {
            return vec![error_reply(request, RESULT_NO_DATA)];
        };
        let Ok(container) = Tlv::parse(container_body) else {
            return vec![error_reply(request, RESULT_NO_DATA)];
        };
        let mut alarms = Vec::new();
        for item in container.all(0x82) {
            let Ok(fields) = Tlv::parse(item) else {
                return vec![error_reply(request, RESULT_NO_DATA)];
            };
            if fields.first(0x03).is_none() {
                return vec![error_reply(request, RESULT_NO_DATA)];
            }
            alarms.push(EventAlarmModel {
                fields: fields.fields().to_vec(),
            });
        }
        if self.alarm_write.applies() {
            match self.alarm_write {
                AlarmWriteModel::SuccessSiblingRemoved => {
                    if alarms.len() > 1 {
                        alarms.pop();
                    }
                }
                AlarmWriteModel::SuccessSiblingChanged => {
                    if alarms.len() > 1
                        && let Some(sibling) = alarms.last_mut()
                    {
                        sibling
                            .fields
                            .push(TlvField::new(0x09, b"simulator-changed".to_vec()));
                    }
                }
                AlarmWriteModel::SuccessReordered => alarms.reverse(),
                _ => {}
            }
            self.event_alarms = alarms;
        }
        self.alarm_write
            .reply(request)
            .map_or_else(Vec::new, |reply| vec![reply])
    }

    /// `08/04`: only served when the capability map advertises it; the Fit 4 does not.
    fn smart_alarm(&self, request: &Message) -> Message {
        if !self.dataset.capabilities.supports_command(0x08, 0x04) {
            return error_reply(request, RESULT_NO_DATA);
        }
        // No smart alarm is configured. The reply shape is `81 { 82 { … } }` with no fields.
        Message::new(
            0x08,
            0x04,
            Tlv::encode(&[container(0x81, &[container(0x82, &[])])]),
        )
    }

    /// `27/02`: the installed faces, including any `27/03` activation or deletion.
    ///
    /// With [`OtherResponder::with_watchface_reread_fault`], the first `27/02` after a `27/03` is
    /// a malformed payload instead, so the client's re-read failure path is exercised.
    fn installed_watchfaces(&mut self) -> Message {
        if self.watchface_reread_pending {
            self.watchface_reread_pending = false;
            return Message::new(0x27, 0x02, vec![0xff]);
        }
        installed_watchfaces(&self.faces)
    }

    /// `27/03`: activate (`1`) or delete (`2`) a face.
    ///
    /// A factory face is never deleted by this virtual watch, matching the phase-3 rule that the
    /// client must not offer it. The reply code comes from [`WatchfaceOperationModel`]; the client
    /// must re-read `27/02` rather than trust it.
    fn watchface_operation(&mut self, request: &Message) -> Message {
        let Some(tlv) = request_tlv(request) else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let name = tlv
            .first(0x01)
            .and_then(|value| std::str::from_utf8(value).ok())
            .unwrap_or_default();
        let version = tlv
            .first(0x02)
            .and_then(|value| std::str::from_utf8(value).ok())
            .unwrap_or_default();
        let operation = tlv.first(0x03).and_then(be_int).unwrap_or(0);
        // A host may send the listed file name unchanged (`face002.hwt`) or the extensionless
        // identity (`face002`); the virtual watch stored the listed name.
        let index = self.faces.iter().position(|face| {
            (name == face.file_name || face_identity(face) == name)
                && (version.is_empty() || face.version == version)
        });
        let Some(index) = index else {
            return error_reply(request, RESULT_NO_DATA);
        };
        let model = self.watchface_operation;
        match operation {
            WATCHFACE_OPERATION_ACTIVE => {
                if model.applies() {
                    for (position, face) in self.faces.iter_mut().enumerate() {
                        if position == index {
                            face.type_flags |= FACE_FLAG_CURRENT;
                        } else {
                            face.type_flags &= !FACE_FLAG_CURRENT;
                        }
                    }
                }
            }
            WATCHFACE_OPERATION_DELETE => {
                if self.faces[index].type_flags & FACE_FLAG_FACTORY != 0 {
                    return error_reply(request, RESULT_NO_DATA);
                }
                if model.applies() {
                    self.faces.remove(index);
                }
            }
            _ => return error_reply(request, RESULT_NO_DATA),
        }
        if self.watchface_reread_fault {
            self.watchface_reread_pending = true;
        }
        error_reply(request, model.code())
    }

    /// `27/06`: display names for the requested file names, or every face when none parsed.
    fn watchface_names(&self, request: &Message) -> Message {
        let requested = request_watchface_names(request);
        let entries: Vec<TlvField> = self
            .faces
            .iter()
            .filter(|face| requested.is_empty() || requested.contains(&face.file_name))
            .map(|face| {
                container(
                    0x83,
                    &[
                        TlvField::new(0x04, face.file_name.clone().into_bytes()),
                        TlvField::new(0x05, face.display_name.clone().into_bytes()),
                    ],
                )
            })
            .collect();
        Message::new(0x27, 0x06, Tlv::encode(&[container(0x82, &entries)]))
    }
}

/// `28/05`: ask the host for the bytes from `sent` up to `remaining`.
fn next_chunk_request(sent: u32, remaining: u32, chunk_size: u32) -> Message {
    Message::new(
        0x28,
        0x05,
        Tlv::encode(&[
            TlvField::new(0x02, be32(sent)),
            TlvField::new(0x03, be32(remaining.min(chunk_size))),
        ]),
    )
}

/// `25/09`: the watch asks for the title and artist of the file it stored.
///
fn music_metadata_request(stored_name: &str) -> Message {
    Message::new(
        0x25,
        0x09,
        Tlv::encode(&[
            TlvField::new(0x01, be16(UPLOAD_SONG_INDEX)),
            TlvField::new(0x02, stored_name.as_bytes().to_vec()),
        ]),
    )
}

/// The part of a file name before its last dot, or the whole name.
fn name_without_extension(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() && !extension.is_empty() => stem.to_owned(),
        _ => name.to_owned(),
    }
}

/// `28/08`: the synthetic watch's error report.
/// The plaintext cut-off burst: `UPLOAD_CUTOFF_FRAMES` `28/06` frames with only a `7f` code.
fn cutoff_burst() -> Vec<Message> {
    (0..UPLOAD_CUTOFF_FRAMES)
        .map(|_| {
            Message::new(
                0x28,
                0x06,
                Tlv::encode(&[TlvField::new(0x7f, be32(UPLOAD_CUTOFF_CODE))]),
            )
        })
        .collect()
}

fn upload_error(file_id: u8) -> Message {
    Message::new(
        0x28,
        0x08,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x7f, be32(UPLOAD_ERROR_GENERIC)),
        ]),
    )
}

/// One raw `28/06` payload: file id, packet index, 32-bit offset and bytes.
fn decode_chunk(payload: &[u8]) -> Option<UploadChunk> {
    if payload.len() < CHUNK_HEADER_LEN {
        return None;
    }
    Some(UploadChunk {
        file_id: payload[0],
        offset: u32::from_be_bytes([payload[2], payload[3], payload[4], payload[5]]),
        data: payload[CHUNK_HEADER_LEN..].to_vec(),
    })
}

/// A decoded `28/06` payload.
#[derive(Debug, Clone)]
struct UploadChunk {
    file_id: u8,
    offset: u32,
    data: Vec<u8>,
}

/// `27/01`: watchface parameters.
///
/// The screen size is the model's: the Fit 4 and the MagicWatch 2 keep the historical synthetic
/// `390 × 450`, while the experimental Fit family reports its published `408 × 480` panel
/// (`docs/sim.md`, "Fit family").
fn watchface_parameters(model: crate::SimModel) -> Message {
    let (width, height) = model.watchface_screen();
    Message::new(
        0x27,
        0x01,
        Tlv::encode(&[
            TlvField::new(0x01, WATCHFACE_MAX_VERSION.as_bytes().to_vec()),
            TlvField::new(0x02, be16(width)),
            TlvField::new(0x03, be16(height)),
            TlvField::new(0x04, [WATCHFACE_FILE_TYPE]),
            TlvField::new(0x05, [WATCHFACE_SORT]),
            TlvField::new(0x06, WATCHFACE_OTHER_VERSIONS.as_bytes().to_vec()),
        ]),
    )
}

/// `27/02`: the installed faces currently in the responder's state.
fn installed_watchfaces(faces: &[Watchface]) -> Message {
    let entries: Vec<TlvField> = faces
        .iter()
        .map(|face| {
            container(
                0x82,
                &[
                    TlvField::new(0x03, face.file_name.clone().into_bytes()),
                    TlvField::new(0x04, face.version.clone().into_bytes()),
                    TlvField::new(0x05, [face.type_flags]),
                    TlvField::new(0x07, [face.expanded_type]),
                ],
            )
        })
        .collect();
    Message::new(0x27, 0x02, Tlv::encode(&[container(0x81, &entries)]))
}

/// `2A/06`: the platform parameters, in the `81 { 82 { … } }` shape the reader expects.
fn app_parameters() -> Message {
    let item = container(
        0x82,
        &[
            TlvField::new(0x03, [APP_PLATFORM_TYPE]),
            TlvField::new(0x04, [APP_OS_API_LEVEL]),
            TlvField::new(0x05, APP_OS_VERSION.as_bytes().to_vec()),
            TlvField::new(0x06, APP_SCREEN_SHAPE.as_bytes().to_vec()),
            TlvField::new(0x07, be16(APP_WIDTH)),
            TlvField::new(0x08, be16(APP_HEIGHT)),
            TlvField::new(0x09, [APP_BUILD_LEVEL]),
            TlvField::new(0x0a, APP_BUILD_TYPE.as_bytes().to_vec()),
        ],
    );
    Message::new(0x2a, 0x06, Tlv::encode(&[container(0x81, &[item])]))
}

/// `2A/03`: the two installed applications.
fn installed_apps(dataset: &SimDataset) -> Message {
    let entries: Vec<TlvField> = App::observed(dataset)
        .iter()
        .map(|app| {
            container(
                0x82,
                &[
                    TlvField::new(0x03, app.package.clone().into_bytes()),
                    TlvField::new(0x04, app.version.clone().into_bytes()),
                    TlvField::new(0x05, be32(app.size)),
                    TlvField::new(0x06, app.name.clone().into_bytes()),
                    TlvField::new(0x07, be32(app.install_time)),
                    TlvField::new(0x09, be16(app.version_code)),
                    TlvField::new(0x0d, [app.package_type]),
                ],
            )
        })
        .collect();
    Message::new(0x2a, 0x03, Tlv::encode(&[container(0x81, &entries)]))
}

impl OtherResponder {
    /// `25/04`: the format bits, the slot counts and this model's page count.
    fn music_parameters(&self) -> Message {
        Message::new(
            0x25,
            0x04,
            Tlv::encode(&[
                TlvField::new(0x01, be16(self.music_library.frame_count)),
                TlvField::new(0x02, be32(MUSIC_AVAILABLE_SPACE)),
                TlvField::new(0x03, [MUSIC_FORMAT_BITS]),
                TlvField::new(0x04, be16(MUSIC_MAX_COUNT)),
                TlvField::new(0x05, be16(self.music_library.current_music_count)),
            ]),
        )
    }

    /// `25/05`: one page, with the armed [`MusicPageFault`] applied.
    fn music_page(&self, request: &Message) -> Vec<Message> {
        let start_frame = page_start_frame(request);
        let page = self.music_tracks(start_frame);
        match (self.music_page_fault, start_frame) {
            (MusicPageFault::TrailingError, 0) => {
                vec![page, error_reply(request, RESULT_NO_DATA)]
            }
            (MusicPageFault::MatchingError, 1..) => vec![page_error(request, start_frame)],
            _ => vec![page],
        }
    }

    /// `25/05`: one page of the model's tracks, echoing the request's `startFrame`.
    ///
    /// The reply carries the top-level `01` page ordinal and `04` end index that
    /// `MusicControl.MusicList.Response.parseTlv` reads, plus the `82 { 83 { … } … }` items. The
    /// item index is the nested `83/04`; it is not the page ordinal.
    fn music_tracks(&self, start_frame: u16) -> Message {
        let page = self.music_library.page(start_frame);
        let items: Vec<TlvField> = page
            .iter()
            .map(|track| {
                container(
                    0x83,
                    &[
                        TlvField::new(0x04, be16(track.index)),
                        TlvField::new(0x05, track.title.as_bytes().to_vec()),
                        TlvField::new(0x06, track.artist.as_bytes().to_vec()),
                        TlvField::new(0x07, track.file.as_bytes().to_vec()),
                    ],
                )
            })
            .collect();
        let end_index = page
            .last()
            .map_or(start_frame, |track| track.index.saturating_add(1));
        Message::new(
            0x25,
            0x05,
            Tlv::encode(&[
                TlvField::new(0x01, be16(start_frame)),
                TlvField::new(0x04, be16(end_index)),
                container(0x82, &items),
            ]),
        )
    }

    /// `25/06`: the model's playlists.
    fn playlists(&self) -> Message {
        let items: Vec<TlvField> = self
            .music_library
            .playlists
            .iter()
            .map(|playlist| {
                container(
                    0x82,
                    &[
                        TlvField::new(0x03, be16(playlist.id)),
                        TlvField::new(0x04, playlist.name.as_bytes().to_vec()),
                        TlvField::new(0x05, be16(playlist.frame_count)),
                    ],
                )
            })
            .collect();
        Message::new(0x25, 0x06, Tlv::encode(&[container(0x81, &items)]))
    }

    /// `25/08`: delete a playlist (operation `1`) or songs from All songs (operation `4`).
    ///
    /// The independent watch side of `MusicControl.MusicOperation` and
    /// `MusicManagerActivity.deletePlaylistFromDevice` / `deleteMusicFromDevice`: operation `1`
    /// removes the playlist and keeps its songs, operation `4` with playlist `0` removes the
    /// songs from the library, and any other operation or id is refused. Playlist membership is
    /// not modelled (`25/07` is not read by this build), so operation `4` with a non-zero playlist
    /// id is refused rather than guessed. The reply is the documented echo with `7f` first.
    fn music_operation(&mut self, request: &Message) -> Vec<Message> {
        let Some(tlv) = request_tlv(request) else {
            return vec![error_reply(request, RESULT_NO_DATA)];
        };
        let Some(operation) = tlv.first(0x01).and_then(|value| value.first().copied()) else {
            return vec![error_reply(request, RESULT_NO_DATA)];
        };
        let playlist_id = tlv
            .first(0x02)
            .and_then(be_int)
            .and_then(|value| u16::try_from(value).ok())
            .unwrap_or(0);
        let music_ids = match operation {
            4 => match tlv.first(0x04) {
                Some(value) if !value.is_empty() && value.len() % 2 == 0 => value
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| u16::from_be_bytes(*pair))
                    .collect::<Vec<_>>(),
                _ => return vec![operation_error(request, operation, playlist_id, &[])],
            },
            _ => Vec::new(),
        };

        match operation {
            // Delete playlist: its songs stay in the watch's library.
            1 if playlist_id != 0 => {
                let before = self.music_library.playlists.len();
                self.music_library
                    .playlists
                    .retain(|playlist| playlist.id != playlist_id);
                if self.music_library.playlists.len() == before {
                    vec![operation_error(request, operation, playlist_id, &[])]
                } else {
                    vec![operation_ok(
                        operation,
                        playlist_id,
                        &[],
                        self.music_operation_echo,
                    )]
                }
            }
            // Delete songs from All songs: remove them from the watch's library.
            4 if playlist_id == 0 => {
                let known = music_ids.iter().all(|id| {
                    self.music_library
                        .tracks
                        .iter()
                        .any(|track| track.index == *id)
                });
                if !known {
                    return vec![operation_error(request, operation, playlist_id, &music_ids)];
                }
                self.music_library
                    .tracks
                    .retain(|track| !music_ids.contains(&track.index));
                self.music_library.current_music_count =
                    u16::try_from(self.music_library.tracks.len()).unwrap_or(u16::MAX);
                if self.music_library.tracks.is_empty() {
                    self.music_library.frame_count = 0;
                }
                vec![operation_ok(
                    operation,
                    playlist_id,
                    &music_ids,
                    self.music_operation_echo,
                )]
            }
            _ => vec![operation_error(request, operation, playlist_id, &music_ids)],
        }
    }
}

/// A successful `25/08` echo: `7f` first, then the operation and the requested ids.
///
/// [`MusicOperationEcho::ResultCodeOnly`] stops after `01`; [`MusicOperationEcho::Different`] names
/// one different item so the client's echo check sees it.
fn operation_ok(
    operation: u8,
    playlist_id: u16,
    music_ids: &[u16],
    echo: MusicOperationEcho,
) -> Message {
    let mut fields = vec![
        TlvField::new(0x7f, be32(RESULT_OK)),
        TlvField::new(0x01, vec![operation]),
    ];
    match echo {
        MusicOperationEcho::ResultCodeOnly => {}
        MusicOperationEcho::Requested => {
            fields.push(TlvField::new(0x02, be16(playlist_id).to_vec()));
            if !music_ids.is_empty() {
                fields.push(TlvField::new(0x04, be16_list(music_ids)));
            }
        }
        MusicOperationEcho::Different => {
            if operation == 4 {
                // The playlist is right; the song list names one id that was not requested.
                fields.push(TlvField::new(0x02, be16(playlist_id).to_vec()));
                let altered: Vec<u16> = music_ids.iter().map(|id| id.wrapping_add(1)).collect();
                fields.push(TlvField::new(0x04, be16_list(&altered)));
            } else {
                // A playlist reply names a different playlist.
                fields.push(TlvField::new(0x02, be16(playlist_id.wrapping_add(1))));
            }
        }
    }
    Message::new(0x25, 0x08, Tlv::encode(&fields))
}

/// The page ordinal a `25/05` request carries in top-level `01`.
fn page_start_frame(request: &Message) -> u16 {
    request_tlv(request)
        .and_then(|tlv| tlv.first(0x01).and_then(be_int))
        .and_then(|value| u16::try_from(value).ok())
        .unwrap_or(0)
}

/// A `25/05` rejection that echoes the page ordinal, so the client can attribute it.
fn page_error(request: &Message, start_frame: u16) -> Message {
    Message::new(
        request.service,
        request.command,
        Tlv::encode(&[
            TlvField::new(0x01, be16(start_frame)),
            TlvField::new(0x7f, be32(RESULT_NO_DATA)),
        ]),
    )
}

/// The ids as consecutive big-endian `u16` bytes.
fn be16_list(ids: &[u16]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(ids.len() * 2);
    for id in ids {
        bytes.extend_from_slice(&be16(*id));
    }
    bytes
}

/// A refused `25/08`: the generic "no data" code, with the request echoed for the client's error.
fn operation_error(
    request: &Message,
    operation: u8,
    playlist_id: u16,
    music_ids: &[u16],
) -> Message {
    let mut fields = vec![
        TlvField::new(0x7f, be32(RESULT_NO_DATA)),
        TlvField::new(0x01, vec![operation]),
        TlvField::new(0x02, be16(playlist_id).to_vec()),
    ];
    if !music_ids.is_empty() {
        let mut bytes = Vec::with_capacity(music_ids.len() * 2);
        for id in music_ids {
            bytes.extend_from_slice(&be16(*id));
        }
        fields.push(TlvField::new(0x04, bytes));
    }
    Message::new(request.service, request.command, Tlv::encode(&fields))
}

/// `03/02`: the contact capacity. Only reachable when the watch advertises `0x03`.
fn contact_capacity() -> Message {
    Message::new(
        0x03,
        0x02,
        Tlv::encode(&[TlvField::new(0x01, be16(MAX_CONTACTS))]),
    )
}

/// The name `27/03` uses for a face: its file name without the `.hwt` suffix.
fn face_identity(face: &Watchface) -> &str {
    face.file_name
        .strip_suffix(".hwt")
        .unwrap_or(&face.file_name)
}

/// Collects the file names a `27/06` request asks display names for.
fn request_watchface_names(request: &Message) -> Vec<String> {
    let Some(tlv) = request_tlv(request) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for value in tlv.all(0x82) {
        let Ok(container) = Tlv::parse(value) else {
            continue;
        };
        for entry in container.all(0x83) {
            let Ok(entry) = Tlv::parse(entry) else {
                continue;
            };
            if let Some(name) = entry
                .first(0x04)
                .and_then(|value| std::str::from_utf8(value).ok())
            {
                names.push(name.to_owned());
            }
        }
    }
    names
}

/// Dataset clock in epoch seconds.
fn epoch_seconds(dataset: &SimDataset) -> u32 {
    u32::try_from(dataset.generated_at.timestamp()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_face_list_is_synthetic_and_deterministic() {
        let faces = watchfaces();
        assert_eq!(faces.len(), WATCHFACE_COUNT);
        assert_eq!(faces[0].type_flags, FACE_FLAGS_CURRENT);
        assert_eq!(faces[2].type_flags, FACE_FLAGS_PHOTO);
        assert_eq!(faces[1].type_flags, FACE_FLAGS_FACTORY);
        assert_eq!(faces[0].file_name, "face001.hwt");
        assert_eq!(
            faces[WATCHFACE_COUNT - 1].display_name,
            format!("Synthetic Face {WATCHFACE_COUNT:02}")
        );
    }

    #[test]
    fn account_pushes_are_the_two_documented_ones() {
        let pushes = account_pushes();
        assert_eq!(pushes.len(), 2);
        assert_eq!((pushes[0].service, pushes[0].command), (0x37, 0x04));
        assert_eq!((pushes[1].service, pushes[1].command), (0x0f, 0x04));
    }

    use crate::Scenario;
    use crate::engine::{SimConfig, UploadCarry};
    use chrono::DateTime;
    use rand::SeedableRng as _;
    use rand_chacha::ChaCha20Rng;

    fn sim_context() -> SimContext {
        SimContext {
            now: DateTime::from_timestamp(1_700_000_000, 0).unwrap_or_default(),
            encrypted: true,
            rng: ChaCha20Rng::seed_from_u64(7),
            commands_served: 0,
            scenario: Scenario::Default,
            model: crate::SimModel::WatchFit4,
        }
    }

    fn request(service: u8, command: u8, fields: Vec<TlvField>) -> Message {
        Message::new(service, command, Tlv::encode(&fields))
    }

    /// Drives the four upload steps that precede the first chunk.
    ///
    /// Returns the `28/03` reply batch (the `28/04` consult, or the `25/09` metadata request plus
    /// the consult when the watch asks early) and the `28/04` acknowledgement's reply, which is the
    /// first `28/05` chunk request.
    fn announce(
        responder: &mut OtherResponder,
        context: &mut SimContext,
    ) -> (Vec<Message>, Vec<Message>) {
        let info = request(
            0x28,
            0x02,
            vec![
                TlvField::new(0x01, b"track.mp3".to_vec()),
                TlvField::new(0x02, 20_u32.to_be_bytes()),
                TlvField::new(0x03, vec![0x02]),
            ],
        );
        assert!(responder.handle(&info, context).is_some(), "file info");
        let hash = request(
            0x28,
            0x03,
            vec![
                TlvField::new(0x01, vec![1]),
                TlvField::new(0x03, vec![0x33; 32]),
            ],
        );
        let consulted = responder.handle(&hash, context).expect("file hash");
        let ack = request(
            0x28,
            0x04,
            vec![
                TlvField::new(0x7f, 0x0001_86a0_u32.to_be_bytes()),
                TlvField::new(0x01, vec![1]),
            ],
        );
        let first_chunk = responder.handle(&ack, context).expect("consult");
        (consulted, first_chunk)
    }

    #[test]
    fn a_cut_connection_ends_with_the_plaintext_burst_and_keeps_the_bytes() {
        let config = SimConfig::default();
        let dataset = Arc::new(SimDataset::generate(config.seed, config.now));
        let carry = UploadCarry::new();
        let resume = UploadResume {
            mode: UploadResumeMode::Continue,
            carry: carry.clone(),
        };
        let mut responder = OtherResponder::new(dataset)
            .with_upload(Some(UploadCutoff::AfterBytes(4)), Some(resume));
        let mut context = sim_context();
        announce(&mut responder, &mut context);

        // One four-byte chunk reaches the allowance, so the watch cuts the connection.
        let chunk = Message::new(0x28, 0x06, vec![1, 0, 0, 0, 0, 0, b'a', b'b', b'c', b'd']);
        let replies = responder.handle(&chunk, &mut context).expect("chunk");
        assert_eq!(replies.len(), UPLOAD_CUTOFF_FRAMES);
        for reply in &replies {
            assert_eq!((reply.service, reply.command), (0x28, 0x06));
            assert_eq!(reply.payload.len(), 6, "tag, length and four-byte code");
            let tlv = Tlv::parse(&reply.payload).expect("plaintext TLV");
            assert_eq!(tlv.fields().len(), 1, "a `7f` tag and nothing else");
            assert_eq!(tlv.fields()[0].tag, 0x7f);
        }
        assert_eq!(
            carry.stored_bytes(),
            Some(4),
            "the bytes are kept for resume"
        );
        assert_eq!(carry.stored_file_name().as_deref(), Some("track.mp3"));

        // The connection is silent after the burst, like the live watch.
        let more = responder.handle(&chunk, &mut context).expect("chunk again");
        assert!(more.is_empty(), "a cut connection answers nothing more");
    }

    #[test]
    fn a_resumed_announcement_reports_the_kept_bytes() {
        let config = SimConfig::default();
        let dataset = Arc::new(SimDataset::generate(config.seed, config.now));
        let carry = UploadCarry::new();
        let resume = UploadResume {
            mode: UploadResumeMode::Continue,
            carry: carry.clone(),
        };
        let mut responder = OtherResponder::new(dataset)
            .with_upload(Some(UploadCutoff::AfterBytes(4)), Some(resume));
        let mut context = sim_context();
        announce(&mut responder, &mut context);
        let chunk = Message::new(0x28, 0x06, vec![1, 0, 0, 0, 0, 0, b'a', b'b', b'c', b'd']);
        responder.handle(&chunk, &mut context).expect("cut");

        // A second watch, sharing the carry, announces the same file again.
        let config = SimConfig::default();
        let dataset = Arc::new(SimDataset::generate(config.seed, config.now));
        let resume = UploadResume {
            mode: UploadResumeMode::Continue,
            carry: carry.clone(),
        };
        let mut second = OtherResponder::new(dataset)
            .with_upload(Some(UploadCutoff::AfterBytes(4)), Some(resume));
        let mut resumed = sim_context();
        let (consulted, first_chunk) = announce(&mut second, &mut resumed);
        // The consult's `28/04` tag `08` and the first `28/05` offset both carry the kept bytes.
        let consult = consulted
            .iter()
            .find(|message| message.service == 0x28 && message.command == 0x04)
            .expect("consult");
        let consult = Tlv::parse(&consult.payload).expect("consult TLV");
        assert_eq!(consult.first(0x08), Some(4_u32.to_be_bytes().as_slice()));
        assert_eq!(first_chunk.len(), 1);
        let tlv = Tlv::parse(&first_chunk[0].payload).expect("next chunk request");
        assert_eq!(tlv.first(0x02), Some(4_u32.to_be_bytes().as_slice()));
        assert_eq!(tlv.first(0x03), Some(16_u32.to_be_bytes().as_slice()));
    }

    #[test]
    fn deleting_songs_from_all_songs_updates_the_virtual_library() {
        let dataset = Arc::new(SimDataset::generate(
            SimConfig::default().seed,
            SimConfig::default().now,
        ));
        let library = MusicLibraryModel {
            frame_count: 1,
            current_music_count: 2,
            tracks: vec![
                MusicTrackModel {
                    index: 1,
                    title: "One".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "one.mp3".to_owned(),
                },
                MusicTrackModel {
                    index: 7,
                    title: "Seven".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "seven.mp3".to_owned(),
                },
            ],
            playlists: vec![MusicPlaylistModel {
                id: 2,
                name: "Morning".to_owned(),
                frame_count: 2,
            }],
        };
        let mut responder = OtherResponder::new(dataset).with_music_library(library);
        let mut context = sim_context();

        let delete = request(
            0x25,
            0x08,
            vec![
                TlvField::new(0x01, vec![0x04]),
                TlvField::new(0x02, 0_u16.to_be_bytes().to_vec()),
                TlvField::new(0x04, vec![0x00, 0x01]),
            ],
        );
        let replies = responder.handle(&delete, &mut context).expect("operation");
        assert_eq!(replies.len(), 1);
        assert_eq!((replies[0].service, replies[0].command), (0x25, 0x08));
        let reply = Tlv::parse(&replies[0].payload).expect("reply TLV");
        assert_eq!(
            reply.first(0x7f),
            Some(RESULT_OK.to_be_bytes().as_slice()),
            "the documented success code"
        );
        assert_eq!(reply.first(0x01), Some([0x04].as_slice()));
        // The watch now reports one track, and a later read sees the removal.
        assert_eq!(responder.music_library.tracks.len(), 1);
        assert_eq!(responder.music_library.tracks[0].index, 7);
        assert_eq!(responder.music_library.current_music_count, 1);
        // An unknown id is refused, and nothing else is removed.
        let unknown = request(
            0x25,
            0x08,
            vec![
                TlvField::new(0x01, vec![0x04]),
                TlvField::new(0x02, 0_u16.to_be_bytes().to_vec()),
                TlvField::new(0x04, vec![0x00, 0x63]),
            ],
        );
        let replies = responder.handle(&unknown, &mut context).expect("operation");
        let reply = Tlv::parse(&replies[0].payload).expect("reply TLV");
        assert_eq!(
            reply.first(0x7f),
            Some(RESULT_NO_DATA.to_be_bytes().as_slice())
        );
        assert_eq!(responder.music_library.tracks.len(), 1);
    }

    #[test]
    fn deleting_a_playlist_keeps_its_songs_and_refuses_id_zero() {
        let dataset = Arc::new(SimDataset::generate(
            SimConfig::default().seed,
            SimConfig::default().now,
        ));
        let library = MusicLibraryModel {
            frame_count: 1,
            current_music_count: 1,
            tracks: vec![MusicTrackModel {
                index: 1,
                title: "One".to_owned(),
                artist: "Artist".to_owned(),
                file: "one.mp3".to_owned(),
            }],
            playlists: vec![MusicPlaylistModel {
                id: 2,
                name: "Morning".to_owned(),
                frame_count: 1,
            }],
        };
        let mut responder = OtherResponder::new(dataset).with_music_library(library);
        let mut context = sim_context();

        let delete = request(
            0x25,
            0x08,
            vec![
                TlvField::new(0x01, vec![0x01]),
                TlvField::new(0x02, 0x0002_u16.to_be_bytes().to_vec()),
            ],
        );
        let replies = responder.handle(&delete, &mut context).expect("operation");
        let reply = Tlv::parse(&replies[0].payload).expect("reply TLV");
        assert_eq!(reply.first(0x7f), Some(RESULT_OK.to_be_bytes().as_slice()));
        assert_eq!(reply.first(0x02), Some([0x00, 0x02].as_slice()));
        assert!(responder.music_library.playlists.is_empty());
        assert_eq!(
            responder.music_library.tracks.len(),
            1,
            "deleting a playlist keeps its songs"
        );

        // Playlist id 0 is All songs and cannot be deleted as a playlist.
        let zero = request(
            0x25,
            0x08,
            vec![
                TlvField::new(0x01, vec![0x01]),
                TlvField::new(0x02, 0_u16.to_be_bytes().to_vec()),
            ],
        );
        let replies = responder.handle(&zero, &mut context).expect("operation");
        let reply = Tlv::parse(&replies[0].payload).expect("reply TLV");
        assert_eq!(
            reply.first(0x7f),
            Some(RESULT_NO_DATA.to_be_bytes().as_slice())
        );
    }

    #[test]
    fn a_music_operation_this_build_does_not_send_is_refused() {
        let dataset = Arc::new(SimDataset::generate(
            SimConfig::default().seed,
            SimConfig::default().now,
        ));
        let mut responder = OtherResponder::new(dataset);
        let mut context = sim_context();
        // Operation 2 (rename) is documented but not part of this build.
        let rename = request(
            0x25,
            0x08,
            vec![
                TlvField::new(0x01, vec![0x02]),
                TlvField::new(0x02, 0x0001_u16.to_be_bytes().to_vec()),
                TlvField::new(0x03, b"New name".to_vec()),
            ],
        );
        let replies = responder.handle(&rename, &mut context).expect("operation");
        let reply = Tlv::parse(&replies[0].payload).expect("reply TLV");
        assert_eq!(
            reply.first(0x7f),
            Some(RESULT_NO_DATA.to_be_bytes().as_slice())
        );
    }
}
