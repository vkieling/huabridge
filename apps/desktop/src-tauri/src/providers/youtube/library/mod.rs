//! The app-local YouTube library (lane **Y2**).
//!
//! Layout under the app's data directory:
//!
//! ```text
//! <app data>/music-library/
//!   manifest.json          the library index (schema in `manifest.rs`)
//!   files/<videoId>.mp3    one MP3 per downloaded video
//! ```
//!
//! This directory is not the provider cache: a downloaded track stays here until the user deletes
//! it, and the watch upload reads it from here. `manifest.rs` owns the index, the atomic write and
//! the file install; `upload.rs` owns preparing one file for the shared watch upload and recording
//! the result.
//!
//! Demo mode uses the demo workspace's own data directory, so the library is real (files on disk)
//! and the simulator receives real bytes. On first use the demo library is seeded with the shared
//! one-second silence fixture, exactly once: as soon as `manifest.json` exists, deleting a row
//! sticks.

pub mod manifest;
pub mod upload;

use std::fs;
use std::path::{Path, PathBuf};

use super::YoutubeError;
use super::types::LibraryTrack;
use super::{LIBRARY_FILES_DIRECTORY, MANIFEST_FILE};

/// Paths of one library rooted at a data directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryPaths {
    root: PathBuf,
}

impl LibraryPaths {
    /// A library rooted at `<data>/music-library`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    /// The library root.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `manifest.json`.
    #[must_use]
    pub fn manifest(&self) -> PathBuf {
        self.root.join(MANIFEST_FILE)
    }

    /// The directory that holds the MP3 files.
    #[must_use]
    pub fn files(&self) -> PathBuf {
        self.root.join(LIBRARY_FILES_DIRECTORY)
    }

    /// `<files>/<video_id>.<format>`.
    ///
    /// The caller has already validated the id with [`is_valid_id`] and the format is one of
    /// [`manifest::TRACK_FORMATS`], so this cannot leave [`Self::files`].
    #[must_use]
    pub fn file_for(&self, video_id: &str, format: &str) -> PathBuf {
        self.files().join(format!("{video_id}.{format}"))
    }
}

/// Whether a store id is safe to turn into a file name.
///
/// The rule is the download-side `[A-Za-z0-9_-]{1,64}` token, repeated here because every command
/// that names a track (delete, prepare, mark uploaded) reads an id from the webview, not only a
/// value the runner validated. An id that fails this check is ignored or refused; it never becomes
/// a path and can never leave `<data>/music-library/files/`.
#[must_use]
pub fn is_valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// The library file name announced to the watch for one track.
///
/// Reuses the Pocket Casts ASCII-safe, capped name so the Fit 4 never receives a byte it mishandles
/// (`docs/data/music-upload.md`). The extension is the row's format (`mp3` on the live path).
#[must_use]
pub fn watch_file_name(track: &LibraryTrack) -> String {
    crate::providers::episode_file_name(&track.artist, &track.title, &track.format)
}

/// Writes the documented two-track demo library once, when no manifest exists yet.
///
/// The demo rows use the shared one-second silence WAV ([`super::demo::audio_payload`]) so a demo
/// upload into the simulator sends a real file. The fixture's on-watch marker is kept until a real
/// music snapshot replaces it.
///
/// # Errors
///
/// [`YoutubeError::Library`] when a fixture file or its row cannot be written.
pub fn ensure_demo_library(paths: &LibraryPaths) -> Result<(), YoutubeError> {
    if paths.manifest().exists() {
        return Ok(());
    }
    let payload = super::demo::audio_payload();
    manifest::ensure_directories(paths)?;
    for track in super::demo::library().tracks {
        let file = paths.file_for(&track.id, &track.format);
        fs::write(&file, &payload).map_err(|_| {
            YoutubeError::Library("The demo YouTube library could not be written.".to_owned())
        })?;
        manifest::set_file_mode(&file);
        manifest::insert(paths, track)?;
    }
    tracing::debug!("music youtube demo library seeded");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_short_token_is_a_store_id() {
        for valid in ["demoTrack01", "a", "A-b_9", &"a".repeat(64)] {
            assert!(is_valid_id(valid), "{valid:?}");
        }
        for invalid in [
            "",
            "a/b",
            "../escape",
            "a.b",
            "two words",
            "é",
            &"a".repeat(65),
            "tab\there",
        ] {
            assert!(!is_valid_id(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn the_demo_library_is_seeded_once_from_the_silence_fixture() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = LibraryPaths::new(directory.path().join("music-library"));

        ensure_demo_library(&paths).expect("seed");
        let summary = manifest::load(&paths).expect("load");
        assert_eq!(summary.tracks.len(), 2);
        assert!(summary.tracks.iter().all(|track| track.format == "wav"));
        assert_eq!(summary.tracks[0].id, "demoTrack01");
        assert!(summary.tracks[0].on_watch, "the fixture starts on-watch");
        assert_eq!(
            summary.total_bytes,
            super::super::demo::DEMO_AUDIO_BYTES * 2
        );
        for track in &summary.tracks {
            let file = paths.file_for(&track.id, &track.format);
            assert_eq!(
                fs::metadata(&file).expect("fixture file").len(),
                super::super::demo::DEMO_AUDIO_BYTES
            );
        }

        // A second call never duplicates and never rewrites the rows.
        ensure_demo_library(&paths).expect("seed again");
        assert_eq!(manifest::load(&paths).expect("load").tracks.len(), 2);

        // Once deleted, the fixture does not come back.
        let ids: Vec<String> = summary
            .tracks
            .iter()
            .map(|track| track.id.clone())
            .collect();
        manifest::delete(&paths, &ids).expect("delete the fixture");
        ensure_demo_library(&paths).expect("seed after delete");
        assert!(manifest::load(&paths).expect("load").tracks.is_empty());
    }
}
