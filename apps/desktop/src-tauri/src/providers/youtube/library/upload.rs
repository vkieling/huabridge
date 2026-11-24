//! Preparing one library track for the shared watch upload (lane **Y2**).
//!
//! The upload path is the Files path: read the MP3, run the same local pre-upload check, claim the
//! one watch-operation lease, and call `perform_music_upload` in `src-tauri/src/lib.rs`. This module
//! only supplies the bytes and records the result; it never opens a Bluetooth connection and never
//! builds a second upload.
//!
//! The command (`upload_library_track`) is the only caller. It receives a [`PreparedUpload`] with
//! the real file size and watch-safe name, then applies [`crate::music_upload_problem`] with the
//! cached `25/04` capabilities before it takes the lease. [`prepare_for_watch`] is the same check
//! available as one call, for tests and for a caller that already holds the snapshot.
//!
//! In demo mode the library holds a generated one-second silence WAV under a `.wav` name, so the
//! simulator upload is exercised without a real MP3 encoder.

use std::fs;

use crate::dto::{MusicLibrary, MusicUploadResult};
use crate::providers::youtube::{LibrarySummary, LibraryTrack, YoutubeError};

use super::manifest;
use super::{LibraryPaths, is_valid_id, watch_file_name};

/// One library track ready to hand to the watch upload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedUpload {
    /// The manifest row.
    pub track: LibraryTrack,
    /// Absolute path of the MP3 (or the demo WAV).
    pub path: std::path::PathBuf,
    /// ASCII-safe name announced to the watch in `28/02`.
    pub file_name: String,
    /// Real file size in bytes, read from disk.
    pub size_bytes: u64,
}

/// Reads one track from the manifest and checks its file.
///
/// The file must exist, be a regular file, hold at least one byte and stay below the library's
/// [`manifest::MAX_TRACK_BYTES`]. The watch's free space, advertised formats and track slots are
/// checked by the caller with [`crate::music_upload_problem`]; use [`prepare_for_watch`] to run
/// both in one call.
///
/// # Errors
///
/// [`YoutubeError::Library`] when the id is not in the manifest, the file is missing, empty or
/// unreadable, or the row names a format the library does not store. The message is safe to show
/// and names the title, not the path.
pub fn prepare(paths: &LibraryPaths, id: &str) -> Result<PreparedUpload, YoutubeError> {
    let prepared = inspect(paths, id)?;
    Ok(prepared)
}

/// [`prepare`] plus the same local pre-upload check the command runs against the cached watch.
///
/// # Errors
///
/// [`prepare`]'s failures, and [`YoutubeError::Library`] carrying the [`crate::music_upload_problem`]
/// sentence when the watch cannot accept the file.
pub fn prepare_for_watch(
    paths: &LibraryPaths,
    id: &str,
    watch: &MusicLibrary,
) -> Result<PreparedUpload, YoutubeError> {
    let prepared = inspect(paths, id)?;
    if let Some(problem) =
        crate::music_upload_problem(&prepared.file_name, prepared.size_bytes, watch)
    {
        return Err(YoutubeError::Library(problem));
    }
    Ok(prepared)
}

/// Records a finished watch upload on the track and returns the updated library.
///
/// The watch file name comes from [`MusicUploadResult::watch_file_name`]; when the watch asked for
/// no name, the row is still marked on-watch and any name recorded by an earlier snapshot stays.
///
/// # Errors
///
/// The manifest write failures of [`manifest::mark_uploaded`].
pub fn mark_uploaded(
    paths: &LibraryPaths,
    id: &str,
    result: &MusicUploadResult,
) -> Result<LibrarySummary, YoutubeError> {
    manifest::mark_uploaded(paths, id, result.watch_file_name.as_deref())
}

fn inspect(paths: &LibraryPaths, id: &str) -> Result<PreparedUpload, YoutubeError> {
    if !is_valid_id(id) {
        return Err(not_in_library());
    }
    let track = manifest::load(paths)?
        .tracks
        .into_iter()
        .find(|track| track.id == id)
        .ok_or_else(not_in_library)?;
    if !manifest::TRACK_FORMATS.contains(&track.format.as_str()) {
        return Err(YoutubeError::Library(
            "That track's file type is not offered to the watch.".to_owned(),
        ));
    }
    let title = describe(&track.title);
    let path = paths.file_for(&track.id, &track.format);
    let metadata = fs::metadata(&path).map_err(|_| {
        YoutubeError::Library(format!(
            "The track \"{title}\" is missing from this Mac. Delete its library row and download it again."
        ))
    })?;
    if !metadata.is_file() {
        return Err(YoutubeError::Library(format!(
            "The track \"{title}\" could not be read on this Mac."
        )));
    }
    if metadata.len() == 0 {
        return Err(YoutubeError::Library(format!(
            "The track \"{title}\" is empty on this Mac. Delete its library row and download it again."
        )));
    }
    if metadata.len() > manifest::MAX_TRACK_BYTES {
        return Err(YoutubeError::Library(format!(
            "The track \"{title}\" is larger than the {} MB the library accepts.",
            manifest::MAX_TRACK_BYTES / (1024 * 1024)
        )));
    }
    Ok(PreparedUpload {
        file_name: watch_file_name(&track),
        size_bytes: metadata.len(),
        track,
        path,
    })
}

fn not_in_library() -> YoutubeError {
    YoutubeError::Library("That track is not in the YouTube library any more.".to_owned())
}

