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
//! Rules every change keeps:
//!
//! - writes are atomic: a unique sibling temporary file, `sync_all`, then `rename` over
//!   `manifest.json`; a failed write removes the temporary and leaves the old index in place;
//! - the index is the source of truth for "what is in the library"; a file without an index row is
//!   orphaned and is ignored, an index row without a file is reported as a broken track and can be
//!   deleted;
//! - `id` is the YouTube video id and is unique; a second download of the same video replaces the
//!   row instead of adding a duplicate;
//! - the library directory is created with mode 0700 and the files with 0600;
//! - `version` is [`MANIFEST_VERSION`]; an unreadable or unknown-version document is moved aside
//!   as `manifest.json.corrupt-…` and the library starts empty with a logged warning, so a bad
//!   index never breaks the panel;
//! - an id is only ever used as a path after [`super::is_valid_id`] accepted it; a title is never
//!   used as a path.
//!
//! Matching against the watch (`reconcile_on_watch`) uses, in order: the recorded `watchFile`
//! compared with `25/09`'s stored name, then `<title, artist>` equality against the watch's track
//! list. A match sets `onWatch` and, when the watch reported a name, records it. An unsynced music
//! area leaves every row exactly as it was.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::dto::{MusicLibrary, MusicTrackInfo};
use crate::providers::youtube::{LibrarySummary, LibraryTrack, YoutubeError};

use super::{LibraryPaths, is_valid_id};

/// Schema version written by this build.
pub const MANIFEST_VERSION: u32 = 1;

/// Largest file the library accepts, in bytes.
///
/// The same cap the download verifier applies before it installs a file. The watch's own free
/// space is checked separately with [`crate::music_upload_problem`] when a track is prepared for
/// upload.
pub const MAX_TRACK_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// The file formats the library stores.
///
/// `mp3` is every downloaded track; `wav` is the demo fixture, which exists so the simulator gets
/// real bytes without pretending an MP3 encoder ran.
pub const TRACK_FORMATS: [&str; 2] = ["mp3", "wav"];

const MANIFEST_UNREADABLE: &str = "The YouTube library index could not be read.";
const MANIFEST_UNWRITABLE: &str = "The YouTube library could not be saved.";
const TRACK_UNKNOWN: &str = "That track is not in the YouTube library any more.";
const TRACK_NOT_ADDED: &str = "The downloaded track could not be added to the library.";
const TRACK_FORMAT_UNSUPPORTED: &str =
    "That audio format cannot be stored in the YouTube library. Only MP3 files are offered.";

static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The document on disk. Rows are the wire [`LibraryTrack`] unchanged, so the manifest and the
/// panel never disagree about a field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestDocument {
    version: u32,
    tracks: Vec<LibraryTrack>,
}

impl Default for ManifestDocument {
    fn default() -> Self {
        Self {
            version: MANIFEST_VERSION,
            tracks: Vec::new(),
        }
    }
}

/// Reads the manifest into a summary, newest download first.
///
/// A missing manifest is an empty library, not an error. A document that is not JSON, or names a
/// version this build does not know, is renamed to a `manifest.json.corrupt-…` sibling and an
/// empty library is returned; a warning records the reason without a path.
///
/// # Errors
///
/// [`YoutubeError::Library`] when the file exists but cannot be read for an environmental reason
/// (for example, a permission problem).
pub fn load(paths: &LibraryPaths) -> Result<LibrarySummary, YoutubeError> {
    Ok(summary(document(paths)?.tracks))
}

/// Writes the manifest atomically.
///
/// The temporary is a unique sibling in the library root, written with mode 0600 and synced, then
/// renamed over `manifest.json`. A failure removes the temporary and leaves the previous index
/// untouched.
///
/// # Errors
///
/// [`YoutubeError::Library`] when the directory, temporary file or rename fails.
pub fn save(paths: &LibraryPaths, tracks: &[LibraryTrack]) -> Result<(), YoutubeError> {
    ensure_directories(paths)?;
    let document = ManifestDocument {
        version: MANIFEST_VERSION,
        tracks: tracks.to_vec(),
    };
    let text = serde_json::to_vec_pretty(&document)
        .map_err(|_| YoutubeError::Library(MANIFEST_UNWRITABLE.to_owned()))?;
    let temporary = temporary_manifest(paths);
    if write_manifest(&temporary, paths, &text).is_err() {
        let _ = fs::remove_file(&temporary);
        return Err(YoutubeError::Library(MANIFEST_UNWRITABLE.to_owned()));
    }
    Ok(())
}

