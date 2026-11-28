//! Raw area cache and sync log, stored beside the SQLite database.
//!
//! The store owns the typed records the dashboard queries (per-minute activity, sleep periods,
//! workouts, tracks, P2P rows, the three typed snapshots, per-workout pace/SpO₂/sections, TruSleep
//! nights and stress intervals). Several view-model fields still come from area documents that
//! have no table in the store — the device identity document, the capability map, alarms,
//! contacts, watchfaces, apps and music. Those documents are kept verbatim as JSON under
//! `<data dir>/desktop-cache/<device>/<area>.json`, next to `store.sqlite3`, so a restart keeps the
//! device screen and the sync history usable without re-reading the watch. The durable import
//! reads the cache but never deletes it.
//!
//! Nothing here is secret beyond what the store already holds: the files are created with mode
//! 0600 in a 0700 directory, like the database.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::Serialize;
use serde_json::Value;

use crate::dto::SyncRun;

/// Directory under the store's data directory.
pub(crate) const CACHE_DIRECTORY: &str = "desktop-cache";
/// File holding the recent sync runs.
const SYNC_LOG_FILE: &str = "sync-log";
/// File holding the watch's answer to this Mac's saved pairing.
const PAIRING_FILE: &str = "pairing";
/// How many runs the log keeps.
pub const SYNC_LOG_LIMIT: usize = 20;

/// One watch's cached area documents and sync history.
#[derive(Debug, Clone)]
pub struct AreaCache {
    root: PathBuf,
}

/// The watch's explicit rejection of this Mac's saved pairing.
///
/// The credential file only proves that a verified credential exists, not that the watch still
/// accepts it. This marker records the rejection a sync, upload or pair saw, so the device list and
/// the shell can keep saying "pairing rejected" after a relaunch. It holds no credential, account
/// or address data: the file name is already keyed by the device directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingRejection {
    /// When the rejection was observed, ISO 8601 with the machine's offset.
    pub rejected_at: String,
}

impl AreaCache {
    /// A cache rooted at `<data dir>/desktop-cache/<device>`.
    #[must_use]
    pub fn new(data_dir: &Path, device_address: &str) -> Self {
        Self {
            root: data_dir
                .join(CACHE_DIRECTORY)
                .join(sanitize(device_address)),
        }
    }

    /// Reads one area document.
    ///
    /// # Errors
    ///
    /// [`io::Error`] when the file exists but cannot be read, and the JSON error when it is not a
    /// document.
    pub fn read(&self, area: &str) -> Result<Option<Value>, CacheError> {
        let path = self.root.join(format!("{}.json", sanitize(area)));
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(CacheError::Io { path, source }),
        };
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|source| CacheError::Json { path, source })
    }

    /// Writes one area document.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] or [`CacheError::Json`].
    pub fn write<T: Serialize>(&self, area: &str, value: &T) -> Result<(), CacheError> {
        fs::create_dir_all(&self.root).map_err(|source| CacheError::Io {
            path: self.root.clone(),
            source,
        })?;
        set_mode(&self.root, 0o700);
        let path = self.root.join(format!("{}.json", sanitize(area)));
        let text = serde_json::to_string(value).map_err(|source| CacheError::Json {
            path: path.clone(),
            source,
        })?;
        fs::write(&path, text).map_err(|source| CacheError::Io {
            path: path.clone(),
            source,
        })?;
        set_mode(&path, 0o600);
        Ok(())
    }

    /// When the area document was last written, in epoch milliseconds.
    ///
    /// [`write`](Self::write) is the only writer, and a failed area is never persisted, so this is
    /// the time of the last successful read of that area — not the time a screen asks for it. It is
    /// `None` when the document is absent or the filesystem does not report a modification time.
    #[must_use]
    pub fn modified(&self, area: &str) -> Option<i64> {
        let path = self.root.join(format!("{}.json", sanitize(area)));
        let modified = fs::metadata(path).ok()?.modified().ok()?;
        modified
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
    }

    /// A cheap identity for one area document: its modification time and byte length.
    ///
    /// The durable import stores this beside the rows it recovered, so an unchanged cache costs
    /// two metadata calls instead of a parse. A missing document is a stable `"absent"`.
    #[must_use]
    pub fn fingerprint(&self, area: &str) -> String {
        let path = self.root.join(format!("{}.json", sanitize(area)));
        let Ok(metadata) = fs::metadata(path) else {
            return "absent".to_owned();
        };
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or_default();
        format!("{modified}:{}", metadata.len())
    }

    /// The file one area document lives in, for tests that need to touch it.
    #[cfg(test)]
    pub(crate) fn document_path(&self, area: &str) -> PathBuf {
        self.root.join(format!("{}.json", sanitize(area)))
    }

    /// Reads the sync history, oldest first.
    #[must_use]
    pub fn sync_log(&self) -> Vec<SyncRun> {
        let path = self.root.join(format!("{}.json", sanitize(SYNC_LOG_FILE)));
        fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<SyncRun>>(&text).ok())
            .unwrap_or_default()
    }

    /// Prepends `run` and keeps the newest [`SYNC_LOG_LIMIT`] entries.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] or [`CacheError::Json`].
    pub fn append_sync_run(&self, run: &SyncRun) -> Result<(), CacheError> {
        let mut runs = self.sync_log();
        runs.insert(0, run.clone());
        runs.truncate(SYNC_LOG_LIMIT);
        self.write(SYNC_LOG_FILE, &runs)
    }

    /// The saved pairing rejection for this watch, when one was recorded.
    ///
    /// An unreadable or malformed marker reads as "no rejection": the credential file remains the
    /// authority for whether a pairing is saved, and a corrupt flag must not invent a problem.
    #[must_use]
    pub fn pairing_rejection(&self) -> Option<PairingRejection> {
        let value = self.read(PAIRING_FILE).ok()??;
        serde_json::from_value(value).ok()
    }

    /// Records that the watch rejected this Mac's saved pairing at `rejected_at`.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] or [`CacheError::Json`].
    pub fn record_pairing_rejection(&self, rejected_at: &str) -> Result<(), CacheError> {
        self.write(
            PAIRING_FILE,
            &PairingRejection {
                rejected_at: rejected_at.to_owned(),
            },
        )
    }

    /// Forgets a recorded rejection, after the pairing was accepted again.
    ///
    /// A missing file is already the desired state and is not an error.
    ///
    /// # Errors
    ///
    /// [`CacheError::Io`] when the file exists but cannot be removed.
    pub fn clear_pairing_rejection(&self) -> Result<(), CacheError> {
        let path = self.root.join(format!("{}.json", sanitize(PAIRING_FILE)));
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(CacheError::Io { path, source }),
        }
    }
}

