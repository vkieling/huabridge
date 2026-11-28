//! The desktop **YouTube** music source.
//!
//! Music → YouTube & Music takes one public playlist, mix or video link, reads it with the user's
//! own Homebrew-installed `yt-dlp`, downloads the checked items as MP3 128 kbps with `ffmpeg`,
//! keeps them in an app-local library, and hands a chosen track to the existing app-wide transfer
//! queue.
//! It is desktop-only: the CLI has no YouTube command.
//!
//! The full design is `docs/desktop-youtube-source.md`. The invariants every lane keeps:
//!
//! - **No bundling, no auto-install.** A missing tool is reported in the panel with the Homebrew
//!   command; nothing is downloaded from the network to fix it.
//! - **No shell.** `yt-dlp` is started with an argument vector, a fixed working directory and
//!   `--ignore-config --no-exec --no-plugin-dirs`.
//! - **An allow-listed link becomes an id.** The pasted URL is validated by [`url`] and never
//!   passed to a process; the process receives a URL rebuilt from the id.
//! - **The network needs the notice.** Every playlist read and download refuses before the stored
//!   one-time notice (`~/.config/huabridge/providers/youtube.json`, mode 0600).
//! - **One watch path.** A library track is uploaded through `perform_music_upload` in `lib.rs`
//!   under the same operation lease and confirmation as Files. This module never opens Bluetooth.
//! - **The watch is not re-read.** `onWatch` comes from the cached music snapshot and the recorded
//!   watch file name; the upload result updates the row.
//! - **Nothing personal reaches the trace.** Tags, counts, byte totals and durations only — no URL,
//!   title, video id or path.
//!
//! # Lane ownership
//!
//! | Lane | Files | Work |
//! |---|---|---|
//! | Y0 (this phase) | `youtube/mod.rs`, `types.rs`, `library/mod.rs`, commands in `lib.rs`, UI types/mock/registry, this doc | contract and stubs |
//! | Y1 | `tools.rs`, `url.rs`, `runner.rs`, `demo.rs`; `status`/`accept_notice`/`resolve_playlist`/`download` in `mod.rs` | discovery, validation, playlist JSON, download + progress; the `YoutubeDownloads` slot and cancel flag in `mod.rs` are final |
//! | Y2 | `library/manifest.rs`, `library/upload.rs`; `library`/`delete`/`prepare_upload`/`mark_uploaded` in `mod.rs` | manifest, files, dedup, on-watch matching, upload preparation |
//! | Y3 | `screens/music/YoutubeSource.tsx` and its tests; `screens/music/sources.tsx` panel body | the panel: notice, tools, URL, playlist, selection, library, queue |
//!
//! `mod.rs` is shared by Y1 and Y2 method by method; the method table above is the boundary. The
//! command signatures and the DTOs in [`types`] are final.

pub mod demo;
pub mod library;
pub mod runner;
pub mod tools;
pub mod types;
pub mod url;

pub use types::{
    LibrarySummary, LibraryTrack, ToolInfo, YoutubeDownloadItem, YoutubeDownloadProgress,
    YoutubeDownloadRequest, YoutubeDownloadResult, YoutubeDownloadStage, YoutubePlaylist,
    YoutubePlaylistContext, YoutubePlaylistItem, YoutubeSourceKind, YoutubeToolStatus,
};

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::dto::{MusicLibrary, MusicUploadResult};
use crate::error::CommandError;

use crate::providers::store::ProviderStore;

use library::LibraryPaths;
use tools::YoutubeTools;

/// Directory under the app's data directory that holds the downloaded MP3s and the manifest.
pub const LIBRARY_DIRECTORY: &str = "music-library";
/// The directory under [`LIBRARY_DIRECTORY`] that holds the MP3 files.
pub const LIBRARY_FILES_DIRECTORY: &str = "files";
/// The manifest's file name.
pub const MANIFEST_FILE: &str = "manifest.json";
/// Working directory for every `yt-dlp` run, under the app's data directory.
pub const DOWNLOAD_CACHE_DIRECTORY: &str = "youtube-cache";
/// The message the stubs return until the owning lane lands.
pub const NOT_IMPLEMENTED: &str = "The YouTube source is not implemented in this build yet.";

