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
//! it, and the watch upload reads it from here. `manifest.rs` owns the index and the atomic write;
//! `upload.rs` owns preparing one file for the shared watch upload and recording the result.
//!
//! The stub in this phase returns [`super::YoutubeError::NotImplemented`] from every operation, so
//! the commands compile and the panel can say the feature is not in this build yet.

pub mod manifest;
pub mod upload;

use std::path::{Path, PathBuf};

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
    /// The caller has already validated the id through [`super::url::validate_video_id`] and the
    /// format is the fixed `mp3`, so this cannot leave [`Self::files`].
    #[must_use]
    pub fn file_for(&self, video_id: &str, format: &str) -> PathBuf {
        self.files().join(format!("{video_id}.{format}"))
    }
}

/// The library file name announced to the watch for one track.
///
/// Reuses the Pocket Casts ASCII-safe, capped name so the Fit 4 never receives a byte it mishandles
/// (`docs/data/music-upload.md`). The extension is always `mp3` on this path.
#[must_use]
pub fn watch_file_name(track: &LibraryTrack) -> String {
    crate::providers::episode_file_name(&track.artist, &track.title, &track.format)
}
