//! Preparing one library track for the shared watch upload (lane **Y2**).
//!
//! The upload path is the Files path: read the MP3, run the same local pre-upload check, claim the
//! one watch-operation lease, and call `perform_music_upload` in `src-tauri/src/lib.rs`. This module
//! only supplies the bytes and records the result; it never opens a Bluetooth connection and never
//! builds a second upload.
//!
//! The command (`upload_library_track`) is the only caller. In demo mode the library holds a
//! generated one-second silence WAV under a `.wav` name, so the simulator upload is exercised
//! without a real MP3 encoder.
//!
//! Lane **Y2** replaces the stub bodies. The signatures are final.

use std::path::PathBuf;

use crate::dto::MusicUploadResult;
use crate::providers::youtube::{LibrarySummary, LibraryTrack, YoutubeError};

use super::LibraryPaths;

/// One library track ready to hand to the watch upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedUpload {
    /// The manifest row.
    pub track: LibraryTrack,
    /// Absolute path of the MP3 (or the demo WAV).
    pub path: PathBuf,
    /// ASCII-safe name announced to the watch in `28/02`.
    pub file_name: String,
    /// Real file size in bytes, read from disk.
    pub size_bytes: u64,
}

/// Reads one track from the manifest and checks its file.
///
/// # Errors
///
/// [`YoutubeError::Library`] when the id is not in the manifest, the file is missing, or it cannot
/// be read; the message is safe to show and names the title, not the path.
pub fn prepare(_paths: &LibraryPaths, _id: &str) -> Result<PreparedUpload, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Records a finished watch upload on the track and returns the updated library.
///
/// The watch file name comes from [`MusicUploadResult::watch_file_name`]; when the watch asked for
/// no name, the row is still marked on-watch and the name stays absent.
///
/// # Errors
///
/// The manifest write failures of [`super::manifest::mark_uploaded`].
pub fn mark_uploaded(
    _paths: &LibraryPaths,
    _id: &str,
    _result: &MusicUploadResult,
) -> Result<LibrarySummary, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}
