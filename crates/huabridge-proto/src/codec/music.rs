//! Stored music capabilities, tracks and playlists (`25/04`, `25/05`, `25/06`) and the
//! delete operations (`25/08`). Lane C4.
//!
//! Read port of `HuaweiMusicReader` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`);
//! spec: `devices/huawei/packets/MusicControl.java` (`MusicInfoParams`, `MusicList`,
//! `MusicPlaylists`) and `docs/data/other.md`. This is the music stored on the watch, not phone
//! playback state. Uploads (`25/09`) and playlist membership (`25/07`) stay out of scope.
//!
//! `25/08` is `MusicControl.MusicOperation`. Gadgetbridge parses all five operations; this port
//! builds only the two this build may send: delete a playlist (`1`) and delete songs (`4`, with
//! playlist id `0` meaning "All songs", which removes them from the watch). The request tags are
//! `01` operation, `02` playlist id (ops 1–4), `03` playlist name (ops 0 and 2) and `04` music ids
//! as consecutive big-endian `u16` (ops 3 and 4); the reply echoes `7f` result, `01` operation,
//! `02` playlist id, `03` name and `04` ids. The music id is the `25/05` tag `04` index, which
//! Gadgetbridge passes to `GBDeviceMusic(id, …)` and sends back in `25/08` tag `04`
//! (`MusicManagerActivity.deleteMusicFromDevice`).

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ProtoError;
use crate::message::Message;
use crate::tlv::{Tlv, TlvField};

/// Service id of the music family.
pub const SERVICE: u8 = 0x25;

/// Command id of the music capabilities.
pub const INFO: u8 = 0x04;

/// Command id of the paged track list.
pub const LIST: u8 = 0x05;

/// Command id of the playlist list.
pub const PLAYLISTS: u8 = 0x06;

/// Command id of the music operations (`MusicControl.MusicOperation.id`).
///
/// One command carries create/delete/rename playlist and add/remove songs; this build sends only
/// the two delete operations. Source: `devices/huawei/packets/MusicControl.java`,
/// `MusicControl.MusicOperation`; `docs/data/other.md`, "Music operations".
pub const OPERATION: u8 = 0x08;

/// The `0x7f` code `HuaweiMusicManager.onMusicOperationResponse` treats as success.
///
/// Port of the `0x000186A0` comparison in `HuaweiMusicManager.java:292`.
pub const OPERATION_SUCCESS: u32 = 100_000;

/// The "All songs" playlist id Gadgetbridge keeps locally.
///
/// Port of `new GBDeviceMusicPlaylist(0, …)` in `MusicManagerActivity.initPlaylists`: deleting
/// songs from playlist `0` removes them from the watch, while any other id would only remove them
/// from that playlist.
pub const ALL_SONGS_PLAYLIST: u16 = 0;

/// Expanded-capability bit that raises the track page cap from `frameCount` to 250.
///
/// Port of the `122` literal in `HuaweiMusicReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); Gadgetbridge calls it
/// `supportsMoreMusic`.
pub const EXPANDED_MORE_MUSIC: u16 = 122;

/// Hard cap on track pages, from `HuaweiMusicReader.read`.
pub const MAX_FRAMES: u64 = 2_000;

/// Cap when [`EXPANDED_MORE_MUSIC`] is set, from `HuaweiMusicReader.read`.
pub const EXPANDED_FRAME_LIMIT: u64 = 250;

/// Hard cap on playlists, from the `maxRecords: 100` argument in `HuaweiMusicReader.read`.
pub const MAX_PLAYLISTS: usize = 100;

/// Initial `endIndex`, from `HuaweiMusicReader.read`.
const INITIAL_END_INDEX: u16 = 65_535;

/// The `0x7f` result code that means "OK".
const SUCCESS: u64 = 100_000;

/// Format names for byte 0 of the `25/04` bitmap, low bit first.
///
/// Port of `HuaweiMusicUtils.formatsByte0` (`devices/huawei/HuaweiMusicUtils.java`). Gadgetbridge
/// is the spec here; the Swift reader's four-name list disagrees and is not followed.
pub const FORMAT_NAMES_BYTE0: [&str; 7] = ["mp3", "wav", "aac", "sbc", "msbc", "hwa", "cvsd"];

/// Format names for byte 1 of the bitmap.
///
/// Port of `HuaweiMusicUtils.formatsByte1` (`devices/huawei/HuaweiMusicUtils.java`).
pub const FORMAT_NAMES_BYTE1: [&str; 7] = ["pcm", "ape", "m4a", "flac", "opus", "ogg", "butt"];

/// Format names for byte 2 of the bitmap.
///
/// Port of `HuaweiMusicUtils.formatsByte2` (`devices/huawei/HuaweiMusicUtils.java`).
pub const FORMAT_NAMES_BYTE2: [&str; 2] = ["amr", "imy"];

