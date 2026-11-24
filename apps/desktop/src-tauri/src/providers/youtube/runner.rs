//! Running `yt-dlp` for the YouTube source (lane **Y1**).
//!
//! Every invocation is a [`tokio::process::Command`] with an argument vector, never a shell string.
//! The rules in `docs/desktop-youtube-source.md`:
//!
//! - fixed working directory: the app's `youtube-cache` directory, which the runner creates;
//! - fixed flags: `--ignore-config --no-exec --no-plugin-dirs`; no config file, no `--exec`, no
//!   third-party plugin directory can change what runs;
//! - the URL is rebuilt from the validated playlist id / video id, never the pasted string;
//! - the playlist read is `--flat-playlist -J` and only the documented fields are read;
//! - the download is
//!   `-f bestaudio -x --audio-format mp3 --audio-quality 128K --embed-metadata --newline
//!   --progress-template <fixed> --ffmpeg-location <found ffmpeg> --paths <temp> --output <temp>/<id>.%(ext)s`;
//! - `--no-playlist` keeps a video run to the one requested id;
//! - a timeout (playlist read and idle download) kills the process group, and
//!   `youtube_cancel_download` sets the atomic flag the runner checks between output lines;
//! - stderr is read for a short, safe message only; the URL, the title and the local paths are not
//!   copied into it.
//!
//! A download needs the title and uploader for the watch's metadata, but the command's request
//! carries only video ids. The runner therefore reads the video's own metadata with
//! `yt-dlp -J --no-playlist` (title, channel/uploader, duration) and then downloads it. A video
//! whose metadata cannot be read is one failed item, never a failed batch.
//!
//! Lane **Y1** replaces the stub bodies. The signatures are final.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use super::YoutubeError;
use super::library::LibraryPaths;
use super::tools::YoutubeTools;
use super::types::{LibraryTrack, YoutubeDownloadProgress, YoutubePlaylist, YoutubeSourceKind};
use super::url::PlaylistRef;

/// Display context for one video, taken from the batch request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadContext {
    /// Front end the batch came from.
    pub source: YoutubeSourceKind,
    /// Playlist title, when the batch carried one.
    pub playlist_title: Option<String>,
}

/// Reads a public playlist with `yt-dlp --flat-playlist -J`.
///
/// # Errors
///
/// [`YoutubeError::ToolMissing`] when `yt-dlp` is unusable, [`YoutubeError::Failed`] for a non-zero
/// exit, a timeout, unreadable JSON, or a response that is not a playlist.
pub async fn resolve_playlist(
    _tools: &YoutubeTools,
    _reference: &PlaylistRef,
) -> Result<YoutubePlaylist, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Reads a video's metadata and downloads it as a 128 kbps MP3 into the library directory.
///
/// The caller (the service in `mod.rs`) inserts the returned row into the manifest and owns the
/// per-batch cancellation flag and progress callback.
///
/// # Errors
///
/// [`YoutubeError::ToolMissing`] when a tool is unusable, [`YoutubeError::Failed`] for a non-zero
/// exit, a timeout, a cancelled process or an output file that is missing, and
/// [`YoutubeError::Library`] when the cache directory cannot be created.
pub async fn download_track(
    _tools: &YoutubeTools,
    _video_id: &str,
    _context: &DownloadContext,
    _paths: &LibraryPaths,
    _cache_root: &Path,
    _cancelled: &AtomicBool,
    _on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
) -> Result<LibraryTrack, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}
