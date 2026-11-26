//! Wire types of the desktop Apple Music source.
//!
//! The panel sends a public `music.apple.com` playlist or album link, receives Apple Music's track
//! list with one YouTube search result per track, and sends back the rows the user checked. The
//! audio is always downloaded from the matched YouTube video id by the existing YouTube runner;
//! Apple Music supplies the list and its metadata only.
//!
//! Nothing here holds an Apple Music account, token, cookie or DRM key. The pasted link is
//! validated by [`super::url`] and never stored; the page request is made from the canonical URL
//! rebuilt from the validated id.

use serde::{Deserialize, Serialize};
use specta::Type;

use super::super::youtube::LibraryTrack;

/// Which kind of public Apple Music page the link names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AppleMusicLinkKind {
    /// `music.apple.com/<cc>/playlist/<slug>/<pl.…>`.
    Playlist,
    /// `music.apple.com/<cc>/album/<slug>/<numeric id>`.
    Album,
}

impl AppleMusicLinkKind {
    /// The path segment used to rebuild the canonical URL.
    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            Self::Playlist => "playlist",
            Self::Album => "album",
        }
    }
}

/// How sure the app is that a YouTube search result is the requested track.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AppleMusicConfidence {
    /// The normalised title and artist match and the durations agree within ten seconds.
    High,
    /// A result was chosen, but at least one signal was weak. The row is not selected by default.
    Low,
}

/// The YouTube result chosen for one Apple Music track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicMatch {
    /// The matched YouTube video id. It is validated again before it becomes an argument or a path.
    pub video_id: String,
    /// The candidate's YouTube title.
    pub title: String,
    /// The candidate's channel or uploader.
    pub channel: String,
    /// The candidate's duration, when the search reported one.
    pub duration_seconds: Option<u32>,
    /// High or low, from the normalised title/artist/duration score.
    pub confidence: AppleMusicConfidence,
}

/// One track read from the public Apple Music page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicTrack {
    /// Catalog song id when the page named one, otherwise a stable row id. Display and row key only.
    pub apple_music_id: String,
    /// Apple Music's title. This is the title the library and the watch receive.
    pub title: String,
    /// Apple Music's artist. It is the search term and the artist the watch receives.
    pub artist: String,
    /// Apple Music's duration in seconds, when the page reported one.
    pub duration_seconds: Option<u32>,
    /// The chosen YouTube result, or `null` when no candidate was acceptable.
    #[serde(rename = "match")]
    pub matched: Option<AppleMusicMatch>,
    /// The Apple Music and YouTube durations differ by more than ten seconds.
    pub duration_mismatch: bool,
    /// The matched YouTube video is already in this app's local library.
    pub in_library: bool,
}

/// A resolved Apple Music playlist or album.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicResolveResult {
    /// Which kind of page the link named.
    pub kind: AppleMusicLinkKind,
    /// The validated Apple Music catalog id.
    pub apple_music_id: String,
    /// The list name the page reported, when it did.
    pub title: Option<String>,
    /// Tracks in page order.
    pub items: Vec<AppleMusicTrack>,
    /// Rows without an acceptable YouTube result. They stay in `items` but cannot be selected.
    pub unmatched_count: u32,
    /// Apple Music reported more tracks than its public page exposed (see the source doc).
    pub truncated: bool,
    /// The track count the page reported, when it named one.
    pub reported_total: Option<u32>,
}

/// Phase of one Apple Music read, as the progress event reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AppleMusicResolveStage {
    /// The page request is starting.
    Starting,
    /// The public page is being read and parsed.
    ReadingList,
    /// `yt-dlp` is searching YouTube once per track.
    Matching,
    /// Every track has an answer and the matches are being assembled.
    Done,
}

/// Progress of one Apple Music read.
///
/// Emitted as `apple-music-resolve-progress` (tauri-specta event name
/// `appleMusicResolveProgress`). It carries the phase and two integer counts only: never a track
/// name, artist, URL or local path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicResolveProgress {
    /// What the reader is doing.
    pub stage: AppleMusicResolveStage,
    /// Tracks matched so far.
    pub completed: Option<u32>,
    /// Tracks in the list, once it has been read.
    pub total: Option<u32>,
}

/// One checked row the panel asks to download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicDownloadTrack {
    /// Apple Music row id the request came from.
    pub apple_music_id: String,
    /// The validated YouTube video id that will be downloaded.
    pub video_id: String,
    /// Apple Music title; stored as the library track's title.
    pub title: String,
    /// Apple Music artist; stored as the watch's artist.
    pub artist: String,
    /// Apple Music duration, when known.
    pub duration_seconds: Option<u32>,
}

/// Display context for an Apple Music download batch; never the pasted link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicCollectionContext {
    /// Which kind of page the batch came from.
    pub kind: AppleMusicLinkKind,
    /// The validated Apple Music catalog id.
    pub apple_music_id: String,
    /// The list name; the library row records it as the playlist title.
    pub title: Option<String>,
}

/// A download batch from the Apple Music panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicDownloadRequest {
    /// Checked rows, in panel order. Every `videoId` must be unique.
    pub items: Vec<AppleMusicDownloadTrack>,
    /// The resolved collection, when the rows came from one.
    pub collection: Option<AppleMusicCollectionContext>,
}

/// What happened to one requested Apple Music row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicDownloadItem {
    /// Apple Music row id the result belongs to.
    pub apple_music_id: String,
    /// YouTube video id that was downloaded, or would have been.
    pub video_id: String,
    /// True when the MP3 is in the local library.
    pub ok: bool,
    /// The library row after a successful download.
    pub track: Option<LibraryTrack>,
    /// A message safe to show, for a failed or cancelled item.
    pub error: Option<String>,
}

/// The result of one Apple Music download batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AppleMusicDownloadResult {
    /// One entry per requested row, in request order.
    pub items: Vec<AppleMusicDownloadItem>,
    /// True when cancellation stopped the batch before it finished.
    pub cancelled: bool,
}
