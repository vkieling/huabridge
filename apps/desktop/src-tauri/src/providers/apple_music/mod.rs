//! The desktop **Apple Music** music source.
//!
//! Music → Apple Music accepts one public `music.apple.com` playlist or album link, reads the track
//! list from the page's schema.org document (falling back to the web player's serialized data), and
//! finds each track on YouTube with the user's own `yt-dlp` (`ytsearch5:`). The audio is never
//! fetched from Apple: the existing YouTube runner downloads the chosen video as MP3 128 kbps, and
//! the ordinary Transfers upload sends it to the watch.
//!
//! Apple Music subscription downloads are DRM-protected and out of scope. This module does not use
//! Apple's private web-player API token, does not sign in, and does not bypass DRM.
//!
//! Invariants every change keeps:
//!
//! - **No bundling, no auto-install.** A missing `yt-dlp` or `ffmpeg` is reported with an install
//!   hint; nothing is downloaded to fix it.
//! - **No shell.** `yt-dlp` is started with an argument vector and `--ignore-config --no-exec
//!   --no-plugin-dirs`.
//! - **An allow-listed link becomes a canonical page URL.** The pasted string never reaches a
//!   process; the page request is rebuilt from the validated storefront, kind, slug and id.
//! - **The network needs the notice.** Every read and download refuses before the stored one-time
//!   notice (`~/.config/huabridge/providers/apple-music.json`, mode 0600).
//! - **One watch path.** A downloaded row is uploaded through the same library preparation and
//!   `perform_music_upload` as every other source. This module never opens Bluetooth.
//! - **Nothing personal reaches the trace.** Counts, durations and statuses only — no title,
//!   artist, URL or path.

pub mod demo;
pub mod matcher;
pub mod parser;
pub mod types;
pub mod url;

pub use types::{
    AppleMusicCollectionContext, AppleMusicConfidence, AppleMusicDownloadItem,
    AppleMusicDownloadRequest, AppleMusicDownloadResult, AppleMusicDownloadTrack,
    AppleMusicLinkKind, AppleMusicMatch, AppleMusicResolveProgress, AppleMusicResolveResult,
    AppleMusicResolveStage, AppleMusicTrack,
};

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tokio::task::JoinSet;

use super::store::{PROVIDERS_DIRECTORY_ENV, ProviderStore};
use super::youtube::library::{self, LibraryPaths};
use super::youtube::runner::{self as youtube_runner, DownloadContext, TrackMetadata};
use super::youtube::types::{YoutubeDownloadProgress, YoutubeDownloadStage, YoutubeSourceKind};
use super::youtube::{LibraryTrack, YoutubeDownloads};
use crate::error::CommandError;

use demo::DEMO_PLAYLIST_TITLE;
use parser::{ParsedCollection, ParsedTrack};

/// Directory under the app's data directory that holds the search working directories.
pub const APPLE_MUSIC_CACHE_DIRECTORY: &str = "apple-music-cache";
/// The notice file's name; it holds only `{"consent":true}`.
pub const APPLE_MUSIC_FILE: &str = "apple-music.json";
/// The most rows one resolve or download accepts.
pub const MAX_COLLECTION_ITEMS: usize = 500;
/// How many `ytsearch5:` runs happen at once.
const MATCH_CONCURRENCY: usize = 4;
/// A whole match phase stops after this long; tracks without an answer stay unmatched.
const MATCH_BUDGET: Duration = Duration::from_secs(600);
/// A public playlist page is well under this; a larger answer is refused rather than kept.
const PAGE_BYTES_CAP: usize = 16 * 1024 * 1024;
/// The page request timeout.
const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
/// The browser user agent used for a public Apple Music page.
///
/// Apple's public page answers a browser-shaped request with the schema.org and web-player data
/// this reader needs; a bare client string can get a different page or a challenge. The request
/// therefore identifies itself as Safari, the browser this Mac actually runs. The stored notice
/// states that reading the page is still subject to Apple's terms.
const PAGE_USER_AGENT: &str = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1 Safari/605.1.15";

