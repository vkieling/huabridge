//! Running `yt-dlp` for the YouTube source (lane **Y1**).
//!
//! Every invocation is a [`tokio::process::Command`] with an argument vector, never a shell string.
//! The rules in `docs/desktop-music.md`:
//!
//! - fixed working directory: the app's `youtube-cache` directory, which the runner creates;
//! - fixed flags: `--ignore-config --no-exec --no-plugin-dirs`; no config file, no `--exec`, no
//!   third-party plugin directory can change what runs;
//! - the URL is rebuilt from the validated playlist, mix or video id, never the pasted string;
//! - a playlist/mix read is `--flat-playlist -J` and only the documented fields are read; a mix
//!   with a seed uses the canonical `watch?v=<seed>&list=<RD id>` form;
//! - a single video read is the metadata invocation (`--no-playlist -J`) and becomes a one-item
//!   playlist, so the panel handles it with the same rows;
//! - the download is
//!   `-f bestaudio -x --audio-format mp3 --audio-quality 128K --embed-metadata --newline
//!   --progress-template <fixed> --ffmpeg-location <found ffmpeg> --paths <temp> --output <temp>/<id>.%(ext)s`;
//! - `--no-playlist` keeps a video run to the one requested id;
//! - a timeout (playlist read and idle download) stops the process, and
//!   `youtube_cancel_download` sets the atomic flag the runner checks between output lines;
//! - stderr is read for a short, safe message only; the URL, the title and the local paths are not
//!   copied into it.
//!
//! A download needs the title and uploader for the watch's metadata, but the command's request
//! carries only video ids. The runner therefore reads the video's own metadata with
//! `yt-dlp -J --no-playlist` (title, channel/uploader, duration) and then downloads it. A video
//! whose metadata cannot be read is one failed item, never a failed batch.
//!
//! # Cancellation and process groups
//!
//! Every child is started in its own process group (`Command::process_group(0)`). Cancellation and
//! the download timeouts kill the leader with [`tokio::process::Child::start_kill`] and the whole
//! group with `/bin/kill -KILL -- -<pgid>`, the same argument-vector helper the Spotify source
//! uses. That takes a `yt-dlp`-spawned `ffmpeg` down with it instead of letting the converter
//! outlive a cancelled download. No new dependency (and no `unsafe`) is needed. The playlist and
//! metadata reads are short and do not spawn children; they still use the same helper.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use tokio::io::{AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, BufReader};
use tokio::process::Command;

use super::YoutubeError;
use super::library::{self, LibraryPaths};
use super::tools::{self, YoutubeTools};
use super::types::{
    LibraryTrack, YoutubeDownloadProgress, YoutubeDownloadStage, YoutubePlaylist,
    YoutubePlaylistItem, YoutubeSourceKind,
};
use super::url::{self, PlaylistRef, VideoRef};

/// The fixed progress template. `yt-dlp` fills the two numbers; the runner parses them.
pub const PROGRESS_TEMPLATE: &str =
    "download:%(progress.downloaded_bytes)s/%(progress.total_bytes_estimate)s";
/// The only output template field is the id; a YouTube title never becomes a path.
pub const OUTPUT_TEMPLATE: &str = "%(id)s.%(ext)s";
/// A resolved playlist stops at this many rows.
pub const MAX_PLAYLIST_ITEMS: usize = 500;
/// A finished MP3 larger than this is refused (`docs/desktop-music.md`, "Download").
pub const MAX_TRACK_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// The estimate uses the fixed 128 kbps bitrate: bytes per second.
const ESTIMATED_BYTES_PER_SECOND: u64 = 16_000;
/// How much of a child's stderr is kept for the failure classification.
const STDERR_TAIL_BYTES: usize = 8 * 1024;
/// Cancellation is polled at this interval while a child runs.
const POLL_INTERVAL: Duration = Duration::from_millis(100);
/// How long a killed child may take to be reaped.
const KILL_WAIT: Duration = Duration::from_secs(5);
/// How long the pipe readers get to see EOF after a kill. A grandchild can inherit the pipes, so a
/// failed run must never wait on them for long.
const READER_DRAIN_WAIT: Duration = Duration::from_secs(1);

/// Display context for one video, taken from the batch request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadContext {
    /// Front end the batch came from.
    pub source: YoutubeSourceKind,
    /// Playlist title, when the batch carried one.
    pub playlist_title: Option<String>,
}

/// The three fields one downloaded row stores from the video itself.
///
/// The YouTube source reads them with `yt-dlp -J`; the Spotify source supplies the Spotify title,
/// artist and duration instead, because those are the metadata the watch should receive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackMetadata {
    /// Title stored in the library and sent to the watch.
    pub title: String,
    /// Artist stored in the library and sent to the watch.
    pub artist: String,
    /// Duration in seconds, when known.
    pub duration_seconds: Option<u32>,
    /// A small public thumbnail on a YouTube image host, when the document carried one.
    pub image_url: Option<String>,
}

/// Timeouts and stdout caps. Production uses [`Limits::default`]; tests shrink them.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Wall clock for one playlist read.
    pub resolve_timeout: Duration,
    /// Wall clock for one video's metadata read.
    pub metadata_timeout: Duration,
    /// How long a download may print nothing.
    pub download_idle_timeout: Duration,
    /// Wall clock for one video download and its conversion.
    pub download_timeout: Duration,
    /// Largest playlist document this app accepts.
    pub resolve_stdout_cap: usize,
    /// Largest video document this app accepts.
    pub metadata_stdout_cap: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            resolve_timeout: Duration::from_secs(60),
            metadata_timeout: Duration::from_secs(30),
            download_idle_timeout: Duration::from_secs(120),
            download_timeout: Duration::from_secs(30 * 60),
            resolve_stdout_cap: 16 * 1024 * 1024,
            metadata_stdout_cap: 8 * 1024 * 1024,
        }
    }
}

/// Reads a public playlist with `yt-dlp --flat-playlist -J`.
///
/// # Errors
///
/// [`YoutubeError::ToolMissing`] when `yt-dlp` is unusable, [`YoutubeError::Failed`] for a non-zero
/// exit, a timeout, unreadable JSON, or a response that is not a playlist.
pub async fn resolve_playlist(
    tools: &YoutubeTools,
    reference: &PlaylistRef,
    cache_root: &Path,
) -> Result<YoutubePlaylist, YoutubeError> {
    resolve_playlist_with(tools, reference, cache_root, &Limits::default()).await
}

async fn resolve_playlist_with(
    tools: &YoutubeTools,
    reference: &PlaylistRef,
    cache_root: &Path,
    limits: &Limits,
) -> Result<YoutubePlaylist, YoutubeError> {
    let yt_dlp = yt_dlp_path(tools)?;
    ensure_directory(cache_root).map_err(|_| {
        YoutubeError::Failed("The YouTube working directory could not be created.".to_owned())
    })?;

    let mut command = Command::new(yt_dlp);
    command
        .args([
            "--ignore-config",
            "--no-exec",
            "--no-plugin-dirs",
            "--flat-playlist",
            "-J",
        ])
        .arg(url::playlist_url(reference))
        .current_dir(cache_root);
    #[cfg(unix)]
    command.process_group(0);

    let started = Instant::now();
    let capture = run_capture(
        command,
        limits.resolve_timeout,
        limits.resolve_stdout_cap,
        None,
    )
    .await
    .map_err(resolve_failure)?;
    let playlist = parse_playlist(&capture.stdout, reference)?;

    if huabridge_proto::trace::enabled() {
        tracing::debug!(
            target: "huabridge_desktop_lib::providers",
            items = playlist.items.len(),
            unavailable = playlist.unavailable_count,
            elapsed_ms = started.elapsed().as_millis() as u64,
            "music youtube playlist read"
        );
    }
    Ok(playlist)
}