/// Inserts or replaces one track row and writes the manifest.
///
/// The caller installs the file (or uses [`add_track`]); this only records metadata. A row with the
/// same id is replaced in place, so a re-download never adds a second row.
///
/// # Errors
///
/// [`YoutubeError::Library`] for an invalid id or format, or the read/write failures of [`load`]
/// and [`save`].
pub fn insert(paths: &LibraryPaths, track: LibraryTrack) -> Result<LibrarySummary, YoutubeError> {
    validate_track(&track)?;
    let mut document = document(paths)?;
    upsert(&mut document.tracks, track);
    sort_newest_first(&mut document.tracks);
    save(paths, &document.tracks)?;
    Ok(summary(document.tracks))
}

/// Installs a finished download: validates it, moves it to `files/<id>.<format>` and records the
/// row.
///
/// This is the seam the download runner uses once the tool has produced a file. The file is
/// validated (regular file, non-empty, at most [`MAX_TRACK_BYTES`]) and moved into place with one
/// rename on the same volume, so a reader never sees a half-written track. The row records the
/// file's real size and starts off-watch; replacing an existing row keeps exactly one file.
///
/// # Errors
///
/// [`YoutubeError::Library`] for an invalid id or format, a missing, empty or oversized file, or a
/// failed move or manifest write.
pub fn add_track(
    paths: &LibraryPaths,
    finished: &Path,
    track: LibraryTrack,
) -> Result<LibrarySummary, YoutubeError> {
    let mut track = track;
    validate_track(&track)?;
    let metadata =
        fs::metadata(finished).map_err(|_| YoutubeError::Library(TRACK_NOT_ADDED.to_owned()))?;
    if !metadata.is_file() {
        return Err(YoutubeError::Library(TRACK_NOT_ADDED.to_owned()));
    }
    if metadata.len() == 0 {
        return Err(YoutubeError::Library(
            "The downloaded track is empty.".to_owned(),
        ));
    }
    if metadata.len() > MAX_TRACK_BYTES {
        return Err(YoutubeError::Library(format!(
            "The downloaded track is larger than the {} MB the library accepts.",
            MAX_TRACK_BYTES / (1024 * 1024)
        )));
    }

    ensure_directories(paths)?;
    let mut document = document(paths)?;
    let previous = document
        .tracks
        .iter()
        .find(|row| row.id == track.id)
        .cloned();
    let destination = paths.file_for(&track.id, &track.format);
    if finished != destination {
        move_into_library(finished, &destination)?;
    }
    set_file_mode(&destination);

    track.size_bytes = fs::metadata(&destination).map_or(metadata.len(), |value| value.len());
    track.on_watch = false;
    track.watch_file = None;
    if let Some(previous) = previous
        && previous.format != track.format
    {
        let _ = fs::remove_file(paths.file_for(&previous.id, &previous.format));
    }

    upsert(&mut document.tracks, track);
    sort_newest_first(&mut document.tracks);
    save(paths, &document.tracks)?;
    Ok(summary(document.tracks))
}

/// Removes the given ids, their files, and writes the manifest.
///
/// An unknown or malformed id is ignored: an id is only ever turned into a path after
/// [`is_valid_id`] accepted it. A file that is already gone is tolerated. The returned summary is
/// the library after the delete.
///
/// # Errors
///
/// [`YoutubeError::Library`] when a file exists but cannot be removed, or the manifest cannot be
/// read or written. The index is not rewritten when a file removal fails.
pub fn delete(paths: &LibraryPaths, ids: &[String]) -> Result<LibrarySummary, YoutubeError> {
    let mut document = document(paths)?;
    let wanted: Vec<&str> = ids
        .iter()
        .map(String::as_str)
        .filter(|id| is_valid_id(id))
        .collect();
    if wanted.is_empty() {
        return Ok(summary(document.tracks));
    }
    for track in &document.tracks {
        if !wanted.contains(&track.id.as_str()) {
            continue;
        }
        // The id was validated, and the format came from the index: refuse to build a path from a
        // hand-edited value that is not one of the formats this library stores.
        if !is_supported_format(&track.format) {
            continue;
        }
        let file = paths.file_for(&track.id, &track.format);
        match fs::remove_file(&file) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => {
                return Err(YoutubeError::Library(
                    "The track's file could not be deleted from this Mac.".to_owned(),
                ));
            }
        }
    }
    let before = document.tracks.len();
    document
        .tracks
        .retain(|track| !wanted.contains(&track.id.as_str()));
    if document.tracks.len() == before {
        return Ok(summary(document.tracks));
    }
    save(paths, &document.tracks)?;
    Ok(summary(document.tracks))
}