/// Capabilities reported by a `25/04` reply.
///
/// Port of the `capabilities` dictionary in `HuaweiMusicReader.infoParams`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/MusicControl.java` (`MusicInfoParams.Response`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicCapabilities {
    /// Tag `02`: free space in **megabytes**, not bytes.
    ///
    /// Gadgetbridge prints the raw value as megabytes with the `music_huawei_device_info` string,
    /// "Watch storage: %2$d MB" (`app/src/main/res/values/strings.xml`, used by
    /// `HuaweiMusicManager.onMusicInfoResponse`), and stores it as an `int` on
    /// `HuaweiMusicUtils.MusicCapabilities.availableSpace`. The field keeps the wire value as read;
    /// the JSON key stays `availableSpace` for the frozen fixtures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_space: Option<u64>,
    /// Tag `03`: the raw format bitmap bytes, one integer per byte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_bits: Option<Vec<u64>>,
    /// Tag `03`: set format bits as names (`mp3`, `wav`, …; see [`format_names`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub formats: Option<Vec<String>>,
    /// Tag `04`: maximum number of tracks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_music_count: Option<u64>,
    /// Tag `05`: current number of tracks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_music_count: Option<u64>,
}

/// One track from a `25/05` reply.
///
/// Port of the track dictionary in `HuaweiMusicReader.list`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/MusicControl.java` (`MusicList.Response`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// Tag `04`: track index on the watch, which is also its music id.
    ///
    /// Gadgetbridge builds `GBDeviceMusic(index, …)` from this tag
    /// (`MusicControl.MusicList.Response.parseTlv`) and sends `getId()` in `25/08` tag `04`
    /// (`MusicManagerActivity.deleteMusicFromDevice`), so a delete needs this value, not the
    /// track's position in the page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<u64>,
    /// Tag `05`: title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Tag `06`: artist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    /// Tag `07`: file name on the watch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// One `25/05` reply: its tracks and the `endIndex` the watch echoed.
///
/// Port of the tuple returned by `HuaweiMusicReader.list`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackPage {
    /// Tracks in wire order.
    pub items: Vec<Track>,
    /// Tag `04`: the end index to use for the next page, or the requested value when absent.
    pub end_index: u16,
}

/// One playlist from a `25/06` reply.
///
/// Port of the playlist dictionary in `HuaweiMusicReader.playlists`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/MusicControl.java` (`MusicPlaylists.Response`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Playlist {
    /// Tag `03`: playlist id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// Tag `04`: playlist name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Tag `05`: number of frames (tracks) in the playlist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_count: Option<u64>,
}

/// Combined output of the music area.
///
/// Port of the dictionary built by `HuaweiMusicReader.read`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicRead {
    /// `capabilities`: what the watch stores and accepts.
    pub capabilities: MusicCapabilities,
    /// `frameCount`: number of track pages the watch announced.
    pub frame_count: u64,
    /// `tracks`: every track found by paging `25/05`.
    pub tracks: Vec<Track>,
    /// `playlists`: up to [`MAX_PLAYLISTS`] playlists.
    pub playlists: Vec<Playlist>,
    /// True when `frameCount` announced more pages than [`page_limit`] allowed.
    ///
    /// The track list is then a prefix, not the watch's whole library, so a view must not call it
    /// empty or complete. Omitted from JSON when false, which keeps the Swift fixture output and
    /// older cache documents unchanged.
    #[serde(default, skip_serializing_if = "is_false")]
    pub pages_truncated: bool,
}

/// The page count a read may ask for, and whether `frame_count` exceeds it.
///
/// Port of the `min(frameCount, expanded ? 250 : frameCount, 2000)` expression in
/// `HuaweiMusicReader.read` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); the
/// second value is this port's own signal that the list is a prefix.
#[must_use]
pub fn page_limit(frame_count: u64, more_music: bool) -> (u64, bool) {
    let cap = if more_music {
        EXPANDED_FRAME_LIMIT
    } else {
        frame_count
    };
    let limit = frame_count.min(cap).min(MAX_FRAMES);
    (limit, frame_count > limit)
}

/// `serde` predicate for a field that older documents do not carry.
fn is_false(value: &bool) -> bool {
    !*value
}

/// Everything that can go wrong while reading music.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum MusicError {
    /// The reply is not the expected TLV shape.
    #[error("Malformed Huawei data: {0}")]
    Malformed(String),
    /// The reply carried a `0x7f` code other than `0x000186A0`.
    #[error("The watch rejected {request} (0x{code:08x}).")]
    WatchError { code: u32, request: String },
    /// The reply is not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
}

impl MusicError {
    /// Stable fixture kind, matching `FixtureErrorKind.name` in the Swift exporter.
    #[must_use]
    pub fn kind(&self) -> String {
        match self {
            Self::Malformed(_) | Self::Protocol(_) => "malformed".to_owned(),
            Self::WatchError { code, .. } => format!("watchError({code})"),
        }
    }

    /// The Swift `localizedDescription` text for this error.
    #[must_use]
    pub fn description(&self) -> String {
        self.to_string()
    }
}

/// Builds the `25/04` request: empty `01`, `02` and `03` tags.
///
/// Port of `MusicInfoParams.Request` (`devices/huawei/packets/MusicControl.java`) as used by
/// `HuaweiMusicReader.infoParams` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[must_use]
pub fn info_request() -> Message {
    Message::new(SERVICE, INFO, Tlv::encode_empty_tags(&[0x01, 0x02, 0x03]))
}

