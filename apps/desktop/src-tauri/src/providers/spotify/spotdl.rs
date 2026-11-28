//! Running `spotdl` for the Spotify source, without downloading audio.
//!
//! The only operation is `spotdl save`, which reads the Spotify list and resolves a YouTube match
//! for every song. It never downloads audio: the app's own `yt-dlp` runner does that later, from the
//! matched video id. The save file is spotDL's JSON array of songs, written under the app's
//! `spotify-cache` directory and deleted on every return path.
//!
//! # What the arguments mean and why they are fixed
//!
//! ```text
//! spotdl save <canonical spotify url>
//!        --save-file <cache>/<random>.spotdl
//!        --preload
//!        --audio youtube-music
//!        --lyrics
//!        --threads 4
//!        --max-retries 1
//!        --headless
//!        --no-cache
//!        --cache-path <private spotdl-env>/cache/spotipy-cache
//!        --log-level INFO
//!        --yt-dlp-args ""
//!        --ffmpeg <discovered ffmpeg>
//! ```
//!
//! - `save` is the metadata operation; it has no audio output. `--preload` is what fills each
//!   song's `download_url` with the YouTube match (without it the field is `null`).
//! - `--audio youtube-music` forces the provider this app can download from, even when a spotDL
//!   config names another one.
//! - `--lyrics` with no provider disables spotDL's lyric lookups, which `save` otherwise performs
//!   against third-party lyric sites.
//! - `--threads 4` is fixed; the app resolves one list at a time.
//! - `--headless` never opens a browser for an OAuth prompt, `--no-cache` keeps spotDL from reading
//!   or writing its token cache, and `--max-retries 1` bounds the Spotify metadata retries.
//! - `--yt-dlp-args ""` overrides a config-provided yt-dlp argument string, so a config cannot add a
//!   post-processing hook to the search client.
//! - `--ffmpeg <path>` uses the ffmpeg this app discovered; spotDL's downloader initialisation
//!   refuses to start without one even when the operation saves metadata only.
//! - `--log-level INFO` is the lowest level that reports the progress lines this module reads.
//!   spotDL 4.6.0 logs `Processing query: …` (utils/search.py), `Found N songs in …`
//!   (utils/search.py), `Found url for …` and `Could not find a match for …` (console/save.py) at
//!   INFO, and `Saved N song(s) to …` (console/save.py) when the file is written. DEBUG adds
//!   per-thread prefixes and a duplicate `Found N songs in M lists` line but no extra count; ERROR
//!   would hide every line, so the panel could not tell a long read from a stuck one. The INFO
//!   lines name songs and URLs; [`ProgressParser`] keeps only the integers and the phase, and no
//!   line is logged, traced or copied into an error.
//! - `--config` is **not** passed, and the child runs in a private `HOME`/XDG tree. spotDL's
//!   `load_config` defaults to true and there is no ignore-config flag, so `--config` alone would
//!   not keep a user's `~/.spotdl/config.json` out; the private home is the isolation mechanism.
//!   spotDL's own generated default config lands inside that tree.
//!
//! # Other rules
//!
//! - argument vector, never a shell;
//! - fixed working directory under the app data directory, mode 0700;
//! - 10 minute wall clock, 2 MiB stdout cap, 8 KiB stderr tail;
//! - a private `HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/`XDG_DATA_HOME`/`TMPDIR` replaces the
//!   user's state, and module, loader and `SPOTIPY_*` variables are removed from the child; the
//!   absolute executable, absolute `--ffmpeg`, `--cache-path` and `PATH` are preserved;
//! - the save file is pre-created 0600 so its metadata is never world-readable;
//! - only `download_url` values on the YouTube hosts are accepted as matches; a SoundCloud,
//!   Bandcamp or Piped match becomes "no match" instead of being downloaded;
//! - nothing from the save file is logged: the trace gets counts and an elapsed time only;
//! - spotDL's stdout and stderr are scanned line by line while the child runs, and the progress
//!   callback receives phases and counts only. Song names, artists and URLs stay in the reader's
//!   scratch buffer and are dropped with the line.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio::process::Command;
use tokio::sync::mpsc;

use super::super::youtube::url as youtube_url;
use super::ResolveControl;
use super::SpotifyError;
use super::isolation::{self, PrivateEnvironment};
use super::tools::SpotifyTools;
use super::types::{SpotifyResolveProgress, SpotifyResolveStage};
use super::url::{self, SpotifyRef};

/// A resolved collection stops at this many songs, the same cap the YouTube playlist read uses.
pub const MAX_COLLECTION_ITEMS: usize = 500;
/// A save file larger than this is refused: a JSON list of 500 songs is far below it.
pub const MAX_SAVE_FILE_BYTES: u64 = 8 * 1024 * 1024;
/// The tail of spotDL's stderr kept for a safe failure classification.
const STDERR_TAIL_BYTES: usize = 8 * 1024;
/// A log line longer than this is not spotDL's format; the partial buffer is dropped instead of
/// growing with a stream that never sends a newline.
const MAX_PROGRESS_LINE_BYTES: usize = 16 * 1024;
/// How long a killed child may take to be reaped.
const KILL_WAIT: Duration = Duration::from_secs(5);
/// How long the pipe readers get after a kill.
const READER_DRAIN_WAIT: Duration = Duration::from_secs(1);
/// Cancellation/timeout polling interval while the child runs.
const POLL_INTERVAL: Duration = Duration::from_millis(100);

static SAVE_FILE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One song as spotDL's save file reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedSong {
    /// Spotify track id, already checked as 22 ASCII letters/digits.
    pub spotify_id: String,
    /// Spotify title.
    pub title: String,
    /// Every credited artist, in Spotify order.
    pub artists: Vec<String>,
    /// Spotify duration in seconds.
    pub duration_seconds: Option<u32>,
    /// Album name, when reported.
    pub album: Option<String>,
    /// The validated YouTube video id of the match, when the match was on a YouTube host.
    pub match_video_id: Option<String>,
    /// Spotify's cover art URL, only when it is `https` on a Spotify image host.
    pub cover_url: Option<String>,
}