/// Records that one track now matches the watch, and writes the manifest.
///
/// # Errors
///
/// [`YoutubeError::Library`] for an unknown id or the read/write failures of [`load`] and [`save`].
pub fn mark_uploaded(
    paths: &LibraryPaths,
    id: &str,
    watch_file: Option<&str>,
) -> Result<LibrarySummary, YoutubeError> {
    if !is_valid_id(id) {
        return Err(YoutubeError::Library(TRACK_UNKNOWN.to_owned()));
    }
    let mut document = document(paths)?;
    let Some(track) = document.tracks.iter_mut().find(|row| row.id == id) else {
        return Err(YoutubeError::Library(TRACK_UNKNOWN.to_owned()));
    };
    track.on_watch = true;
    if let Some(name) = watch_file.map(str::trim).filter(|name| !name.is_empty()) {
        track.watch_file = Some(name.to_owned());
    }
    save(paths, &document.tracks)?;
    Ok(summary(document.tracks))
}

/// Recomputes `onWatch` for every row against the cached watch music library.
///
/// The recorded watch file name wins; otherwise normalized title **and** artist must both match.
/// A row that no longer matches becomes off-watch but keeps its recorded name, so a later exact
/// match still works. An unsynced snapshot leaves every row unchanged and writes nothing.
///
/// # Errors
///
/// The read/write failures of [`load`] and [`save`].
pub fn reconcile_on_watch(
    paths: &LibraryPaths,
    watch: &MusicLibrary,
) -> Result<LibrarySummary, YoutubeError> {
    let mut document = document(paths)?;
    if !watch.synced {
        return Ok(summary(document.tracks));
    }
    let mut changed = false;
    for track in &mut document.tracks {
        match find_on_watch(track, watch) {
            Some(found) => {
                if !track.on_watch {
                    track.on_watch = true;
                    changed = true;
                }
                if !found.file.is_empty()
                    && track.watch_file.as_deref() != Some(found.file.as_str())
                {
                    track.watch_file = Some(found.file.clone());
                    changed = true;
                }
            }
            None => {
                if track.on_watch {
                    track.on_watch = false;
                    changed = true;
                }
            }
        }
    }
    if changed {
        save(paths, &document.tracks)?;
    }
    Ok(summary(document.tracks))
}

/// Creates the library root and `files/`, both 0700, when they do not exist yet.
pub(super) fn ensure_directories(paths: &LibraryPaths) -> Result<(), YoutubeError> {
    for directory in [paths.root().to_path_buf(), paths.files()] {
        if directory.exists() {
            continue;
        }
        fs::create_dir_all(&directory)
            .map_err(|_| YoutubeError::Library(MANIFEST_UNWRITABLE.to_owned()))?;
        set_directory_mode(&directory);
    }
    Ok(())
}

/// Sets mode 0600 on a library file where the platform has POSIX permissions.
pub(super) fn set_file_mode(path: &Path) {
    set_mode(path, 0o600);
}

fn document(paths: &LibraryPaths) -> Result<ManifestDocument, YoutubeError> {
    let text = match fs::read_to_string(paths.manifest()) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ManifestDocument::default());
        }
        Err(_) => return Err(YoutubeError::Library(MANIFEST_UNREADABLE.to_owned())),
    };
    match serde_json::from_str::<ManifestDocument>(&text) {
        Ok(document) if document.version == MANIFEST_VERSION => Ok(document),
        Ok(_) => {
            recover_corrupt(paths, "its version is not supported");
            Ok(ManifestDocument::default())
        }
        Err(_) => {
            recover_corrupt(paths, "it is not valid JSON");
            Ok(ManifestDocument::default())
        }
    }
}

