//! Wire types of the desktop YouTube source.
//!
//! These are the only shapes that cross the Tauri boundary. They are mirrored in
//! `apps/desktop/ui/src/data/types.ts`; adding a field is a deliberate change to the Tauri
//! contract, so update the bindings and the TypeScript side together.
//!
//! Nothing here holds a cookie, a signed-in account, a URL query string or a token. A playlist URL
//! is validated by [`super::url`], used for one `yt-dlp` call and never stored.

use serde::{Deserialize, Serialize};
use specta::Type;

/// Which YouTube front end the link came from.
///
/// One source covers both: `youtube.com`, `www.youtube.com`, `m.youtube.com`, `youtu.be` and
/// `music.youtube.com` links all become a [`Self::Youtube`] or [`Self::YoutubeMusic`] playlist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum YoutubeSourceKind {
    /// A normal YouTube playlist link.
    Youtube,
    /// A `music.youtube.com` playlist link; the same download path, different display badge.
    YoutubeMusic,
    /// The row came from the Spotify source and was downloaded from a matched YouTube video.
    /// This variant is only ever a **library origin**; a YouTube link is never parsed as Spotify.
    Spotify,
}

impl YoutubeSourceKind {
    /// The wire id (`youtube` / `youtubeMusic` / `spotify`).
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Youtube => "youtube",
            Self::YoutubeMusic => "youtubeMusic",
            Self::Spotify => "spotify",
        }
    }
}

/// One local executable the source depends on.
///
/// `path` is the absolute path that was found. It belongs to this Mac, contains no secret and is
/// shown in the panel so a wrong Homebrew prefix is obvious; the diagnostic trace still names only
/// the tool and the result, never the path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolInfo {
    /// The executable exists, is a file and can be started.
    pub found: bool,
    /// Absolute path of the executable, when found.
    pub path: Option<String>,
    /// Version string as the tool printed it (`yt-dlp --version`), when it could be read.
    pub version: Option<String>,
    /// What is wrong and what to do about it, when `found` is false or the version failed.
    pub problem: Option<String>,
}

impl ToolInfo {
    /// A missing tool with an install hint, for the panel and for the command error.
    #[must_use]
    pub fn missing(problem: impl Into<String>) -> Self {
        Self {
            found: false,
            path: None,
            version: None,
            problem: Some(problem.into()),
        }
    }
}

/// Tool discovery and the one-time notice, as the source panel sees them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeToolStatus {
    /// The `yt-dlp` used for playlist reads and downloads.
    pub yt_dlp: ToolInfo,
    /// The `ffmpeg` yt-dlp is told about with `--ffmpeg-location`.
    pub ffmpeg: ToolInfo,
    /// The one-time notice about YouTube contact, the terms of service and responsibility.
    pub notice_accepted: bool,
}

impl YoutubeToolStatus {
    /// True when both tools were found and the notice was accepted.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.yt_dlp.found && self.ffmpeg.found && self.notice_accepted
    }
}

/// One item of a resolved playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct YoutubePlaylistItem {
    /// YouTube video id. It is the library id and the file stem.
    pub video_id: String,
    /// Video title as the playlist reports it.
    pub title: String,
    /// Channel, uploader or artist. The watch stores this as the track artist.
    pub artist: String,
    /// Duration in seconds, when the listing reported one.
    pub duration_seconds: Option<u32>,
    /// Size at the fixed 128 kbps MP3 bitrate: `16_000 × duration_seconds` bytes.
    #[specta(type = Option<specta_typescript::Number>)]
    pub estimated_bytes: Option<u64>,
    /// The video is already in this app's local library.
    pub in_library: bool,
    /// The entry can be downloaded (not a deleted, private or members-only video).
    pub available: bool,
    /// A small public thumbnail on a YouTube image host, when the listing reported one.
    pub image_url: Option<String>,
}

/// A public playlist, read with `yt-dlp --flat-playlist -J`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct YoutubePlaylist {
    /// YouTube playlist id, from the link's `list=` parameter or a `youtu.be` playlist path.
    pub playlist_id: String,
    /// Playlist title as YouTube reports it.
    pub title: String,
    /// Channel or uploader, when reported.
    pub uploader: Option<String>,
    /// Which front end the link named.
    pub source: YoutubeSourceKind,
    /// Playable and unavailable entries, in listing order.
    pub items: Vec<YoutubePlaylistItem>,
    /// Entries the listing marked unavailable; they are not in `items` as selectable rows.
    pub unavailable_count: u32,
}