/// Command id of the extended music parameters (`MusicControl.ExtendedMusicInfoParams.id`).
///
/// Gadgetbridge queues it in its init chain (`GetExtendedMusicInfoParams`) right after
/// `MusicInfoParams`, gated on the same `25/04` advertisement
/// (`docs/fit4-connection-flow.md`, "Gadgetbridge init queue experiment").
pub const EXTENDED_INFO: u8 = 0x0d;

/// Builds the `25/0D` extended music parameters request: empty tags `01`–`05`.
///
/// Port of `MusicControl.ExtendedMusicInfoParams.Request`
/// (`devices/huawei/packets/MusicControl.java:487-507`), queued by
/// `GetExtendedMusicInfoParams`.
#[must_use]
pub fn extended_info_request() -> Message {
    Message::new(
        SERVICE,
        EXTENDED_INFO,
        Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05]),
    )
}

/// Builds a `25/05` request for one track page.
///
/// Port of `MusicList.Request` (`devices/huawei/packets/MusicControl.java`) as used by
/// `HuaweiMusicReader.list` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[must_use]
pub fn track_page_request(start_frame: u16, end_index: u16) -> Message {
    Message::new(
        SERVICE,
        LIST,
        Tlv::encode(&[
            TlvField::new(0x01, start_frame.to_be_bytes().to_vec()),
            TlvField::new(0x04, end_index.to_be_bytes().to_vec()),
        ]),
    )
}

/// Builds the `25/06` request: an empty `01` tag.
///
/// Port of `MusicPlaylists.Request` (`devices/huawei/packets/MusicControl.java`) as used by
/// `HuaweiMusicReader.playlists` (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`).
#[must_use]
pub fn playlists_request() -> Message {
    Message::new(SERVICE, PLAYLISTS, Tlv::encode_empty_tags(&[0x01]))
}

/// Parses a `25/04` reply into the announced frame count and capabilities.
///
/// Port of `HuaweiMusicReader.infoParams`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/MusicControl.java` (`MusicInfoParams.Response`).
pub fn parse_info(payload: &[u8]) -> Result<(u64, MusicCapabilities), MusicError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "25/04")?;

    let mut capabilities = MusicCapabilities::default();
    if let Some(value) = tlv.first(0x02) {
        capabilities.available_space = value_u64(value);
    }
    if let Some(value) = tlv.first(0x03) {
        capabilities.format_bits = Some(value.iter().map(|byte| u64::from(*byte)).collect());
        capabilities.formats = Some(format_names(value));
    }
    if let Some(value) = tlv.first(0x04) {
        capabilities.max_music_count = value_u64(value);
    }
    if let Some(value) = tlv.first(0x05) {
        capabilities.current_music_count = value_u64(value);
    }
    let frame_count = tlv.first(0x01).and_then(value_u64).unwrap_or(0);
    Ok((frame_count, capabilities))
}

/// Parses a `25/05` reply into the page's tracks and its echoed end index.
///
/// Port of `HuaweiMusicReader.list`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/MusicControl.java` (`MusicList.Response`).
pub fn parse_track_page(payload: &[u8], requested_end_index: u16) -> Result<TrackPage, MusicError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "25/05")?;

    let mut items = Vec::new();
    for container in nested(&tlv, 0x82)? {
        for item in nested(&container, 0x83)? {
            let mut track = Track::default();
            if let Some(value) = item.first(0x04) {
                track.index = value_u64(value);
            }
            if let Some(value) = item.first(0x05) {
                track.title = value_string(value);
            }
            if let Some(value) = item.first(0x06) {
                track.artist = value_string(value);
            }
            if let Some(value) = item.first(0x07) {
                track.file = value_string(value);
            }
            items.push(track);
        }
    }
    let end_index = tlv
        .first(0x04)
        .and_then(value_u64)
        .map_or(requested_end_index, |value| {
            // Swift converts to UInt16 when building the next request; saturate instead of
            // trapping on a watch value that does not fit.
            u16::try_from(value).unwrap_or(u16::MAX)
        });
    Ok(TrackPage { items, end_index })
}

/// Parses a `25/06` reply into its playlists, in wire order.
///
/// Port of `HuaweiMusicReader.playlists`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`); spec:
/// `devices/huawei/packets/MusicControl.java` (`MusicPlaylists.Response`).
pub fn parse_playlists(payload: &[u8]) -> Result<Vec<Playlist>, MusicError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "25/06")?;

    let mut playlists = Vec::new();
    for container in nested(&tlv, 0x81)? {
        for item in nested(&container, 0x82)? {
            let mut playlist = Playlist::default();
            if let Some(value) = item.first(0x03) {
                playlist.id = value_u64(value);
            }
            if let Some(value) = item.first(0x04) {
                playlist.name = value_string(value);
            }
            if let Some(value) = item.first(0x05) {
                playlist.frame_count = value_u64(value);
            }
            playlists.push(playlist);
        }
    }
    Ok(playlists)
}