/// An Apple Music-source failure. Messages are safe to show and to store in a queue row.
#[derive(Debug, thiserror::Error)]
pub enum AppleMusicError {
    /// `yt-dlp` or `ffmpeg` is missing; the message carries the install hint.
    #[error("{0}")]
    ToolMissing(String),
    /// A network command ran before the one-time notice was accepted.
    #[error(
        "Apple Music network access is off. Read and accept the Apple Music notice before loading a link."
    )]
    NoticeRequired,
    /// The pasted link is not an allowed public Apple Music playlist or album link.
    #[error("Paste a public Apple Music playlist or album link.")]
    InvalidUrl,
    /// The local library could not be read or written.
    #[error("{0}")]
    Library(String),
    /// A request, a parse or a download failed.
    #[error("{0}")]
    Failed(String),
}

impl From<AppleMusicError> for CommandError {
    fn from(error: AppleMusicError) -> Self {
        Self::Provider(error.to_string())
    }
}

/// The live service behind the four Apple Music commands.
#[derive(Debug, Clone)]
pub struct AppleMusic {
    library: LibraryPaths,
    cache_root: PathBuf,
    store: ProviderStore,
    demo: bool,
}

impl AppleMusic {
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
    /// The status shape is the YouTube source's: this source needs the same `yt-dlp` and `ffmpeg`.
    ///
    /// # Errors
    ///
    /// [`AppleMusicError::Library`] when the notice file cannot be read.
    pub fn status(&self) -> Result<super::youtube::YoutubeToolStatus, AppleMusicError> {
        if self.demo {
            return Ok(demo::tool_status());
        }
        let notice_accepted = self
            .store
            .consent()
            .map_err(|error| AppleMusicError::Library(error.to_string()))?;
        let tools = super::youtube::tools::detect();
        Ok(super::youtube::YoutubeToolStatus {
            yt_dlp: tools.yt_dlp,
            ffmpeg: tools.ffmpeg,
            notice_accepted,
        })
    }

    /// Records the one-time notice and returns the new status.
    ///
    /// # Errors
    ///
    /// [`AppleMusicError::Library`] when the notice file cannot be written.
    pub fn accept_notice(&self) -> Result<super::youtube::YoutubeToolStatus, AppleMusicError> {
        if self.demo {
            return Ok(demo::tool_status());
        }
        self.store
            .set_consent(true)
            .map_err(|error| AppleMusicError::Library(error.to_string()))?;
        self.status()
    }

    /// Validates and resolves one public Apple Music link into matched tracks.
    ///
    /// `on_progress` receives phases and counts while the page is read and the tracks are matched;
    /// it never receives a title, artist, URL or path.
    ///
    /// # Errors
    ///
    /// [`AppleMusicError::InvalidUrl`] for a refused link, [`AppleMusicError::NoticeRequired`]
    /// before the notice, [`AppleMusicError::ToolMissing`] when a tool is missing, and
    /// [`AppleMusicError::Failed`] for a request, parse or no-tracks failure.
    pub async fn resolve(
        &self,
        input: &str,
        on_progress: &mut (dyn FnMut(AppleMusicResolveProgress) + Send),
    ) -> Result<AppleMusicResolveResult, AppleMusicError> {
        let reference = url::parse_apple_music_url(input)?;
        if self.demo {
            let mut result = demo::resolve();
            self.annotate_in_library(&mut result);
            return Ok(result);
        }
        self.require_notice()?;
        let tools = super::youtube::tools::detect();
        require_tools(&tools)?;
        on_progress(progress(AppleMusicResolveStage::Starting, None, None));
        let started = Instant::now();
        let html = fetch_page(&reference).await?;
        on_progress(progress(AppleMusicResolveStage::ReadingList, None, None));
        let parsed = parser::parse_page(&html)?;
        let mut result = self
            .resolve_parsed(&reference, parsed, &tools, on_progress)
            .await?;
        self.annotate_in_library(&mut result);
        trace_resolve(&result, started);
        Ok(result)
    }

