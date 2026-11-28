//! The desktop **Spotify** music source.
//!
//! Music → Spotify accepts one public `open.spotify.com` playlist, album or track link, reads it
//! with the user's own `spotdl`, and resolves each song to a YouTube match. The audio is **never**
//! downloaded by spotDL: the app's existing YouTube runner downloads the matched video id with
//! `yt-dlp`, stores the file in the same app-local library, and the ordinary Transfers upload sends
//! it to the watch.
//!
//! The full design is `docs/desktop-spotify-source.md`. The invariants every change keeps:
//!
//! - **No bundling, no auto-install.** A missing `spotdl`, `yt-dlp` or `ffmpeg` is reported in the
//!   panel with an install hint; nothing is downloaded to fix it.
//! - **No shell.** spotDL is started with an argument vector, a fixed working directory, a fixed
//!   flag set and a scrubbed Python environment.
//! - **Metadata only.** `spotdl save --preload` resolves matches; every download goes through
//!   [`super::youtube::runner`] from a validated YouTube video id.
//! - **An allow-listed link becomes an id.** The pasted URL is validated by [`url`] and never passed
//!   to a process; spotDL receives a URL rebuilt from the id.
//! - **The network needs the notice.** Every resolve and download refuses before the stored
//!   one-time notice (`~/.config/huabridge/providers/spotify.json`, mode 0600).
//! - **One watch path.** A downloaded row is uploaded through the same library preparation and
//!   `perform_music_upload` as every other source. This module never opens Bluetooth.
//! - **Nothing personal reaches the trace.** Counts and durations only — no URL, title, id or path.

pub mod demo;
pub mod isolation;
pub mod spotdl;
pub mod tools;
pub mod types;
pub mod url;

pub use types::{
    SpotifyCollectionContext, SpotifyDownloadItem, SpotifyDownloadRequest, SpotifyDownloadResult,
    SpotifyDownloadTrack, SpotifyLinkKind, SpotifyMatch, SpotifyResolveProgress,
    SpotifyResolveResult, SpotifyResolveStage, SpotifyToolStatus, SpotifyTrack,
};

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::task::JoinSet;

use super::store::ProviderStore;
use super::youtube::library::{self, LibraryPaths};
use super::youtube::runner::{self as youtube_runner, DownloadContext, TrackMetadata};
use super::youtube::types::{YoutubeDownloadProgress, YoutubeDownloadStage, YoutubeSourceKind};
use super::youtube::{LibraryTrack, YoutubeDownloads};
use crate::error::CommandError;

use spotdl::{MAX_COLLECTION_ITEMS, SavedSong};
use tools::SpotifyTools;

/// Directory under the app's data directory that holds spotDL's temporary save file.
pub const SPOTIFY_CACHE_DIRECTORY: &str = "spotify-cache";
/// How many yt-dlp metadata probes run at once during a resolve.
const PROBE_CONCURRENCY: usize = 4;
/// A whole resolve stops probing matches after this long; unresolved rows keep their video id but
/// no YouTube title or duration, so the panel still shows them.
const PROBE_BUDGET: Duration = Duration::from_secs(180);

/// A Spotify-source failure. Messages are safe to show and to store in a queue row.
#[derive(Debug, thiserror::Error)]
pub enum SpotifyError {
    /// `spotdl`, `yt-dlp` or `ffmpeg` is missing; the message carries the install hint.
    #[error("{0}")]
    ToolMissing(String),
    /// A network command ran before the one-time notice was accepted.
    #[error(
        "Spotify network access is off. Read and accept the Spotify notice before loading a link."
    )]
    NoticeRequired,
    /// The pasted link is not an allowed public Spotify playlist, album or track link.
    #[error("Paste a public Spotify playlist, album or track link.")]
    InvalidUrl,
    /// The local library could not be read or written.
    #[error("{0}")]
    Library(String),
    /// A process, a parse or a download failed.
    #[error("{0}")]
    Failed(String),
    /// The user cancelled the read through `spotify_cancel_resolve`.
    #[error("The Spotify read was cancelled.")]
    Cancelled,
}

impl From<SpotifyError> for CommandError {
    fn from(error: SpotifyError) -> Self {
        match error {
            SpotifyError::ToolMissing(message) => Self::SpotifyToolMissing(message),
            SpotifyError::NoticeRequired => Self::SpotifyNoticeRequired,
            SpotifyError::InvalidUrl => Self::SpotifyInvalidUrl,
            SpotifyError::Cancelled => Self::SpotifyCancelled,
            SpotifyError::Library(message) | SpotifyError::Failed(message) => {
                Self::Spotify(message)
            }
        }
    }
}

/// The process-wide "one resolve at a time" slot and a handle to the running spotDL child.
///
/// A resolve claims the slot for its whole run, so a second link cannot start a second process
/// tree. `spotify_cancel_resolve` sets the flag and kills the child's process group; spotDL's own
/// children (its `yt-dlp` searches) receive the same signal.
#[derive(Debug, Default)]
pub struct SpotifyResolves {
    running: Mutex<Option<ResolveControl>>,
}