/// Reads one video's metadata as a one-item playlist.
///
/// The panel accepts a single video next to playlists and mixes, so the resolve command returns the
/// same [`YoutubePlaylist`] shape for it. `playlist_id` is the video id: it is a stable marker for
/// the row, and the batch request only carries video ids. The read is the existing metadata
/// invocation (`--no-playlist -J https://www.youtube.com/watch?v=<id>`), so it never resolves a
/// playlist that a copied link happened to carry.
///
/// # Errors
///
/// [`YoutubeError::ToolMissing`] when `yt-dlp` is unusable, and [`YoutubeError::Failed`] for a
/// non-zero exit, a timeout or unreadable metadata.
pub async fn resolve_video(
    tools: &YoutubeTools,
    video: &VideoRef,
    cache_root: &Path,
) -> Result<YoutubePlaylist, YoutubeError> {
    resolve_video_with(tools, video, cache_root, &Limits::default()).await
}

async fn resolve_video_with(
    tools: &YoutubeTools,
    video: &VideoRef,
    cache_root: &Path,
    limits: &Limits,
) -> Result<YoutubePlaylist, YoutubeError> {
    let yt_dlp = yt_dlp_path(tools)?;
    ensure_directory(cache_root).map_err(|_| {
        YoutubeError::Failed("The YouTube working directory could not be created.".to_owned())
    })?;

    let started = Instant::now();
    let cancelled = AtomicBool::new(false);
    let metadata = fetch_metadata(yt_dlp, &video.video_id, cache_root, &cancelled, limits).await?;
    let estimated_bytes = metadata
        .duration_seconds
        .map(|seconds| u64::from(seconds).saturating_mul(ESTIMATED_BYTES_PER_SECOND));

    if huabridge_proto::trace::enabled() {
        tracing::debug!(
            target: "huabridge_desktop_lib::providers",
            elapsed_ms = started.elapsed().as_millis() as u64,
            "music youtube video read"
        );
    }

    Ok(YoutubePlaylist {
        // A single video has no playlist title; this id is only a marker for the one-item list.
        playlist_id: video.video_id.clone(),
        title: metadata.title.clone(),
        uploader: Some(metadata.artist.clone()),
        source: video.source,
        items: vec![YoutubePlaylistItem {
            video_id: video.video_id.clone(),
            title: metadata.title,
            artist: metadata.artist,
            duration_seconds: metadata.duration_seconds,
            estimated_bytes,
            in_library: false,
            available: true,
            image_url: metadata.image_url,
        }],
        unavailable_count: 0,
    })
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
    tools: &YoutubeTools,
    video_id: &str,
    context: &DownloadContext,
    paths: &LibraryPaths,
    cache_root: &Path,
    cancelled: &AtomicBool,
    on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
) -> Result<LibraryTrack, YoutubeError> {
    download_track_inner(
        tools,
        video_id,
        None,
        context,
        paths,
        cache_root,
        cancelled,
        on_progress,
        &Limits::default(),
    )
    .await
}

/// Downloads one video and stores the supplied Spotify metadata instead of the video's own.
///
/// The audio path is identical to [`download_track`]; only the title, artist and duration that the
/// library and the watch receive come from the caller. The video id is still validated here.
///
/// # Errors
///
/// The same failures as [`download_track`].
#[expect(
    clippy::too_many_arguments,
    reason = "the download takes the track, its metadata and the run context"
)]
pub async fn download_track_with_metadata(
    tools: &YoutubeTools,
    video_id: &str,
    metadata: &TrackMetadata,
    context: &DownloadContext,
    paths: &LibraryPaths,
    cache_root: &Path,
    cancelled: &AtomicBool,
    on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
) -> Result<LibraryTrack, YoutubeError> {
    download_track_inner(
        tools,
        video_id,
        Some(metadata),
        context,
        paths,
        cache_root,
        cancelled,
        on_progress,
        &Limits::default(),
    )
    .await
}

/// Reads one video's title, artist and duration without downloading it.
///
/// This is the Spotify panel's duration check: spotDL resolves the match, and this read reports what
/// YouTube thinks the match is. The URL is rebuilt from the validated id.
///
/// # Errors
///
/// [`YoutubeError::ToolMissing`] when `yt-dlp` is unusable, and [`YoutubeError::Failed`] for a
/// non-zero exit, a timeout or an unreadable answer.
pub async fn probe_video(
    tools: &YoutubeTools,
    video_id: &str,
    cache_root: &Path,
) -> Result<TrackMetadata, YoutubeError> {
    let video_id = url::validate_video_id(video_id)
        .map_err(|_| YoutubeError::Failed("That video id is not valid.".to_owned()))?;
    let yt_dlp = yt_dlp_path(tools)?;
    ensure_directory(cache_root).map_err(|_| {
        YoutubeError::Failed("The YouTube working directory could not be created.".to_owned())
    })?;
    fetch_metadata(
        yt_dlp,
        video_id,
        cache_root,
        &AtomicBool::new(false),
        &Limits::default(),
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "the download takes the track, its metadata and the run context"
)]
async fn download_track_inner(
    tools: &YoutubeTools,
    video_id: &str,
    metadata_override: Option<&TrackMetadata>,
    context: &DownloadContext,
    paths: &LibraryPaths,
    cache_root: &Path,
    cancelled: &AtomicBool,
    on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    limits: &Limits,
) -> Result<LibraryTrack, YoutubeError> {
    let video_id = url::validate_video_id(video_id)
        .map_err(|_| YoutubeError::Failed("That video id is not valid.".to_owned()))?;
    let yt_dlp = yt_dlp_path(tools)?;
    let ffmpeg_directory = ffmpeg_directory(tools)?;

    let metadata = match metadata_override {
        Some(metadata) => metadata.clone(),
        None => match fetch_metadata(yt_dlp, video_id, cache_root, cancelled, limits).await {
            Ok(metadata) => metadata,
            Err(error) => {
                let message = error.to_string();
                report_failure(on_progress, video_id, &message, None);
                return Err(error);
            }
        },
    };

    if cancelled.load(Ordering::SeqCst) {
        let message = "The download was cancelled.";
        report_failure(on_progress, video_id, message, None);
        return Err(YoutubeError::Failed(message.to_owned()));
    }

    ensure_directory(cache_root).map_err(|_| {
        YoutubeError::Library("The YouTube working directory could not be created.".to_owned())
    })?;
    let directory = cache_root.join(video_id);
    if directory.exists() {
        let _ = std::fs::remove_dir_all(&directory);
    }
    std::fs::create_dir_all(&directory).map_err(|_| {
        YoutubeError::Library("The YouTube working directory could not be created.".to_owned())
    })?;
    set_mode(&directory, 0o700);
    let _cleanup = CacheDirectory {
        path: directory.clone(),
    };

    let video_url = url::video_url(video_id)?;
    let mut command = Command::new(yt_dlp);
    command
        .args(download_arguments(ffmpeg_directory, &directory, &video_url))
        .current_dir(cache_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(_) => {
            let message = "yt-dlp was found but could not be started. Reinstall it with \
                           `brew install yt-dlp`, then check again.";
            report_failure(on_progress, video_id, message, None);
            return Err(YoutubeError::ToolMissing(message.to_owned()));
        }
    };
    let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
        let message = "yt-dlp could not be started with readable output.";
        report_failure(on_progress, video_id, message, None);
        return Err(YoutubeError::Failed(message.to_owned()));
    };
    let stderr_task = tokio::spawn(read_tail(stderr));

    let started = Instant::now();
    let mut last_output = started;
    let mut last_bytes: Option<u64> = None;
    let mut saw_progress = false;
    let mut converting_reported = false;
    let mut lines = BufReader::new(stdout).lines();
    let mut stop: Option<DownloadStop> = None;

    loop {
        if cancelled.load(Ordering::SeqCst) {
            stop = Some(DownloadStop::Cancelled);
            break;
        }
        let now = Instant::now();
        let overall_left = limits
            .download_timeout
            .saturating_sub(now.duration_since(started));
        if overall_left.is_zero() {
            stop = Some(DownloadStop::Timeout);
            break;
        }
        let idle_left = limits
            .download_idle_timeout
            .saturating_sub(now.duration_since(last_output));
        if idle_left.is_zero() {
            stop = Some(DownloadStop::Idle);
            break;
        }
        let wait = idle_left.min(overall_left).min(POLL_INTERVAL);
        match tokio::time::timeout(wait, lines.next_line()).await {
            Ok(Ok(Some(line))) => {
                last_output = Instant::now();
                if let Some((downloaded, total)) = parse_progress_line(&line) {
                    saw_progress = true;
                    last_bytes = Some(downloaded);
                    let fraction = total
                        .filter(|total| *total > 0)
                        .map(|total| (downloaded as f64 / total as f64).clamp(0.0, 1.0));
                    on_progress(YoutubeDownloadProgress {
                        video_id: video_id.to_owned(),
                        stage: YoutubeDownloadStage::Downloading,
                        fraction,
                        bytes: Some(downloaded),
                        message: None,
                    });
                } else if saw_progress && !converting_reported {
                    // `yt-dlp` prints `[ExtractAudio]`/`[Metadata]` once the stream is complete;
                    // the next stage is ffmpeg, which can run for a while.
                    converting_reported = true;
                    on_progress(YoutubeDownloadProgress {
                        video_id: video_id.to_owned(),
                        stage: YoutubeDownloadStage::Converting,
                        fraction: None,
                        bytes: last_bytes,
                        message: None,
                    });
                }
            }
            Ok(Ok(None)) => break,
            Ok(Err(_)) => {
                stop = Some(DownloadStop::Stream);
                break;
            }
            Err(_) => {}
        }
    }

    let status = if stop.is_some() {
        stop_child(&mut child).await;
        None
    } else {
        wait_for_exit(&mut child, started, cancelled, limits, &mut stop).await
    };
    let stderr = collect_tail(stderr_task).await;

    if let Some(stop) = stop {
        let message = match stop {
            DownloadStop::Cancelled => "The download was cancelled.",
            DownloadStop::Idle => "yt-dlp stopped reporting progress.",
            DownloadStop::Timeout => "The download took too long.",
            DownloadStop::Stream => "The download output could not be read.",
        };
        report_failure(on_progress, video_id, message, last_bytes);
        return Err(YoutubeError::Failed(message.to_owned()));
    }
    if status.is_none_or(|status| !status.success()) {
        let message = download_failure_message(&stderr);
        report_failure(on_progress, video_id, &message, last_bytes);
        return Err(YoutubeError::Failed(message));
    }

    if !converting_reported {
        on_progress(YoutubeDownloadProgress {
            video_id: video_id.to_owned(),
            stage: YoutubeDownloadStage::Converting,
            fraction: None,
            bytes: last_bytes,
            message: None,
        });
    }

    if cancelled.load(Ordering::SeqCst) {
        let message = "The download was cancelled.";
        report_failure(on_progress, video_id, message, last_bytes);
        return Err(YoutubeError::Failed(message.to_owned()));
    }

    let produced = directory.join(format!("{video_id}.mp3"));
    let size = match std::fs::metadata(&produced) {
        Ok(metadata) if metadata.is_file() && metadata.len() > 0 => metadata.len(),
        Ok(_) => {
            let message = "The downloaded file was empty.";
            report_failure(on_progress, video_id, message, last_bytes);
            return Err(YoutubeError::Failed(message.to_owned()));
        }
        Err(_) => {
            let message = "yt-dlp finished without writing an MP3 file.";
            report_failure(on_progress, video_id, message, last_bytes);
            return Err(YoutubeError::Failed(message.to_owned()));
        }
    };
    if size > MAX_TRACK_BYTES {
        let message = format!(
            "The downloaded track is larger than the {} MB limit.",
            MAX_TRACK_BYTES / (1024 * 1024)
        );
        report_failure(on_progress, video_id, &message, Some(size));
        return Err(YoutubeError::Failed(message));
    }

    let track = LibraryTrack {
        id: video_id.to_owned(),
        title: metadata.title,
        artist: metadata.artist,
        duration_seconds: metadata.duration_seconds,
        size_bytes: size,
        format: "mp3".to_owned(),
        source: context.source,
        playlist_title: context.playlist_title.clone(),
        downloaded_at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
        on_watch: false,
        watch_file: None,
    };

    // The library owns the install: it validates again, moves the file into `files/` with one
    // rename, sets 0600 and writes the authoritative row (real size, off-watch).
    let summary = match library::manifest::add_track(paths, &produced, track) {
        Ok(summary) => summary,
        Err(error) => {
            let message = error.to_string();
            report_failure(on_progress, video_id, &message, Some(size));
            return Err(error);
        }
    };
    let Some(track) = summary.tracks.into_iter().find(|row| row.id == video_id) else {
        let message = "The downloaded track was not recorded in the library.";
        report_failure(on_progress, video_id, message, Some(size));
        return Err(YoutubeError::Library(message.to_owned()));
    };

    on_progress(YoutubeDownloadProgress {
        video_id: video_id.to_owned(),
        stage: YoutubeDownloadStage::Done,
        fraction: Some(1.0),
        bytes: Some(track.size_bytes),
        message: None,
    });

    Ok(track)
}

