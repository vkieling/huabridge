//! Raw area cache and sync log, stored beside the SQLite database.
//!
//! The store owns the typed records the dashboard queries (per-minute activity, sleep periods,
//! workouts, tracks, P2P rows) and the three typed snapshots. Several view-model fields come from
//! area documents that have no table in the store — the device identity document, the capability
//! map, alarms, contacts, the TruSleep dictionary, stress entries and the workout pace/section
//! extras. Those documents are kept verbatim as JSON under
//! `<data dir>/desktop-cache/<device>/<area>.json`, next to `store.sqlite3`, so a restart keeps the
//! device screen and the sync history usable without re-reading the watch.
//!
//! Nothing here is secret beyond what the store already holds: the files are created with mode
//! 0600 in a 0700 directory, like the database.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::Value;

use crate::dto::SyncRun;

/// Directory under the store's data directory.
const CACHE_DIRECTORY: &str = "desktop-cache";
/// File holding the recent sync runs.
const SYNC_LOG_FILE: &str = "sync-log";
/// How many runs the log keeps.
pub const SYNC_LOG_LIMIT: usize = 20;

/// One watch's cached area documents and sync history.
#[derive(Debug, Clone)]
pub struct AreaCache {
    root: PathBuf,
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

/// Replaces path separators and other unsafe characters.
fn sanitize(name: &str) -> String {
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