/// Moves an unreadable index aside so the next write starts clean, and logs without a path.
fn recover_corrupt(paths: &LibraryPaths, reason: &str) {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let sequence = TEMPORARY_COUNTER.fetch_add(1, Ordering::Relaxed);
    let backup = paths
        .root()
        .join(format!("manifest.json.corrupt-{millis}-{sequence}.json"));
    match fs::rename(paths.manifest(), &backup) {
        Ok(()) => tracing::warn!(
            reason,
            "the YouTube library index was unreadable; it was backed up and an empty library was started"
        ),
        Err(error) => tracing::warn!(
            reason,
            %error,
            "the YouTube library index was unreadable and could not be backed up; an empty library was started"
        ),
    }
}

fn temporary_manifest(paths: &LibraryPaths) -> PathBuf {
    let sequence = TEMPORARY_COUNTER.fetch_add(1, Ordering::Relaxed);
    paths.root().join(format!(
        "manifest.json.{}-{sequence}.tmp",
        std::process::id()
    ))
}

fn write_manifest(temporary: &Path, paths: &LibraryPaths, text: &[u8]) -> Result<(), io::Error> {
    {
        let mut file = fs::File::create(temporary)?;
        set_file_mode(temporary);
        file.write_all(text)?;
        file.sync_all()?;
    }
    fs::rename(temporary, paths.manifest())
}

fn move_into_library(finished: &Path, destination: &Path) -> Result<(), YoutubeError> {
    match fs::rename(finished, destination) {
        Ok(()) => Ok(()),
        // The cache and the library normally share the app data directory. A caller that passes a
        // file from another volume still gets a finished file, just not with one atomic rename.
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            fs::copy(finished, destination)
                .and_then(|_| fs::remove_file(finished))
                .map(|_| ())
                .map_err(|_| YoutubeError::Library(TRACK_NOT_ADDED.to_owned()))
        }
        Err(_) => Err(YoutubeError::Library(TRACK_NOT_ADDED.to_owned())),
    }
}

fn validate_track(track: &LibraryTrack) -> Result<(), YoutubeError> {
    if !is_valid_id(&track.id) {
        return Err(YoutubeError::Library(TRACK_UNKNOWN.to_owned()));
    }
    if !is_supported_format(&track.format) {
        return Err(YoutubeError::Library(TRACK_FORMAT_UNSUPPORTED.to_owned()));
    }
    Ok(())
}

fn is_supported_format(format: &str) -> bool {
    TRACK_FORMATS.contains(&format) && format == format.to_ascii_lowercase()
}

fn upsert(tracks: &mut Vec<LibraryTrack>, track: LibraryTrack) {
    match tracks.iter_mut().find(|row| row.id == track.id) {
        Some(row) => *row = track,
        None => tracks.push(track),
    }
}

/// `downloadedAt` descending; a timestamp that does not parse sorts by the raw string.
fn sort_newest_first(tracks: &mut [LibraryTrack]) {
    tracks.sort_by(|left, right| {
        match (
            chrono::DateTime::parse_from_rfc3339(&left.downloaded_at),
            chrono::DateTime::parse_from_rfc3339(&right.downloaded_at),
        ) {
            (Ok(left), Ok(right)) => right.cmp(&left),
            _ => right.downloaded_at.cmp(&left.downloaded_at),
        }
    });
}

fn summary(tracks: Vec<LibraryTrack>) -> LibrarySummary {
    let total_bytes = tracks
        .iter()
        .map(|track| track.size_bytes)
        .fold(0_u64, u64::saturating_add);
    LibrarySummary {
        tracks,
        total_bytes,
    }
}

/// The watch's row for one library track, by recorded file name and then by title + artist.
fn find_on_watch<'a>(track: &LibraryTrack, watch: &'a MusicLibrary) -> Option<&'a MusicTrackInfo> {
    let recorded = track
        .watch_file
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty());
    if let Some(recorded) = recorded
        && let Some(found) = watch
            .tracks
            .iter()
            .find(|row| !row.file.is_empty() && row.file == recorded)
    {
        return Some(found);
    }
    let title = normalize_match(&track.title);
    if title.is_empty() {
        return None;
    }
    let artist = normalize_match(&track.artist);
    watch
        .tracks
        .iter()
        .find(|row| normalize_match(&row.title) == title && normalize_match(&row.artist) == artist)
}