/// The parsed save file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedCollection {
    /// The list name spotDL reported on its songs, when any.
    pub title: Option<String>,
    /// Songs in Spotify order.
    pub songs: Vec<SavedSong>,
}

/// Timeouts and caps; production uses [`Limits::default`], tests shrink them.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// Wall clock for one `spotdl save` run.
    pub timeout: Duration,
    /// Largest stdout stream accepted.
    pub stdout_cap: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10 * 60),
            stdout_cap: 2 * 1024 * 1024,
        }
    }
}

/// The exact argument vector of one `spotdl save` run.
///
/// Public so a test can assert that no download, output or config flag is present. The URL is
/// always rebuilt from the validated id, never the pasted link.
#[must_use]
pub fn save_arguments(
    ffmpeg: &Path,
    save_file: &Path,
    cache_path: &Path,
    reference: &SpotifyRef,
) -> Vec<String> {
    vec![
        "save".to_owned(),
        url::canonical_url(reference),
        "--save-file".to_owned(),
        save_file.display().to_string(),
        "--preload".to_owned(),
        "--audio".to_owned(),
        "youtube-music".to_owned(),
        "--lyrics".to_owned(),
        "--threads".to_owned(),
        "4".to_owned(),
        "--max-retries".to_owned(),
        "1".to_owned(),
        "--headless".to_owned(),
        "--no-cache".to_owned(),
        "--cache-path".to_owned(),
        cache_path.display().to_string(),
        "--log-level".to_owned(),
        "INFO".to_owned(),
        "--yt-dlp-args".to_owned(),
        String::new(),
        "--ffmpeg".to_owned(),
        ffmpeg.display().to_string(),
    ]
}

/// Reads one Spotify list with `spotdl save` and returns the parsed matches.
///
/// `on_progress` receives a phase and two counts while the child runs; it never receives a song
/// name, artist, URL or path.
///
/// # Errors
///
/// [`SpotifyError::ToolMissing`] when spotDL or the ffmpeg it needs is unusable,
/// [`SpotifyError::Library`] when the cache directory or save file cannot be used, and
/// [`SpotifyError::Failed`] for a non-zero exit, a timeout or an unreadable save file.
pub async fn save(
    tools: &SpotifyTools,
    reference: &SpotifyRef,
    cache_root: &Path,
    control: &ResolveControl,
    on_progress: &mut (dyn FnMut(SpotifyResolveProgress) + Send),
) -> Result<SavedCollection, SpotifyError> {
    save_with(
        tools,
        reference,
        cache_root,
        control,
        &Limits::default(),
        on_progress,
    )
    .await
}