/// One `25/08` operation this build may send.
///
/// Port of the request half of `MusicControl.MusicOperation.Request`
/// (`devices/huawei/packets/MusicControl.java`), restricted to the delete operations the desktop
/// exposes: `MusicManagerActivity.deletePlaylistFromDevice` (operation `1`) and
/// `MusicManagerActivity.deleteMusicFromDevice` (operation `4`). Create (`0`), rename (`2`) and
/// add songs (`3`) are not implemented.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum MusicOperation {
    /// Operation `1`: delete the playlist with this id.
    ///
    /// The songs in it stay on the watch; Gadgetbridge's local list removes only the playlist
    /// (`MusicManagerActivity.musicOperationResponse`, operation `1`).
    DeletePlaylist {
        /// Playlist id from `25/06` tag `03`.
        playlist_id: u16,
    },
    /// Operation `4`: delete these songs from the watch.
    ///
    /// Playlist id [`ALL_SONGS_PLAYLIST`] removes the songs from the watch; any other id would
    /// remove them from that playlist only. This build only offers the former because the reader
    /// never fetches playlist membership (`25/07`).
    DeleteSongs {
        /// Playlist id: [`ALL_SONGS_PLAYLIST`] for a real delete.
        playlist_id: u16,
        /// Music ids from `25/05` tag `04`, sent as consecutive big-endian `u16`.
        music_ids: Vec<u16>,
    },
}

impl MusicOperation {
    /// The wire operation byte (`25/08` tag `01`).
    #[must_use]
    pub const fn code(&self) -> u8 {
        match self {
            Self::DeletePlaylist { .. } => 1,
            Self::DeleteSongs { .. } => 4,
        }
    }

    /// Short name used by progress lines and errors.
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::DeletePlaylist { .. } => "delete playlist",
            Self::DeleteSongs { .. } => "delete songs",
        }
    }

    /// The playlist id the request carries in tag `02`.
    #[must_use]
    pub const fn playlist_id(&self) -> u16 {
        match self {
            Self::DeletePlaylist { playlist_id } | Self::DeleteSongs { playlist_id, .. } => {
                *playlist_id
            }
        }
    }

    /// Builds the request exactly as `MusicControl.MusicOperation.Request` does.
    ///
    /// Tags: `01` operation (one byte), `02` playlist id (big-endian `u16`) and, for
    /// [`Self::DeleteSongs`], `04` the ids as consecutive big-endian `u16`.
    #[must_use]
    pub fn request(&self) -> Message {
        let mut fields = vec![TlvField::new(0x01, vec![self.code()])];
        fields.push(TlvField::new(
            0x02,
            self.playlist_id().to_be_bytes().to_vec(),
        ));
        if let Self::DeleteSongs { music_ids, .. } = self {
            let mut bytes = Vec::with_capacity(music_ids.len() * 2);
            for id in music_ids {
                bytes.extend_from_slice(&id.to_be_bytes());
            }
            fields.push(TlvField::new(0x04, bytes));
        }
        Message::new(SERVICE, OPERATION, Tlv::encode(&fields))
    }
}

/// The watch's `25/08` reply.
///
/// Port of the response half of `MusicControl.MusicOperation.Response`
/// (`devices/huawei/packets/MusicControl.java:469-501`): `7f` result code, `01` operation,
/// `02` playlist id, `03` playlist name and `04` music ids as consecutive big-endian `u16`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MusicOperationReply {
    /// Tag `7f`: the result code. An absent code is **not** success for an operation: Gadgetbridge
    /// starts at `-1` and only accepts `0x000186A0`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result_code: Option<u32>,
    /// Tag `01`: the operation the watch echoed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub operation: Option<u8>,
    /// Tag `02`: the playlist id the watch echoed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_id: Option<u16>,
    /// Tag `03`: the playlist name, present for create and rename replies only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub playlist_name: Option<String>,
    /// Tag `04`: the music ids the watch echoed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub music_ids: Vec<u16>,
}

impl MusicOperationReply {
    /// True only when the reply carries the documented success code.
    ///
    /// `HuaweiMusicManager.onMusicOperationResponse` starts `resultCode` at `-1` and treats every
    /// value other than [`OPERATION_SUCCESS`] as a failure, so an absent `7f` is not proof that a
    /// destructive request was accepted. The other music readers are read-only and may treat a
    /// missing code as success; this one deliberately does not.
    #[must_use]
    pub fn succeeded(&self) -> bool {
        self.result_code == Some(OPERATION_SUCCESS)
    }
}