/// A cache file failed.
#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// The file or directory could not be read or written.
    #[error("{} could not be accessed: {source}", path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The document was not valid JSON.
    #[error("{} is not valid JSON: {source}", path.display())]
    Json {
        /// Path that failed.
        path: PathBuf,
        /// Serde error.
        #[source]
        source: serde_json::Error,
    },
}

impl CacheError {
    /// Short text for a command error.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::Io { source, .. } => source.to_string(),
            Self::Json { source, .. } => source.to_string(),
        }
    }
}

/// Placeholder for an empty, current-directory or parent-directory name.
///
/// The value is a single safe component: it never names a directory and never escapes the cache
/// root.
const SANITIZED_PLACEHOLDER: &str = "_unsafe_name_";

/// Replaces path separators and other unsafe characters.
///
/// `""`, `"."` and `".."` become [`SANITIZED_PLACEHOLDER`]: joined with `format!("{}.json", …)`
/// they would otherwise produce names such as `..json`, and a future join without the suffix would
/// walk out of the cache root.
fn sanitize(name: &str) -> String {
    if matches!(name, "" | "." | "..") {
        return SANITIZED_PLACEHOLDER.to_owned();
    }
    name.chars()
        .map(|character| match character {
            '/' | '\\' | ':' | '\0' => '-',
            other => other,
        })
        .collect()
}

/// Sets POSIX permissions where the platform has them.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

/// Permissions are not modelled on non-Unix platforms.
#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use super::*;

    #[test]
    fn modified_reports_when_a_document_was_written() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = AreaCache::new(directory.path(), "AA:BB:CC:DD:EE:FF");
        cache
            .write("music", &serde_json::json!({ "tracks": [] }))
            .expect("write");
        let path = cache.document_path("music");
        let file = fs::OpenOptions::new()
            .write(true)
            .open(&path)
            .expect("open document");
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000))
            .expect("set mtime");

        assert_eq!(cache.modified("music"), Some(1_700_000_000_000));
        assert_eq!(cache.modified("sleep"), None, "no document, no time");
    }

    #[test]
    fn a_pairing_rejection_round_trips_and_clears() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = AreaCache::new(directory.path(), "AA:BB:CC:DD:EE:FF");
        assert_eq!(cache.pairing_rejection(), None);

        cache
            .record_pairing_rejection("2026-11-24T09:30:00+01:00")
            .expect("record rejection");
        assert_eq!(
            cache.pairing_rejection(),
            Some(PairingRejection {
                rejected_at: "2026-11-24T09:30:00+01:00".to_owned(),
            })
        );

        cache.clear_pairing_rejection().expect("clear rejection");
        assert_eq!(cache.pairing_rejection(), None);
        cache
            .clear_pairing_rejection()
            .expect("clearing an absent marker is not an error");
    }

    #[test]
    fn a_pairing_rejection_belongs_to_one_watch_only() {
        let directory = tempfile::tempdir().expect("temp dir");
        let rejected = AreaCache::new(directory.path(), "AA:BB:CC:DD:EE:FF");
        let healthy = AreaCache::new(directory.path(), "11:22:33:44:55:66");

        rejected
            .record_pairing_rejection("2026-11-24T09:30:00+01:00")
            .expect("record rejection");

        assert!(rejected.pairing_rejection().is_some());
        assert_eq!(
            healthy.pairing_rejection(),
            None,
            "another watch's marker is not borrowed"
        );
    }

    #[test]
    fn traversal_and_empty_names_are_replaced_with_a_safe_component() {
        assert_eq!(sanitize(""), SANITIZED_PLACEHOLDER);
        assert_eq!(sanitize("."), SANITIZED_PLACEHOLDER);
        assert_eq!(sanitize(".."), SANITIZED_PLACEHOLDER);
        assert_eq!(sanitize("../../escape"), "..-..-escape");
        assert_eq!(sanitize("AA:BB:CC:DD:EE:FF"), "AA-BB-CC-DD-EE-FF");
    }

    #[test]
    fn an_unsafe_device_name_stays_under_the_cache_root() {
        let directory = tempfile::tempdir().expect("temp dir");
        for device in ["", ".", "..", "../../escape"] {
            let cache = AreaCache::new(directory.path(), device);
            assert!(
                cache
                    .root
                    .starts_with(directory.path().join(CACHE_DIRECTORY)),
                "{device:?} escaped the cache root: {}",
                cache.root.display()
            );
            assert!(
                cache.document_path("music").starts_with(&cache.root),
                "{device:?} escaped the device directory"
            );
        }
    }
}
