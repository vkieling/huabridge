//! The library index and its atomic write (lane **Y2**).
//!
//! `<app data>/music-library/manifest.json`:
//!
//! ```json
//! {
//!   "version": 1,
//!   "tracks": [
//!     {
//!       "id": "demoTrack01",
//!       "title": "Example Session One",
//!       "artist": "Demo Channel",
//!       "durationSeconds": 214,
//!       "sizeBytes": 3424000,
//!       "format": "mp3",
//!       "source": "youtube",
//!       "playlistTitle": "Example Playlist",
//!       "downloadedAt": "2026-11-22T16:38:00+01:00",
//!       "onWatch": false,
//!       "watchFile": null
//!     }
//!   ]
//! }
//! ```
//!
//! Rules every lane keeps:
//!
//! - writes are atomic: a unique sibling temporary file, `sync_all`, then `rename` over
//!   `manifest.json`; a failed write removes the temporary and leaves the old index in place;
//! - the index is the source of truth for "what is in the library"; a file without an index row is
//!   orphaned and is ignored, an index row without a file is reported as a broken track and can be
//!   deleted;
//! - `id` is the YouTube video id and is unique; a second download of the same video replaces the
//!   row instead of adding a duplicate;
//! - the library directory is created with mode 0700 and the files with 0600;
//! - `version` is `1`; an unknown version is a read error rather than a silent reset.
//!
//! Matching against the watch (`reconcile_on_watch`) uses, in order: the recorded `watchFile`
//! compared with `25/09`'s stored name, then `<title, artist>` equality against the watch's track
//! list. A match sets `onWatch` and, when the watch reported a name, records it.
//!
//! Lane **Y2** replaces the stub bodies. The signatures are final.

use crate::dto::MusicLibrary;
use crate::providers::youtube::{LibrarySummary, LibraryTrack, YoutubeError};

use super::LibraryPaths;

/// Reads the manifest into a summary, newest download first.
///
/// # Errors
///
/// [`YoutubeError::Library`] when the file exists but cannot be read or parsed, or names a version
/// this build does not know.
pub fn load(_paths: &LibraryPaths) -> Result<LibrarySummary, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Writes the manifest atomically.
///
/// # Errors
///
/// [`YoutubeError::Library`] when the directory or temporary file cannot be written or the rename
/// fails.
pub fn save(_paths: &LibraryPaths, _tracks: &[LibraryTrack]) -> Result<(), YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Inserts or replaces one track row and writes the manifest.
///
/// # Errors
///
/// The same failures as [`load`] and [`save`].
pub fn insert(_paths: &LibraryPaths, _track: LibraryTrack) -> Result<LibrarySummary, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Removes the given ids, their files, and writes the manifest.
///
/// An unknown id is ignored; the returned summary is the library after the delete.
///
/// # Errors
///
/// The same failures as [`load`] and [`save`], plus a file that exists and cannot be removed.
pub fn delete(_paths: &LibraryPaths, _ids: &[String]) -> Result<LibrarySummary, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Records that one track now matches the watch, and writes the manifest.
///
/// # Errors
///
/// The same failures as [`load`] and [`save`].
pub fn mark_uploaded(
    _paths: &LibraryPaths,
    _id: &str,
    _watch_file: Option<&str>,
) -> Result<LibrarySummary, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}

/// Recomputes `onWatch` for every row against the cached watch music library.
///
/// # Errors
///
/// The same failures as [`load`] and [`save`]; a watch that was never read is not an error and
/// leaves every row unchanged.
pub fn reconcile_on_watch(
    _paths: &LibraryPaths,
    _watch: &MusicLibrary,
) -> Result<LibrarySummary, YoutubeError> {
    Err(YoutubeError::NotImplemented)
}