/// The metadata read's result, only the three fields the watch row needs.
async fn fetch_metadata(
    yt_dlp: &Path,
    video_id: &str,
    cache_root: &Path,
    cancelled: &AtomicBool,
    limits: &Limits,
) -> Result<TrackMetadata, YoutubeError> {
    let video_url = url::video_url(video_id)?;
    let mut command = Command::new(yt_dlp);
    command
        .args([
            "--ignore-config",
            "--no-exec",
            "--no-plugin-dirs",
            "--no-playlist",
            "-J",
        ])
        .arg(video_url)
        .current_dir(cache_root);
    #[cfg(unix)]
    command.process_group(0);
    let capture = run_capture(
        command,
        limits.metadata_timeout,
        limits.metadata_stdout_cap,
        Some(cancelled),
    )
    .await
    .map_err(metadata_failure)?;
    parse_metadata(&capture.stdout)
}

fn parse_metadata(bytes: &[u8]) -> Result<TrackMetadata, YoutubeError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| {
        YoutubeError::Failed("YouTube's video answer could not be read.".to_owned())
    })?;
    let object = value.as_object().ok_or_else(|| {
        YoutubeError::Failed("YouTube's video answer could not be read.".to_owned())
    })?;
    if object.get("_type").and_then(Value::as_str) == Some("playlist") {
        return Err(YoutubeError::Failed(
            "YouTube returned a playlist instead of one video.".to_owned(),
        ));
    }
    Ok(TrackMetadata {
        title: text_field(object, "title").unwrap_or_else(|| "Untitled video".to_owned()),
        artist: text_field(object, "uploader")
            .or_else(|| text_field(object, "channel"))
            .unwrap_or_else(|| "Unknown artist".to_owned()),
        duration_seconds: duration_seconds(&value),
        image_url: thumbnail_url(object),
    })
}

/// Maps `--flat-playlist -J` to the wire playlist. Only the documented fields are read.
fn parse_playlist(bytes: &[u8], reference: &PlaylistRef) -> Result<YoutubePlaylist, YoutubeError> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| {
        YoutubeError::Failed("YouTube's playlist answer could not be read.".to_owned())
    })?;
    let object = value.as_object().ok_or_else(|| {
        YoutubeError::Failed("YouTube's playlist answer could not be read.".to_owned())
    })?;
    let Some(entries) = object.get("entries").and_then(Value::as_array) else {
        return Err(YoutubeError::Failed(
            "That link is not a playlist.".to_owned(),
        ));
    };
    let playlist_id = object
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_playlist_id(id))
        .map_or_else(|| reference.playlist_id.clone(), str::to_owned);
    let title = text_field(object, "title").unwrap_or_else(|| "YouTube playlist".to_owned());
    let uploader = text_field(object, "uploader").or_else(|| text_field(object, "channel"));

    let mut items = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut unavailable_count = 0_u32;
    for entry in entries {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let unavailable = entry_unavailable(entry);
        let Some(video_id) = entry
            .get("id")
            .and_then(Value::as_str)
            .filter(|id| url::validate_video_id(id).is_ok())
        else {
            if unavailable {
                unavailable_count = unavailable_count.saturating_add(1);
            }
            continue;
        };
        if !seen.insert(video_id.to_owned()) {
            continue;
        }
        if items.len() >= MAX_PLAYLIST_ITEMS {
            break;
        }
        if unavailable {
            unavailable_count = unavailable_count.saturating_add(1);
        }
        let title = text_field(entry, "title").unwrap_or_else(|| {
            if unavailable {
                "Unavailable video".to_owned()
            } else {
                "Untitled video".to_owned()
            }
        });
        let artist = text_field(entry, "uploader")
            .or_else(|| text_field(entry, "channel"))
            .or_else(|| uploader.clone())
            .unwrap_or_else(|| "Unknown artist".to_owned());
        let duration = entry_duration(entry);
        items.push(YoutubePlaylistItem {
            video_id: video_id.to_owned(),
            title,
            artist,
            duration_seconds: duration,
            estimated_bytes: duration
                .map(|seconds| u64::from(seconds).saturating_mul(ESTIMATED_BYTES_PER_SECOND)),
            in_library: false,
            available: !unavailable,
            image_url: thumbnail_url(entry),
        });
    }

    Ok(YoutubePlaylist {
        playlist_id,
        title,
        uploader,
        source: reference.source,
        items,
        unavailable_count,
    })
}

