//! Local replay of the user's own captures and raw files. Lane R.
//!
//! `--sim-files <dir>` points the simulator at one run written by `fetch`
//! (`docs/data/samples.md`: `<run>/meta.json` plus `<run>/raw/*.bin`) and serves the raw files
//! through the `2C`/`0A` responders instead of the generated ones. That lets the user re-parse
//! their own bytes after a parser change without a watch.
//!
//! Only the file names `docs/data/samples.md` lists are replayed; every other area and every other
//! file keeps the generated [`crate::dataset::SimDataset`]. The `since`/`until` pair from
//! `meta.json` dates the generated dataset, so the areas that are not replayed line up with the
//! bytes that are.
//!
//! Privacy: the values in `meta.json` (device name) and the contents of `raw/` are personal. This
//! module reads the time window and the file bytes and nothing else; it never logs a device name,
//! a file name or a file value. [`std::fmt::Debug`] for [`ReplayStore`] prints the window, the file
//! count and the byte total only, and [`PRIVACY_NOTICE`] is the one line the helper prints to the
//! user. Paths appear only in [`ReplayError`] messages, which the user typed.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde_json::Value;
use thiserror::Error;

/// One-line notice the helper prints when replay mode is enabled.
///
/// It deliberately names neither the directory nor any file: replay data is the user's health data
/// and must stay off shared logs, commits and issues.
pub const PRIVACY_NOTICE: &str =
    "replay: reading only your own raw files; this data is private, so do not share or commit it";

/// Raw file names every run may contain, from `docs/data/samples.md`.
pub const FIXED_FILES: [&str; 5] = [
    "sequence_data.bin",
    "rrisqi_data.bin",
    "ecg_analysis_data.bin",
    "sleep_state.bin",
    "sleep_data.bin",
];

/// Suffixes of the per-workout track files (`<number>_gps.bin`, `<number>_pdr.bin`).
pub const TRACK_SUFFIXES: [&str; 2] = ["_gps.bin", "_pdr.bin"];

/// Name of the run metadata file.
pub const META_FILE: &str = "meta.json";

/// Name of the directory the raw files live in.
pub const RAW_DIRECTORY: &str = "raw";

/// Replay mode refused to load a directory.
#[derive(Debug, Error)]
pub enum ReplayError {
    /// A path under the replay directory could not be read.
    #[error("replay: cannot read {path}: {source}")]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying filesystem error.
        source: std::io::Error,
    },
    /// The directory is inside the repository's checked-in `fixtures/`.
    #[error(
        "replay: refusing {path}: fixtures are checked in and shared; point --sim-files at \
         samples/<run> or samples/<run>/raw instead"
    )]
    Fixtures {
        /// Directory that was refused.
        path: PathBuf,
    },
    /// The run has no `meta.json`.
    #[error("replay: {path} has no meta.json; pass one run directory or its raw/ child")]
    MissingMeta {
        /// Directory that was passed.
        path: PathBuf,
    },
    /// The run has no `raw/` directory.
    #[error("replay: {path} has no raw/ directory")]
    MissingRaw {
        /// Directory that was passed.
        path: PathBuf,
    },
    /// `meta.json` is not valid JSON.
    #[error("replay: meta.json is not valid JSON: {source}")]
    MetaJson {
        /// Parser error; its message names a line and column, never a value.
        #[source]
        source: serde_json::Error,
    },
    /// `meta.json` lacks a field replay needs.
    #[error("replay: meta.json has no {field} field")]
    MetaField {
        /// Missing field name.
        field: &'static str,
    },
    /// A `meta.json` timestamp is neither ISO 8601 nor epoch seconds.
    #[error("replay: meta.json {field} is not an ISO 8601 timestamp or epoch seconds")]
    MetaTimestamp {
        /// Field name.
        field: &'static str,
    },
    /// `since` is not before `until`.
    #[error("replay: meta.json since must be before until")]
    WindowOrder,
    /// The raw directory holds none of the known file names.
    #[error("replay: {path} holds none of the known raw files")]
    Empty {
        /// Raw directory that was passed.
        path: PathBuf,
    },
}