    async fn resolve_parsed(
        &self,
        reference: &url::AppleMusicRef,
        mut parsed: ParsedCollection,
        tools: &super::youtube::tools::YoutubeTools,
        on_progress: &mut (dyn FnMut(AppleMusicResolveProgress) + Send),
    ) -> Result<AppleMusicResolveResult, AppleMusicError> {
        // A page can list more rows than one import accepts. Like the YouTube and Spotify readers,
        // keep the first `MAX_COLLECTION_ITEMS` and let the existing truncation notice say so rather
        // than refusing a list the user can still import in part.
        let capped = parsed.tracks.len() > MAX_COLLECTION_ITEMS;
        if capped {
            parsed.tracks.truncate(MAX_COLLECTION_ITEMS);
        }
        let total = u32::try_from(parsed.tracks.len()).unwrap_or(u32::MAX);
        on_progress(progress(
            AppleMusicResolveStage::Matching,
            Some(0),
            Some(total),
        ));

        let mut results = match_tracks(tools, &self.cache_root, &parsed.tracks, on_progress).await;
        on_progress(progress(
            AppleMusicResolveStage::Done,
            Some(total),
            Some(total),
        ));

        let mut used_ids = HashSet::new();
        let mut items = Vec::with_capacity(parsed.tracks.len());
        let mut unmatched_count = 0_u32;
        for (index, track) in parsed.tracks.iter().enumerate() {
            let matched = results
                .remove(&index)
                .flatten()
                .map(|(candidate, confidence)| AppleMusicMatch {
                    video_id: candidate.video_id,
                    title: candidate.title,
                    channel: candidate.channel,
                    duration_seconds: candidate.duration_seconds,
                    confidence,
                });
            if matched.is_none() {
                unmatched_count = unmatched_count.saturating_add(1);
            }
            let duration_mismatch = matched.as_ref().is_some_and(|matched| {
                durations_mismatch(track.duration_seconds, matched.duration_seconds)
            });
            items.push(AppleMusicTrack {
                apple_music_id: row_id(track, index, &mut used_ids),
                title: track.title.clone(),
                artist: track.artist.clone(),
                duration_seconds: track.duration_seconds,
                matched,
                duration_mismatch,
                in_library: false,
            });
        }

        let reported_total = parsed.reported_total;
        let truncated = capped
            || reported_total
                .is_some_and(|reported| reported > u32::try_from(items.len()).unwrap_or(u32::MAX));
        Ok(AppleMusicResolveResult {
            kind: reference.kind,
            apple_music_id: reference.id.clone(),
            title: parsed.title,
            items,
            unmatched_count,
            truncated,
            reported_total,
        })
    }