async fn save_with(
    tools: &SpotifyTools,
    reference: &SpotifyRef,
    cache_root: &Path,
    control: &ResolveControl,
    limits: &Limits,
    on_progress: &mut (dyn FnMut(SpotifyResolveProgress) + Send),
) -> Result<SavedCollection, SpotifyError> {
    let spotdl = tools.spotdl_path().ok_or_else(|| {
        SpotifyError::ToolMissing(
            tools
                .spotdl
                .problem
                .clone()
                .unwrap_or_else(|| super::tools::MISSING_SPOTDL.to_owned()),
        )
    })?;
    let ffmpeg = tools
        .ffmpeg
        .path
        .as_deref()
        .filter(|_| tools.ffmpeg.found)
        .map(Path::new)
        .ok_or_else(|| {
            SpotifyError::ToolMissing(
                tools
                    .ffmpeg
                    .problem
                    .clone()
                    .unwrap_or_else(|| super::super::youtube::tools::MISSING_FFMPEG.to_owned()),
            )
        })?;

    ensure_directory(cache_root)?;
    let environment = PrivateEnvironment::create(cache_root).map_err(|_| {
        SpotifyError::Library("The private spotDL workspace could not be created.".to_owned())
    })?;
    let save_file = cache_root.join(format!(
        "spotify-{}-{}.spotdl",
        std::process::id(),
        SAVE_FILE_COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    // Pre-create the file 0600; spotDL truncates and writes it. The guard removes it on every path.
    create_private_file(&save_file)?;
    let _cleanup = SaveFileGuard {
        path: save_file.clone(),
    };

    let mut command = Command::new(spotdl);
    command
        .args(save_arguments(
            ffmpeg,
            &save_file,
            &environment.spotify_cache_path(),
            reference,
        ))
        .current_dir(cache_root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // A private HOME/XDG tree replaces the user's spotDL config and token locations; module and
    // loader variables are removed. The absolute executable and `--ffmpeg` path stay explicit, and
    // PATH is preserved for the interpreter and spotDL's own tool checks.
    isolation::apply_tokio(&mut command, &environment);
    #[cfg(unix)]
    command.process_group(0);

    let started = Instant::now();
    let output = run_capture(command, control, limits, on_progress)
        .await
        .map_err(|failure| failure.into_error())?;
    let _ = output;

    let bytes = read_save_file(&save_file)?;
    let collection = parse_save_file(&bytes)?;

    if huabridge_proto::trace::enabled() {
        tracing::debug!(
            target: "huabridge_desktop_lib::providers",
            songs = collection.songs.len(),
            matched = collection
                .songs
                .iter()
                .filter(|song| song.match_video_id.is_some())
                .count(),
            elapsed_ms = started.elapsed().as_millis() as u64,
            "music spotify resolve"
        );
    }
    Ok(collection)
}

/// Parses spotDL's `.spotdl` JSON array. Only the documented fields are read.
fn parse_save_file(bytes: &[u8]) -> Result<SavedCollection, SpotifyError> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|_| SpotifyError::Failed("spotDL's match file could not be read.".to_owned()))?;
    let entries = value.as_array().ok_or_else(|| {
        SpotifyError::Failed("spotDL's match file was not a list of songs.".to_owned())
    })?;

    let mut songs = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut title: Option<String> = None;
    for entry in entries {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let Some(spotify_id) = entry
            .get("song_id")
            .and_then(Value::as_str)
            .filter(|id| url::validate_spotify_id(id).is_ok())
        else {
            continue;
        };
        if !seen.insert(spotify_id.to_owned()) {
            continue;
        }
        if songs.len() >= MAX_COLLECTION_ITEMS {
            break;
        }
        if title.is_none() {
            title = text_field(entry, "list_name");
        }
        let title_text = text_field(entry, "name").unwrap_or_else(|| "Untitled track".to_owned());
        let mut artists: Vec<String> = entry
            .get("artists")
            .and_then(Value::as_array)
            .map(|artists| {
                artists
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|artist| !artist.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        if artists.is_empty()
            && let Some(artist) = text_field(entry, "artist")
        {
            artists.push(artist);
        }
        if artists.is_empty() {
            artists.push("Unknown artist".to_owned());
        }
        songs.push(SavedSong {
            spotify_id: spotify_id.to_owned(),
            title: title_text,
            artists,
            duration_seconds: entry
                .get("duration")
                .and_then(Value::as_u64)
                .filter(|seconds| *seconds > 0)
                .map(|seconds| u32::try_from(seconds).unwrap_or(u32::MAX)),
            album: text_field(entry, "album_name"),
            match_video_id: entry
                .get("download_url")
                .and_then(Value::as_str)
                .and_then(youtube_match_id),
            cover_url: text_field(entry, "cover_url").and_then(|url| spotify_image_url(&url)),
        });
    }

    Ok(SavedCollection { title, songs })
}

/// Extracts a YouTube video id from a match URL. Non-YouTube providers are not matches.
///
/// spotDL's default `youtube-music` provider returns `https://music.youtube.com/watch?v=<id>` or
/// `https://www.youtube.com/watch?v=<id>`; `youtu.be/<id>` is accepted too. The id is validated with
/// the YouTube source's rule before it can become a download argument or a file name.
#[must_use]
pub fn youtube_match_id(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = rest.split('#').next().unwrap_or_default();
    let (authority, tail) = rest.split_once('/').unwrap_or((rest, ""));
    let host = authority.to_ascii_lowercase();
    if !matches!(
        host.as_str(),
        "youtube.com" | "www.youtube.com" | "m.youtube.com" | "music.youtube.com" | "youtu.be"
    ) {
        return None;
    }
    let path = format!("/{tail}");
    let path = path.split('?').next().unwrap_or_default();
    let candidate = if host == "youtu.be" {
        path.strip_prefix('/')?.split('/').next()?
    } else {
        let query = rest.split_once('?').map_or("", |(_, query)| query);
        query
            .split('&')
            .find_map(|pair| pair.strip_prefix("v="))?
            .split('&')
            .next()?
    };
    youtube_url::validate_video_id(candidate)
        .ok()
        .map(str::to_owned)
}

/// A Spotify cover-art URL, only when it is `https` on a Spotify image host.
///
/// spotDL's `cover_url` is the album's largest image (`i.scdn.co/image/<hash>`); playlist mosaics
/// come from `mosaic.scdn.co`, and the image CDN also serves `*.spotifycdn.com`. Any other host is
/// refused, so the webview never requests an arbitrary URL from a save file.
#[must_use]
pub fn spotify_image_url(value: &str) -> Option<String> {
    let (scheme, rest) = value.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let authority = rest
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .rsplit('@')
        .next()
        .unwrap_or_default();
    let host = authority.split(':').next().unwrap_or_default();
    let host = host.to_ascii_lowercase();
    let allowed = host == "i.scdn.co"
        || host == "mosaic.scdn.co"
        || host.ends_with(".scdn.co")
        || host.ends_with(".spotifycdn.com");
    if !allowed {
        return None;
    }
    let path = rest.split(['?', '#']).next().unwrap_or_default();
    let (_, tail) = path.split_once('/')?;
    (!tail.trim().is_empty()).then(|| value.to_owned())
}

fn text_field(entry: &serde_json::Map<String, Value>, key: &str) -> Option<String> {
    entry
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

fn read_save_file(path: &Path) -> Result<Vec<u8>, SpotifyError> {
    let metadata = std::fs::metadata(path).map_err(|_| {
        SpotifyError::Failed("spotDL finished without writing its match file.".to_owned())
    })?;
    if !metadata.is_file() || metadata.len() == 0 {
        return Err(SpotifyError::Failed(
            "spotDL finished without writing its match file.".to_owned(),
        ));
    }
    if metadata.len() > MAX_SAVE_FILE_BYTES {
        return Err(SpotifyError::Failed(
            "spotDL returned more song data than this app accepts.".to_owned(),
        ));
    }
    let mut file = std::fs::File::open(path).map_err(|_| {
        SpotifyError::Library("spotDL's match file could not be read on this Mac.".to_owned())
    })?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|_| {
        SpotifyError::Library("spotDL's match file could not be read on this Mac.".to_owned())
    })?;
    Ok(bytes)
}

/// The numbers and phase read from spotDL's log stream. Song text is never stored.
#[derive(Debug, Default)]
struct ProgressParser {
    stage: Option<SpotifyResolveStage>,
    completed: u32,
    total: Option<u32>,
    last: Option<(SpotifyResolveStage, Option<u32>, Option<u32>)>,
}

impl ProgressParser {
    /// Feeds one complete log line and returns the new event when the visible state changed.
    ///
    /// The markers are the exact spotDL 4.6.0 messages: `Processing query:` (utils/search.py,
    /// INFO), `Found N songs in …` (utils/search.py, INFO and DEBUG), `Found url for …` and
    /// `Could not find a match for …` (console/save.py, INFO and ERROR), and
    /// `Saved N song(s) to …` (console/save.py, INFO). The rest of each line is discarded.
    fn apply(&mut self, line: &str) -> Option<SpotifyResolveProgress> {
        let line = line.trim_end_matches('\r');
        if line.starts_with("Processing query:") {
            self.stage = Some(SpotifyResolveStage::ReadingList);
            self.completed = 0;
            self.total = None;
        } else if let Some(total) = found_song_count(line) {
            self.stage = Some(SpotifyResolveStage::Matching);
            self.total = Some(total);
            self.completed = self.completed.min(total);
        } else if line.starts_with("Found url for ")
            || line.starts_with("Could not find a match for ")
        {
            self.stage = Some(SpotifyResolveStage::Matching);
            self.completed = self.completed.saturating_add(1);
            if let Some(total) = self.total {
                self.completed = self.completed.min(total);
            }
        } else if saved_song_count(line).is_some() {
            self.stage = Some(SpotifyResolveStage::Done);
            if let Some(total) = self.total {
                self.completed = total;
            }
        } else {
            return None;
        }
        self.snapshot()
    }

    /// The final event for a successful run, when the log did not end with `Saved …`.
    fn finish(&mut self) -> Option<SpotifyResolveProgress> {
        if self.stage.is_none() || self.stage == Some(SpotifyResolveStage::Done) {
            return None;
        }
        self.stage = Some(SpotifyResolveStage::Done);
        if let Some(total) = self.total {
            self.completed = total;
        }
        self.snapshot()
    }

    fn snapshot(&mut self) -> Option<SpotifyResolveProgress> {
        let stage = self.stage?;
        let (completed, total) = match stage {
            SpotifyResolveStage::Starting | SpotifyResolveStage::ReadingList => (None, None),
            SpotifyResolveStage::Matching | SpotifyResolveStage::Done => {
                (Some(self.completed), self.total)
            }
        };
        if self.last == Some((stage, completed, total)) {
            return None;
        }
        self.last = Some((stage, completed, total));
        Some(SpotifyResolveProgress {
            stage,
            completed,
            total,
        })
    }
}

/// `Found N songs in <list>` from spotDL's aggregate line; the list name is not kept.
fn found_song_count(line: &str) -> Option<u32> {
    let rest = line.strip_prefix("Found ")?;
    let (digits, tail) = rest.split_once(' ')?;
    if !tail.starts_with("songs in ") {
        return None;
    }
    digits.parse::<u32>().ok().filter(|count| *count > 0)
}

/// `Saved N song(s) to <path>` from spotDL's final line; the path is not kept.
fn saved_song_count(line: &str) -> Option<u32> {
    let rest = line.strip_prefix("Saved ")?;
    let (digits, tail) = rest.split_once(' ')?;
    if !tail.starts_with("song") {
        return None;
    }
    digits.parse::<u32>().ok()
}

/// Shared parser and event channel for the two reader tasks.
#[derive(Clone)]
struct ProgressSink {
    parser: Arc<Mutex<ProgressParser>>,
    sender: mpsc::UnboundedSender<SpotifyResolveProgress>,
}

impl ProgressSink {
    fn new(sender: mpsc::UnboundedSender<SpotifyResolveProgress>) -> Self {
        Self {
            parser: Arc::new(Mutex::new(ProgressParser::default())),
            sender,
        }
    }

    fn line(&self, line: &str) {
        let Ok(mut parser) = self.parser.lock() else {
            return;
        };
        if let Some(event) = parser.apply(line) {
            let _ = self.sender.send(event);
        }
    }

    fn finish(&self) -> Option<SpotifyResolveProgress> {
        let Ok(mut parser) = self.parser.lock() else {
            return None;
        };
        parser.finish()
    }
}

/// Splits a byte stream into lines without keeping more than one partial line.
#[derive(Debug, Default)]
struct LineScanner {
    pending: Vec<u8>,
}

impl LineScanner {
    fn feed(&mut self, bytes: &[u8], sink: &ProgressSink) {
        self.pending.extend_from_slice(bytes);
        while let Some(index) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=index).collect();
            let text = String::from_utf8_lossy(&line[..line.len() - 1]);
            sink.line(&text);
        }
        if self.pending.len() > MAX_PROGRESS_LINE_BYTES {
            self.pending.clear();
        }
    }

    fn flush(&mut self, sink: &ProgressSink) {
        if !self.pending.is_empty() {
            sink.line(&String::from_utf8_lossy(&self.pending));
            self.pending.clear();
        }
    }
}

/// Why a `spotdl save` run failed.
#[derive(Debug)]
enum CaptureError {
    Spawn,
    Timeout,
    Cancelled,
    TooLarge,
    Failed { stderr: Vec<u8> },
}

impl CaptureError {
    fn into_error(self) -> SpotifyError {
        match self {
            Self::Spawn => SpotifyError::ToolMissing(
                "spotDL was found but could not be started. Reinstall it with `pipx install spotdl`, then check again."
                    .to_owned(),
            ),
            Self::Timeout => {
                SpotifyError::Failed("Reading the Spotify list took too long.".to_owned())
            }
            Self::Cancelled => SpotifyError::Cancelled,
            Self::TooLarge => SpotifyError::Failed(
                "spotDL printed more output than this app accepts.".to_owned(),
            ),
            Self::Failed { stderr } => classify_failure(&stderr),
        }
    }
}

/// Runs the save command, enforcing the timeout and both output caps.
///
/// Progress is parsed from both streams as the child writes them; the callback is invoked on this
/// task, never from the reader tasks, and sees phases and counts only.
async fn run_capture(
    mut command: Command,
    control: &ResolveControl,
    limits: &Limits,
    on_progress: &mut (dyn FnMut(SpotifyResolveProgress) + Send),
) -> Result<Vec<u8>, CaptureError> {
    let (sender, mut receiver) = mpsc::unbounded_channel();
    let sink = ProgressSink::new(sender);
    let mut child = command.spawn().map_err(|_| CaptureError::Spawn)?;
    // `process_group(0)` made the child its own group leader, so its pid is the group id. A cancel
    // that arrived between spawning and this registration kills the group as soon as it is known.
    let cancelled_before_start = child
        .id()
        .is_some_and(|process_group| control.started(process_group));
    on_progress(SpotifyResolveProgress {
        stage: SpotifyResolveStage::Starting,
        completed: None,
        total: None,
    });
    let Some(stdout) = child.stdout.take() else {
        control.finished();
        return Err(CaptureError::Spawn);
    };
    let Some(stderr) = child.stderr.take() else {
        control.finished();
        return Err(CaptureError::Spawn);
    };
    let stdout_task = tokio::spawn(read_capped(stdout, limits.stdout_cap, sink.clone()));
    let stderr_task = tokio::spawn(read_tail(stderr, sink.clone()));

    let started = Instant::now();
    let mut failure: Option<CaptureError> =
        cancelled_before_start.then_some(CaptureError::Cancelled);
    let mut status = None;
    while failure.is_none() {
        if control.is_cancelled() {
            failure = Some(CaptureError::Cancelled);
            break;
        }
        let remaining = limits.timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            failure = Some(CaptureError::Timeout);
            break;
        }
        match tokio::time::timeout(remaining.min(POLL_INTERVAL), child.wait()).await {
            Ok(Ok(exit)) => {
                // A killed group is also a non-zero exit; report the user's cancel, not a failure.
                if control.is_cancelled() {
                    failure = Some(CaptureError::Cancelled);
                } else {
                    status = Some(exit);
                }
                break;
            }
            Ok(Err(_)) => {
                failure = Some(CaptureError::Spawn);
                break;
            }
            Err(_) => {}
        }
        drain_progress(&mut receiver, on_progress);
    }
    if failure.is_some() {
        // The cancel command may already have killed the group; for a timeout this is the point
        // that stops the child and its own children together. `start_kill` covers a child that has
        // not been registered (or a platform without process groups).
        control.cancel();
        let _ = child.start_kill();
        let _ = tokio::time::timeout(KILL_WAIT, child.wait()).await;
    }
    control.finished();

    let (stdout, overflow) = collect_capped(stdout_task).await;
    let stderr = collect_tail(stderr_task).await;
    drain_progress(&mut receiver, on_progress);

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
    if let Some(done) = sink.finish() {
        on_progress(done);
    }
    Ok(stdout)
}