/// Raw files of one `fetch` run, served by the file responders.
///
/// Constructed by [`ReplayStore::load`] (repository root taken from this crate's manifest) or
/// [`ReplayStore::load_with_root`] (explicit root, for embedders and tests).
#[derive(Clone)]
pub struct ReplayStore {
    since: DateTime<Utc>,
    until: DateTime<Utc>,
    files: BTreeMap<String, Vec<u8>>,
    total_bytes: usize,
}

impl std::fmt::Debug for ReplayStore {
    /// Counts and sizes only: file names, device names and contents stay out of logs.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReplayStore")
            .field("files", &self.files.len())
            .field("bytes", &self.total_bytes)
            .field("since", &self.since)
            .field("until", &self.until)
            .finish()
    }
}

impl ReplayStore {
    /// Loads one run directory or its `raw/` child, refusing `fixtures/`.
    ///
    /// # Errors
    ///
    /// [`ReplayError`] when the directory is inside this repository's `fixtures/`, has no
    /// `meta.json`, has no `raw/` directory, holds no known raw file, or `meta.json` carries no
    /// usable `since`/`until` window.
    pub fn load(directory: impl AsRef<Path>) -> Result<Self, ReplayError> {
        // `CARGO_MANIFEST_DIR` is `crates/huabridge-sim`; the repository root holds `fixtures/`.
        let repository_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        Self::load_with_root(directory, &repository_root)
    }