/// Case-insensitive, whitespace-collapsed text for the title/artist fallback match.
fn normalize_match(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

#[cfg(unix)]
fn set_directory_mode(path: &Path) {
    set_mode(path, 0o700);
}

#[cfg(not(unix))]
fn set_directory_mode(_path: &Path) {}

/// Sets POSIX permissions where the platform has them.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;

    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::dto::{MusicLibrary, MusicTrackInfo, PlaylistInfo};
    use crate::providers::youtube::YoutubeSourceKind;

    fn track(id: &str, title: &str, at: &str) -> LibraryTrack {
        LibraryTrack {
            id: id.to_owned(),
            title: title.to_owned(),
            artist: "Neon Ferry".to_owned(),
            duration_seconds: Some(214),
            size_bytes: 0,
            format: "mp3".to_owned(),
            source: YoutubeSourceKind::Youtube,
            playlist_title: Some("Example Playlist".to_owned()),
            downloaded_at: at.to_owned(),
            on_watch: false,
            watch_file: None,
        }
    }

    fn paths(directory: &tempfile::TempDir) -> LibraryPaths {
        LibraryPaths::new(directory.path().join("music-library"))
    }

    fn source_file(directory: &tempfile::TempDir, name: &str, bytes: &[u8]) -> PathBuf {
        let cache = directory.path().join("youtube-cache");
        fs::create_dir_all(&cache).expect("cache directory");
        let path = cache.join(name);
        fs::write(&path, bytes).expect("source file");
        path
    }

    fn watch(tracks: Vec<MusicTrackInfo>, synced: bool) -> MusicLibrary {
        MusicLibrary {
            tracks,
            playlists: Vec::<PlaylistInfo>::new(),
            formats: vec!["mp3".to_owned()],
            max_tracks: Some(100),
            available_space_mb: Some(4_198),
            frame_count: 1,
            synced,
            read_at: "2026-11-23T10:00:00+01:00".to_owned(),
            incomplete: false,
        }
    }

    fn watch_track(title: &str, artist: &str, file: &str) -> MusicTrackInfo {
        MusicTrackInfo {
            index: Some(1),
            title: title.to_owned(),
            artist: artist.to_owned(),
            file: file.to_owned(),
        }
    }

    #[test]
    fn a_missing_manifest_is_an_empty_library() {
        let directory = tempfile::tempdir().expect("temp dir");
        let summary = load(&paths(&directory)).expect("empty library");
        assert!(summary.tracks.is_empty());
        assert_eq!(summary.total_bytes, 0);
    }

    #[test]
    fn the_manifest_round_trips_with_the_newest_download_first() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        insert(
            &paths,
            track("olderTrack1", "Older", "2026-11-21T09:00:00+01:00"),
        )
        .expect("insert old");
        insert(
            &paths,
            track("newerTrack1", "Newer", "2026-11-23T09:00:00+01:00"),
        )
        .expect("insert new");

        let summary = load(&paths).expect("load");
        assert_eq!(summary.tracks.len(), 2);
        assert_eq!(summary.tracks[0].id, "newerTrack1");
        assert_eq!(summary.tracks[1].id, "olderTrack1");
        assert_eq!(
            summary.total_bytes,
            summary.tracks.iter().map(|t| t.size_bytes).sum::<u64>()
        );

        let document: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(paths.manifest()).expect("manifest"))
                .expect("json");
        assert_eq!(document["version"], MANIFEST_VERSION);
        assert_eq!(document["tracks"][0]["id"], "newerTrack1");
        assert!(document["tracks"][0]["onWatch"].is_boolean());
    }

    #[test]
    fn a_failed_rename_leaves_no_temporary_behind() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        fs::create_dir_all(paths.manifest()).expect("a directory where the manifest belongs");

        assert!(
            save(
                &paths,
                &[track("oneTrack001", "One", "2026-11-22T09:00:00+01:00")]
            )
            .is_err()
        );
        let leftovers: Vec<String> = fs::read_dir(paths.root())
            .expect("library root")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temporaries left: {leftovers:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_write_keeps_the_previous_manifest() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        let one = track("oneTrack001", "One", "2026-11-22T09:00:00+01:00");
        save(&paths, std::slice::from_ref(&one)).expect("first save");

        fs::set_permissions(paths.root(), fs::Permissions::from_mode(0o500))
            .expect("make the root read-only");
        let result = save(
            &paths,
            &[
                one,
                track("twoTrack002", "Two", "2026-11-23T09:00:00+01:00"),
            ],
        );
        fs::set_permissions(paths.root(), fs::Permissions::from_mode(0o700))
            .expect("restore the root");

        assert!(result.is_err(), "a read-only root must fail the write");
        let summary = load(&paths).expect("the previous manifest");
        assert_eq!(summary.tracks.len(), 1);
        assert_eq!(summary.tracks[0].id, "oneTrack001");
    }

    #[test]
    fn a_corrupt_manifest_is_backed_up_and_the_library_starts_empty() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        fs::create_dir_all(paths.root()).expect("library root");
        fs::write(paths.manifest(), "{not json").expect("corrupt manifest");

        let summary = load(&paths).expect("a corrupt manifest never fails the panel");
        assert!(summary.tracks.is_empty());

        let backups: Vec<PathBuf> = fs::read_dir(paths.root())
            .expect("library root")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(std::ffi::OsStr::to_str)
                    .is_some_and(|name| name.starts_with("manifest.json.corrupt-"))
            })
            .collect();
        assert_eq!(backups.len(), 1, "the bad index is preserved");
        assert_eq!(
            fs::read_to_string(&backups[0]).expect("backup"),
            "{not json"
        );
        assert!(!paths.manifest().exists(), "the corrupt index moved aside");
    }

    #[test]
    fn an_unknown_version_is_backed_up_too() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        fs::create_dir_all(paths.root()).expect("library root");
        fs::write(paths.manifest(), r#"{"version":99,"tracks":[]}"#).expect("future manifest");

        assert!(load(&paths).expect("empty library").tracks.is_empty());
        let names: Vec<String> = fs::read_dir(paths.root())
            .expect("library root")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names
                .iter()
                .any(|name| name.starts_with("manifest.json.corrupt-")),
            "an unknown-version index is moved aside: {names:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_library_is_0700_and_its_files_are_0600() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        let source = source_file(&directory, "oneTrack001.mp3", b"first bytes");
        add_track(
            &paths,
            &source,
            track("oneTrack001", "One", "2026-11-22T09:00:00+01:00"),
        )
        .expect("add track");

        let mode = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode(paths.root()), 0o700);
        assert_eq!(mode(&paths.files()), 0o700);
        assert_eq!(mode(&paths.manifest()), 0o600);
        assert_eq!(mode(&paths.file_for("oneTrack001", "mp3")), 0o600);
        assert!(!source.exists(), "the finished file was moved, not copied");
    }

    #[test]
    fn adding_the_same_id_twice_keeps_one_row_and_one_file() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        let first = source_file(&directory, "first.mp3", b"first bytes");
        add_track(
            &paths,
            &first,
            track("oneTrack001", "First title", "2026-11-22T09:00:00+01:00"),
        )
        .expect("first add");

        let second = source_file(&directory, "second.mp3", b"second, longer bytes");
        let mut replacement = track(
            "oneTrack001",
            "Replacement title",
            "2026-11-23T09:00:00+01:00",
        );
        replacement.size_bytes = 999;
        let summary = add_track(&paths, &second, replacement).expect("second add");

        assert_eq!(summary.tracks.len(), 1);
        assert_eq!(summary.tracks[0].title, "Replacement title");
        assert_eq!(summary.tracks[0].size_bytes, 20, "the real size wins");
        let files: Vec<_> = fs::read_dir(paths.files())
            .expect("files directory")
            .collect();
        assert_eq!(files.len(), 1, "one id keeps one file");
        assert_eq!(
            fs::read(paths.file_for("oneTrack001", "mp3")).expect("file"),
            b"second, longer bytes"
        );
    }

    #[test]
    fn insert_replaces_a_row_instead_of_duplicating_it() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        insert(
            &paths,
            track("oneTrack001", "First", "2026-11-22T09:00:00+01:00"),
        )
        .expect("first insert");
        let summary = insert(
            &paths,
            track("oneTrack001", "Second", "2026-11-23T09:00:00+01:00"),
        )
        .expect("second insert");
        assert_eq!(summary.tracks.len(), 1);
        assert_eq!(summary.tracks[0].title, "Second");
    }

    #[test]
    fn delete_removes_the_file_and_tolerates_missing_files_and_unknown_ids() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        let one = source_file(&directory, "one.mp3", b"one");
        add_track(
            &paths,
            &one,
            track("oneTrack001", "One", "2026-11-22T09:00:00+01:00"),
        )
        .expect("add one");
        let two = source_file(&directory, "two.mp3", b"two");
        add_track(
            &paths,
            &two,
            track("twoTrack002", "Two", "2026-11-23T09:00:00+01:00"),
        )
        .expect("add two");

        fs::remove_file(paths.file_for("twoTrack002", "mp3")).expect("lose the second file");

        let summary = delete(
            &paths,
            &[
                "oneTrack001".to_owned(),
                "missing001".to_owned(),
                "../escape".to_owned(),
                String::new(),
            ],
        )
        .expect("delete");
        assert_eq!(summary.tracks.len(), 1);
        assert_eq!(summary.tracks[0].id, "twoTrack002");
        assert!(!paths.file_for("oneTrack001", "mp3").exists());
        assert!(!directory.path().join("escape.mp3").exists());

        let summary = delete(&paths, &["twoTrack002".to_owned()]).expect("delete the broken row");
        assert!(summary.tracks.is_empty());
        assert!(load(&paths).expect("load").tracks.is_empty());
    }

    #[test]
    fn an_id_that_is_not_a_token_is_refused_or_ignored() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);

        for id in ["", "../escape", "a/b", "a.b", "with space", &"a".repeat(65)] {
            let source = source_file(&directory, "source.mp3", b"bytes");
            let mut bad = track(id, "Bad", "2026-11-22T09:00:00+01:00");
            bad.id = id.to_owned();
            assert!(add_track(&paths, &source, bad).is_err(), "refuse id {id:?}");
            assert!(insert(&paths, track(id, "Bad", "2026-11-22T09:00:00+01:00")).is_err());
        }
        assert!(load(&paths).expect("load").tracks.is_empty());

        let summary = delete(&paths, &["../escape".to_owned(), "a/b".to_owned()])
            .expect("an invalid delete id is ignored");
        assert!(summary.tracks.is_empty());
    }

    #[test]
    fn add_track_refuses_empty_oversized_and_unsupported_files() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);

        let empty = source_file(&directory, "empty.mp3", b"");
        assert!(
            add_track(
                &paths,
                &empty,
                track("oneTrack001", "One", "2026-11-22T09:00:00+01:00")
            )
            .is_err()
        );

        let huge = source_file(&directory, "huge.mp3", b"start");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&huge)
            .expect("open huge fixture");
        file.set_len(MAX_TRACK_BYTES + 1).expect("sparse file");
        drop(file);
        assert!(
            add_track(
                &paths,
                &huge,
                track("oneTrack001", "One", "2026-11-22T09:00:00+01:00")
            )
            .is_err()
        );

        let source = source_file(&directory, "source.ogg", b"bytes");
        let mut unsupported = track("oneTrack001", "One", "2026-11-22T09:00:00+01:00");
        unsupported.format = "ogg".to_owned();
        assert!(add_track(&paths, &source, unsupported).is_err());

        assert!(
            add_track(
                &paths,
                &directory.path().join("missing.mp3"),
                track("oneTrack001", "One", "2026-11-22T09:00:00+01:00")
            )
            .is_err()
        );
        assert!(!paths.file_for("oneTrack001", "mp3").exists());
    }

    #[test]
    fn on_watch_matches_the_recorded_name_then_title_and_artist() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);

        let mut recorded = track("recorded001", "Stored Title", "2026-11-22T09:00:00+01:00");
        recorded.on_watch = true;
        recorded.watch_file = Some("3f6c1f9e-0000-4000-8000-000000000001.mp3".to_owned());
        insert(&paths, recorded).expect("recorded row");

        insert(
            &paths,
            track(
                "fallback002",
                "Glass   Harbour",
                "2026-11-23T09:00:00+01:00",
            ),
        )
        .expect("fallback row");

        let mut gone = track("goneTrack03", "Gone", "2026-11-21T09:00:00+01:00");
        gone.on_watch = true;
        gone.watch_file = Some("old-name.wav".to_owned());
        insert(&paths, gone).expect("gone row");

        let snapshot = watch(
            vec![
                // Same stored file, different title: the recorded name wins.
                watch_track(
                    "A different title",
                    "An unrelated artist",
                    "3f6c1f9e-0000-4000-8000-000000000001.mp3",
                ),
                // Case and whitespace differ: the normalized title + artist match.
                watch_track("glass harbour", "NEON   FERRY", "low-tide.mp3"),
            ],
            true,
        );

        let summary = reconcile_on_watch(&paths, &snapshot).expect("reconcile");
        let by_id = |id: &str| {
            summary
                .tracks
                .iter()
                .find(|track| track.id == id)
                .expect("track")
        };
        assert!(by_id("recorded001").on_watch);
        assert!(by_id("fallback002").on_watch);
        assert_eq!(
            by_id("fallback002").watch_file.as_deref(),
            Some("low-tide.mp3")
        );
        assert!(!by_id("goneTrack03").on_watch, "deleted on the watch");

        // The reconciliation is persisted, not only returned.
        let reloaded = load(&paths).expect("reload");
        assert_eq!(
            reloaded
                .tracks
                .iter()
                .find(|track| track.id == "fallback002")
                .and_then(|track| track.watch_file.clone())
                .as_deref(),
            Some("low-tide.mp3")
        );
    }

    #[test]
    fn an_unsynced_snapshot_changes_nothing() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        let mut row = track("oneTrack001", "One", "2026-11-22T09:00:00+01:00");
        row.on_watch = true;
        insert(&paths, row).expect("row");
        let before = fs::read_to_string(paths.manifest()).expect("manifest");

        let summary =
            reconcile_on_watch(&paths, &watch(Vec::new(), false)).expect("reconcile unsynced");
        assert!(
            summary.tracks[0].on_watch,
            "an unsynced area is not an empty one"
        );
        assert_eq!(
            fs::read_to_string(paths.manifest()).expect("manifest"),
            before,
            "nothing was rewritten"
        );
    }

    #[test]
    fn mark_uploaded_records_the_watch_file_name() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        insert(
            &paths,
            track("oneTrack001", "One", "2026-11-22T09:00:00+01:00"),
        )
        .expect("row");

        let summary =
            mark_uploaded(&paths, "oneTrack001", Some("uuid-example.mp3")).expect("mark uploaded");
        assert!(summary.tracks[0].on_watch);
        assert_eq!(
            summary.tracks[0].watch_file.as_deref(),
            Some("uuid-example.mp3")
        );

        let summary = mark_uploaded(&paths, "oneTrack001", None).expect("mark without a name");
        assert!(summary.tracks[0].on_watch);
        assert_eq!(
            summary.tracks[0].watch_file.as_deref(),
            Some("uuid-example.mp3"),
            "a missing name keeps the last recorded one"
        );

        assert!(mark_uploaded(&paths, "missing001", None).is_err());
        assert!(mark_uploaded(&paths, "../escape", None).is_err());
    }

    #[test]
    fn a_hand_edited_format_is_never_used_as_a_path() {
        let directory = tempfile::tempdir().expect("temp dir");
        let paths = paths(&directory);
        fs::create_dir_all(paths.files().join("oneTrack001.mp3")).expect("a directory in files/");
        let unrelated = paths.root().join("credentials.json");
        fs::write(&unrelated, b"not a library file").expect("unrelated file");
        fs::write(
            paths.manifest(),
            r#"{"version":1,"tracks":[{"id":"oneTrack001","title":"One","artist":"Neon Ferry","durationSeconds":null,"sizeBytes":0,"format":"mp3/../../credentials.json","source":"youtube","playlistTitle":null,"downloadedAt":"2026-11-22T09:00:00+01:00","onWatch":false,"watchFile":null}]}"#,
        )
        .expect("hand-edited manifest");

        let summary = delete(&paths, &["oneTrack001".to_owned()]).expect("delete the row");
        assert!(summary.tracks.is_empty());
        assert_eq!(
            fs::read(&unrelated).expect("the unrelated file"),
            b"not a library file",
            "a format from the index is never turned into a path"
        );
    }
}