/// A flat entry the listing marked private, deleted, members-only or otherwise unplayable.
fn entry_unavailable(entry: &Map<String, Value>) -> bool {
    if entry.get("is_unavailable").and_then(Value::as_bool) == Some(true) {
        return true;
    }
    match entry.get("availability").and_then(Value::as_str) {
        Some(availability) => !matches!(availability, "public" | "unlisted"),
        None => false,
    }
}

fn text_field(object: &Map<String, Value>, key: &str) -> Option<String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn duration_seconds(value: &Value) -> Option<u32> {
    duration_of(value.get("duration"))
}

fn entry_duration(entry: &Map<String, Value>) -> Option<u32> {
    duration_of(entry.get("duration"))
}

fn duration_of(value: Option<&Value>) -> Option<u32> {
    value
        .and_then(Value::as_u64)
        .filter(|seconds| *seconds > 0)
        .map(|seconds| u32::try_from(seconds).unwrap_or(u32::MAX))
}

/// The smallest thumbnail worth showing at a 40 px row; anything smaller looks blurry.
const THUMBNAIL_MIN_PIXELS: u64 = 64;

/// A listing entry's thumbnail: the smallest `thumbnails[]` entry at least
/// [`THUMBNAIL_MIN_PIXELS`] wide (or tall), then the single `thumbnail` string.
///
/// Only an `https` URL on a `*.ytimg.com` host is accepted, so a feed cannot make the webview
/// request another host. A missing or refused URL is `None` and the row keeps the tab icon.
fn thumbnail_url(object: &Map<String, Value>) -> Option<String> {
    let mut best: Option<(u64, String)> = None;
    if let Some(thumbnails) = object.get("thumbnails").and_then(Value::as_array) {
        for thumbnail in thumbnails {
            let Some(thumbnail) = thumbnail.as_object() else {
                continue;
            };
            let Some(url) = thumbnail
                .get("url")
                .and_then(Value::as_str)
                .filter(|url| is_youtube_image_url(url))
            else {
                continue;
            };
            let width = thumbnail.get("width").and_then(Value::as_u64).unwrap_or(0);
            let height = thumbnail.get("height").and_then(Value::as_u64).unwrap_or(0);
            let size = width.max(height);
            if size < THUMBNAIL_MIN_PIXELS {
                continue;
            }
            if best.as_ref().is_none_or(|(best_size, _)| size < *best_size) {
                best = Some((size, url.to_owned()));
            }
        }
    }
    if let Some((_, url)) = best {
        return Some(url);
    }
    object
        .get("thumbnail")
        .and_then(Value::as_str)
        .filter(|url| is_youtube_image_url(url))
        .map(str::to_owned)
}

/// `https://` on `i.ytimg.com` or any `*.ytimg.com` host.
fn is_youtube_image_url(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    // The authority ends at the first path, query or fragment. Userinfo is dropped first, so
    // `https://i.ytimg.com@evil.example/` cannot pass as a YouTube host.
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default();
    let host = authority.split(':').next().unwrap_or_default();
    let host = host.to_ascii_lowercase();
    host == "i.ytimg.com" || host.ends_with(".ytimg.com")
}

fn valid_playlist_id(value: &str) -> bool {
    (10..=64).contains(&value.len())
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

/// The exact argument vector of one download. The last element is the canonical video URL, never
/// the pasted link.
fn download_arguments(
    ffmpeg_directory: &Path,
    cache_directory: &Path,
    video_url: &str,
) -> Vec<String> {
    vec![
        "--ignore-config".to_owned(),
        "--no-exec".to_owned(),
        "--no-plugin-dirs".to_owned(),
        "--no-playlist".to_owned(),
        "-f".to_owned(),
        "bestaudio".to_owned(),
        "-x".to_owned(),
        "--audio-format".to_owned(),
        "mp3".to_owned(),
        "--audio-quality".to_owned(),
        "128K".to_owned(),
        "--embed-metadata".to_owned(),
        "--newline".to_owned(),
        "--no-part".to_owned(),
        "--progress-template".to_owned(),
        PROGRESS_TEMPLATE.to_owned(),
        "--ffmpeg-location".to_owned(),
        ffmpeg_directory.display().to_string(),
        "--paths".to_owned(),
        cache_directory.display().to_string(),
        "--output".to_owned(),
        cache_directory.join(OUTPUT_TEMPLATE).display().to_string(),
        video_url.to_owned(),
    ]
}

fn yt_dlp_path(tools: &YoutubeTools) -> Result<&Path, YoutubeError> {
    tools.yt_dlp_path().ok_or_else(|| {
        YoutubeError::ToolMissing(
            tools
                .yt_dlp
                .problem
                .clone()
                .unwrap_or_else(|| tools::MISSING_YT_DLP.to_owned()),
        )
    })
}

fn ffmpeg_directory(tools: &YoutubeTools) -> Result<&Path, YoutubeError> {
    tools.ffmpeg_directory().ok_or_else(|| {
        YoutubeError::ToolMissing(
            tools
                .ffmpeg
                .problem
                .clone()
                .unwrap_or_else(|| tools::MISSING_FFMPEG.to_owned()),
        )
    })
}

/// One value per progress line. `NA` and `0` mean "no estimate yet", not a fraction.
fn parse_progress_line(line: &str) -> Option<(u64, Option<u64>)> {
    let payload = line.strip_prefix("download:").unwrap_or(line).trim();
    let (downloaded, total) = payload.split_once('/')?;
    let downloaded: u64 = downloaded.trim().parse().ok()?;
    let total = total.trim().parse::<u64>().ok().filter(|total| *total > 0);
    Some((downloaded, total))
}

fn report_failure(
    on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    video_id: &str,
    message: &str,
    bytes: Option<u64>,
) {
    on_progress(YoutubeDownloadProgress {
        video_id: video_id.to_owned(),
        stage: YoutubeDownloadStage::Failed,
        fraction: None,
        bytes,
        message: Some(message.to_owned()),
    });
}

/// Why a finished or stopped download did not produce a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DownloadStop {
    Cancelled,
    Idle,
    Timeout,
    Stream,
}

/// Why a short capture (playlist or metadata) failed.
#[derive(Debug)]
enum CaptureError {
    Spawn,
    Timeout,
    Cancelled,
    TooLarge,
    Failed { stderr: Vec<u8> },
}

struct Capture {
    stdout: Vec<u8>,
}

/// Runs a command, captures its stdout (bounded) and stderr (tail only), and enforces a timeout.
async fn run_capture(
    mut command: Command,
    timeout: Duration,
    stdout_cap: usize,
    cancelled: Option<&AtomicBool>,
) -> Result<Capture, CaptureError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = command.spawn().map_err(|_| CaptureError::Spawn)?;
    let Some(stdout) = child.stdout.take() else {
        return Err(CaptureError::Spawn);
    };
    let Some(stderr) = child.stderr.take() else {
        return Err(CaptureError::Spawn);
    };
    let stdout_task = tokio::spawn(read_capped(stdout, stdout_cap));
    let stderr_task = tokio::spawn(read_tail(stderr));

    let started = Instant::now();
    let mut failure: Option<CaptureError> = None;
    let mut status = None;
    loop {
        if cancelled.is_some_and(|flag| flag.load(Ordering::SeqCst)) {
            failure = Some(CaptureError::Cancelled);
            break;
        }
        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            failure = Some(CaptureError::Timeout);
            break;
        }
        match tokio::time::timeout(remaining.min(POLL_INTERVAL), child.wait()).await {
            Ok(Ok(exit)) => {
                status = Some(exit);
                break;
            }
            Ok(Err(_)) => {
                failure = Some(CaptureError::Spawn);
                break;
            }
            Err(_) => {}
        }
    }
    if failure.is_some() {
        stop_child(&mut child).await;
    }

    let (stdout, overflow) = collect_capped(stdout_task).await;
    let stderr = collect_tail(stderr_task).await;

    if let Some(failure) = failure {
        return Err(failure);
    }
    let Some(status) = status else {
        return Err(CaptureError::Spawn);
    };
    if !status.success() {
        return Err(CaptureError::Failed { stderr });
    }
    if overflow {
        return Err(CaptureError::TooLarge);
    }
    Ok(Capture { stdout })
}