/// Parses the watch's `25/08` reply.
///
/// Port of `MusicControl.MusicOperation.Response.parseTlv`; an odd-length tag `04` is malformed
/// because Gadgetbridge reads it as shorts in a loop.
///
/// # Errors
///
/// [`MusicError::Malformed`] for an odd id list and [`MusicError::Protocol`] for a payload that
/// is not TLV.
pub fn parse_operation_reply(payload: &[u8]) -> Result<MusicOperationReply, MusicError> {
    let tlv = Tlv::parse(payload)?;
    let result_code = tlv
        .first(0x7f)
        .and_then(value_u64)
        .map(|code| u32::try_from(code).unwrap_or(u32::MAX));
    let operation = tlv.first(0x01).and_then(|value| value.first().copied());
    let playlist_id = tlv
        .first(0x02)
        .and_then(value_u64)
        .map(|value| u16::try_from(value).unwrap_or(u16::MAX));
    let playlist_name = tlv.first(0x03).and_then(value_string);
    let music_ids = match tlv.first(0x04) {
        Some(value) if value.len() % 2 == 0 => value
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_be_bytes(*pair))
            .collect(),
        Some(_) => {
            return Err(MusicError::Malformed(
                "25/08 tag 04 has an odd number of bytes".to_owned(),
            ));
        }
        None => Vec::new(),
    };
    Ok(MusicOperationReply {
        result_code,
        operation,
        playlist_id,
        playlist_name,
        music_ids,
    })
}

/// Reads capabilities, every track page and the playlist list.
///
/// Port of `HuaweiMusicReader.read(using:capabilities:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiSimpleReaders.swift`). `expanded(bit)` answers
/// `HuaweiCapabilities.hasExpandedCapability(_:)` (pass `|_| false` when capabilities are
/// unknown); `request` sends one message and returns the decrypted reply payload, with framing
/// and encryption left to the caller.
pub fn read<E, F>(expanded: E, mut request: F) -> Result<MusicRead, MusicError>
where
    E: Fn(u16) -> bool,
    F: FnMut(&Message) -> Result<Vec<u8>, MusicError>,
{
    let info = request(&info_request()).and_then(|payload| parse_info(&payload))?;
    let (frame_count, capabilities) = info;

    // Gadgetbridge caps the list at 250 when expanded capability bit 122 is set; the Swift reader
    // never asks for more than 2000 pages.
    let (limit, pages_truncated) = page_limit(frame_count, expanded(EXPANDED_MORE_MUSIC));

    let mut tracks = Vec::new();
    let mut frame = 0_u64;
    let mut end_index = INITIAL_END_INDEX;
    while frame < limit {
        let start_frame = u16::try_from(frame).unwrap_or(u16::MAX);
        let page = request(&track_page_request(start_frame, end_index))
            .and_then(|payload| parse_track_page(&payload, end_index))?;
        if page.items.len() == 2
            && let Some(index) = page.items[1].index
        {
            end_index = u16::try_from(index).unwrap_or(u16::MAX);
        }
        tracks.extend(page.items);
        frame += 1;
    }

    let playlists = request(&playlists_request())
        .and_then(|payload| parse_playlists(&payload))?
        .into_iter()
        .take(MAX_PLAYLISTS)
        .collect();

    Ok(MusicRead {
        capabilities,
        frame_count,
        tracks,
        playlists,
        pages_truncated,
    })
}

/// Names the set bits of the format bitmap.
///
/// Port of `HuaweiMusicUtils.parseFormatBits` and `parseFormats`
/// (`devices/huawei/HuaweiMusicUtils.java`). Byte 0 is `mp3, wav, aac, sbc, msbc, hwa, cvsd`;
/// byte 1 is `pcm, ape, m4a, flac, opus, ogg, butt`; byte 2 is `amr, imy`. Gadgetbridge stops
/// after the first byte whose high bit is clear and never parses a fourth byte, so this port does
/// the same. Unknown bits are dropped rather than named `bitN`.
#[must_use]
pub fn format_names(value: &[u8]) -> Vec<String> {
    const TABLES: [&[&str]; 3] = [
        &FORMAT_NAMES_BYTE0,
        &FORMAT_NAMES_BYTE1,
        &FORMAT_NAMES_BYTE2,
    ];
    let mut names = Vec::new();
    for (index, byte) in value.iter().take(TABLES.len()).enumerate() {
        let table = TABLES[index];
        for (bit, name) in table.iter().enumerate() {
            if *byte & (1_u8 << bit) != 0 {
                names.push((*name).to_owned());
            }
        }
        if *byte & 0x80 == 0 {
            break;
        }
    }
    names
}

/// Value of `0x7f`, rejecting anything but the documented success code.
///
/// Port of `HuaweiDataEncoding.checkError`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn check_error(tlv: &Tlv, request: &str) -> Result<(), MusicError> {
    let Some(raw) = tlv.first(0x7f) else {
        return Ok(());
    };
    let Some(code) = value_u64(raw) else {
        return Ok(());
    };
    if code == SUCCESS {
        Ok(())
    } else {
        Err(MusicError::WatchError {
            code: u32::try_from(code).unwrap_or(u32::MAX),
            request: request.to_owned(),
        })
    }
}

/// Parses every `tag` value as its own TLV.
///
/// Port of `HuaweiDataEncoding.nested`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, MusicError> {
    tlv.all(tag)
        .map(Tlv::parse)
        .collect::<Result<Vec<_>, ProtoError>>()
        .map_err(MusicError::from)
}

/// Big-endian unsigned integer, or `None` when empty or longer than eight bytes.
///
/// Port of `HuaweiDataEncoding.int`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn value_u64(value: &[u8]) -> Option<u64> {
    if value.is_empty() || value.len() > 8 {
        return None;
    }
    Some(
        value
            .iter()
            .fold(0_u64, |number, byte| (number << 8) | u64::from(*byte)),
    )
}

