//! Wire types of the desktop Spotify source.
//!
//! The panel sends a Spotify link, receives the resolved songs with their YouTube matches, and
//! sends back the rows the user checked. The audio is always downloaded by the existing YouTube
//! runner from the matched YouTube video id; Spotify supplies metadata only.
//!
//! Nothing here holds a Spotify token, cookie or account: the app never signs in to Spotify. The
//! pasted link is validated by [`super::url`] and never stored or passed to a process; spotDL
//! receives a URL rebuilt from the validated id.

use serde::{Deserialize, Serialize};
use specta::Type;

use super::super::youtube::{LibraryTrack, ToolInfo};

/// Which kind of public Spotify page the link names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SpotifyLinkKind {
    /// `open.spotify.com/playlist/<id>`.
    Playlist,
    /// `open.spotify.com/album/<id>`.
    Album,
    /// `open.spotify.com/track/<id>`.
    Track,
}

impl SpotifyLinkKind {
    /// The path segment used to rebuild the canonical URL.
    #[must_use]
    pub fn path(self) -> &'static str {
        match self {
            Self::Playlist => "playlist",
            Self::Album => "album",
            Self::Track => "track",
        }
    }
}

/// Tool discovery and the one-time notice, as the Spotify panel sees them.
///
/// `yt_dlp` and `ffmpeg` are the same executables the YouTube source uses: spotDL resolves the
/// matches, but the audio is downloaded by the app's own `yt-dlp` runner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyToolStatus {
    /// The `spotdl` executable used to read the Spotify list and find YouTube matches.
    pub spotdl: ToolInfo,
    /// The `yt-dlp` that downloads the matched audio.
    pub yt_dlp: ToolInfo,
    /// The `ffmpeg` used for the MP3 conversion.
    pub ffmpeg: ToolInfo,
    /// The one-time notice about Spotify, YouTube, spotDL and the user's responsibility.
    pub notice_accepted: bool,
}

impl SpotifyToolStatus {
    /// True when all three tools were found and the notice was accepted.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.spotdl.found && self.yt_dlp.found && self.ffmpeg.found && self.notice_accepted
    }
}

/// The YouTube video spotDL matched to one Spotify song.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyMatch {
    /// The matched YouTube video id. It is validated again before it becomes an argument or a path.
    pub video_id: String,
    /// YouTube's own title for the match, when the metadata read answered.
    pub title: Option<String>,
    /// YouTube's duration, when the metadata read answered.
    pub duration_seconds: Option<u32>,
}

/// One resolved Spotify song, with its YouTube match and the warnings the panel shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyTrack {
    /// Spotify track id from the save file. It is display data and a row key, never a path.
    pub spotify_id: String,
    /// Spotify's title. This is the title the library and the watch receive.
    pub title: String,
    /// Every credited artist, in Spotify order.
    pub artists: Vec<String>,
    /// Spotify duration in seconds.
    pub duration_seconds: Option<u32>,
    /// Album name, when spotDL reported one.
    pub album: Option<String>,
    /// The YouTube match, or `null` when spotDL found none or the match was not a YouTube URL.
    #[serde(rename = "match")]
    pub matched: Option<SpotifyMatch>,
    /// The Spotify and YouTube durations differ by more than about 10 seconds or 10 percent.
    pub duration_mismatch: bool,
    /// The matched YouTube video is already in this app's local library.
    pub in_library: bool,
    /// Spotify's cover art on a Spotify image host, when spotDL reported one.
    pub image_url: Option<String>,
}

/// A resolved Spotify playlist, album or single track.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyResolveResult {
    /// Which kind of page the link named.
    pub kind: SpotifyLinkKind,
    /// The validated Spotify id.
    pub spotify_id: String,
    /// The list name spotDL reported, when it did.
    pub title: Option<String>,
    /// Songs in Spotify order, capped at 500.
    pub items: Vec<SpotifyTrack>,
    /// Rows without a usable YouTube match. They stay in `items` but cannot be selected.
    pub unmatched_count: u32,
}

/// Phase of one Spotify read, as the progress event reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SpotifyResolveStage {
    /// spotDL is starting; no Spotify request has answered yet.
    Starting,
    /// spotDL is reading the playlist, album or track from Spotify.
    ReadingList,
    /// spotDL is searching YouTube Music for each song.
    Matching,
    /// spotDL finished its list; the app is checking the matched YouTube metadata.
    Done,
}

/// Progress of one Spotify read.
///
/// Emitted as `spotify-resolve-progress` (tauri-specta event name `spotifyResolveProgress`). It
/// carries the phase and two integer counts only: never a song name, artist, URL, Spotify id or
/// local path. A parser that cannot read the counts leaves them `None`, and the panel falls back to
/// an indeterminate status rather than guessing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyResolveProgress {
    /// What spotDL is doing.
    pub stage: SpotifyResolveStage,
    /// Songs finished so far, when spotDL reported enough to know it.
    pub completed: Option<u32>,
    /// Songs in the list, when spotDL reported enough to know it.
    pub total: Option<u32>,
}

/// One checked row the panel asks to download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyDownloadTrack {
    /// Spotify track id the row came from.
    pub spotify_id: String,
    /// The validated YouTube video id that will be downloaded.
    pub video_id: String,
    /// Spotify title; stored as the library track's title.
    pub title: String,
    /// Spotify artists joined into one string; stored as the watch's artist.
    pub artist: String,
    /// Spotify duration in seconds, when known.
    pub duration_seconds: Option<u32>,
}

/// Display context for a Spotify download batch; never the pasted link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyCollectionContext {
    /// Which kind of Spotify page the batch came from.
    pub kind: SpotifyLinkKind,
    /// The validated Spotify id.
    pub spotify_id: String,
    /// The list name, when known; the library row records it as the playlist title.
    pub title: Option<String>,
}

/// A download batch from the Spotify panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyDownloadRequest {
    /// Checked rows, in panel order. Every `videoId` must be unique.
    pub items: Vec<SpotifyDownloadTrack>,
    /// The resolved collection, when the rows came from one.
    pub collection: Option<SpotifyCollectionContext>,
}

/// What happened to one requested Spotify row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyDownloadItem {
    /// Spotify id the result belongs to.
    pub spotify_id: String,
    /// YouTube video id that was downloaded, or would have been.
    pub video_id: String,
    /// True when the MP3 is in the local library.
    pub ok: bool,
    /// The library row after a successful download.
    pub track: Option<LibraryTrack>,
    /// A message safe to show, for a failed or cancelled item.
    pub error: Option<String>,
}

/// The result of one Spotify download batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SpotifyDownloadResult {
    /// One entry per requested row, in request order.
    pub items: Vec<SpotifyDownloadItem>,
    /// True when cancellation stopped the batch before it finished.
    pub cancelled: bool,
}