/// Reads at most `cap` bytes and drains the rest; `true` means the child printed more.
async fn read_capped(mut reader: impl AsyncRead + Unpin, cap: usize) -> (Vec<u8>, bool) {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 8 * 1024];
    let mut overflow = false;
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(read) => {
                let room = cap.saturating_sub(buffer.len());
                if read <= room {
                    buffer.extend_from_slice(&chunk[..read]);
                } else {
                    buffer.extend_from_slice(&chunk[..room]);
                    overflow = true;
                }
            }
            Err(_) => break,
        }
    }
    (buffer, overflow)
}

/// Reads all of a stream but keeps only its last [`STDERR_TAIL_BYTES`].
async fn read_tail(mut reader: impl AsyncRead + Unpin) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4 * 1024];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(read) => {
                buffer.extend_from_slice(&chunk[..read]);
                if buffer.len() > STDERR_TAIL_BYTES {
                    let excess = buffer.len() - STDERR_TAIL_BYTES;
                    buffer.drain(..excess);
                }
            }
            Err(_) => break,
        }
    }
    buffer
}

async fn collect_capped(mut handle: tokio::task::JoinHandle<(Vec<u8>, bool)>) -> (Vec<u8>, bool) {
    match tokio::time::timeout(READER_DRAIN_WAIT, &mut handle).await {
        Ok(Ok(value)) => value,
        Ok(Err(_)) => (Vec::new(), false),
        Err(_) => {
            handle.abort();
            (Vec::new(), false)
        }
    }
}

async fn collect_tail(mut handle: tokio::task::JoinHandle<Vec<u8>>) -> Vec<u8> {
    match tokio::time::timeout(READER_DRAIN_WAIT, &mut handle).await {
        Ok(Ok(bytes)) => bytes,
        Ok(Err(_)) => Vec::new(),
        Err(_) => {
            handle.abort();
            Vec::new()
        }
    }
}

/// Kills the child and waits a bounded time for it to be reaped.
async fn stop_child(child: &mut tokio::process::Child) {
    // `process_group(0)` made the child its own group leader, so its pid is also the pgid. Killing
    // the group first stops a converter `yt-dlp` spawned; `start_kill` covers a child that already
    // left the group or a platform without process groups.
    if let Some(process_group) = child.id() {
        kill_process_group(process_group);
    }
    let _ = child.start_kill();
    let _ = tokio::time::timeout(KILL_WAIT, child.wait()).await;
}

/// Sends `SIGKILL` to a whole process group, so a `yt-dlp`-spawned `ffmpeg` stops too.
///
/// The group is created by `process_group(0)` on the spawn, making the child its own group leader.
/// `/bin/kill` is invoked with an argument vector (never a shell); a group that already exited makes
/// it fail harmlessly. This is the same helper shape the Spotify source uses
/// (`providers/spotify/mod.rs`), and it needs no `libc` or `unsafe` code.
#[cfg(unix)]
fn kill_process_group(process_group: u32) {
    if process_group == 0 {
        return;
    }
    let _ = std::process::Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{process_group}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(unix))]
fn kill_process_group(_process_group: u32) {}

async fn wait_for_exit(
    child: &mut tokio::process::Child,
    started: Instant,
    cancelled: &AtomicBool,
    limits: &Limits,
    stop: &mut Option<DownloadStop>,
) -> Option<std::process::ExitStatus> {
    loop {
        if cancelled.load(Ordering::SeqCst) {
            *stop = Some(DownloadStop::Cancelled);
            stop_child(child).await;
            return None;
        }
        let remaining = limits.download_timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            *stop = Some(DownloadStop::Timeout);
            stop_child(child).await;
            return None;
        }
        match tokio::time::timeout(remaining.min(POLL_INTERVAL), child.wait()).await {
            Ok(Ok(status)) => return Some(status),
            Ok(Err(_)) => {
                *stop = Some(DownloadStop::Stream);
                stop_child(child).await;
                return None;
            }
            Err(_) => {}
        }
    }
}

fn resolve_failure(failure: CaptureError) -> YoutubeError {
    match failure {
        CaptureError::Spawn => YoutubeError::ToolMissing(
            "yt-dlp was found but could not be started. Reinstall it with `brew install yt-dlp`, \
             then check again."
                .to_owned(),
        ),
        CaptureError::Timeout => {
            YoutubeError::Failed("Reading the playlist took too long.".to_owned())
        }
        CaptureError::Cancelled => {
            YoutubeError::Failed("Reading the playlist was cancelled.".to_owned())
        }
        CaptureError::TooLarge => YoutubeError::Failed(
            "yt-dlp returned more playlist data than this app accepts.".to_owned(),
        ),
        CaptureError::Failed { stderr } => youtube_failure("playlist", &stderr),
    }
}

fn metadata_failure(failure: CaptureError) -> YoutubeError {
    match failure {
        CaptureError::Spawn => YoutubeError::ToolMissing(
            "yt-dlp was found but could not be started. Reinstall it with `brew install yt-dlp`, \
             then check again."
                .to_owned(),
        ),
        CaptureError::Timeout => {
            YoutubeError::Failed("Reading this video's metadata took too long.".to_owned())
        }
        CaptureError::Cancelled => YoutubeError::Failed("The download was cancelled.".to_owned()),
        CaptureError::TooLarge => {
            YoutubeError::Failed("yt-dlp returned more metadata than this app accepts.".to_owned())
        }
        CaptureError::Failed { stderr } => youtube_failure("metadata", &stderr),
    }
}

/// Classifies a child's stderr into a fixed, safe sentence.
///
/// The raw line is never returned: it routinely contains the URL, the file path and the video
/// title. Only a short known failure class survives, and an unknown failure becomes one generic
/// sentence.
fn youtube_failure(kind: &str, stderr: &[u8]) -> YoutubeError {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let message = match kind {
        "playlist" => {
            if text.contains("private")
                || text.contains("members-only")
                || text.contains("join this channel")
            {
                "Private and members-only playlists are not supported."
            } else if text.contains("http error 404") || text.contains("not found") {
                "YouTube did not find that playlist."
            } else if text.contains("unsupported url") {
                "That link was not a playlist yt-dlp could read."
            } else if text.contains("sign in") || text.contains("cookies") {
                "YouTube asked for a sign-in; this build does not use cookies."
            } else {
                "yt-dlp could not read that playlist."
            }
        }
        "metadata" => {
            "YouTube did not return metadata for this video. It may be private, removed or \
             region-locked."
        }
        _ => "yt-dlp could not download this video.",
    };
    YoutubeError::Failed(message.to_owned())
}

fn download_failure_message(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let message = if text.contains("private video") || text.contains("this video is private") {
        "The video is private."
    } else if text.contains("members-only") || text.contains("join this channel") {
        "The video is for channel members only."
    } else if text.contains("video unavailable")
        || text.contains("not available")
        || text.contains("has been removed")
    {
        "The video is unavailable."
    } else if text.contains("sign in to confirm")
        || text.contains("cookies")
        || text.contains("not a bot")
    {
        "YouTube asked for a sign-in; this build does not use cookies."
    } else if text.contains("http error 404") || text.contains("not found") {
        "YouTube did not find that video."
    } else if text.contains("http error 429") || text.contains("too many requests") {
        "YouTube is rate-limiting this Mac. Try again later."
    } else if text.contains("ffmpeg")
        && (text.contains("not found") || text.contains("not installed"))
    {
        "ffmpeg was not found where yt-dlp expected it."
    } else if text.contains("unsupported url") {
        "The video link was not one yt-dlp could read."
    } else if text.contains("timed out") || text.contains("timeout") {
        "yt-dlp timed out."
    } else {
        "yt-dlp could not download this video."
    };
    message.to_owned()
}