/// One resolve's cancellation flag and, once spotDL has spawned, its process-group id.
///
/// It is cloned only so the cancel command can reach the running run; every operation is
/// idempotent, and a group id is cleared as soon as the child has been reaped.
#[derive(Debug, Clone, Default)]
pub struct ResolveControl {
    inner: Arc<ResolveControlInner>,
}

#[derive(Debug, Default)]
struct ResolveControlInner {
    cancelled: AtomicBool,
    process_group: Mutex<Option<u32>>,
}

impl SpotifyResolves {
    /// A free slot.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Claims the slot for one resolve.
    ///
    /// # Errors
    ///
    /// [`SpotifyError::Failed`] when another resolve already owns the slot.
    pub fn begin(&self) -> Result<ResolveGuard<'_>, SpotifyError> {
        let mut running = self.running.lock().map_err(|_| {
            SpotifyError::Failed(
                "The Spotify resolver is unavailable until the app restarts.".to_owned(),
            )
        })?;
        if running.is_some() {
            return Err(SpotifyError::Failed(
                "A Spotify link is already loading. Wait for it to finish or cancel it.".to_owned(),
            ));
        }
        let control = ResolveControl::new();
        *running = Some(control.clone());
        Ok(ResolveGuard {
            owner: self,
            control,
        })
    }

    /// Asks the running resolve to stop, killing its process group when a child is running.
    pub fn cancel(&self) {
        let control = self.running.lock().ok().and_then(|running| running.clone());
        if let Some(control) = control {
            control.cancel();
        }
    }
}

/// One resolve's ownership of the slot; dropping it frees the slot for the next link.
#[derive(Debug)]
pub struct ResolveGuard<'a> {
    owner: &'a SpotifyResolves,
    control: ResolveControl,
}

impl ResolveGuard<'_> {
    /// The flag and process group shared with `spotdl::save` and the cancel command.
    #[must_use]
    pub fn control(&self) -> &ResolveControl {
        &self.control
    }
}

impl Drop for ResolveGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut running) = self.owner.running.lock() {
            *running = None;
        }
    }
}

impl ResolveControl {
    /// A live control that nothing has registered a child with yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks the read to stop and kills the child's process group; safe to call twice.
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::SeqCst);
        self.kill_group();
    }

    /// Whether cancellation was requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::SeqCst)
    }

    /// Records the spawned child's process-group id. Returns true when cancellation arrived first,
    /// in which case the group is killed here so the caller can return at once.
    pub fn started(&self, process_group: u32) -> bool {
        if let Ok(mut slot) = self.inner.process_group.lock() {
            *slot = Some(process_group);
        }
        if self.is_cancelled() {
            self.kill_group();
            true
        } else {
            false
        }
    }

    /// Forgets the process group after the child has been reaped.
    pub fn finished(&self) {
        if let Ok(mut slot) = self.inner.process_group.lock() {
            *slot = None;
        }
    }

    fn kill_group(&self) {
        let process_group = self.inner.process_group.lock().ok().and_then(|slot| *slot);
        if let Some(process_group) = process_group {
            kill_process_group(process_group);
        }
    }
}