    /// Loads one run directory with an explicit repository root for the `fixtures/` check.
    ///
    /// `repository_root` must be the directory that contains `fixtures/` and `crates/`.
    ///
    /// # Errors
    ///
    /// Same as [`ReplayStore::load`].
    pub fn load_with_root(
        directory: impl AsRef<Path>,
        repository_root: &Path,
    ) -> Result<Self, ReplayError> {
        let directory = directory.as_ref();
        let run = fs::canonicalize(directory).map_err(|source| ReplayError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
        let fixtures = repository_root.join("fixtures");
        let fixtures = fs::canonicalize(&fixtures).unwrap_or(fixtures);
        if run.starts_with(&fixtures) {
            return Err(ReplayError::Fixtures { path: run });
        }

        let raw_directory = if run.join(RAW_DIRECTORY).is_dir() {
            run.join(RAW_DIRECTORY)
        } else if run.file_name().is_some_and(|name| name == RAW_DIRECTORY) {
            run.clone()
        } else {
            return Err(ReplayError::MissingRaw { path: run });
        };
        // `meta.json` sits next to `raw/`; inside `raw/` it is one level up.
        let meta_path = if run.join(META_FILE).is_file() {
            run.join(META_FILE)
        } else if let Some(parent) = run.parent() {
            parent.join(META_FILE)
        } else {
            run.join(META_FILE)
        };
        if !meta_path.is_file() {
            return Err(ReplayError::MissingMeta { path: run });
        }
        let (since, until) = read_window(&meta_path)?;

        let entries = fs::read_dir(&raw_directory).map_err(|source| ReplayError::Io {
            path: raw_directory.clone(),
            source,
        })?;
        let mut files = BTreeMap::new();
        let mut total_bytes = 0_usize;
        for entry in entries {
            let entry = entry.map_err(|source| ReplayError::Io {
                path: raw_directory.clone(),
                source,
            })?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if !is_known_file(name) {
                continue;
            }
            let data = fs::read(&path).map_err(|source| ReplayError::Io {
                path: path.clone(),
                source,
            })?;
            total_bytes = total_bytes.saturating_add(data.len());
            files.insert(name.to_owned(), data);
        }
        if files.is_empty() {
            return Err(ReplayError::Empty {
                path: raw_directory,
            });
        }
        tracing::info!(
            files = files.len(),
            bytes = total_bytes,
            "loaded replay files from a local run"
        );
        Ok(Self {
            since,
            until,
            files,
            total_bytes,
        })
    }

    /// Start of the run's `since`/`until` window.
    #[must_use]
    pub fn since(&self) -> DateTime<Utc> {
        self.since
    }

    /// End of the run's `since`/`until` window.
    #[must_use]
    pub fn until(&self) -> DateTime<Utc> {
        self.until
    }

    /// Number of raw files replay serves.
    #[must_use]
    pub fn file_count(&self) -> usize {
        self.files.len()
    }

    /// Total bytes of every replayed file.
    #[must_use]
    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    /// Raw bytes for a request name, if this run captured them.
    ///
    /// `2C/01` asks for the TruSleep dictionary as `sequence_data` without a suffix
    /// (`docs/data/files.md`); the run stores it as `sequence_data.bin`, so both spellings match.
    #[must_use]
    pub fn file(&self, name: &str) -> Option<&[u8]> {
        if let Some(data) = self.files.get(name) {
            return Some(data);
        }
        let with_suffix = format!("{name}.bin");
        self.files.get(&with_suffix).map(Vec::as_slice)
    }
}

/// Reads `since` and `until` from a run's `meta.json`.
///
/// Everything else in the file, including the device name, is ignored on purpose.
fn read_window(meta_path: &Path) -> Result<(DateTime<Utc>, DateTime<Utc>), ReplayError> {
    let text = fs::read_to_string(meta_path).map_err(|source| ReplayError::Io {
        path: meta_path.to_path_buf(),
        source,
    })?;
    let meta: Value =
        serde_json::from_str(&text).map_err(|source| ReplayError::MetaJson { source })?;
    let since = parse_time(&meta, "since")?;
    let until = parse_time(&meta, "until")?;
    if since >= until {
        return Err(ReplayError::WindowOrder);
    }
    Ok((since, until))
}

/// Parses one `meta.json` timestamp: ISO 8601 (what `fetch` writes) or epoch seconds.
fn parse_time(meta: &Value, field: &'static str) -> Result<DateTime<Utc>, ReplayError> {
    let value = meta.get(field).ok_or(ReplayError::MetaField { field })?;
    if let Some(text) = value.as_str() {
        let parsed =
            DateTime::parse_from_rfc3339(text).map_err(|_| ReplayError::MetaTimestamp { field })?;
        return Ok(parsed.with_timezone(&Utc));
    }
    if let Some(seconds) = value.as_i64() {
        return DateTime::from_timestamp(seconds, 0).ok_or(ReplayError::MetaTimestamp { field });
    }
    Err(ReplayError::MetaTimestamp { field })
}

/// True for the raw file names `docs/data/samples.md` lists.
fn is_known_file(name: &str) -> bool {
    if FIXED_FILES.contains(&name) {
        return true;
    }
    TRACK_SUFFIXES
        .iter()
        .any(|suffix| match name.strip_suffix(suffix) {
            Some(number) => !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit()),
            None => false,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_files_cover_the_documented_names_only() {
        for name in FIXED_FILES {
            assert!(is_known_file(name), "{name} should be known");
        }
        assert!(is_known_file("1_gps.bin"));
        assert!(is_known_file("43_pdr.bin"));
        assert!(!is_known_file("report.json"));
        assert!(!is_known_file("gps.bin"));
        assert!(!is_known_file("x_gps.bin"));
        assert!(!is_known_file("1_gps.bin.bak"));
    }

    #[test]
    fn debug_prints_counts_and_sizes_not_contents() {
        let mut files = BTreeMap::new();
        files.insert("sleep_state.bin".to_owned(), vec![0xde, 0xad]);
        let store = ReplayStore {
            since: DateTime::from_timestamp(1_700_000_000, 0).unwrap_or_default(),
            until: DateTime::from_timestamp(1_700_003_600, 0).unwrap_or_default(),
            files,
            total_bytes: 2,
        };
        let debug = format!("{store:?}");
        assert!(debug.contains("files: 1"));
        assert!(debug.contains("bytes: 2"));
        assert!(!debug.contains("sleep_state"));
        assert!(!debug.contains("\\xde"));
    }

    #[test]
    fn sequence_data_matches_with_and_without_the_bin_suffix() {
        let mut files = BTreeMap::new();
        files.insert("sequence_data.bin".to_owned(), vec![1, 2, 3]);
        let store = ReplayStore {
            since: DateTime::from_timestamp(1_700_000_000, 0).unwrap_or_default(),
            until: DateTime::from_timestamp(1_700_003_600, 0).unwrap_or_default(),
            files,
            total_bytes: 3,
        };
        assert_eq!(store.file("sequence_data"), Some([1, 2, 3].as_slice()));
        assert_eq!(store.file("sequence_data.bin"), Some([1, 2, 3].as_slice()));
        assert_eq!(store.file("rrisqi_data.bin"), None);
    }
}