/// A short, one-line title for an error message; never a path.
fn describe(title: &str) -> String {
    let compact = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let compact: String = compact.chars().take(80).collect();
    if compact.is_empty() {
        "Untitled".to_owned()
    } else {
        compact
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::dto::{MusicTrackInfo, PlaylistInfo};
    use crate::providers::youtube::{LibraryTrack, YoutubeSourceKind};

    fn track(id: &str, title: &str, artist: &str) -> LibraryTrack {
        LibraryTrack {
            id: id.to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            duration_seconds: Some(214),
            size_bytes: 0,
            format: "mp3".to_owned(),
            source: YoutubeSourceKind::Youtube,
            playlist_title: None,
            downloaded_at: "2026-11-22T09:00:00+01:00".to_owned(),
            on_watch: false,
            watch_file: None,
        }
    }

    fn add(directory: &tempfile::TempDir, row: LibraryTrack, bytes: &[u8]) -> LibraryPaths {
        let paths = LibraryPaths::new(directory.path().join("music-library"));
        manifest::ensure_directories(&paths).expect("library directories");
        let source = directory.path().join("source.mp3");
        fs::write(&source, bytes).expect("source file");
        manifest::add_track(&paths, &source, row).expect("add track");
        paths
    }

    fn watch(formats: &[&str], free_mb: Option<i64>, synced: bool) -> MusicLibrary {
        MusicLibrary {
            tracks: Vec::<MusicTrackInfo>::new(),
            playlists: Vec::<PlaylistInfo>::new(),
            formats: formats.iter().map(|format| (*format).to_owned()).collect(),
            max_tracks: Some(100),
            available_space_mb: free_mb,
            frame_count: 1,
            synced,
            read_at: String::new(),
            incomplete: false,
        }
    }

    fn result(watch_file_name: Option<&str>) -> MusicUploadResult {
        MusicUploadResult {
            file_name: "Neon Ferry - Glass Harbour.mp3".to_owned(),
            title: "Glass Harbour".to_owned(),
            artist: "Neon Ferry".to_owned(),
            file_id: 1,
            song_index: Some(1),
            metadata_sent: true,
            watch_file_name: watch_file_name.map(str::to_owned),
            bytes_sent: 8_044,
        }
    }

    #[test]
    fn prepare_returns_the_bytes_metadata_and_a_watch_safe_name() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = add(
            &directory,
            track("demoTrack01", "Episödé №5 / Part 2", "Über Café"),
            b"1234567890",
        );

        let prepared = prepare(&paths, "demoTrack01").expect("prepare");
        assert_eq!(prepared.track.title, "Episödé №5 / Part 2");
        assert_eq!(prepared.track.artist, "Über Café");
        assert_eq!(prepared.size_bytes, 10);
        assert_eq!(prepared.file_name, "Uber Cafe - Episode 5 Part 2.mp3");
        assert!(prepared.file_name.is_ascii());
        assert_eq!(prepared.path, paths.file_for("demoTrack01", "mp3"));
    }

    #[test]
    fn prepare_refuses_unknown_invalid_missing_and_empty_tracks() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = add(
            &directory,
            track("demoTrack01", "Glass Harbour", "Neon Ferry"),
            b"bytes",
        );

        assert!(prepare(&paths, "missing001").is_err());
        assert!(prepare(&paths, "../escape").is_err());

        fs::remove_file(paths.file_for("demoTrack01", "mp3")).expect("lose the file");
        let error = prepare(&paths, "demoTrack01").expect_err("a missing file is refused");
        assert!(error.to_string().contains("Glass Harbour"), "{error}");
        assert!(!error.to_string().contains("music-library"));

        let paths = add(
            &directory,
            track("demoTrack02", "Empty Track", "Neon Ferry"),
            b"bytes",
        );
        fs::write(paths.file_for("demoTrack02", "mp3"), b"").expect("empty the file");
        let error = prepare(&paths, "demoTrack02").expect_err("an empty file is refused");
        assert!(error.to_string().contains("empty"), "{error}");
    }

    #[test]
    fn prepare_for_watch_refuses_a_format_or_free_space_the_watch_lacks() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = add(
            &directory,
            track("demoTrack01", "Glass Harbour", "Neon Ferry"),
            b"bytes",
        );

        let no_mp3 = watch(&["aac"], None, true);
        let error = prepare_for_watch(&paths, "demoTrack01", &no_mp3).expect_err("format");
        assert!(error.to_string().contains("does not accept mp3"), "{error}");

        let no_space = watch(&["mp3"], Some(0), true);
        let error = prepare_for_watch(&paths, "demoTrack01", &no_space).expect_err("space");
        assert!(error.to_string().contains("free space"), "{error}");

        let unsynced = watch(&["mp3"], Some(4_198), false);
        let error = prepare_for_watch(&paths, "demoTrack01", &unsynced).expect_err("unsynced");
        assert_eq!(error.to_string(), crate::MUSIC_NOT_READ);

        let fits = watch(&["mp3"], Some(4_198), true);
        assert!(prepare_for_watch(&paths, "demoTrack01", &fits).is_ok());
    }

    #[test]
    fn mark_uploaded_flips_the_row_and_records_the_watch_name() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = add(
            &directory,
            track("demoTrack01", "Glass Harbour", "Neon Ferry"),
            b"bytes",
        );

        let summary =
            mark_uploaded(&paths, "demoTrack01", &result(Some("uuid-example.mp3"))).expect("mark");
        assert!(summary.tracks[0].on_watch);
        assert_eq!(
            summary.tracks[0].watch_file.as_deref(),
            Some("uuid-example.mp3")
        );

        let summary = mark_uploaded(&paths, "demoTrack01", &result(None)).expect("mark again");
        assert!(summary.tracks[0].on_watch);
        assert_eq!(
            summary.tracks[0].watch_file.as_deref(),
            Some("uuid-example.mp3")
        );
    }
}