fn drain_progress(
    receiver: &mut mpsc::UnboundedReceiver<SpotifyResolveProgress>,
    on_progress: &mut (dyn FnMut(SpotifyResolveProgress) + Send),
) {
    while let Ok(event) = receiver.try_recv() {
        on_progress(event);
    }
}

async fn read_capped(
    mut reader: impl AsyncRead + Unpin,
    cap: usize,
    sink: ProgressSink,
) -> (Vec<u8>, bool) {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 8 * 1024];
    let mut overflow = false;
    let mut lines = LineScanner::default();
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(read) => {
                lines.feed(&chunk[..read], &sink);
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
    lines.flush(&sink);
    (buffer, overflow)
}

async fn read_tail(mut reader: impl AsyncRead + Unpin, sink: ProgressSink) -> Vec<u8> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4 * 1024];
    let mut lines = LineScanner::default();
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(read) => {
                lines.feed(&chunk[..read], &sink);
                buffer.extend_from_slice(&chunk[..read]);
                if buffer.len() > STDERR_TAIL_BYTES {
                    let excess = buffer.len() - STDERR_TAIL_BYTES;
                    buffer.drain(..excess);
                }
            }
            Err(_) => break,
        }
    }
    lines.flush(&sink);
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

/// Classifies spotDL's stderr into a fixed, safe sentence; the raw line is never shown.
fn classify_failure(stderr: &[u8]) -> SpotifyError {
    let text = String::from_utf8_lossy(stderr).to_ascii_lowercase();
    let message = if text.contains("user-auth")
        || text.contains("sign in")
        || text.contains("login")
    {
        "spotDL asked for a Spotify sign-in, but this app supports public links only and never stores an account. Use a public playlist, album or track link."
    } else if text.contains("invalid client") || text.contains("unauthorized") {
        "Spotify did not accept spotDL's API credentials. Update spotDL and try again."
    } else if text.contains("429") || text.contains("rate limit") {
        "Spotify is rate-limiting this Mac. Try again later."
    } else if text.contains("404") || text.contains("not found") {
        "Spotify did not find that link."
    } else if text.contains("ffmpeg") {
        "spotDL needs ffmpeg; this app could not give it one."
    } else if text.contains("connection")
        || text.contains("network")
        || text.contains("timed out")
        || text.contains("timeout")
    {
        "spotDL could not reach Spotify or YouTube. Check the connection and try again."
    } else if text.contains("no results") || text.contains("could not find") {
        "spotDL could not find any songs for that link."
    } else {
        "spotDL could not read that Spotify link."
    };
    SpotifyError::Failed(message.to_owned())
}