/// `<app data>/youtube-cache/<videoId>`, removed on every return path.
struct CacheDirectory {
    path: PathBuf,
}

impl Drop for CacheDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn ensure_directory(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    set_mode(path, 0o700);
    Ok(())
}

/// Sets POSIX permissions where the platform has them.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::youtube::types::ToolInfo;

    const STUB_PLAYLIST: &str = "PLdemoPlaylist00000000000000000001";

    fn stub() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/yt-dlp-stub.sh")
    }

    fn tools() -> YoutubeTools {
        let path = stub().display().to_string();
        YoutubeTools {
            yt_dlp: ToolInfo {
                found: true,
                path: Some(path.clone()),
                version: Some("2026.11.23".to_owned()),
                problem: None,
            },
            ffmpeg: ToolInfo {
                found: true,
                path: Some(path),
                version: Some("8.0.1-stub".to_owned()),
                problem: None,
            },
        }
    }

    fn reference(playlist_id: &str) -> PlaylistRef {
        PlaylistRef {
            playlist_id: playlist_id.to_owned(),
            source: YoutubeSourceKind::Youtube,
            kind: url::PlaylistKind::Playlist,
            seed_video_id: None,
        }
    }

    fn mix(playlist_id: &str, seed_video_id: Option<&str>) -> PlaylistRef {
        PlaylistRef {
            playlist_id: playlist_id.to_owned(),
            source: YoutubeSourceKind::Youtube,
            kind: url::PlaylistKind::Mix,
            seed_video_id: seed_video_id.map(str::to_owned),
        }
    }

    fn record_arguments(cache: &Path) {
        std::fs::write(cache.join(".yt-dlp-stub-record"), b"").expect("the fixture marker");
    }

    fn recorded_arguments(cache: &Path) -> Vec<String> {
        std::fs::read_to_string(cache.join(".yt-dlp-stub-args"))
            .expect("the fixture argument record")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[tokio::test]
    async fn resolve_maps_the_flat_playlist() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let playlist = resolve_playlist_with(
            &tools(),
            &reference(STUB_PLAYLIST),
            cache.path(),
            &Limits::default(),
        )
        .await
        .expect("the stub playlist");

        assert_eq!(playlist.playlist_id, STUB_PLAYLIST);
        assert_eq!(playlist.title, "Example Playlist");
        assert_eq!(playlist.uploader.as_deref(), Some("Demo Channel"));
        assert_eq!(playlist.source, YoutubeSourceKind::Youtube);
        assert_eq!(playlist.unavailable_count, 0);
        assert_eq!(playlist.items.len(), 3);
        assert_eq!(playlist.items[0].video_id, "demoTrack01");
        assert_eq!(playlist.items[0].title, "Example Session One");
        assert_eq!(playlist.items[0].artist, "Demo Channel");
        assert_eq!(playlist.items[0].duration_seconds, Some(214));
        assert_eq!(playlist.items[0].estimated_bytes, Some(214 * 16_000));
        assert!(playlist.items[0].available);
        assert!(!playlist.items[0].in_library);
        assert_eq!(
            playlist.items[0].image_url.as_deref(),
            Some("https://i.ytimg.com/vi/demoTrack01/default.jpg"),
            "the smallest thumbnail at or above 64 px"
        );
        assert_eq!(
            playlist.items[1].image_url.as_deref(),
            Some("https://i.ytimg.com/vi/demoTrack02/mqdefault.jpg"),
            "the single thumbnail string is the fallback"
        );
        assert_eq!(playlist.items[2].image_url, None);
    }

    #[tokio::test]
    async fn unavailable_duplicate_and_unknown_entries_are_mapped() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let playlist = resolve_playlist_with(
            &tools(),
            &reference("PLunavailable000000000000000"),
            cache.path(),
            &Limits::default(),
        )
        .await
        .expect("the mixed playlist");

        let ids: Vec<&str> = playlist
            .items
            .iter()
            .map(|item| item.video_id.as_str())
            .collect();
        assert_eq!(
            ids,
            ["demoTrack01", "demoGone001", "demoPriv001", "demoNoMeta1"],
            "the duplicate collapses to its first occurrence"
        );
        assert_eq!(
            playlist.unavailable_count, 3,
            "including the entry without an id"
        );
        assert!(playlist.items[0].available);
        assert!(!playlist.items[1].available);
        assert!(!playlist.items[2].available);
        assert!(playlist.items[3].available);
        assert_eq!(playlist.items[1].title, "Gone Video");
        assert_eq!(playlist.items[1].artist, "Demo Channel");
        assert_eq!(playlist.items[3].duration_seconds, None);
        assert_eq!(playlist.items[3].estimated_bytes, None);
        assert_eq!(playlist.items[2].duration_seconds, None);
        assert_eq!(
            playlist.items[0].image_url.as_deref(),
            Some("https://i.ytimg.com/vi/demoTrack01/default.jpg")
        );
        assert_eq!(
            playlist.items[1].image_url, None,
            "an http thumbnail is refused"
        );
        assert_eq!(
            playlist.items[2].image_url, None,
            "a look-alike host is refused"
        );
        assert_eq!(
            playlist.items[3].image_url.as_deref(),
            Some("https://i9.ytimg.com/vi/demoNoMeta1/default.jpg"),
            "another *.ytimg.com host is accepted"
        );
    }

    #[tokio::test]
    async fn a_video_document_is_not_a_playlist() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let error = resolve_playlist_with(
            &tools(),
            &reference("PLvideoonly000000000000000"),
            cache.path(),
            &Limits::default(),
        )
        .await
        .expect_err("a video is not a playlist");
        assert!(error.to_string().contains("not a playlist"));
    }

    #[tokio::test]
    async fn a_slow_resolve_times_out() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let limits = Limits {
            resolve_timeout: Duration::from_millis(200),
            ..Limits::default()
        };
        let started = Instant::now();
        let error = resolve_playlist_with(
            &tools(),
            &reference("PLtimeout00000000000000000"),
            cache.path(),
            &limits,
        )
        .await
        .expect_err("the stub never answers");
        assert!(error.to_string().contains("took too long"));
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[tokio::test]
    async fn too_much_stdout_is_refused() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let limits = Limits {
            resolve_stdout_cap: 1024,
            ..Limits::default()
        };
        let error = resolve_playlist_with(
            &tools(),
            &reference("PLhuge00000000000000000000"),
            cache.path(),
            &limits,
        )
        .await
        .expect_err("the stub prints more than the cap");
        assert!(error.to_string().contains("more playlist data"));
    }

    #[tokio::test]
    async fn the_resolve_argument_vector_is_fixed_and_the_url_is_rebuilt() {
        let cache = tempfile::tempdir().expect("a cache directory");
        record_arguments(cache.path());
        resolve_playlist_with(
            &tools(),
            &reference(STUB_PLAYLIST),
            cache.path(),
            &Limits::default(),
        )
        .await
        .expect("the stub playlist");

        let arguments = recorded_arguments(cache.path());
        for required in [
            "--ignore-config",
            "--no-exec",
            "--no-plugin-dirs",
            "--flat-playlist",
            "-J",
        ] {
            assert!(
                arguments.iter().any(|argument| argument == required),
                "missing {required} in {arguments:?}"
            );
        }
        let expected = format!("https://www.youtube.com/playlist?list={STUB_PLAYLIST}");
        assert_eq!(
            arguments.last().map(String::as_str),
            Some(expected.as_str())
        );
        assert!(
            !arguments
                .iter()
                .any(|argument| argument == "sh" || argument == "-c"),
            "yt-dlp is never run through a shell"
        );
        assert!(
            !arguments
                .iter()
                .any(|argument| argument.contains("example.invalid")),
            "the pasted link is not forwarded"
        );
    }

    #[tokio::test]
    async fn a_mix_with_a_seed_is_read_through_the_watch_form() {
        let cache = tempfile::tempdir().expect("a cache directory");
        record_arguments(cache.path());
        let playlist = resolve_playlist_with(
            &tools(),
            &mix("RDdemoMix000000000000000001", Some("demoTrack01")),
            cache.path(),
            &Limits::default(),
        )
        .await
        .expect("the stub mix");

        assert_eq!(playlist.playlist_id, "RDdemoMix000000000000000001");
        assert_eq!(playlist.title, "Mix - Demo Channel");
        assert_eq!(playlist.items.len(), 2);
        assert_eq!(playlist.items[0].video_id, "demoTrack02");

        let arguments = recorded_arguments(cache.path());
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("https://www.youtube.com/watch?v=demoTrack01&list=RDdemoMix000000000000000001")
        );
        assert!(
            arguments
                .iter()
                .any(|argument| argument == "--flat-playlist")
        );
        assert!(
            !arguments.iter().any(|argument| argument.contains("si=")),
            "tracking parameters are not forwarded"
        );
    }

    #[tokio::test]
    async fn a_mix_without_a_seed_uses_the_playlist_form() {
        let cache = tempfile::tempdir().expect("a cache directory");
        record_arguments(cache.path());
        resolve_playlist_with(
            &tools(),
            &mix("RDdemoMix000000000000000001", None),
            cache.path(),
            &Limits::default(),
        )
        .await
        .expect("the stub mix");

        let arguments = recorded_arguments(cache.path());
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("https://www.youtube.com/playlist?list=RDdemoMix000000000000000001")
        );
    }

    #[tokio::test]
    async fn a_single_video_uses_the_metadata_path_and_becomes_a_one_item_playlist() {
        let cache = tempfile::tempdir().expect("a cache directory");
        record_arguments(cache.path());
        let video = VideoRef {
            video_id: "demoTrack02".to_owned(),
            source: YoutubeSourceKind::YoutubeMusic,
        };
        let playlist = resolve_video_with(&tools(), &video, cache.path(), &Limits::default())
            .await
            .expect("the stub video");

        assert_eq!(playlist.playlist_id, "demoTrack02");
        assert_eq!(playlist.title, "Example Session Two");
        assert_eq!(playlist.uploader.as_deref(), Some("Demo Channel"));
        assert_eq!(playlist.source, YoutubeSourceKind::YoutubeMusic);
        assert_eq!(playlist.unavailable_count, 0);
        assert_eq!(playlist.items.len(), 1);
        let item = &playlist.items[0];
        assert_eq!(item.video_id, "demoTrack02");
        assert_eq!(item.title, "Example Session Two");
        assert_eq!(item.artist, "Demo Channel");
        assert_eq!(item.duration_seconds, Some(187));
        assert_eq!(item.estimated_bytes, Some(187 * 16_000));
        assert!(item.available);
        assert!(!item.in_library);
        assert_eq!(
            item.image_url.as_deref(),
            Some("https://i.ytimg.com/vi/demoTrack02/default.jpg")
        );

        let arguments = recorded_arguments(cache.path());
        assert!(
            arguments.iter().any(|argument| argument == "--no-playlist"),
            "a copied list is never resolved: {arguments:?}"
        );
        assert!(arguments.iter().any(|argument| argument == "-J"));
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("https://www.youtube.com/watch?v=demoTrack02")
        );
        assert!(
            !arguments.iter().any(|argument| argument.contains("list=")),
            "the canonical video URL carries no list: {arguments:?}"
        );
    }

    #[tokio::test]
    async fn download_hands_the_mp3_to_the_library_and_reports_every_stage() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let library_root = tempfile::tempdir().expect("a library directory");
        record_arguments(cache.path());
        let paths = LibraryPaths::new(library_root.path().join("music-library"));
        let cancelled = AtomicBool::new(false);
        let mut events = Vec::new();
        let track = download_track_inner(
            &tools(),
            "demoTrack02",
            None,
            &DownloadContext {
                source: YoutubeSourceKind::Youtube,
                playlist_title: Some("Example Playlist".to_owned()),
            },
            &paths,
            cache.path(),
            &cancelled,
            &mut |progress| events.push(progress),
            &Limits::default(),
        )
        .await
        .expect("the stub download");

        assert_eq!(track.id, "demoTrack02");
        assert_eq!(track.title, "Example Session Two");
        assert_eq!(track.artist, "Demo Channel");
        assert_eq!(track.duration_seconds, Some(187));
        assert_eq!(track.format, "mp3");
        assert_eq!(track.size_bytes, 4096);
        assert_eq!(track.source, YoutubeSourceKind::Youtube);
        assert_eq!(track.playlist_title.as_deref(), Some("Example Playlist"));
        assert!(!track.on_watch);

        let installed = paths.file_for("demoTrack02", "mp3");
        assert_eq!(
            std::fs::metadata(&installed)
                .expect("the installed file")
                .len(),
            4096
        );
        assert!(
            !cache.path().join("demoTrack02").exists(),
            "the cache directory is deleted after installing"
        );

        let stages: Vec<YoutubeDownloadStage> = events.iter().map(|event| event.stage).collect();
        assert_eq!(
            stages,
            [
                YoutubeDownloadStage::Downloading,
                YoutubeDownloadStage::Downloading,
                YoutubeDownloadStage::Downloading,
                YoutubeDownloadStage::Converting,
                YoutubeDownloadStage::Done,
            ]
        );
        let fractions: Vec<Option<f64>> = events
            .iter()
            .filter(|event| event.stage == YoutubeDownloadStage::Downloading)
            .map(|event| event.fraction)
            .collect();
        assert_eq!(fractions, [Some(0.0), Some(0.5), Some(1.0)]);
        assert_eq!(events.last().and_then(|event| event.bytes), Some(4096));

        let arguments = recorded_arguments(cache.path());
        for pair in [
            ("-f", "bestaudio"),
            ("--audio-format", "mp3"),
            ("--audio-quality", "128K"),
            ("--progress-template", PROGRESS_TEMPLATE),
        ] {
            let index = arguments
                .iter()
                .position(|argument| argument == pair.0)
                .unwrap_or_else(|| panic!("missing {} in {arguments:?}", pair.0));
            assert_eq!(arguments[index + 1], pair.1);
        }
        for required in [
            "--ignore-config",
            "--no-exec",
            "--no-plugin-dirs",
            "--no-playlist",
            "-x",
            "--embed-metadata",
            "--newline",
            "--no-part",
        ] {
            assert!(
                arguments.iter().any(|argument| argument == required),
                "missing {required} in {arguments:?}"
            );
        }
        let output_index = arguments
            .iter()
            .position(|argument| argument == "--output")
            .expect("--output");
        assert!(
            arguments[output_index + 1].ends_with("%(id)s.%(ext)s"),
            "the output template uses only the id: {arguments:?}"
        );
        let ffmpeg_index = arguments
            .iter()
            .position(|argument| argument == "--ffmpeg-location")
            .expect("--ffmpeg-location");
        assert_eq!(
            PathBuf::from(&arguments[ffmpeg_index + 1]),
            stub()
                .parent()
                .expect("the fixture directory")
                .to_path_buf()
        );
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("https://www.youtube.com/watch?v=demoTrack02")
        );
        assert!(
            !arguments
                .iter()
                .any(|argument| argument.contains("Example Session Two")),
            "a YouTube title never becomes an argument"
        );
    }

    #[tokio::test]
    async fn one_failed_item_does_not_leak_its_stderr() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let library_root = tempfile::tempdir().expect("a library directory");
        let paths = LibraryPaths::new(library_root.path().join("music-library"));
        let cancelled = AtomicBool::new(false);
        let mut events = Vec::new();
        let error = download_track_inner(
            &tools(),
            "demoFail01",
            None,
            &DownloadContext {
                source: YoutubeSourceKind::Youtube,
                playlist_title: None,
            },
            &paths,
            cache.path(),
            &cancelled,
            &mut |progress| events.push(progress),
            &Limits::default(),
        )
        .await
        .expect_err("the stub fails this video");

        let message = error.to_string();
        assert!(message.contains("unavailable"), "{message}");
        assert!(!message.contains("https://"), "{message}");
        assert!(!message.contains("Example Title"), "{message}");
        assert_eq!(
            events.last().map(|event| event.stage),
            Some(YoutubeDownloadStage::Failed)
        );
        assert_eq!(
            events
                .iter()
                .filter(|event| event.stage == YoutubeDownloadStage::Failed)
                .count(),
            1
        );
        assert!(!paths.file_for("demoFail01", "mp3").exists());
        assert!(!cache.path().join("demoFail01").exists());
    }

    #[tokio::test]
    async fn unreadable_metadata_fails_only_that_item() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let library_root = tempfile::tempdir().expect("a library directory");
        let paths = LibraryPaths::new(library_root.path().join("music-library"));
        let cancelled = AtomicBool::new(false);
        let error = download_track_inner(
            &tools(),
            "demoBadMeta1",
            None,
            &DownloadContext {
                source: YoutubeSourceKind::Youtube,
                playlist_title: None,
            },
            &paths,
            cache.path(),
            &cancelled,
            &mut |_| {},
            &Limits::default(),
        )
        .await
        .expect_err("the stub fails the metadata read");
        assert!(error.to_string().contains("metadata"), "{error}");
        assert!(!paths.file_for("demoBadMeta1", "mp3").exists());
    }

    #[tokio::test]
    async fn cancelling_stops_the_running_download() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let library_root = tempfile::tempdir().expect("a library directory");
        let paths = LibraryPaths::new(library_root.path().join("music-library"));
        let cancelled = AtomicBool::new(false);
        let cancelled_ref = &cancelled;
        let mut events = Vec::new();
        let started = Instant::now();
        let error = download_track_inner(
            &tools(),
            "demoCancel1",
            None,
            &DownloadContext {
                source: YoutubeSourceKind::Youtube,
                playlist_title: None,
            },
            &paths,
            cache.path(),
            &cancelled,
            &mut |progress| {
                if progress.stage == YoutubeDownloadStage::Downloading {
                    cancelled_ref.store(true, Ordering::SeqCst);
                }
                events.push(progress);
            },
            &Limits::default(),
        )
        .await
        .expect_err("cancellation stops the item");

        assert!(error.to_string().contains("cancelled"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(3));
        assert_eq!(
            events.last().map(|event| event.stage),
            Some(YoutubeDownloadStage::Failed)
        );
        assert!(!paths.file_for("demoCancel1", "mp3").exists());
        assert!(!cache.path().join("demoCancel1").exists());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn cancelling_kills_yt_dlp_and_its_ffmpeg_group() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let library_root = tempfile::tempdir().expect("a library directory");
        let paths = LibraryPaths::new(library_root.path().join("music-library"));
        let cancelled = AtomicBool::new(false);
        let cancelled_ref = &cancelled;
        let error = download_track_inner(
            &tools(),
            "demoGroup1",
            None,
            &DownloadContext {
                source: YoutubeSourceKind::Youtube,
                playlist_title: None,
            },
            &paths,
            cache.path(),
            &cancelled,
            &mut |progress| {
                if progress.stage == YoutubeDownloadStage::Downloading {
                    cancelled_ref.store(true, Ordering::SeqCst);
                }
            },
            &Limits::default(),
        )
        .await
        .expect_err("cancellation stops the item");
        assert!(error.to_string().contains("cancelled"), "{error}");

        let child = std::fs::read_to_string(cache.path().join(".yt-dlp-stub-child"))
            .expect("the stub recorded its background child")
            .trim()
            .parse::<u32>()
            .expect("a pid");
        let alive = || {
            std::process::Command::new("/bin/kill")
                .args(["-0", &child.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|status| status.success())
        };
        let started = Instant::now();
        while alive() && started.elapsed() < Duration::from_secs(3) {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let still_alive = alive();
        if still_alive {
            // Never leave the fixture's child behind when the assertion fails.
            let _ = std::process::Command::new("/bin/kill")
                .args(["-KILL", &child.to_string()])
                .status();
        }
        assert!(
            !still_alive,
            "the background child {child} survived the group kill"
        );
    }

    #[tokio::test]
    async fn a_silent_download_hits_the_idle_timeout() {
        let cache = tempfile::tempdir().expect("a cache directory");
        let library_root = tempfile::tempdir().expect("a library directory");
        let paths = LibraryPaths::new(library_root.path().join("music-library"));
        let cancelled = AtomicBool::new(false);
        let limits = Limits {
            download_idle_timeout: Duration::from_millis(200),
            download_timeout: Duration::from_secs(5),
            ..Limits::default()
        };
        let started = Instant::now();
        let error = download_track_inner(
            &tools(),
            "demoHang01",
            None,
            &DownloadContext {
                source: YoutubeSourceKind::Youtube,
                playlist_title: None,
            },
            &paths,
            cache.path(),
            &cancelled,
            &mut |_| {},
            &limits,
        )
        .await
        .expect_err("no output means a timeout");
        assert!(error.to_string().contains("stopped reporting progress"));
        assert!(started.elapsed() < Duration::from_secs(3));
        assert!(!paths.file_for("demoHang01", "mp3").exists());
    }

    #[test]
    fn progress_lines_map_to_bytes_and_fractions() {
        assert_eq!(
            parse_progress_line("download:123/456"),
            Some((123, Some(456)))
        );
        assert_eq!(parse_progress_line("download:123/NA"), Some((123, None)));
        assert_eq!(parse_progress_line("download:123/0"), Some((123, None)));
        assert_eq!(
            parse_progress_line("download:0/4096"),
            Some((0, Some(4096)))
        );
        assert_eq!(parse_progress_line("[download] Destination: example"), None);
        assert_eq!(parse_progress_line("download:abc/1"), None);
        assert_eq!(parse_progress_line("download:12"), None);
    }

    #[test]
    fn thumbnails_pick_the_smallest_usable_ytimg_url() {
        let object = |value: serde_json::Value| value.as_object().expect("object").clone();
        assert_eq!(
            thumbnail_url(&object(serde_json::json!({
                "thumbnails": [
                    { "url": "https://i.ytimg.com/vi/x/too-small.jpg", "width": 48, "height": 48 },
                    { "url": "https://i.ytimg.com/vi/x/default.jpg", "width": 120, "height": 90 },
                    { "url": "https://i.ytimg.com/vi/x/hqdefault.jpg", "width": 480, "height": 360 }
                ]
            })))
            .as_deref(),
            Some("https://i.ytimg.com/vi/x/default.jpg")
        );
        assert_eq!(
            thumbnail_url(&object(serde_json::json!({
                "thumbnails": [
                    { "url": "https://i.ytimg.com/vi/x/too-small.jpg", "width": 48, "height": 48 }
                ]
            }))),
            None,
            "nothing at or above 64 px is left"
        );
        assert_eq!(
            thumbnail_url(&object(serde_json::json!({
                "thumbnail": "https://i.ytimg.com/vi/x/mqdefault.jpg"
            })))
            .as_deref(),
            Some("https://i.ytimg.com/vi/x/mqdefault.jpg")
        );
        for url in [
            "http://i.ytimg.com/vi/x/default.jpg",
            "https://i.ytimg.com.evil.example/vi/x/default.jpg",
            "https://i.ytimg.com@evil.example/vi/x/default.jpg",
            "https://evil.example/vi/x/default.jpg",
            "",
        ] {
            assert!(!is_youtube_image_url(url), "refused: {url}");
        }
        assert!(is_youtube_image_url(
            "https://i9.ytimg.com/vi/x/default.jpg"
        ));
    }

    #[test]
    fn the_download_vector_is_exact_and_shell_free() {
        let arguments = download_arguments(
            Path::new("/opt/homebrew/bin"),
            Path::new("/example/youtube-cache/demoTrack01"),
            "https://www.youtube.com/watch?v=demoTrack01",
        );
        assert_eq!(
            arguments.first().map(String::as_str),
            Some("--ignore-config")
        );
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("https://www.youtube.com/watch?v=demoTrack01")
        );
        assert!(
            !arguments
                .iter()
                .any(|argument| argument.contains("/bin/sh"))
        );
        assert!(!arguments.iter().any(|argument| argument.contains("list=")));
    }
}