/// Sends `SIGKILL` to a whole process group, so spotDL's own children stop too.
///
/// The group is created by `process_group(0)` on the spawn, making the child its own group leader.
/// `/bin/kill` is invoked with an argument vector (never a shell); a group that already exited makes
/// it fail harmlessly.
#[cfg(unix)]
fn kill_process_group(process_group: u32) {
    if process_group == 0 {
        return;
    }
    let _ = std::process::Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{process_group}")])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}

#[cfg(not(unix))]
fn kill_process_group(_process_group: u32) {}

/// The live service behind the four Spotify commands.
#[derive(Debug, Clone)]
pub struct Spotify {
    library: LibraryPaths,
    cache_root: PathBuf,
    store: ProviderStore,
    demo: bool,
}

impl Spotify {
    /// A service rooted at one app data directory.
    #[must_use]
    pub fn new(
        library_root: PathBuf,
        cache_root: PathBuf,
        store: ProviderStore,
        demo: bool,
    ) -> Self {
        Self {
            library: LibraryPaths::new(library_root),
            cache_root,
            store,
            demo,
        }
    }

    /// Tool discovery and the notice flag. Makes no request and starts no process.
    ///
    /// # Errors
    ///
    /// [`SpotifyError::Library`] when the notice file cannot be read.
    pub fn status(&self) -> Result<SpotifyToolStatus, SpotifyError> {
        if self.demo {
            return Ok(demo::tool_status());
        }
        let notice_accepted = self
            .store
            .consent()
            .map_err(|error| SpotifyError::Library(error.to_string()))?;
        Ok(tools::detect().status(notice_accepted))
    }

    /// Records the one-time notice and returns the new status.
    ///
    /// # Errors
    ///
    /// [`SpotifyError::Library`] when the notice file cannot be written.
    pub fn accept_notice(&self) -> Result<SpotifyToolStatus, SpotifyError> {
        if self.demo {
            return Ok(demo::tool_status());
        }
        self.store
            .set_consent(true)
            .map_err(|error| SpotifyError::Library(error.to_string()))?;
        self.status()
    }

    /// Validates and resolves one public Spotify link into matched songs.
    ///
    /// `on_progress` receives spotDL's phase and counts while the list is read; it never receives
    /// a song name, artist, URL or path.
    ///
    /// # Errors
    ///
    /// [`SpotifyError::InvalidUrl`] for a refused link, [`SpotifyError::NoticeRequired`] before the
    /// notice, [`SpotifyError::ToolMissing`] when a tool is missing, [`SpotifyError::Cancelled`] when
    /// the user stopped the read, and [`SpotifyError::Failed`] for a process, parse or no-songs
    /// failure.
    pub async fn resolve(
        &self,
        input: &str,
        control: &ResolveControl,
        on_progress: &mut (dyn FnMut(SpotifyResolveProgress) + Send),
    ) -> Result<SpotifyResolveResult, SpotifyError> {
        let reference = url::parse_spotify_url(input)?;
        if control.is_cancelled() {
            return Err(SpotifyError::Cancelled);
        }
        if self.demo {
            let mut result = demo::resolve();
            self.annotate_in_library(&mut result);
            return Ok(result);
        }
        self.require_notice()?;
        let tools = tools::detect();
        require_tools(&tools, true)?;
        let mut result = self
            .resolve_with_tools(&reference, &tools, control, on_progress)
            .await?;
        if control.is_cancelled() {
            return Err(SpotifyError::Cancelled);
        }
        self.annotate_in_library(&mut result);
        Ok(result)
    }

    async fn resolve_with_tools(
        &self,
        reference: &url::SpotifyRef,
        tools: &SpotifyTools,
        control: &ResolveControl,
        on_progress: &mut (dyn FnMut(SpotifyResolveProgress) + Send),
    ) -> Result<SpotifyResolveResult, SpotifyError> {
        let collection =
            spotdl::save(tools, reference, &self.cache_root, control, on_progress).await?;
        if control.is_cancelled() {
            return Err(SpotifyError::Cancelled);
        }
        if collection.songs.is_empty() {
            return Err(SpotifyError::Failed(
                "Spotify returned no songs for that link.".to_owned(),
            ));
        }
        let probes = probe_matches(tools, &self.cache_root, &collection.songs).await;
        if control.is_cancelled() {
            return Err(SpotifyError::Cancelled);
        }
        let mut items = Vec::with_capacity(collection.songs.len());
        let mut unmatched_count = 0_u32;
        for song in &collection.songs {
            let matched = song.match_video_id.as_ref().map(|video_id| {
                let probe = probes.get(video_id).and_then(Option::as_ref);
                types::SpotifyMatch {
                    video_id: video_id.clone(),
                    title: probe.map(|info| info.title.clone()),
                    duration_seconds: probe.and_then(|info| info.duration_seconds),
                }
            });
            if matched.is_none() {
                unmatched_count = unmatched_count.saturating_add(1);
            }
            let duration_mismatch = matched.as_ref().is_some_and(|matched| {
                durations_mismatch(song.duration_seconds, matched.duration_seconds)
            });
            items.push(types::SpotifyTrack {
                spotify_id: song.spotify_id.clone(),
                title: song.title.clone(),
                artists: song.artists.clone(),
                duration_seconds: song.duration_seconds,
                album: song.album.clone(),
                matched,
                duration_mismatch,
                in_library: false,
                image_url: song.cover_url.clone(),
            });
        }
        Ok(types::SpotifyResolveResult {
            kind: reference.kind,
            spotify_id: reference.id.clone(),
            title: collection.title,
            items,
            unmatched_count,
        })
    }

    /// Marks the rows whose matched YouTube video is already in the local library.
    ///
    /// `inLibrary` is display data, so a manifest that cannot be read leaves every row false
    /// instead of failing a network read.
    fn annotate_in_library(&self, result: &mut types::SpotifyResolveResult) {
        let Ok(summary) = library::manifest::load(&self.library) else {
            return;
        };
        let ids: HashSet<&str> = summary
            .tracks
            .iter()
            .map(|track| track.id.as_str())
            .collect();
        for item in &mut result.items {
            item.in_library = item
                .matched
                .as_ref()
                .is_some_and(|matched| ids.contains(matched.video_id.as_str()));
        }
    }

    /// Downloads the checked rows through the existing YouTube runner, one at a time.
    ///
    /// The caller holds the shared [`YoutubeDownloads`] guard for the duration, exactly like
    /// `youtube_download`; `youtube_cancel_download` is therefore the cancel command for both
    /// sources.
    ///
    /// # Errors
    ///
    /// [`SpotifyError::NoticeRequired`], [`SpotifyError::ToolMissing`] before anything starts, the
    /// download's own failures, and [`SpotifyError::Library`] when the manifest cannot be written.
    pub async fn download(
        &self,
        request: &types::SpotifyDownloadRequest,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<types::SpotifyDownloadResult, SpotifyError> {
        validate_request(request)?;
        if self.demo {
            return self.demo_download(request, downloads, on_progress);
        }
        self.require_notice()?;
        let tools = tools::detect();
        // The download needs yt-dlp and ffmpeg only; spotDL is not invoked here.
        require_tools(&tools, false)?;
        self.download_with_tools(request, &tools, downloads, on_progress)
            .await
    }

    async fn download_with_tools(
        &self,
        request: &types::SpotifyDownloadRequest,
        tools: &SpotifyTools,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<types::SpotifyDownloadResult, SpotifyError> {
        let youtube = tools.youtube();
        let context = DownloadContext {
            source: YoutubeSourceKind::Spotify,
            playlist_title: request
                .collection
                .as_ref()
                .and_then(|collection| collection.title.clone()),
        };
        let started = Instant::now();
        let mut items = Vec::with_capacity(request.items.len());
        let mut cancelled = false;
        for item in &request.items {
            if downloads.is_cancelled() {
                cancelled = true;
                items.push(cancelled_item(item));
                continue;
            }
            let metadata = TrackMetadata {
                title: item.title.clone(),
                artist: item.artist.clone(),
                duration_seconds: item.duration_seconds,
                image_url: None,
            };
            match youtube_runner::download_track_with_metadata(
                &youtube,
                &item.video_id,
                &metadata,
                &context,
                &self.library,
                &self.cache_root,
                downloads.cancelled_flag(),
                on_progress,
            )
            .await
            {
                Ok(track) => items.push(types::SpotifyDownloadItem {
                    spotify_id: item.spotify_id.clone(),
                    video_id: item.video_id.clone(),
                    ok: true,
                    track: Some(track),
                    error: None,
                }),
                Err(error) => items.push(types::SpotifyDownloadItem {
                    spotify_id: item.spotify_id.clone(),
                    video_id: item.video_id.clone(),
                    ok: false,
                    track: None,
                    error: Some(error.to_string()),
                }),
            }
        }
        let cancelled = cancelled || downloads.is_cancelled();
        trace_download(&items, started);
        Ok(types::SpotifyDownloadResult { items, cancelled })
    }

    /// The demo batch: no process, one generated WAV per row, the same progress stages.
    fn demo_download(
        &self,
        request: &types::SpotifyDownloadRequest,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<types::SpotifyDownloadResult, SpotifyError> {
        let playlist_title = request
            .collection
            .as_ref()
            .and_then(|collection| collection.title.as_deref())
            .unwrap_or(demo::DEMO_PLAYLIST_TITLE);
        let mut items = Vec::with_capacity(request.items.len());
        let mut cancelled = false;
        for item in &request.items {
            if downloads.is_cancelled() {
                cancelled = true;
                items.push(cancelled_item(item));
                continue;
            }
            let (file, track) = match demo::write_download(
                &self.cache_root,
                &item.video_id,
                &item.title,
                &item.artist,
                item.duration_seconds,
                Some(playlist_title),
            ) {
                Ok(download) => download,
                Err(error) => {
                    items.push(types::SpotifyDownloadItem {
                        spotify_id: item.spotify_id.clone(),
                        video_id: item.video_id.clone(),
                        ok: false,
                        track: None,
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            };
            let track = match library::manifest::add_track(&self.library, &file, track) {
                Ok(summary) => {
                    match summary
                        .tracks
                        .into_iter()
                        .find(|row| row.id == item.video_id)
                    {
                        Some(track) => track,
                        None => {
                            items.push(types::SpotifyDownloadItem {
                                spotify_id: item.spotify_id.clone(),
                                video_id: item.video_id.clone(),
                                ok: false,
                                track: None,
                                error: Some(
                                    "The demo track was not recorded in the library.".to_owned(),
                                ),
                            });
                            continue;
                        }
                    }
                }
                Err(error) => {
                    let _ = std::fs::remove_file(&file);
                    items.push(types::SpotifyDownloadItem {
                        spotify_id: item.spotify_id.clone(),
                        video_id: item.video_id.clone(),
                        ok: false,
                        track: None,
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            };
            for progress in demo_progress(&item.video_id, track.size_bytes) {
                on_progress(progress);
            }
            items.push(types::SpotifyDownloadItem {
                spotify_id: item.spotify_id.clone(),
                video_id: item.video_id.clone(),
                ok: true,
                track: Some(track),
                error: None,
            });
        }
        let _ = std::fs::remove_dir(&self.cache_root);
        Ok(types::SpotifyDownloadResult { items, cancelled })
    }

    /// Refuses a network command before the stored notice.
    fn require_notice(&self) -> Result<(), SpotifyError> {
        if self.demo {
            return Ok(());
        }
        if self
            .store
            .consent()
            .map_err(|error| SpotifyError::Library(error.to_string()))?
        {
            Ok(())
        } else {
            Err(SpotifyError::NoticeRequired)
        }
    }
}

/// Refuses a live command while a required executable is missing.
fn require_tools(tools: &SpotifyTools, need_spotdl: bool) -> Result<(), SpotifyError> {
    if need_spotdl && !tools.spotdl.found {
        return Err(SpotifyError::ToolMissing(
            tools
                .spotdl
                .problem
                .clone()
                .unwrap_or_else(|| tools::MISSING_SPOTDL.to_owned()),
        ));
    }
    for tool in [&tools.yt_dlp, &tools.ffmpeg] {
        if !tool.found {
            return Err(SpotifyError::ToolMissing(
                tool.problem.clone().unwrap_or_else(|| {
                    "A required tool was not found. Install it with Homebrew, then check again."
                        .to_owned()
                }),
            ));
        }
    }
    Ok(())
}

/// The request must be non-empty, use valid ids, and never contain the same YouTube video twice.
fn validate_request(request: &types::SpotifyDownloadRequest) -> Result<(), SpotifyError> {
    if request.items.is_empty() {
        return Err(SpotifyError::Failed(
            "Nothing was selected to download.".to_owned(),
        ));
    }
    if request.items.len() > MAX_COLLECTION_ITEMS {
        return Err(SpotifyError::Failed(
            "The selection is larger than one Spotify import allows.".to_owned(),
        ));
    }
    let mut video_ids = HashSet::new();
    for item in &request.items {
        url::validate_spotify_id(&item.spotify_id).map_err(|_| {
            SpotifyError::Failed("A selected Spotify track id is not valid.".to_owned())
        })?;
        super::youtube::url::validate_video_id(&item.video_id).map_err(|_| {
            SpotifyError::Failed("A selected YouTube match is not valid.".to_owned())
        })?;
        if !video_ids.insert(item.video_id.as_str()) {
            return Err(SpotifyError::Failed(
                "The selection contains the same YouTube match twice.".to_owned(),
            ));
        }
    }
    Ok(())
}

async fn probe_matches(
    tools: &SpotifyTools,
    cache_root: &std::path::Path,
    songs: &[SavedSong],
) -> HashMap<String, Option<TrackMetadata>> {
    let mut ids: Vec<String> = songs
        .iter()
        .filter_map(|song| song.match_video_id.clone())
        .collect();
    ids.sort();
    ids.dedup();
    let mut results = HashMap::new();
    if ids.is_empty() {
        return results;
    }
    let youtube = tools.youtube();
    let cache = cache_root.to_path_buf();
    let mut pending = ids.into_iter();
    let mut set: JoinSet<(String, Option<TrackMetadata>)> = JoinSet::new();
    for _ in 0..PROBE_CONCURRENCY {
        let Some(id) = pending.next() else {
            break;
        };
        spawn_probe(&mut set, &youtube, &cache, id);
    }
    let deadline = Instant::now() + PROBE_BUDGET;
    while !set.is_empty() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            set.abort_all();
            break;
        }
        match tokio::time::timeout(remaining, set.join_next()).await {
            Ok(Some(Ok((id, info)))) => {
                results.insert(id, info);
                if let Some(next) = pending.next() {
                    spawn_probe(&mut set, &youtube, &cache, next);
                }
            }
            Ok(Some(Err(_))) => {
                if let Some(next) = pending.next() {
                    spawn_probe(&mut set, &youtube, &cache, next);
                }
            }
            Ok(None) => break,
            Err(_) => {
                set.abort_all();
                break;
            }
        }
    }
    results
}

fn spawn_probe(
    set: &mut JoinSet<(String, Option<TrackMetadata>)>,
    tools: &super::youtube::tools::YoutubeTools,
    cache: &std::path::Path,
    id: String,
) {
    let tools = tools.clone();
    let cache = cache.to_path_buf();
    set.spawn(async move {
        let info = youtube_runner::probe_video(&tools, &id, &cache).await.ok();
        (id, info)
    });
}

/// A difference larger than about 10 seconds **or** 10 percent of the Spotify duration.
fn durations_mismatch(spotify: Option<u32>, youtube: Option<u32>) -> bool {
    let (Some(spotify), Some(youtube)) = (spotify, youtube) else {
        return false;
    };
    if spotify == 0 || youtube == 0 {
        return false;
    }
    let difference = spotify.abs_diff(youtube);
    difference > 10 || u64::from(difference) * 10 > u64::from(spotify)
}

fn cancelled_item(item: &types::SpotifyDownloadTrack) -> types::SpotifyDownloadItem {
    types::SpotifyDownloadItem {
        spotify_id: item.spotify_id.clone(),
        video_id: item.video_id.clone(),
        ok: false,
        track: None,
        error: Some("The download was cancelled.".to_owned()),
    }
}

fn demo_progress(video_id: &str, size_bytes: u64) -> [YoutubeDownloadProgress; 4] {
    [
        YoutubeDownloadProgress {
            video_id: video_id.to_owned(),
            stage: YoutubeDownloadStage::Downloading,
            fraction: Some(0.0),
            bytes: Some(0),
            message: None,
        },
        YoutubeDownloadProgress {
            video_id: video_id.to_owned(),
            stage: YoutubeDownloadStage::Downloading,
            fraction: Some(1.0),
            bytes: Some(size_bytes),
            message: None,
        },
        YoutubeDownloadProgress {
            video_id: video_id.to_owned(),
            stage: YoutubeDownloadStage::Converting,
            fraction: None,
            bytes: Some(size_bytes),
            message: None,
        },
        YoutubeDownloadProgress {
            video_id: video_id.to_owned(),
            stage: YoutubeDownloadStage::Done,
            fraction: Some(1.0),
            bytes: Some(size_bytes),
            message: None,
        },
    ]
}

fn trace_download(items: &[types::SpotifyDownloadItem], started: Instant) {
    if !huabridge_proto::trace::enabled() {
        return;
    }
    let ok = items.iter().filter(|item| item.ok).count();
    let bytes: u64 = items
        .iter()
        .filter_map(|item| item.track.as_ref())
        .map(|track: &LibraryTrack| track.size_bytes)
        .sum();
    tracing::debug!(
        target: "huabridge_desktop_lib::providers",
        ok,
        failed = items.len() - ok,
        bytes,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "music spotify download"
    );
}

#[cfg(test)]
impl Spotify {
    /// Test helper: whether a row can be prepared for the shared watch upload.
    fn prepare_library_track(&self, id: &str) -> Result<(), SpotifyError> {
        self.prepare_upload(id).map(|_| ())
    }

    /// The same preparation the Transfers upload command uses.
    fn prepare_upload(
        &self,
        id: &str,
    ) -> Result<super::youtube::library::upload::PreparedUpload, SpotifyError> {
        library::upload::prepare(&self.library, id)
            .map_err(|error| SpotifyError::Library(error.to_string()))
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;
    use crate::providers::youtube::ToolInfo;

    fn store(root: &std::path::Path) -> ProviderStore {
        ProviderStore::new(root.join("spotify.json"))
    }

    fn service(root: &std::path::Path, demo: bool) -> Spotify {
        Spotify::new(
            root.join("music-library"),
            root.join(SPOTIFY_CACHE_DIRECTORY),
            store(root),
            demo,
        )
    }

    fn stub_tools() -> SpotifyTools {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let spotdl = root.join("tests/fixtures/spotdl-stub.sh");
        let youtube = root.join("tests/fixtures/yt-dlp-stub.sh");
        let tool = |path: &std::path::Path, version: &str| ToolInfo {
            found: true,
            path: Some(path.display().to_string()),
            version: Some(version.to_owned()),
            problem: None,
        };
        SpotifyTools {
            spotdl: tool(&spotdl, "4.2.11"),
            yt_dlp: tool(&youtube, "2026.11.23"),
            ffmpeg: tool(&youtube, "8.0.1-stub"),
        }
    }

    fn reference() -> url::SpotifyRef {
        url::SpotifyRef {
            kind: types::SpotifyLinkKind::Playlist,
            id: "4uLU6hMCjMI75M1A2tKUQC".to_owned(),
        }
    }

    fn request() -> types::SpotifyDownloadRequest {
        types::SpotifyDownloadRequest {
            items: vec![
                types::SpotifyDownloadTrack {
                    spotify_id: "0000000000000000000001".to_owned(),
                    video_id: "demoTrack03".to_owned(),
                    title: "Example Session Three".to_owned(),
                    artist: "Demo Artist".to_owned(),
                    duration_seconds: Some(245),
                },
                types::SpotifyDownloadTrack {
                    spotify_id: "0000000000000000000002".to_owned(),
                    video_id: "demoTrack04".to_owned(),
                    title: "Example Session Three (Live)".to_owned(),
                    artist: "Demo Artist, Guest Artist".to_owned(),
                    duration_seconds: Some(232),
                },
            ],
            collection: Some(types::SpotifyCollectionContext {
                kind: types::SpotifyLinkKind::Playlist,
                spotify_id: demo::DEMO_PLAYLIST_ID.to_owned(),
                title: Some(demo::DEMO_PLAYLIST_TITLE.to_owned()),
            }),
        }
    }

    #[test]
    fn every_error_has_a_sentence_the_panel_can_show() {
        assert!(
            CommandError::from(SpotifyError::ToolMissing(tools::MISSING_SPOTDL.to_owned()))
                .to_string()
                .contains("pipx install spotdl")
        );
        assert!(
            CommandError::from(SpotifyError::NoticeRequired)
                .to_string()
                .contains("Spotify network access is off")
        );
        assert!(
            CommandError::from(SpotifyError::InvalidUrl)
                .to_string()
                .contains("public Spotify playlist, album or track")
        );
        assert_eq!(
            CommandError::from(SpotifyError::Failed("The tool exited.".to_owned())).to_string(),
            "The tool exited."
        );
        assert_eq!(
            CommandError::from(SpotifyError::Cancelled).to_string(),
            "The Spotify read was cancelled."
        );
    }

    #[test]
    fn one_resolve_owns_the_slot_until_its_guard_is_dropped() {
        let resolves = SpotifyResolves::new();
        let guard = resolves.begin().expect("the first resolve");
        assert!(resolves.begin().is_err(), "a second resolve is refused");
        drop(guard);
        assert!(resolves.begin().is_ok(), "the slot is free again");
    }

    #[tokio::test]
    async fn a_cancelled_demo_resolve_returns_the_distinct_cancelled_error() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), true);
        let control = ResolveControl::new();
        control.cancel();
        let error = spotify
            .resolve(
                "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
                &control,
                &mut |_| {},
            )
            .await
            .expect_err("cancelled before demo work");
        assert!(matches!(error, SpotifyError::Cancelled), "{error}");
    }

    #[test]
    fn the_duration_mismatch_rule_uses_seconds_or_percent() {
        assert!(!durations_mismatch(Some(214), Some(214)));
        assert!(!durations_mismatch(Some(214), Some(220)));
        assert!(durations_mismatch(Some(214), Some(230)));
        assert!(durations_mismatch(Some(100), Some(89)));
        assert!(!durations_mismatch(Some(100), Some(91)));
        assert!(durations_mismatch(Some(600), Some(615)));
        assert!(!durations_mismatch(None, Some(200)));
        assert!(!durations_mismatch(Some(200), None));
    }

    #[test]
    fn the_demo_answers_are_final_and_consistent() {
        let status = demo::tool_status();
        assert!(status.ready());
        let resolved = demo::resolve();
        assert_eq!(resolved.items.len(), 3);
        assert_eq!(resolved.unmatched_count, 1);
        assert!(resolved.items[1].duration_mismatch);
    }

    #[tokio::test]
    async fn the_demo_resolve_marks_a_library_row_after_a_download() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), true);
        let downloads = YoutubeDownloads::new();
        let result = spotify
            .resolve(
                "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
                &ResolveControl::new(),
                &mut |_| {},
            )
            .await
            .expect("demo resolve");
        assert!(!result.items[0].in_library);

        let mut events = Vec::new();
        let mut selected = request();
        selected.items.truncate(1);
        let downloaded = spotify
            .download(&selected, &downloads, &mut |event| events.push(event))
            .await
            .expect("demo download");
        assert!(downloaded.items[0].ok);
        let track = downloaded.items[0].track.as_ref().expect("the row");
        assert_eq!(track.title, "Example Session Three");
        assert_eq!(track.artist, "Demo Artist");
        assert_eq!(track.source, YoutubeSourceKind::Spotify);
        assert_eq!(track.format, "wav");
        assert!(
            events
                .iter()
                .any(|event| event.stage == YoutubeDownloadStage::Done)
        );

        let again = spotify
            .resolve(
                "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC",
                &ResolveControl::new(),
                &mut |_| {},
            )
            .await
            .expect("demo resolve");
        assert!(again.items[0].in_library, "the demo row is now on this Mac");
    }

    #[tokio::test]
    async fn a_cancelled_demo_batch_writes_nothing() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), true);
        let downloads = YoutubeDownloads::new();
        downloads.cancel();
        let result = spotify
            .download(&request(), &downloads, &mut |_| {})
            .await
            .expect("the demo batch");
        assert!(result.cancelled);
        assert!(result.items.iter().all(|item| !item.ok));
        assert!(!root.path().join("music-library").exists());
    }

    #[tokio::test]
    async fn downloading_the_same_youtube_match_twice_replaces_one_library_row() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), true);
        let downloads = YoutubeDownloads::new();

        let mut first = request();
        first.items.truncate(1);
        first.items[0].video_id = "demoTrack03".to_owned();
        first.items[0].title = "First Spotify Title".to_owned();
        let one = spotify
            .download(&first, &downloads, &mut |_| {})
            .await
            .expect("the first demo download");
        assert!(one.items[0].ok);

        let mut second = first.clone();
        second.items[0].title = "Second Spotify Title".to_owned();
        let two = spotify
            .download(&second, &downloads, &mut |_| {})
            .await
            .expect("the replacement download");
        assert!(two.items[0].ok);

        let summary = library::manifest::load(&spotify.library).expect("the library");
        let rows: Vec<_> = summary
            .tracks
            .iter()
            .filter(|track| track.id == "demoTrack03")
            .collect();
        assert_eq!(rows.len(), 1, "one YouTube id keeps one row");
        assert_eq!(rows[0].title, "Second Spotify Title");
        assert_eq!(rows[0].source, YoutubeSourceKind::Spotify);
    }

    #[tokio::test]
    async fn a_duplicate_youtube_match_is_refused_before_any_download() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), true);
        let downloads = YoutubeDownloads::new();
        let mut duplicate = request();
        duplicate.items[1].video_id = duplicate.items[0].video_id.clone();
        let error = spotify
            .download(&duplicate, &downloads, &mut |_| {})
            .await
            .expect_err("duplicate ids");
        assert!(error.to_string().contains("same YouTube match twice"));
        assert!(!root.path().join("music-library").exists());
    }

    #[tokio::test]
    async fn the_stub_resolve_reports_matches_mismatch_and_no_match() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), false);
        let cache = root.path().join(SPOTIFY_CACHE_DIRECTORY);
        std::fs::create_dir_all(&cache).expect("cache");
        std::fs::write(cache.join(".spotdl-stub-record"), b"").expect("marker");
        let result = spotify
            .resolve_with_tools(
                &reference(),
                &stub_tools(),
                &ResolveControl::new(),
                &mut |_| {},
            )
            .await
            .expect("the stub resolve");

        assert_eq!(result.title.as_deref(), Some("Example Spotify Playlist"));
        assert_eq!(result.items.len(), 3);
        assert_eq!(result.unmatched_count, 1);
        assert_eq!(
            result.items[0]
                .matched
                .as_ref()
                .map(|matched| matched.video_id.as_str()),
            Some("demoTrack01")
        );
        assert_eq!(
            result.items[0]
                .matched
                .as_ref()
                .and_then(|matched| matched.duration_seconds),
            Some(214)
        );
        assert_eq!(
            result.items[0].image_url.as_deref(),
            Some("https://i.scdn.co/image/example0000000000000000000000000000000001")
        );
        assert!(
            result.items[2].image_url.is_none(),
            "a non-Spotify cover host is refused"
        );
        assert!(!result.items[0].duration_mismatch);
        assert_eq!(
            result.items[1]
                .matched
                .as_ref()
                .map(|matched| matched.video_id.as_str()),
            Some("demoTrack03")
        );
        assert!(result.items[1].duration_mismatch, "232 vs 245");
        assert!(
            result.items[2].matched.is_none(),
            "a SoundCloud match is refused"
        );
    }

    #[tokio::test]
    async fn the_stub_download_uses_spotify_metadata_and_the_existing_runner() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), false);
        let cache = root.path().join(SPOTIFY_CACHE_DIRECTORY);
        std::fs::create_dir_all(&cache).expect("cache");
        std::fs::write(cache.join(".yt-dlp-stub-record"), b"").expect("marker");
        let downloads = YoutubeDownloads::new();
        let mut events = Vec::new();
        let result = spotify
            .download_with_tools(&request(), &stub_tools(), &downloads, &mut |event| {
                events.push(event)
            })
            .await
            .expect("the stub download");

        assert_eq!(result.items.len(), 2);
        assert!(result.items.iter().all(|item| item.ok));
        let first = result.items[0].track.as_ref().expect("the first row");
        assert_eq!(first.id, "demoTrack03");
        assert_eq!(
            first.title, "Example Session Three",
            "Spotify's title, not the video's"
        );
        assert_eq!(first.artist, "Demo Artist");
        assert_eq!(first.source, YoutubeSourceKind::Spotify);
        assert_eq!(first.format, "mp3");
        assert_eq!(first.size_bytes, 4096);
        assert_eq!(
            first.playlist_title.as_deref(),
            Some(demo::DEMO_PLAYLIST_TITLE)
        );
        let second = result.items[1].track.as_ref().expect("the second row");
        assert_eq!(second.artist, "Demo Artist, Guest Artist");
        assert_eq!(second.duration_seconds, Some(232));
        assert_eq!(
            events
                .iter()
                .filter(|event| event.stage == YoutubeDownloadStage::Done)
                .count(),
            2
        );
        // The runner's metadata override means the download run never asked for `-J`.
        let recorded = std::fs::read_to_string(cache.join(".yt-dlp-stub-args")).expect("args");
        let recorded: Vec<&str> = recorded.lines().collect();
        assert!(recorded.contains(&"-x"));
        assert!(!recorded.contains(&"-J"));
        assert!(spotify.prepare_library_track("demoTrack03").is_ok());
    }

    #[test]
    fn the_service_uses_the_shared_library_directory() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let spotify = service(root.path(), true);
        assert_eq!(
            spotify.library.root(),
            root.path().join("music-library").as_path()
        );
        assert_eq!(
            spotify.cache_root,
            root.path().join(SPOTIFY_CACHE_DIRECTORY)
        );
    }
}