/// A YouTube-source failure. Messages are safe to show and to store in a queue row.
#[derive(Debug, thiserror::Error)]
pub enum YoutubeError {
    /// The feature is not implemented in this build yet.
    #[error("The YouTube source is not implemented in this build yet.")]
    NotImplemented,
    /// `yt-dlp` or `ffmpeg` is missing; the message carries the install hint.
    #[error("{0}")]
    ToolMissing(String),
    /// A network command ran before the one-time notice was accepted.
    #[error(
        "YouTube network access is off. Read and accept the YouTube notice before loading a YouTube link."
    )]
    NoticeRequired,
    /// The pasted link is not an allowed public playlist, mix or video link.
    #[error("Paste a public YouTube or YouTube Music playlist, mix or video link.")]
    InvalidUrl,
    /// The local library or notice file could not be read or written.
    #[error("{0}")]
    Library(String),
    /// A process, a parse or a download failed.
    #[error("{0}")]
    Failed(String),
}

impl From<YoutubeError> for CommandError {
    fn from(error: YoutubeError) -> Self {
        match error {
            YoutubeError::NotImplemented => Self::Youtube(NOT_IMPLEMENTED.to_owned()),
            YoutubeError::ToolMissing(message) => Self::YoutubeToolMissing(message),
            YoutubeError::NoticeRequired => Self::YoutubeNoticeRequired,
            YoutubeError::InvalidUrl => Self::YoutubeInvalidUrl,
            YoutubeError::Library(message) | YoutubeError::Failed(message) => {
                Self::Youtube(message)
            }
        }
    }
}

/// The live service behind the eight YouTube commands.
///
/// One instance is built per command from the current app data directory, because the demo
/// workspace has its own directory. It holds no process between commands.
#[derive(Debug, Clone)]
pub struct Youtube {
    library: LibraryPaths,
    cache_root: PathBuf,
    store: ProviderStore,
    demo: bool,
}

impl Youtube {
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
    /// **Owner: Y1.** The demo answer is final; the live answer composes [`tools::detect`] with the
    /// stored notice.
    ///
    /// # Errors
    ///
    /// [`YoutubeError::Library`] when the notice file cannot be read.
    pub fn status(&self) -> Result<YoutubeToolStatus, YoutubeError> {
        if self.demo {
            return Ok(demo::tool_status());
        }
        let notice_accepted = self
            .store
            .consent()
            .map_err(|error| YoutubeError::Library(error.to_string()))?;
        Ok(tools::detect().status(notice_accepted))
    }

    /// Records the one-time notice and returns the new status.
    ///
    /// **Owner: Y1.**
    ///
    /// # Errors
    ///
    /// [`YoutubeError::Library`] when the notice file cannot be written.
    pub fn accept_notice(&self) -> Result<YoutubeToolStatus, YoutubeError> {
        if self.demo {
            return Ok(demo::tool_status());
        }
        self.store
            .set_consent(true)
            .map_err(|error| YoutubeError::Library(error.to_string()))?;
        self.status()
    }

    /// Validates and reads one public playlist, mix or single video. The live path needs the notice
    /// and both tools.
    ///
    /// **Owner: Y1.**
    ///
    /// # Errors
    ///
    /// [`YoutubeError::InvalidUrl`], [`YoutubeError::NoticeRequired`],
    /// [`YoutubeError::ToolMissing`], or [`YoutubeError::Failed`] for a process/parse failure.
    pub async fn resolve_playlist(&self, input: &str) -> Result<YoutubePlaylist, YoutubeError> {
        if self.demo {
            return Ok(demo::playlist());
        }
        let link = url::parse_playlist_url(input)?;
        self.require_notice()?;
        let tools = tools::detect();
        require_tools(&tools)?;
        let mut playlist = match link {
            url::YoutubeLink::Playlist(reference) => {
                runner::resolve_playlist(&tools, &reference, &self.cache_root).await?
            }
            url::YoutubeLink::Video(video) => {
                runner::resolve_video(&tools, &video, &self.cache_root).await?
            }
        };
        self.annotate_in_library(&mut playlist);
        Ok(playlist)
    }