fn ensure_directory(path: &Path) -> Result<(), SpotifyError> {
    std::fs::create_dir_all(path).map_err(|_| {
        SpotifyError::Library("The Spotify working directory could not be created.".to_owned())
    })?;
    set_mode(path, 0o700);
    Ok(())
}

fn create_private_file(path: &Path) -> Result<(), SpotifyError> {
    std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map(|_| ())
        .map_err(|_| {
            SpotifyError::Library("The spotDL match file could not be created.".to_owned())
        })?;
    set_mode(path, 0o600);
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

/// Removes the save file on success, failure, timeout and panic.
struct SaveFileGuard {
    path: PathBuf,
}

impl Drop for SaveFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::spotify::types::SpotifyLinkKind;

    fn stub() -> SpotdlStub {
        SpotdlStub
    }

    struct SpotdlStub;

    impl SpotdlStub {
        fn tools(&self) -> SpotifyTools {
            let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
            let spotdl = root.join("tests/fixtures/spotdl-stub.sh");
            let youtube = root.join("tests/fixtures/yt-dlp-stub.sh");
            SpotifyTools {
                spotdl: crate::providers::youtube::ToolInfo {
                    found: true,
                    path: Some(spotdl.display().to_string()),
                    version: Some("4.2.11".to_owned()),
                    problem: None,
                },
                yt_dlp: crate::providers::youtube::ToolInfo {
                    found: true,
                    path: Some(youtube.display().to_string()),
                    version: Some("2026.11.23".to_owned()),
                    problem: None,
                },
                ffmpeg: crate::providers::youtube::ToolInfo {
                    found: true,
                    path: Some(youtube.display().to_string()),
                    version: Some("8.0.1-stub".to_owned()),
                    problem: None,
                },
            }
        }
    }

    fn reference(id: &str) -> SpotifyRef {
        SpotifyRef {
            kind: SpotifyLinkKind::Playlist,
            id: id.to_owned(),
        }
    }

    const DEMO_PLAYLIST: &str = "4uLU6hMCjMI75M1A2tKUQC";

    #[test]
    fn the_arguments_save_metadata_and_never_download() {
        let ffmpeg = Path::new("/opt/homebrew/bin/ffmpeg");
        let save_file = Path::new("/tmp/example/spotify-1.spotdl");
        let cache_path = Path::new("/tmp/example/cache/spotipy-cache");
        let arguments = save_arguments(ffmpeg, save_file, cache_path, &reference(DEMO_PLAYLIST));
        assert_eq!(arguments[0], "save");
        assert_eq!(
            arguments[1],
            format!("https://open.spotify.com/playlist/{DEMO_PLAYLIST}")
        );
        for expected in [
            "--save-file",
            "--preload",
            "--audio",
            "youtube-music",
            "--lyrics",
            "--headless",
            "--no-cache",
            "--cache-path",
            "--ffmpeg",
        ] {
            assert!(
                arguments.iter().any(|argument| argument == expected),
                "{expected}"
            );
        }
        let log_level = arguments
            .windows(2)
            .find_map(|pair| (pair[0] == "--log-level").then_some(pair[1].as_str()))
            .expect("--log-level");
        assert_eq!(
            log_level, "INFO",
            "INFO is the lowest level that reports per-song progress"
        );
        for forbidden in [
            "download",
            "--output",
            "--format",
            "--bitrate",
            "--overwrite",
            "--m3u",
            "--archive",
            "--config",
            "--cookie-file",
            "--proxy",
        ] {
            assert!(
                !arguments.iter().any(|argument| argument == forbidden),
                "{forbidden} must not be passed"
            );
        }
        assert_eq!(
            arguments.last().map(String::as_str),
            Some("/opt/homebrew/bin/ffmpeg")
        );
    }

    #[tokio::test]
    async fn a_stub_save_file_is_parsed_and_the_arguments_are_recorded() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let cache = root.path().join("spotify-cache");
        std::fs::create_dir_all(&cache).expect("cache");
        std::fs::write(cache.join(".spotdl-stub-record"), b"").expect("marker");
        let collection = save_with(
            &stub().tools(),
            &reference(DEMO_PLAYLIST),
            &cache,
            &ResolveControl::new(),
            &Limits {
                timeout: Duration::from_secs(5),
                stdout_cap: 1024 * 1024,
            },
            &mut |_| {},
        )
        .await
        .expect("the stub save");

        assert_eq!(
            collection.title.as_deref(),
            Some("Example Spotify Playlist")
        );
        assert_eq!(collection.songs.len(), 3);
        let first = &collection.songs[0];
        assert_eq!(first.spotify_id, "0000000000000000000001");
        assert_eq!(first.title, "Example Session One");
        assert_eq!(first.artists, vec!["Demo Artist".to_owned()]);
        assert_eq!(first.duration_seconds, Some(214));
        assert_eq!(first.album.as_deref(), Some("Example Album"));
        assert_eq!(first.match_video_id.as_deref(), Some("demoTrack01"));
        assert_eq!(
            first.cover_url.as_deref(),
            Some("https://i.scdn.co/image/example0000000000000000000000000000000001")
        );
        assert_eq!(
            collection.songs[1].cover_url.as_deref(),
            Some("https://mosaic.scdn.co/640/example0000000000000000000000000000000002")
        );
        // The duration-mismatch row still has a match.
        assert_eq!(
            collection.songs[1].match_video_id.as_deref(),
            Some("demoTrack03")
        );
        // A missing match and a non-YouTube match both become "no match".
        assert_eq!(collection.songs[2].spotify_id, "0000000000000000000003");
        assert!(collection.songs[2].match_video_id.is_none());

        let recorded = std::fs::read_to_string(cache.join(".spotdl-stub-args")).expect("args");
        let recorded: Vec<&str> = recorded.lines().collect();
        assert_eq!(recorded[0], "save");
        assert!(recorded.contains(&"--preload"));
        assert!(recorded.contains(&"--save-file"));
        assert!(recorded.contains(&"--cache-path"));
        assert!(!recorded.contains(&"download"));
        assert!(!recorded.contains(&"--config"));
        let cache_path = recorded
            .windows(2)
            .find_map(|pair| (pair[0] == "--cache-path").then_some(pair[1]))
            .expect("the explicit spotipy cache path");
        assert!(
            std::path::Path::new(cache_path).starts_with(&cache),
            "the token cache escaped the private tree: {cache_path}"
        );

        // The stub records what the child actually saw. Every state location is the private tree,
        // never the user's home, and the module/credential variables are gone.
        let environment = std::fs::read_to_string(cache.join(".spotdl-stub-env")).expect("env");
        for name in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "TMPDIR",
        ] {
            let value = environment
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{name}=")))
                .unwrap_or_else(|| panic!("{name} is missing"));
            assert!(
                std::path::Path::new(value).starts_with(&cache),
                "{name} escaped the private tree: {value}"
            );
        }
        for name in [
            "PYTHONPATH",
            "PYTHONHOME",
            "SPOTIPY_CLIENT_ID",
            "SPOTIPY_CACHE_PATH",
        ] {
            assert!(
                environment.contains(&format!("{name}=<unset>")),
                "{name} reached the child"
            );
        }
        assert!(environment.contains("PRIVATE_CONFIG=yes"));
        let environment_directories = std::fs::read_dir(&cache)
            .expect("cache")
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("spotdl-env-")
            })
            .count();
        assert_eq!(
            environment_directories, 0,
            "the private tree must be removed"
        );
        // The temporary save file is gone on every return path.
        let leftovers = std::fs::read_dir(&cache)
            .expect("cache")
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "spotdl"))
            .count();
        assert_eq!(leftovers, 0);
    }

    #[tokio::test]
    async fn the_stub_run_reports_phases_and_counts_without_song_text() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let cache = root.path().join("spotify-cache");
        std::fs::create_dir_all(&cache).expect("cache");
        std::fs::write(cache.join(".spotdl-stub-record"), b"").expect("marker");
        let mut events = Vec::new();
        save_with(
            &stub().tools(),
            &reference(DEMO_PLAYLIST),
            &cache,
            &ResolveControl::new(),
            &Limits {
                timeout: Duration::from_secs(5),
                stdout_cap: 1024 * 1024,
            },
            &mut |event| events.push(event),
        )
        .await
        .expect("the stub save");

        assert_eq!(
            events.first().map(|event| event.stage),
            Some(SpotifyResolveStage::Starting)
        );
        assert!(
            events
                .iter()
                .any(|event| event.stage == SpotifyResolveStage::ReadingList)
        );
        let counts: Vec<u32> = events
            .iter()
            .filter(|event| event.stage == SpotifyResolveStage::Matching)
            .filter_map(|event| event.completed)
            .collect();
        assert_eq!(counts, vec![0, 1, 2, 3], "one event per song");
        assert!(
            events
                .iter()
                .filter(|event| event.stage == SpotifyResolveStage::Matching)
                .all(|event| event.total == Some(3))
        );
        let done = events.last().expect("a final event");
        assert_eq!(done.stage, SpotifyResolveStage::Done);
        assert_eq!(done.completed, Some(3));
        assert_eq!(done.total, Some(3));
    }

    #[tokio::test]
    async fn a_slow_save_times_out_and_removes_the_save_file() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let cache = root.path().join("spotify-cache");
        let error = save_with(
            &stub().tools(),
            &reference("slow000000000000000000"),
            &cache,
            &ResolveControl::new(),
            &Limits {
                timeout: Duration::from_millis(100),
                stdout_cap: 1024,
            },
            &mut |_| {},
        )
        .await
        .expect_err("the stub sleeps");
        assert!(error.to_string().contains("took too long"), "{error}");
        let leftovers = std::fs::read_dir(&cache)
            .expect("cache")
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "spotdl"))
            .count();
        assert_eq!(leftovers, 0, "the timed-out run's save file is removed");
    }

    #[tokio::test]
    async fn cancelling_kills_the_spotdl_group_and_removes_its_files() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let cache = root.path().join("spotify-cache");
        std::fs::create_dir_all(&cache).expect("cache");
        let control = ResolveControl::new();
        let pid_file = cache.join(".spotdl-stub-child.pid");
        let limits = Limits {
            timeout: Duration::from_secs(30),
            stdout_cap: 1024 * 1024,
        };

        let tools = stub().tools();
        let source = reference("cancelgrp0000000000000");
        let mut on_progress = |_| {};
        let save = save_with(&tools, &source, &cache, &control, &limits, &mut on_progress);
        // Cancel only after the stub has started its own child, so the group has something to kill.
        let cancel = async {
            let deadline = Instant::now() + Duration::from_secs(5);
            while !pid_file.exists() && Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            assert!(pid_file.exists(), "the stub child did not start");
            control.cancel();
        };
        let (result, ()) = tokio::join!(save, cancel);
        let error = result.expect_err("cancellation stops the read");
        assert!(matches!(error, SpotifyError::Cancelled), "{error}");

        // The stub wrote its background child's pid. A process group kill takes that child down too,
        // not only the shell spotDL was started as.
        let child_pid: u32 = std::fs::read_to_string(&pid_file)
            .expect("the stub child pid")
            .trim()
            .parse()
            .expect("a pid");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let alive = std::process::Command::new("/bin/kill")
                .args(["-0", &child_pid.to_string()])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if !alive {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "spotDL's child {child_pid} survived the group kill"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // The save file and the private HOME/XDG tree are gone on the cancelled path too.
        let entries: Vec<_> = std::fs::read_dir(&cache)
            .expect("cache")
            .filter_map(Result::ok)
            .collect();
        assert!(
            !entries
                .iter()
                .any(|entry| entry.path().extension().is_some_and(|ext| ext == "spotdl")),
            "the cancelled run left a save file"
        );
        assert!(
            !entries.iter().any(|entry| entry
                .file_name()
                .to_string_lossy()
                .starts_with("spotdl-env-")),
            "the cancelled run left its private environment"
        );
    }

    #[test]
    fn a_non_youtube_match_is_not_adopted() {
        assert_eq!(
            youtube_match_id("https://music.youtube.com/watch?v=demoTrack01").as_deref(),
            Some("demoTrack01")
        );
        assert_eq!(
            youtube_match_id("https://www.youtube.com/watch?v=demoTrack02&list=example").as_deref(),
            Some("demoTrack02")
        );
        assert_eq!(
            youtube_match_id("https://youtu.be/demoTrack03").as_deref(),
            Some("demoTrack03")
        );
        for url in [
            "https://soundcloud.com/demo/example",
            "https://bandcamp.com/demo",
            "https://piped.example/watch?v=demoTrack01",
            "http://music.youtube.com/watch?v=demoTrack01",
            "https://music.youtube.com/playlist?list=PLdemo",
            "https://music.youtube.com/watch?v=../etc/passwd",
            "",
        ] {
            assert!(youtube_match_id(url).is_none(), "refused: {url}");
        }
    }

    #[test]
    fn spotify_cover_art_must_be_https_on_a_spotify_image_host() {
        for url in [
            "https://i.scdn.co/image/example0000000000000000000000000000000001",
            "https://mosaic.scdn.co/640/example0000000000000000000000000000000002",
            "https://image-cdn-ak.spotifycdn.com/image/example",
        ] {
            assert_eq!(spotify_image_url(url).as_deref(), Some(url), "{url}");
        }
        for url in [
            "http://i.scdn.co/image/example",
            "https://images.example.com/cover.jpg",
            "https://i.scdn.co.evil.example/image/example",
            "https://i.scdn.co@evil.example/image/example",
            "https://i.scdn.co/",
            "",
        ] {
            assert!(spotify_image_url(url).is_none(), "refused: {url}");
        }
    }

    #[test]
    fn a_save_file_without_usable_songs_parses_to_an_empty_list() {
        let collection = parse_save_file(b"[]").expect("an empty list");
        assert!(collection.songs.is_empty());
        assert!(parse_save_file(b"not json").is_err());
        assert!(parse_save_file(b"{}").is_err());
        // An entry without a usable Spotify id is skipped, not turned into a row.
        let collection = parse_save_file(br#"[{"song_id":"bad","name":"No","download_url":null}]"#)
            .expect("one skipped row");
        assert!(collection.songs.is_empty());
    }

    fn progress_events(lines: &[&str]) -> Vec<SpotifyResolveProgress> {
        let mut parser = ProgressParser::default();
        lines.iter().filter_map(|line| parser.apply(line)).collect()
    }

    #[test]
    fn progress_follows_the_spotdl_log_phases() {
        let events = progress_events(&[
            "Processing query: https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
            "Found 80 songs in Example Playlist (Playlist)",
            "Found url for Demo Artist - Example Session One: https://music.youtube.com/watch?v=demoTrack01",
            "Could not find a match for Demo Artist - Example Session Two",
            "Saved 80 songs to /private/var/folders/example/spotify-1.spotdl",
        ]);
        assert_eq!(
            events.iter().map(|event| event.stage).collect::<Vec<_>>(),
            vec![
                SpotifyResolveStage::ReadingList,
                SpotifyResolveStage::Matching,
                SpotifyResolveStage::Matching,
                SpotifyResolveStage::Matching,
                SpotifyResolveStage::Done,
            ]
        );
        assert_eq!(events[0].completed, None);
        assert_eq!(events[0].total, None);
        assert_eq!((events[1].completed, events[1].total), (Some(0), Some(80)));
        assert_eq!((events[2].completed, events[2].total), (Some(1), Some(80)));
        assert_eq!((events[3].completed, events[3].total), (Some(2), Some(80)));
        assert_eq!((events[4].completed, events[4].total), (Some(80), Some(80)));
    }

    #[test]
    fn the_debug_aggregate_and_one_song_saved_line_are_understood() {
        let events = progress_events(&[
            "Found 12 songs in 1 lists",
            "Saved 1 song to /private/var/folders/example/spotify-2.spotdl",
        ]);
        assert_eq!((events[0].completed, events[0].total), (Some(0), Some(12)));
        assert_eq!(events[1].stage, SpotifyResolveStage::Done);
        assert_eq!((events[1].completed, events[1].total), (Some(12), Some(12)));
    }

    #[test]
    fn per_song_text_never_becomes_a_count() {
        // A title can contain digits and the word "of"; only the line's own count moves.
        let events = progress_events(&[
            "Found url for Demo Artist - 1989 (3 of 80): https://music.youtube.com/watch?v=demoTrack02",
            "Could not find a match for Demo Artist - Found 999 songs in a title",
        ]);
        assert_eq!(events.len(), 2);
        assert_eq!((events[0].completed, events[0].total), (Some(1), None));
        assert_eq!(
            (events[1].completed, events[1].total),
            (Some(2), None),
            "a title that looks like an aggregate line is not a total"
        );
    }

    #[test]
    fn unknown_lines_and_repeats_do_not_move_the_progress() {
        let events = progress_events(&[
            "You might be blocked by YouTube Music. If downloads fail, use a VPN, or use other audio providers.",
            "Found 2 songs in Example Playlist (Playlist)",
            "Found 2 songs in Example Playlist (Playlist)",
            "Processing query: https://open.spotify.com/album/4uLU6hMCjMI75M1A2tKUQC",
            "Some unrelated warning",
        ]);
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].stage, SpotifyResolveStage::Matching);
        assert_eq!(events[1].stage, SpotifyResolveStage::ReadingList);
    }

    #[tokio::test]
    async fn the_stderr_tail_stays_capped_and_still_classifies_a_late_error() {
        let mut stderr = Vec::new();
        for _ in 0..2_048 {
            stderr.extend_from_slice(b"INFO background line\n");
        }
        stderr.extend_from_slice(b"HTTP 429 rate limit reached\n");
        let (sender, _receiver) = mpsc::unbounded_channel();
        let tail = read_tail(stderr.as_slice(), ProgressSink::new(sender)).await;
        assert_eq!(tail.len(), STDERR_TAIL_BYTES);
        assert!(String::from_utf8_lossy(&tail).contains("429"));
        let message = classify_failure(&tail).to_string();
        assert!(message.contains("rate-limiting"), "{message}");
    }

    #[test]
    fn a_line_split_across_chunks_is_parsed_once() {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let sink = ProgressSink::new(sender);
        let mut scanner = LineScanner::default();
        scanner.feed(b"Found 2 songs i", &sink);
        assert!(receiver.try_recv().is_err(), "a partial line is held");
        scanner.feed(b"n Example Playlist (Playlist)\n", &sink);
        let event = receiver.try_recv().expect("the complete line");
        assert_eq!(event.stage, SpotifyResolveStage::Matching);
        assert_eq!(event.total, Some(2));
        scanner.flush(&sink);
        assert!(receiver.try_recv().is_err());
    }
}