    /// Marks the rows whose matched YouTube video is already in the local library.
    fn annotate_in_library(&self, result: &mut AppleMusicResolveResult) {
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
    /// `youtube_download`; `youtube_cancel_download` is therefore the cancel command for this source
    /// too.
    ///
    /// # Errors
    ///
    /// [`AppleMusicError::NoticeRequired`], [`AppleMusicError::ToolMissing`] before anything starts,
    /// the download's own failures, and [`AppleMusicError::Library`] when the manifest cannot be
    /// written.
    pub async fn download(
        &self,
        request: &AppleMusicDownloadRequest,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<AppleMusicDownloadResult, AppleMusicError> {
        validate_request(request)?;
        if self.demo {
            return self.demo_download(request, downloads, on_progress);
        }
        self.require_notice()?;
        let tools = super::youtube::tools::detect();
        require_tools(&tools)?;
        self.download_with_tools(request, &tools, downloads, on_progress)
            .await
    }

    async fn download_with_tools(
        &self,
        request: &AppleMusicDownloadRequest,
        tools: &super::youtube::tools::YoutubeTools,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<AppleMusicDownloadResult, AppleMusicError> {
        let youtube = tools;
        let context = DownloadContext {
            source: YoutubeSourceKind::Youtube,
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
                youtube,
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
                Ok(track) => items.push(AppleMusicDownloadItem {
                    apple_music_id: item.apple_music_id.clone(),
                    video_id: item.video_id.clone(),
                    ok: true,
                    track: Some(track),
                    error: None,
                }),
                Err(error) => items.push(AppleMusicDownloadItem {
                    apple_music_id: item.apple_music_id.clone(),
                    video_id: item.video_id.clone(),
                    ok: false,
                    track: None,
                    error: Some(error.to_string()),
                }),
            }
        }
        let cancelled = cancelled || downloads.is_cancelled();
        trace_download(&items, started);
        Ok(AppleMusicDownloadResult { items, cancelled })
    }

    /// The demo batch: no process, one generated WAV per row, the same progress stages.
    fn demo_download(
        &self,
        request: &AppleMusicDownloadRequest,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<AppleMusicDownloadResult, AppleMusicError> {
        let playlist_title = request
            .collection
            .as_ref()
            .and_then(|collection| collection.title.as_deref())
            .unwrap_or(DEMO_PLAYLIST_TITLE);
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
                    items.push(AppleMusicDownloadItem {
                        apple_music_id: item.apple_music_id.clone(),
                        video_id: item.video_id.clone(),
                        ok: false,
                        track: None,
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            };
            let track = match library::manifest::add_track(&self.library, &file, track) {
                Ok(summary) => match summary
                    .tracks
                    .into_iter()
                    .find(|row| row.id == item.video_id)
                {
                    Some(track) => track,
                    None => {
                        items.push(AppleMusicDownloadItem {
                            apple_music_id: item.apple_music_id.clone(),
                            video_id: item.video_id.clone(),
                            ok: false,
                            track: None,
                            error: Some(
                                "The demo track was not recorded in the library.".to_owned(),
                            ),
                        });
                        continue;
                    }
                },
                Err(error) => {
                    let _ = std::fs::remove_file(&file);
                    items.push(AppleMusicDownloadItem {
                        apple_music_id: item.apple_music_id.clone(),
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
            items.push(AppleMusicDownloadItem {
                apple_music_id: item.apple_music_id.clone(),
                video_id: item.video_id.clone(),
                ok: true,
                track: Some(track),
                error: None,
            });
        }
        let _ = std::fs::remove_dir(&self.cache_root);
        Ok(AppleMusicDownloadResult { items, cancelled })
    }

    /// Refuses a network command before the stored notice.
    fn require_notice(&self) -> Result<(), AppleMusicError> {
        if self.demo {
            return Ok(());
        }
        if self
            .store
            .consent()
            .map_err(|error| AppleMusicError::Library(error.to_string()))?
        {
            Ok(())
        } else {
            Err(AppleMusicError::NoticeRequired)
        }
    }
}

/// The provider store for the Apple Music notice.
///
/// `providers/store.rs` owns the default directory rule; this module only names its file so the
/// source stays self-contained.
#[must_use]
pub fn notice_store() -> ProviderStore {
    let directory = huabridge_config::env::var(
        PROVIDERS_DIRECTORY_ENV,
        super::store::PROVIDERS_DIRECTORY_ENV_LEGACY,
    )
    .map(PathBuf::from)
    .or_else(|| {
        std::env::var_os("HOME")
            .filter(|value| !value.is_empty())
            .map(|home| {
                huabridge_config::adopt_config_directory(Path::new(&home)).join("providers")
            })
    });
    match directory {
        Some(directory) => ProviderStore::new(directory.join(APPLE_MUSIC_FILE)),
        None => ProviderStore::unavailable(),
    }
}

fn require_tools(tools: &super::youtube::tools::YoutubeTools) -> Result<(), AppleMusicError> {
    for tool in [&tools.yt_dlp, &tools.ffmpeg] {
        if !tool.found {
            return Err(AppleMusicError::ToolMissing(
                tool.problem.clone().unwrap_or_else(|| {
                    "A required tool was not found. Install it with Homebrew, then check again."
                        .to_owned()
                }),
            ));
        }
    }
    Ok(())
}

async fn fetch_page(reference: &url::AppleMusicRef) -> Result<String, AppleMusicError> {
    let client = reqwest::Client::builder()
        .user_agent(PAGE_USER_AGENT)
        .timeout(PAGE_TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let mut response = client
        .get(url::canonical_url(reference))
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .await
        .map_err(|_| {
            AppleMusicError::Failed(
                "Apple Music could not be reached; check this Mac's network connection.".to_owned(),
            )
        })?;
    let status = response.status();
    if !status.is_success() {
        let message = match status.as_u16() {
            404 => "Apple Music did not find that playlist or album.".to_owned(),
            401 | 403 => "Apple Music refused that page.".to_owned(),
            other => format!("Apple Music answered HTTP {other}."),
        };
        trace_page(status.as_u16(), 0);
        return Err(AppleMusicError::Failed(message));
    }
    if let Some(length) = response.content_length()
        && length > PAGE_BYTES_CAP as u64
    {
        trace_page(status.as_u16(), 0);
        return Err(page_too_large());
    }
    // Stream with a cap instead of `bytes()`: a page (or a hostile response) cannot make the app
    // allocate past `PAGE_BYTES_CAP` before the check.
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| AppleMusicError::Failed("Apple Music's page could not be read.".to_owned()))?
    {
        push_page_chunk(&mut bytes, &chunk)?;
    }
    trace_page(status.as_u16(), bytes.len());
    String::from_utf8(bytes)
        .map_err(|_| AppleMusicError::Failed("Apple Music's page could not be read.".to_owned()))
}

/// Appends one body chunk, refusing the page as soon as it would exceed [`PAGE_BYTES_CAP`].
fn push_page_chunk(body: &mut Vec<u8>, chunk: &[u8]) -> Result<(), AppleMusicError> {
    if body.len().saturating_add(chunk.len()) > PAGE_BYTES_CAP {
        return Err(page_too_large());
    }
    body.extend_from_slice(chunk);
    Ok(())
}

fn page_too_large() -> AppleMusicError {
    AppleMusicError::Failed("Apple Music returned a larger page than this app accepts.".to_owned())
}

fn progress(
    stage: AppleMusicResolveStage,
    completed: Option<u32>,
    total: Option<u32>,
) -> AppleMusicResolveProgress {
    AppleMusicResolveProgress {
        stage,
        completed,
        total,
    }
}

/// Runs the searches four at a time and returns the chosen candidate per track index.
async fn match_tracks(
    tools: &super::youtube::tools::YoutubeTools,
    cache_root: &std::path::Path,
    tracks: &[ParsedTrack],
    on_progress: &mut (dyn FnMut(AppleMusicResolveProgress) + Send),
) -> std::collections::HashMap<usize, Option<(matcher::Candidate, AppleMusicConfidence)>> {
    let tools = tools.clone();
    let total = u32::try_from(tracks.len()).unwrap_or(u32::MAX);
    let mut completed = 0_u32;
    let mut results = std::collections::HashMap::new();
    if tracks.is_empty() {
        return results;
    }
    let deadline = Instant::now() + MATCH_BUDGET;
    let mut pending = tracks.iter().cloned().enumerate();
    let mut set: JoinSet<(usize, Option<(matcher::Candidate, AppleMusicConfidence)>)> =
        JoinSet::new();
    for _ in 0..MATCH_CONCURRENCY {
        let Some((index, track)) = pending.next() else {
            break;
        };
        spawn_search(&mut set, &tools, cache_root, index, track);
    }
    while !set.is_empty() {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            set.abort_all();
            break;
        }
        match tokio::time::timeout(remaining, set.join_next()).await {
            Ok(Some(Ok((index, best)))) => {
                results.insert(index, best);
                completed = completed.saturating_add(1);
                on_progress(progress(
                    AppleMusicResolveStage::Matching,
                    Some(completed),
                    Some(total),
                ));
                if let Some((next_index, track)) = pending.next() {
                    spawn_search(&mut set, &tools, cache_root, next_index, track);
                }
            }
            Ok(Some(Err(_))) | Ok(None) => {
                if let Some((next_index, track)) = pending.next() {
                    spawn_search(&mut set, &tools, cache_root, next_index, track);
                }
            }
            Err(_) => {
                set.abort_all();
                break;
            }
        }
    }
    results
}

fn spawn_search(
    set: &mut JoinSet<(usize, Option<(matcher::Candidate, AppleMusicConfidence)>)>,
    tools: &super::youtube::tools::YoutubeTools,
    cache_root: &std::path::Path,
    index: usize,
    track: ParsedTrack,
) {
    let tools = tools.clone();
    let directory = matcher::cache_directory(cache_root, index);
    set.spawn(async move {
        let best = matcher::search(&tools, &directory, &track)
            .await
            .ok()
            .and_then(|candidates| matcher::pick_best(&track, &candidates));
        let _ = tokio::fs::remove_dir_all(&directory).await;
        (index, best)
    });
}

fn row_id(track: &ParsedTrack, index: usize, used: &mut HashSet<String>) -> String {
    let base = track
        .catalog_id
        .clone()
        .unwrap_or_else(|| format!("am-{}", index + 1));
    let mut candidate = base.clone();
    let mut suffix = 2;
    while !used.insert(candidate.clone()) {
        candidate = format!("{base}-{suffix}");
        suffix += 1;
    }
    candidate
}

/// A difference larger than ten seconds between the Apple Music and YouTube durations.
fn durations_mismatch(apple: Option<u32>, youtube: Option<u32>) -> bool {
    matches!((apple, youtube), (Some(apple), Some(youtube)) if apple > 0 && youtube > 0 && apple.abs_diff(youtube) > 10)
}

fn validate_request(request: &AppleMusicDownloadRequest) -> Result<(), AppleMusicError> {
    if request.items.is_empty() {
        return Err(AppleMusicError::Failed(
            "Nothing was selected to download.".to_owned(),
        ));
    }
    if request.items.len() > MAX_COLLECTION_ITEMS {
        return Err(AppleMusicError::Failed(
            "The selection is larger than one Apple Music import allows.".to_owned(),
        ));
    }
    let mut video_ids = HashSet::new();
    for item in &request.items {
        if item.apple_music_id.is_empty()
            || item.apple_music_id.len() > 64
            || !item.apple_music_id.chars().all(|character| {
                character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
            })
        {
            return Err(AppleMusicError::Failed(
                "A selected Apple Music row id is not valid.".to_owned(),
            ));
        }
        super::youtube::url::validate_video_id(&item.video_id).map_err(|_| {
            AppleMusicError::Failed("A selected YouTube match is not valid.".to_owned())
        })?;
        if !video_ids.insert(item.video_id.as_str()) {
            return Err(AppleMusicError::Failed(
                "The selection contains the same YouTube match twice.".to_owned(),
            ));
        }
    }
    Ok(())
}

fn cancelled_item(item: &AppleMusicDownloadTrack) -> AppleMusicDownloadItem {
    AppleMusicDownloadItem {
        apple_music_id: item.apple_music_id.clone(),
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

fn trace_page(status: u16, bytes: usize) {
    if huabridge_proto::trace::enabled() {
        tracing::debug!(
            target: "huabridge_desktop_lib::providers",
            status,
            bytes,
            "music apple music page"
        );
    }
}

fn trace_resolve(result: &AppleMusicResolveResult, started: Instant) {
    if !huabridge_proto::trace::enabled() {
        return;
    }
    let low = result
        .items
        .iter()
        .filter(|item| {
            item.matched
                .as_ref()
                .is_some_and(|matched| matched.confidence == AppleMusicConfidence::Low)
        })
        .count();
    tracing::debug!(
        target: "huabridge_desktop_lib::providers",
        tracks = result.items.len(),
        matched = result.items.len() - result.unmatched_count as usize,
        low,
        truncated = result.truncated,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "music apple music resolve"
    );
}

fn trace_download(items: &[AppleMusicDownloadItem], started: Instant) {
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
        "music apple music download"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::youtube::ToolInfo;

    fn store(root: &std::path::Path) -> ProviderStore {
        ProviderStore::new(root.join(APPLE_MUSIC_FILE))
    }

    fn service(root: &std::path::Path, demo: bool) -> AppleMusic {
        AppleMusic::new(
            root.join("music-library"),
            root.join(APPLE_MUSIC_CACHE_DIRECTORY),
            store(root),
            demo,
        )
    }

    fn stub_tools() -> super::super::youtube::tools::YoutubeTools {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let stub = root.join("tests/fixtures/yt-dlp-stub.sh");
        let tool = |path: &std::path::Path| ToolInfo {
            found: true,
            path: Some(path.display().to_string()),
            version: Some("2026.11.23".to_owned()),
            problem: None,
        };
        super::super::youtube::tools::YoutubeTools {
            yt_dlp: tool(&stub),
            ffmpeg: tool(&stub),
        }
    }

    fn reference() -> url::AppleMusicRef {
        url::AppleMusicRef {
            kind: AppleMusicLinkKind::Playlist,
            storefront: "us".to_owned(),
            slug: "example-apple-playlist".to_owned(),
            id: "pl.demoAppleMusic0000000000000001".to_owned(),
            song_id: None,
        }
    }

    fn request() -> AppleMusicDownloadRequest {
        AppleMusicDownloadRequest {
            items: vec![
                AppleMusicDownloadTrack {
                    apple_music_id: "111".to_owned(),
                    video_id: "demoTrack03".to_owned(),
                    title: "Example Session Three".to_owned(),
                    artist: "Demo Artist".to_owned(),
                    duration_seconds: Some(245),
                },
                AppleMusicDownloadTrack {
                    apple_music_id: "222".to_owned(),
                    video_id: "demoTrack04".to_owned(),
                    title: "Example Session Three (Live)".to_owned(),
                    artist: "Demo Artist".to_owned(),
                    duration_seconds: Some(232),
                },
            ],
            collection: Some(AppleMusicCollectionContext {
                kind: AppleMusicLinkKind::Playlist,
                apple_music_id: "pl.demoAppleMusic0000000000000001".to_owned(),
                title: Some(DEMO_PLAYLIST_TITLE.to_owned()),
            }),
        }
    }

    #[test]
    fn every_error_has_a_sentence_the_panel_can_show() {
        assert!(
            CommandError::from(AppleMusicError::NoticeRequired)
                .to_string()
                .contains("Apple Music network access is off")
        );
        assert!(
            CommandError::from(AppleMusicError::InvalidUrl)
                .to_string()
                .contains("public Apple Music playlist or album")
        );
        assert_eq!(
            CommandError::from(AppleMusicError::Failed("The page was empty.".to_owned()))
                .to_string(),
            "The page was empty."
        );
    }

    #[test]
    fn the_notice_store_never_falls_back_to_a_relative_path() {
        let store = super::notice_store();
        assert!(
            store.path().is_none_or(std::path::Path::is_absolute),
            "a missing home must leave the store unavailable, not create a file in the cwd: {:?}",
            store.path()
        );
    }

    #[test]
    fn the_page_body_stops_at_the_cap_before_it_grows_past_it() {
        let mut body = Vec::new();
        push_page_chunk(&mut body, &vec![b'a'; PAGE_BYTES_CAP]).expect("exactly the cap");
        assert_eq!(body.len(), PAGE_BYTES_CAP);

        let error = push_page_chunk(&mut body, b"x").expect_err("one byte over the cap");
        assert!(error.to_string().contains("larger page"), "{error}");
        assert_eq!(body.len(), PAGE_BYTES_CAP, "the refused byte is not kept");
    }

    #[test]
    fn the_demo_answers_cover_high_low_and_no_match() {
        let status = demo::tool_status();
        assert!(status.yt_dlp.found && status.ffmpeg.found && status.notice_accepted);
        let resolved = demo::resolve();
        assert_eq!(resolved.items.len(), 3);
        assert_eq!(resolved.unmatched_count, 1);
        assert_eq!(
            resolved.items[0]
                .matched
                .as_ref()
                .map(|matched| matched.confidence),
            Some(AppleMusicConfidence::High)
        );
        assert_eq!(
            resolved.items[1]
                .matched
                .as_ref()
                .map(|matched| matched.confidence),
            Some(AppleMusicConfidence::Low)
        );
        assert!(resolved.items[1].duration_mismatch);
        assert!(!resolved.truncated);
    }

    #[tokio::test]
    async fn demo_resolve_accepts_the_demo_url_and_never_requests() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let apple = service(root.path(), true);
        let result = apple
            .resolve(demo::DEMO_PLAYLIST_URL, &mut |_| {})
            .await
            .expect("the demo resolve");
        assert_eq!(result.title.as_deref(), Some(DEMO_PLAYLIST_TITLE));
        assert_eq!(result.items.len(), 3);
    }

    #[tokio::test]
    async fn the_stub_search_matches_high_low_and_no_match() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let apple = service(root.path(), false);
        let cache = root.path().join(APPLE_MUSIC_CACHE_DIRECTORY);
        std::fs::create_dir_all(&cache).expect("cache");
        std::fs::write(cache.join(".yt-dlp-stub-record"), b"").expect("marker");
        let parsed = parser::ParsedCollection {
            title: Some("Example Apple Playlist".to_owned()),
            reported_total: Some(3),
            tracks: vec![
                ParsedTrack {
                    catalog_id: Some("111".to_owned()),
                    title: "Example Session One".to_owned(),
                    artist: "Demo Artist".to_owned(),
                    duration_seconds: Some(214),
                },
                ParsedTrack {
                    catalog_id: Some("222".to_owned()),
                    title: "Example Session Three".to_owned(),
                    artist: "Demo Artist".to_owned(),
                    duration_seconds: Some(245),
                },
                ParsedTrack {
                    catalog_id: Some("333".to_owned()),
                    title: "Example Session Nine".to_owned(),
                    artist: "Demo Artist".to_owned(),
                    duration_seconds: Some(201),
                },
            ],
        };
        let mut events = Vec::new();
        let result = apple
            .resolve_parsed(&reference(), parsed, &stub_tools(), &mut |event| {
                events.push(event)
            })
            .await
            .expect("the stub resolve");
        assert_eq!(result.items.len(), 3);
        assert_eq!(result.unmatched_count, 1);
        assert_eq!(
            result.items[0]
                .matched
                .as_ref()
                .map(|matched| matched.video_id.as_str()),
            Some("demoTopic01")
        );
        assert_eq!(
            result.items[0]
                .matched
                .as_ref()
                .map(|matched| matched.confidence),
            Some(AppleMusicConfidence::High)
        );
        assert_eq!(
            result.items[1]
                .matched
                .as_ref()
                .map(|matched| matched.confidence),
            Some(AppleMusicConfidence::Low)
        );
        assert!(result.items[1].duration_mismatch);
        assert!(result.items[2].matched.is_none());
        assert!(
            events
                .iter()
                .any(|event| event.stage == AppleMusicResolveStage::Matching)
        );
        assert_eq!(
            events.last().map(|event| event.stage),
            Some(AppleMusicResolveStage::Done)
        );
    }

    #[tokio::test]
    async fn the_stub_download_uses_apple_metadata_and_the_existing_runner() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let apple = service(root.path(), false);
        let cache = root.path().join(APPLE_MUSIC_CACHE_DIRECTORY);
        std::fs::create_dir_all(&cache).expect("cache");
        std::fs::write(cache.join(".yt-dlp-stub-record"), b"").expect("marker");
        let downloads = YoutubeDownloads::new();
        let mut events = Vec::new();
        let result = apple
            .download_with_tools(&request(), &stub_tools(), &downloads, &mut |event| {
                events.push(event)
            })
            .await
            .expect("the stub download");
        assert!(result.items.iter().all(|item| item.ok));
        let first = result.items[0].track.as_ref().expect("the first row");
        assert_eq!(first.title, "Example Session Three");
        assert_eq!(first.artist, "Demo Artist");
        assert_eq!(first.source, YoutubeSourceKind::Youtube);
        assert_eq!(first.format, "mp3");
        assert_eq!(first.playlist_title.as_deref(), Some(DEMO_PLAYLIST_TITLE));
        let recorded = std::fs::read_to_string(cache.join(".yt-dlp-stub-args")).expect("args");
        let recorded: Vec<&str> = recorded.lines().collect();
        assert!(recorded.contains(&"-x"));
        assert!(!recorded.contains(&"-J"));
    }

    #[tokio::test]
    async fn a_demo_download_writes_the_shared_wav() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let apple = service(root.path(), true);
        let downloads = YoutubeDownloads::new();
        let mut selected = request();
        selected.items.truncate(1);
        let result = apple
            .download(&selected, &downloads, &mut |_| {})
            .await
            .expect("the demo download");
        assert!(result.items[0].ok);
        let track = result.items[0].track.as_ref().expect("the row");
        assert_eq!(track.title, "Example Session Three");
        assert_eq!(track.format, "wav");
    }

    #[tokio::test]
    async fn a_duplicate_youtube_match_is_refused_before_any_download() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let apple = service(root.path(), true);
        let downloads = YoutubeDownloads::new();
        let mut duplicate = request();
        duplicate.items[1].video_id = duplicate.items[0].video_id.clone();
        let error = apple
            .download(&duplicate, &downloads, &mut |_| {})
            .await
            .expect_err("duplicate ids");
        assert!(error.to_string().contains("same YouTube match twice"));
    }

    #[tokio::test]
    async fn a_reported_total_above_the_parsed_rows_marks_the_list_truncated() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let apple = service(root.path(), true);
        let parsed = parser::ParsedCollection {
            title: Some("Example".to_owned()),
            reported_total: Some(300),
            tracks: vec![ParsedTrack {
                catalog_id: None,
                title: "Example Session One".to_owned(),
                artist: "Demo Artist".to_owned(),
                duration_seconds: Some(214),
            }],
        };
        let reference = reference();
        let result = apple
            .resolve_parsed(&reference, parsed, &stub_tools(), &mut |_| {})
            .await
            .expect("the parsed resolve");
        assert!(result.truncated);
        assert_eq!(result.reported_total, Some(300));
        assert_eq!(result.items[0].apple_music_id, "am-1");
    }

    #[tokio::test]
    async fn a_list_above_the_cap_is_truncated_instead_of_refused() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let apple = service(root.path(), true);
        let tracks = (0..=MAX_COLLECTION_ITEMS)
            .map(|_| ParsedTrack {
                catalog_id: None,
                title: "Example Session One".to_owned(),
                artist: "Demo Artist".to_owned(),
                duration_seconds: Some(214),
            })
            .collect();
        let parsed = parser::ParsedCollection {
            title: Some("Example".to_owned()),
            reported_total: None,
            tracks,
        };
        let result = apple
            .resolve_parsed(&reference(), parsed, &stub_tools(), &mut |_| {})
            .await
            .expect("a list above the cap still resolves");
        assert_eq!(result.items.len(), MAX_COLLECTION_ITEMS);
        assert!(result.truncated, "the truncation notice must show");
        assert_eq!(result.reported_total, None);
    }
}