    /// Marks the rows already present in the local library.
    ///
    /// `inLibrary` is display data, so a library that cannot be read leaves every row false
    /// instead of failing a network read. The manifest is the source of truth once a download has
    /// gone through [`library::manifest::add_track`].
    fn annotate_in_library(&self, playlist: &mut YoutubePlaylist) {
        let Ok(summary) = library::manifest::load(&self.library) else {
            return;
        };
        let ids: HashSet<&str> = summary
            .tracks
            .iter()
            .map(|track| track.id.as_str())
            .collect();
        for item in &mut playlist.items {
            item.in_library = ids.contains(item.video_id.as_str());
        }
    }

    /// Downloads the checked videos one at a time, emitting progress for each.
    ///
    /// A failure marks that one item; the loop continues unless the whole batch was cancelled. The
    /// caller holds the [`YoutubeDownloads`] guard for the duration.
    ///
    /// **Owner: Y1.**
    ///
    /// # Errors
    ///
    /// [`YoutubeError::NoticeRequired`], [`YoutubeError::ToolMissing`] before anything starts, and
    /// [`YoutubeError::Library`] when the manifest cannot be written.
    pub async fn download(
        &self,
        request: &YoutubeDownloadRequest,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<YoutubeDownloadResult, YoutubeError> {
        if request.video_ids.is_empty() {
            return Err(YoutubeError::Failed(
                "Nothing was selected to download.".to_owned(),
            ));
        }
        if self.demo {
            return self.demo_download(request, downloads, on_progress);
        }
        self.require_notice()?;
        let tools = tools::detect();
        require_tools(&tools)?;
        let context = runner::DownloadContext {
            source: request
                .playlist
                .as_ref()
                .map_or(YoutubeSourceKind::Youtube, |playlist| playlist.source),
            playlist_title: request
                .playlist
                .as_ref()
                .map(|playlist| playlist.title.clone()),
        };
        let started = Instant::now();
        let mut items = Vec::with_capacity(request.video_ids.len());
        let mut cancelled = false;
        for video_id in &request.video_ids {
            if downloads.is_cancelled() {
                cancelled = true;
                items.push(cancelled_item(video_id));
                continue;
            }
            match runner::download_track(
                &tools,
                video_id,
                &context,
                &self.library,
                &self.cache_root,
                downloads.cancelled_flag(),
                on_progress,
            )
            .await
            {
                Ok(track) => items.push(YoutubeDownloadItem {
                    video_id: video_id.clone(),
                    ok: true,
                    track: Some(track),
                    error: None,
                }),
                Err(error) => items.push(YoutubeDownloadItem {
                    video_id: video_id.clone(),
                    ok: false,
                    track: None,
                    error: Some(error.to_string()),
                }),
            }
        }
        // The flag may have been set during the last item; the batch is still "cancelled" even when
        // no later video was left to skip.
        let cancelled = cancelled || downloads.is_cancelled();
        trace_download(&items, started);
        Ok(YoutubeDownloadResult { items, cancelled })
    }

    /// The demo batch: no process, one generated WAV per id, the same progress stages.
    ///
    /// The fixture library is seeded first, so its two rows and any downloaded demo ids coexist;
    /// both go through [`library::manifest::add_track`], which replaces a same-id row and resets
    /// its on-watch state.
    fn demo_download(
        &self,
        request: &YoutubeDownloadRequest,
        downloads: &YoutubeDownloads,
        on_progress: &mut (dyn FnMut(YoutubeDownloadProgress) + Send),
    ) -> Result<YoutubeDownloadResult, YoutubeError> {
        self.ensure_library()?;
        let mut items = Vec::with_capacity(request.video_ids.len());
        let mut cancelled = false;
        for video_id in &request.video_ids {
            if downloads.is_cancelled() {
                cancelled = true;
                items.push(cancelled_item(video_id));
                continue;
            }
            let (file, track) = match demo::write_download(&self.cache_root, video_id) {
                Ok(download) => download,
                Err(error) => {
                    items.push(YoutubeDownloadItem {
                        video_id: video_id.clone(),
                        ok: false,
                        track: None,
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            };
            let track = match library::manifest::add_track(&self.library, &file, track) {
                Ok(summary) => match summary.tracks.into_iter().find(|row| row.id == *video_id) {
                    Some(track) => track,
                    None => {
                        items.push(YoutubeDownloadItem {
                            video_id: video_id.clone(),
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
                    items.push(YoutubeDownloadItem {
                        video_id: video_id.clone(),
                        ok: false,
                        track: None,
                        error: Some(error.to_string()),
                    });
                    continue;
                }
            };
            for progress in demo_progress(video_id, track.size_bytes) {
                on_progress(progress);
            }
            items.push(YoutubeDownloadItem {
                video_id: video_id.clone(),
                ok: true,
                track: Some(track),
                error: None,
            });
        }
        // `add_track` moves each cache file into the library; the cache directory is only removed
        // when nothing else is in it.
        let _ = std::fs::remove_dir(&self.cache_root);
        Ok(YoutubeDownloadResult { items, cancelled })
    }

    /// The library, with `onWatch` reconciled against the cached watch snapshot.
    ///
    /// **Owner: Y2.** Demo mode uses the demo workspace's own library directory, seeded once with
    /// the one-second silence fixture; the reconciliation and manifest rules are the same.
    ///
    /// # Errors
    ///
    /// [`YoutubeError::Library`] when the manifest cannot be read or reconciled.
    pub fn library(&self, watch: Option<&MusicLibrary>) -> Result<LibrarySummary, YoutubeError> {
        self.ensure_library()?;
        match watch {
            Some(watch) => library::manifest::reconcile_on_watch(&self.library, watch),
            None => library::manifest::load(&self.library),
        }
    }

    /// Deletes library rows and their files.
    ///
    /// **Owner: Y2.**
    ///
    /// # Errors
    ///
    /// [`YoutubeError::Library`] when the manifest or a file cannot be removed.
    pub fn delete(&self, ids: &[String]) -> Result<LibrarySummary, YoutubeError> {
        self.ensure_library()?;
        library::manifest::delete(&self.library, ids)
    }

    /// Prepares one library track for the shared watch upload.
    ///
    /// The returned file name and real size are what `upload_library_track` hands to
    /// [`crate::music_upload_problem`] with the cached `25/04` capabilities before it claims the
    /// watch lease.
    ///
    /// **Owner: Y2.**
    ///
    /// # Errors
    ///
    /// [`YoutubeError::Library`] when the id is unknown or its file is missing, empty or unreadable.
    pub fn prepare_upload(
        &self,
        id: &str,
    ) -> Result<library::upload::PreparedUpload, YoutubeError> {
        self.ensure_library()?;
        library::upload::prepare(&self.library, id)
    }

    /// Records a finished upload on the track.
    ///
    /// **Owner: Y2.**
    ///
    /// # Errors
    ///
    /// The manifest write failures of [`library::upload::mark_uploaded`].
    pub fn mark_uploaded(
        &self,
        id: &str,
        result: &MusicUploadResult,
    ) -> Result<LibrarySummary, YoutubeError> {
        self.ensure_library()?;
        library::upload::mark_uploaded(&self.library, id, result)
    }

    /// Seeds the demo fixture library the first time a demo command touches it.
    fn ensure_library(&self) -> Result<(), YoutubeError> {
        if self.demo {
            library::ensure_demo_library(&self.library)?;
        }
        Ok(())
    }

    /// Refuses a network command before the stored notice.
    ///
    /// # Errors
    ///
    /// [`YoutubeError::NoticeRequired`], or [`YoutubeError::Library`] when the file cannot be read.
    fn require_notice(&self) -> Result<(), YoutubeError> {
        if self.demo {
            return Ok(());
        }
        if self
            .store
            .consent()
            .map_err(|error| YoutubeError::Library(error.to_string()))?
        {
            Ok(())
        } else {
            Err(YoutubeError::NoticeRequired)
        }
    }
}

/// Refuses a live command while either executable is missing.
fn require_tools(tools: &YoutubeTools) -> Result<(), YoutubeError> {
    for tool in [&tools.yt_dlp, &tools.ffmpeg] {
        if !tool.found {
            return Err(YoutubeError::ToolMissing(
                tool.problem.clone().unwrap_or_else(|| {
                    "A required tool was not found. Install it with Homebrew, then check again."
                        .to_owned()
                }),
            ));
        }
    }
    Ok(())
}

/// One item the batch never started because cancellation arrived first.
fn cancelled_item(video_id: &str) -> YoutubeDownloadItem {
    YoutubeDownloadItem {
        video_id: video_id.to_owned(),
        ok: false,
        track: None,
        error: Some("The download was cancelled.".to_owned()),
    }
}

/// The stages the demo download reports. It is instantaneous, but the panel sees the same shape as
/// a live run: downloading, converting, done.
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

/// Counts and timings only: no id, title or path reaches the trace.
fn trace_download(items: &[YoutubeDownloadItem], started: Instant) {
    if !huabridge_proto::trace::enabled() {
        return;
    }
    let ok = items.iter().filter(|item| item.ok).count();
    let failed = items.len() - ok;
    let bytes: u64 = items
        .iter()
        .filter_map(|item| item.track.as_ref())
        .map(|track| track.size_bytes)
        .sum();
    tracing::debug!(
        target: "huabridge_desktop_lib::providers",
        ok,
        failed,
        bytes,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "music youtube download"
    );
}

/// The process-wide "one download at a time" slot and the cancel flag.
///
/// The download command takes a guard for its whole run, so a second batch is refused instead of
/// starting a second process tree. `youtube_cancel_download` sets the flag; the runner kills the
/// process group and the loop stops before the next video.
#[derive(Debug, Default)]
pub struct YoutubeDownloads {
    running: AtomicBool,
    cancelled: AtomicBool,
}

/// One download batch's ownership of the slot; dropping it frees the slot.
#[derive(Debug)]
pub struct DownloadGuard<'a> {
    downloads: &'a YoutubeDownloads,
}

impl YoutubeDownloads {
    /// A free slot with no cancellation.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Claims the slot for one batch.
    ///
    /// # Errors
    ///
    /// [`YoutubeError::Failed`] when another batch already owns it.
    pub fn begin(&self) -> Result<DownloadGuard<'_>, YoutubeError> {
        if self.running.swap(true, Ordering::SeqCst) {
            return Err(YoutubeError::Failed(
                "A YouTube download is already running. Wait for it to finish or cancel it."
                    .to_owned(),
            ));
        }
        self.cancelled.store(false, Ordering::SeqCst);
        Ok(DownloadGuard { downloads: self })
    }

    /// Asks the running batch to stop.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Whether the running batch was asked to stop.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// The flag the runner checks between output lines.
    #[must_use]
    pub fn cancelled_flag(&self) -> &AtomicBool {
        &self.cancelled
    }
}

impl Drop for DownloadGuard<'_> {
    fn drop(&mut self) {
        self.downloads.running.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod unit_tests {
    use super::*;

    #[test]
    fn every_error_has_a_sentence_the_panel_can_show() {
        assert!(
            CommandError::from(YoutubeError::NotImplemented)
                .to_string()
                .contains("not implemented")
        );
        assert!(
            CommandError::from(YoutubeError::ToolMissing(
                "yt-dlp was not found. Install it with `brew install yt-dlp`, then check again."
                    .to_owned()
            ))
            .to_string()
            .contains("brew install yt-dlp")
        );
        assert!(
            CommandError::from(YoutubeError::NoticeRequired)
                .to_string()
                .contains("YouTube network access is off")
        );
        assert!(
            CommandError::from(YoutubeError::InvalidUrl)
                .to_string()
                .contains("playlist, mix or video link")
        );
        assert_eq!(
            CommandError::from(YoutubeError::Failed("The tool exited.".to_owned())).to_string(),
            "The tool exited."
        );
    }

    #[test]
    fn one_download_owns_the_slot_and_cancel_survives_until_the_next_begin() {
        let downloads = YoutubeDownloads::new();
        assert!(!downloads.is_cancelled());
        {
            let _guard = downloads.begin().expect("the slot is free");
            assert!(downloads.begin().is_err(), "a second batch is refused");
            downloads.cancel();
            assert!(downloads.is_cancelled());
        }
        let _guard = downloads.begin().expect("the dropped guard freed the slot");
        assert!(!downloads.is_cancelled(), "a new batch starts uncancelled");
    }

    #[test]
    fn the_demo_answers_are_final_and_consistent() {
        let status = demo::tool_status();
        assert!(status.ready());
        let playlist = demo::playlist();
        assert_eq!(playlist.items.len(), 3);
        assert_eq!(playlist.unavailable_count, 0);
        let summary = demo::library();
        assert_eq!(summary.tracks.len(), 2);
        assert_eq!(
            summary.total_bytes,
            summary
                .tracks
                .iter()
                .map(|track| track.size_bytes)
                .sum::<u64>()
        );
        assert!(summary.tracks.iter().all(|track| track.format == "wav"));
    }

    #[test]
    fn the_demo_service_uses_the_workspace_library() {
        let directory = tempfile::tempdir().expect("temp dir");
        let youtube = Youtube::new(
            directory.path().join("music-library"),
            directory.path().join("youtube-cache"),
            ProviderStore::new(directory.path().join("youtube.json")),
            true,
        );
        let summary = youtube.library(None).expect("demo library");
        assert_eq!(summary.tracks.len(), 2);
        assert!(summary.tracks.iter().all(|track| track.format == "wav"));

        let removed = summary.tracks[0].id.clone();
        let after = youtube
            .delete(std::slice::from_ref(&removed))
            .expect("delete");
        assert_eq!(after.tracks.len(), 1);
        assert!(
            !youtube
                .library(None)
                .expect("reload")
                .tracks
                .iter()
                .any(|track| track.id == removed),
            "a deleted demo row stays deleted"
        );
        assert!(youtube.prepare_upload(&after.tracks[0].id).is_ok());
    }

    #[test]
    fn library_paths_stay_inside_the_library() {
        let paths = LibraryPaths::new("/tmp/example/music-library");
        assert_eq!(
            paths.manifest(),
            PathBuf::from("/tmp/example/music-library/manifest.json")
        );
        assert_eq!(
            paths.file_for("demoTrack01", "mp3"),
            PathBuf::from("/tmp/example/music-library/files/demoTrack01.mp3")
        );
    }

    fn service(root: &std::path::Path, demo: bool) -> Youtube {
        Youtube::new(
            root.join(LIBRARY_DIRECTORY),
            root.join(DOWNLOAD_CACHE_DIRECTORY),
            ProviderStore::new(root.join("youtube.json")),
            demo,
        )
    }

    #[tokio::test]
    async fn the_demo_download_never_runs_a_tool_and_writes_a_wav() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let youtube = service(root.path(), true);
        let downloads = YoutubeDownloads::new();
        let request = YoutubeDownloadRequest {
            video_ids: vec!["demoTrack02".to_owned(), "demoUnknown1".to_owned()],
            playlist: Some(YoutubePlaylistContext {
                playlist_id: demo::DEMO_PLAYLIST_ID.to_owned(),
                title: demo::DEMO_PLAYLIST_TITLE.to_owned(),
                source: YoutubeSourceKind::Youtube,
            }),
        };
        let mut events = Vec::new();
        let result = youtube
            .download(&request, &downloads, &mut |progress| events.push(progress))
            .await
            .expect("the demo batch");

        assert_eq!(result.items.len(), 2);
        let downloaded = result.items[0]
            .track
            .as_ref()
            .expect("the first demo item downloaded");
        assert!(result.items[0].ok);
        assert_eq!(downloaded.id, "demoTrack02");
        assert_eq!(downloaded.format, "wav");
        assert_eq!(downloaded.size_bytes, demo::DEMO_AUDIO_BYTES);
        assert!(!result.items[1].ok, "an id outside the demo playlist fails");
        assert!(
            root.path()
                .join(LIBRARY_DIRECTORY)
                .join(LIBRARY_FILES_DIRECTORY)
                .join("demoTrack02.wav")
                .exists()
        );
        // The seeded fixture row for demoTrack01 stays and demoTrack02 is replaced, not duplicated.
        let summary = youtube
            .library(None)
            .expect("the library after the demo download");
        assert_eq!(summary.tracks.len(), 2);
        let row = summary
            .tracks
            .iter()
            .find(|track| track.id == "demoTrack02")
            .expect("the downloaded demo row");
        assert_eq!(row.format, "wav");
        assert_eq!(row.size_bytes, demo::DEMO_AUDIO_BYTES);
        assert!(!row.on_watch, "a replaced row starts off-watch");
        assert_eq!(
            events
                .iter()
                .filter(|event| event.stage == YoutubeDownloadStage::Done)
                .count(),
            1
        );
        assert!(!root.path().join(DOWNLOAD_CACHE_DIRECTORY).exists());
        assert!(!result.cancelled);
    }

    fn stub_tools() -> YoutubeTools {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/yt-dlp-stub.sh")
            .display()
            .to_string();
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

    #[tokio::test]
    async fn resolve_download_resolve_marks_the_downloaded_row_in_the_library() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let youtube = service(root.path(), false);
        let tools = stub_tools();
        let reference = url::PlaylistRef {
            playlist_id: demo::DEMO_PLAYLIST_ID.to_owned(),
            source: YoutubeSourceKind::Youtube,
            kind: url::PlaylistKind::Playlist,
            seed_video_id: None,
        };

        let mut playlist = runner::resolve_playlist(&tools, &reference, &youtube.cache_root)
            .await
            .expect("the stub playlist");
        assert!(
            playlist.items.iter().all(|item| !item.in_library),
            "an empty library marks no row"
        );

        let cancelled = AtomicBool::new(false);
        let track = runner::download_track(
            &tools,
            "demoTrack02",
            &runner::DownloadContext {
                source: YoutubeSourceKind::Youtube,
                playlist_title: None,
            },
            &youtube.library,
            &youtube.cache_root,
            &cancelled,
            &mut |_| {},
        )
        .await
        .expect("the stub download installs the track");

        youtube.annotate_in_library(&mut playlist);
        assert_eq!(track.id, "demoTrack02");
        assert!(
            playlist.items[1].in_library,
            "the downloaded id is marked in the next resolve"
        );
        assert!(
            !playlist.items[0].in_library,
            "a different id stays unmarked"
        );
        assert!(!playlist.items[2].in_library);
    }

    #[tokio::test]
    async fn a_demo_batch_cancelled_before_it_starts_writes_nothing() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let youtube = service(root.path(), true);
        let downloads = YoutubeDownloads::new();
        downloads.cancel();
        let request = YoutubeDownloadRequest {
            video_ids: vec!["demoTrack01".to_owned()],
            playlist: None,
        };
        let result = youtube
            .download(&request, &downloads, &mut |_| {})
            .await
            .expect("the demo batch");
        assert!(result.cancelled);
        assert!(!result.items[0].ok);
        assert!(!root.path().join(DOWNLOAD_CACHE_DIRECTORY).exists());
        // The fixture library is seeded before the batch, but nothing was downloaded on top of it.
        let summary = youtube.library(None).expect("the seeded demo library");
        assert_eq!(summary.tracks.len(), 2);
        assert!(
            summary
                .tracks
                .iter()
                .any(|track| track.id == "demoTrack01" && track.on_watch)
        );
    }

    #[test]
    fn an_unreadable_library_leaves_every_row_out_of_the_library() {
        let root = tempfile::tempdir().expect("a temporary directory");
        let youtube = service(root.path(), false);
        let mut playlist = demo::playlist();
        for item in &mut playlist.items {
            item.in_library = false;
        }
        youtube.annotate_in_library(&mut playlist);
        assert!(
            playlist.items.iter().all(|item| !item.in_library),
            "the manifest stub (or an empty library) must not mark anything"
        );
    }
}