/// UTF-8 string, or `None` when the bytes are not valid UTF-8.
///
/// Port of `HuaweiDataEncoding.string`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn value_string(value: &[u8]) -> Option<String> {
    std::str::from_utf8(value).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_match_the_gadgetbridge_layout() {
        // MusicInfoParams.Request: empty 01, 02, 03.
        assert_eq!(
            info_request().payload,
            vec![0x01, 0x00, 0x02, 0x00, 0x03, 0x00]
        );
        // `MusicControl.ExtendedMusicInfoParams.Request`: empty 01–05, as GetExtendedMusicInfoParams
        // queues it in Gadgetbridge's init chain.
        assert_eq!(
            extended_info_request().payload,
            vec![0x01, 0x00, 0x02, 0x00, 0x03, 0x00, 0x04, 0x00, 0x05, 0x00]
        );
        assert_eq!(extended_info_request().command, EXTENDED_INFO);
        // MusicList.Request: 01 = startFrame, 04 = endIndex, both big-endian shorts.
        assert_eq!(
            track_page_request(0, 65_535).payload,
            vec![0x01, 0x02, 0x00, 0x00, 0x04, 0x02, 0xff, 0xff]
        );
        // MusicPlaylists.Request: a single empty 01.
        assert_eq!(playlists_request().payload, vec![0x01, 0x00]);
    }

    #[test]
    fn music_operation_requests_match_the_gadgetbridge_layout() {
        // MusicControl.MusicOperation.Request: 01 operation, 02 playlist index.
        let delete_playlist = MusicOperation::DeletePlaylist { playlist_id: 3 };
        assert_eq!(delete_playlist.code(), 1);
        assert_eq!(
            delete_playlist.request().payload,
            vec![0x01, 0x01, 0x01, 0x02, 0x02, 0x00, 0x03]
        );
        assert_eq!(delete_playlist.request().service, SERVICE);
        assert_eq!(delete_playlist.request().command, OPERATION);

        // Operation 4 adds 04 with one big-endian u16 per id; playlist 0 is All songs.
        let delete_songs = MusicOperation::DeleteSongs {
            playlist_id: ALL_SONGS_PLAYLIST,
            music_ids: vec![1, 258],
        };
        assert_eq!(delete_songs.code(), 4);
        assert_eq!(
            delete_songs.request().payload,
            vec![
                0x01, 0x01, 0x04, 0x02, 0x02, 0x00, 0x00, 0x04, 0x04, 0x00, 0x01, 0x01, 0x02
            ]
        );
        assert_eq!(delete_songs.name(), "delete songs");
        assert_eq!(delete_songs.playlist_id(), ALL_SONGS_PLAYLIST);
    }

    #[test]
    fn music_operation_reply_reads_every_tag_gadgetbridge_parses() {
        // MusicControl.MusicOperation.Response: 7f = 100000, 01 = 4, 02 = 0, 04 = [1, 258].
        let payload = vec![
            0x7f, 0x04, 0x00, 0x01, 0x86, 0xa0, 0x01, 0x01, 0x04, 0x02, 0x02, 0x00, 0x00, 0x04,
            0x04, 0x00, 0x01, 0x01, 0x02,
        ];
        let reply = parse_operation_reply(&payload).expect("valid reply");
        assert_eq!(reply.result_code, Some(OPERATION_SUCCESS));
        assert!(reply.succeeded());
        assert_eq!(reply.operation, Some(4));
        assert_eq!(reply.playlist_id, Some(ALL_SONGS_PLAYLIST));
        assert_eq!(reply.playlist_name, None);
        assert_eq!(reply.music_ids, vec![1, 258]);

        // A rename reply is the one that carries a name; the parser reads it unchanged.
        let named = Tlv::encode(&[
            TlvField::new(0x7f, OPERATION_SUCCESS.to_be_bytes().to_vec()),
            TlvField::new(0x01, vec![2]),
            TlvField::new(0x02, vec![0x00, 0x07]),
            TlvField::new(0x03, b"Morning".to_vec()),
        ]);
        let reply = parse_operation_reply(&named).expect("valid reply");
        assert_eq!(reply.operation, Some(2));
        assert_eq!(reply.playlist_id, Some(7));
        assert_eq!(reply.playlist_name.as_deref(), Some("Morning"));
        assert!(reply.music_ids.is_empty());
    }

    #[test]
    fn a_music_operation_reply_without_a_result_code_is_not_success() {
        let reply = parse_operation_reply(&[0x01, 0x01, 0x01]).expect("valid reply");
        assert_eq!(reply.result_code, None);
        assert!(
            !reply.succeeded(),
            "a destructive request needs the watch's explicit success code"
        );
        assert_eq!(reply.operation, Some(1));
    }

    #[test]
    fn a_refused_music_operation_names_its_code() {
        let payload = Tlv::encode(&[
            TlvField::new(0x7f, 0x0001_e079_u32.to_be_bytes().to_vec()),
            TlvField::new(0x01, vec![1]),
        ]);
        let reply = parse_operation_reply(&payload).expect("valid reply");
        assert_eq!(reply.result_code, Some(0x0001_e079));
        assert!(!reply.succeeded());
    }

    #[test]
    fn an_odd_music_id_list_is_malformed() {
        let payload = Tlv::encode(&[TlvField::new(0x04, vec![0x00, 0x01, 0x02])]);
        assert!(matches!(
            parse_operation_reply(&payload),
            Err(MusicError::Malformed(_))
        ));
        assert!(matches!(
            parse_operation_reply(&[0xff, 0xff, 0xff]),
            Err(MusicError::Protocol(_))
        ));
    }

    #[test]
    fn format_names_follow_the_gadgetbridge_bit_order() {
        assert_eq!(format_names(&[0x0f]), vec!["mp3", "wav", "aac", "sbc"]);
        assert_eq!(format_names(&[0xf0]), vec!["msbc", "hwa", "cvsd"]);
        assert_eq!(format_names(&[0x80, 0x04]), vec!["m4a"]);
        assert_eq!(format_names(&[0x81, 0x80, 0x01]), vec!["mp3", "amr"]);
        assert_eq!(
            format_names(&[0xff, 0xff]),
            vec![
                "mp3", "wav", "aac", "sbc", "msbc", "hwa", "cvsd", "pcm", "ape", "m4a", "flac",
                "opus", "ogg", "butt"
            ]
        );
        // A clear high bit ends the bitmap; later bytes are not parsed.
        assert_eq!(format_names(&[0x01, 0x01]), vec!["mp3"]);
        assert_eq!(format_names(&[]), Vec::<String>::new());
    }

    #[test]
    fn info_defaults_a_missing_frame_count_to_zero() {
        let (frame_count, capabilities) = parse_info(&[]).expect("empty reply");
        assert_eq!(frame_count, 0);
        assert_eq!(capabilities, MusicCapabilities::default());
    }

    #[test]
    fn track_page_uses_the_echoed_end_index_only_when_present() {
        let with_end = Tlv::encode(&[TlvField::new(0x04, vec![0x00, 0x02])]);
        assert_eq!(
            parse_track_page(&with_end, 65_535)
                .expect("valid")
                .end_index,
            2
        );
        assert_eq!(
            parse_track_page(&[], 65_535).expect("valid").end_index,
            65_535
        );
    }

    #[test]
    fn read_pages_until_frame_count_and_updates_end_index_after_two_items() {
        let info = Tlv::encode(&[TlvField::new(0x01, vec![0x02])]);
        let first_page = Tlv::encode(&[
            TlvField::new(0x04, vec![0x00, 0x03]),
            TlvField::new(
                0x82,
                Tlv::encode(&[
                    TlvField::new(
                        0x83,
                        Tlv::encode(&[
                            TlvField::new(0x04, vec![0x00]),
                            TlvField::new(0x05, b"one".to_vec()),
                        ]),
                    ),
                    TlvField::new(
                        0x83,
                        Tlv::encode(&[
                            TlvField::new(0x04, vec![0x03]),
                            TlvField::new(0x05, b"two".to_vec()),
                        ]),
                    ),
                ]),
            ),
        ]);
        let second_page = Tlv::encode(&[TlvField::new(
            0x82,
            Tlv::encode(&[TlvField::new(
                0x83,
                Tlv::encode(&[
                    TlvField::new(0x04, vec![0x04]),
                    TlvField::new(0x05, b"three".to_vec()),
                ]),
            )]),
        )]);
        let mut list_requests = 0;
        let result = read(
            |_| false,
            |message| match message.command {
                0x04 => Ok(info.clone()),
                0x05 => {
                    list_requests += 1;
                    if list_requests == 1 {
                        // The first page asks for frame 0 with the initial endIndex 65535.
                        assert_eq!(
                            message.payload,
                            vec![0x01, 0x02, 0x00, 0x00, 0x04, 0x02, 0xff, 0xff]
                        );
                        Ok(first_page.clone())
                    } else {
                        // The second page asks for frame 1 and endIndex 3, the second item's index.
                        assert_eq!(
                            message.payload,
                            vec![0x01, 0x02, 0x00, 0x01, 0x04, 0x02, 0x00, 0x03]
                        );
                        Ok(second_page.clone())
                    }
                }
                0x06 => Ok(Vec::new()),
                _ => Err(MusicError::Malformed("unexpected request".to_owned())),
            },
        )
        .expect("two pages");
        assert_eq!(list_requests, 2);
        assert_eq!(result.frame_count, 2);
        assert_eq!(result.tracks.len(), 3);
        assert_eq!(result.tracks[2].title.as_deref(), Some("three"));
        assert!(result.playlists.is_empty());
        assert!(!result.pages_truncated);
    }

    #[test]
    fn expanded_capability_raises_the_page_cap_to_250() {
        // frameCount 1, but the expanded bit makes the loop run 250 times, as in Swift.
        let info = Tlv::encode(&[TlvField::new(0x01, vec![0x01])]);
        let mut list_requests = 0_u64;
        let result = read(
            |bit| bit == EXPANDED_MORE_MUSIC,
            |message| match message.command {
                0x04 => Ok(info.clone()),
                0x05 => {
                    list_requests += 1;
                    Ok(Vec::new())
                }
                0x06 => Ok(Vec::new()),
                _ => Err(MusicError::Malformed("unexpected request".to_owned())),
            },
        )
        .expect("capped pages");
        assert_eq!(result.tracks, Vec::new());
        // frame_count is 1, so min(1, 250, 2000) is still 1: the cap only raises the ceiling.
        assert_eq!(list_requests, 1);
        assert!(!result.pages_truncated);
    }

    #[test]
    fn a_playlist_is_reported_next_to_its_tracks() {
        // The shape of `fixtures/data/music.json`: one page with one track and one playlist. The
        // playlist's frame count is independent of the track list, so both must survive the read.
        let info = Tlv::encode(&[
            TlvField::new(0x01, vec![0x01]),
            TlvField::new(0x04, vec![0x00, 0x64]),
            TlvField::new(0x05, vec![0x00, 0x02]),
        ]);
        let page = Tlv::encode(&[
            TlvField::new(0x04, vec![0x00, 0x02]),
            TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(
                    0x83,
                    Tlv::encode(&[
                        TlvField::new(0x04, vec![0x00]),
                        TlvField::new(0x05, b"Synthetic Song".to_vec()),
                        TlvField::new(0x06, b"Synthetic Artist".to_vec()),
                        TlvField::new(0x07, b"song001.mp3".to_vec()),
                    ]),
                )]),
            ),
        ]);
        let playlists = Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[
                    TlvField::new(0x03, vec![0x01]),
                    TlvField::new(0x04, b"Favourites".to_vec()),
                    TlvField::new(0x05, vec![0x00, 0x02]),
                ]),
            )]),
        )]);
        let result = read(
            |_| false,
            |message| match message.command {
                0x04 => Ok(info.clone()),
                0x05 => Ok(page.clone()),
                0x06 => Ok(playlists.clone()),
                _ => Err(MusicError::Malformed("unexpected request".to_owned())),
            },
        )
        .expect("one page, one playlist");
        assert_eq!(result.frame_count, 1);
        assert_eq!(result.tracks.len(), 1);
        assert_eq!(result.tracks[0].title.as_deref(), Some("Synthetic Song"));
        assert_eq!(result.tracks[0].artist.as_deref(), Some("Synthetic Artist"));
        assert_eq!(result.tracks[0].file.as_deref(), Some("song001.mp3"));
        assert_eq!(result.playlists.len(), 1);
        assert_eq!(result.playlists[0].name.as_deref(), Some("Favourites"));
        assert_eq!(result.playlists[0].frame_count, Some(2));
        assert!(!result.pages_truncated);
    }

    #[test]
    fn page_limit_names_a_list_that_stops_at_the_cap() {
        assert_eq!(page_limit(0, false), (0, false));
        assert_eq!(page_limit(1, true), (1, false));
        // Without the expanded bit the announced count is its own ceiling.
        assert_eq!(page_limit(300, false), (300, false));
        // The expanded bit caps the walk at 250, so the list is a prefix.
        assert_eq!(page_limit(300, true), (EXPANDED_FRAME_LIMIT, true));
        // The hard cap applies even without the expanded bit.
        assert_eq!(page_limit(2_001, false), (MAX_FRAMES, true));
    }

    #[test]
    fn a_capped_read_is_marked_truncated() {
        // The expanded bit caps a 300-page announcement at 250 pages. Every page can be empty; the
        // point is that the read reports a prefix instead of an authoritative list.
        let info = Tlv::encode(&[TlvField::new(0x01, vec![0x01, 0x2c])]);
        let mut list_requests = 0_u64;
        let result = read(
            |bit| bit == EXPANDED_MORE_MUSIC,
            |message| match message.command {
                0x04 => Ok(info.clone()),
                0x05 => {
                    list_requests += 1;
                    Ok(Vec::new())
                }
                0x06 => Ok(Vec::new()),
                _ => Err(MusicError::Malformed("unexpected request".to_owned())),
            },
        )
        .expect("capped pages");
        assert_eq!(list_requests, EXPANDED_FRAME_LIMIT);
        assert!(result.pages_truncated);
    }

    #[test]
    fn playlists_are_truncated_at_the_swift_limit() {
        let mut entries = Vec::new();
        for id in 0..150_u8 {
            entries.extend_from_slice(&Tlv::encode(&[TlvField::new(
                0x82,
                Tlv::encode(&[TlvField::new(0x03, vec![id])]),
            )]));
        }
        let payload = Tlv::encode(&[TlvField::new(0x81, entries)]);
        assert_eq!(parse_playlists(&payload).expect("valid").len(), 150);

        let result = read(
            |_| false,
            |message| match message.command {
                0x04 => Ok(Vec::new()),
                0x06 => Ok(payload.clone()),
                _ => Err(MusicError::Malformed("unexpected request".to_owned())),
            },
        )
        .expect("no tracks, 150 playlists");
        assert_eq!(result.playlists.len(), MAX_PLAYLISTS);
    }
}