/// One MP3 in the app-local library (`<app data>/music-library/`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibraryTrack {
    /// YouTube video id; also the file stem `<videoId>.mp3`.
    pub id: String,
    /// Stored title (the video title).
    pub title: String,
    /// Stored artist (the channel/uploader).
    pub artist: String,
    /// Duration in seconds, when known at download time.
    pub duration_seconds: Option<u32>,
    /// Actual size of the MP3 on this Mac.
    #[specta(type = specta_typescript::Number)]
    pub size_bytes: u64,
    /// Lower-case audio extension. The YouTube path always writes `mp3`.
    pub format: String,
    /// Which front end the playlist came from.
    pub source: YoutubeSourceKind,
    /// Playlist title the track was downloaded from, when the caller supplied one.
    pub playlist_title: Option<String>,
    /// When the download finished, as a local ISO 8601 instant.
    pub downloaded_at: String,
    /// Last known state: the track matches a row in the watch's music library.
    pub on_watch: bool,
    /// The name the watch stored the file under (`25/09`, often a UUID on the Fit 4).
    pub watch_file: Option<String>,
}

/// Everything the app has downloaded from YouTube.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LibrarySummary {
    /// Tracks, newest download first.
    pub tracks: Vec<LibraryTrack>,
    /// Sum of `tracks[].sizeBytes`.
    #[specta(type = specta_typescript::Number)]
    pub total_bytes: u64,
}

/// Optional playlist context for a download batch.
///
/// It is display metadata only; it never contains the URL. The library records the title so the
/// panel can group downloads, and the source so a YouTube Music download keeps its badge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct YoutubePlaylistContext {
    /// Playlist id the selection came from (already validated by `youtube_resolve_playlist`).
    pub playlist_id: String,
    /// Playlist title for the library row.
    pub title: String,
    /// Which front end the playlist was read from.
    pub source: YoutubeSourceKind,
}

/// A download batch from the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeDownloadRequest {
    /// Video ids the user checked, in listing order.
    pub video_ids: Vec<String>,
    /// Playlist context, when the selection came from a resolved playlist.
    pub playlist: Option<YoutubePlaylistContext>,
}

/// What happened to one requested video.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeDownloadItem {
    /// Video id the result belongs to.
    pub video_id: String,
    /// True when the MP3 is in the local library.
    pub ok: bool,
    /// The library row after a successful download.
    pub track: Option<LibraryTrack>,
    /// A message safe to show, for a failed or cancelled item.
    pub error: Option<String>,
}

/// The result of one download batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeDownloadResult {
    /// One entry per requested video id, in request order.
    pub items: Vec<YoutubeDownloadItem>,
    /// True when `youtube_cancel_download` stopped the batch before it finished.
    pub cancelled: bool,
}

/// Stage of one YouTube download, as the progress event reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum YoutubeDownloadStage {
    /// `yt-dlp` is fetching the audio stream.
    Downloading,
    /// `ffmpeg` is converting to MP3 128 kbps.
    Converting,
    /// The MP3 is in the library.
    Done,
    /// The item failed; `message` says why.
    Failed,
}

/// Progress of one video in a download batch.
///
/// Emitted as `youtube-download-progress` (tauri-specta event name `youtubeDownloadProgress`).
/// It carries the video id, a stage, an optional fraction and byte count, and a short message;
/// never the URL, the title or a file path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct YoutubeDownloadProgress {
    /// Video the event belongs to, so a stale event can be ignored.
    pub video_id: String,
    /// What the batch is doing for this video.
    pub stage: YoutubeDownloadStage,
    /// 0–1 while downloading or converting, when the tool reported enough to compute it.
    pub fraction: Option<f64>,
    /// Bytes written for this video so far, when known.
    #[specta(type = Option<specta_typescript::Number>)]
    pub bytes: Option<u64>,
    /// A short status or failure sentence; never a URL, title or local path.
    pub message: Option<String>,
}
