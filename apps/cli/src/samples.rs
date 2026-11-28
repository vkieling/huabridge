//! Sample-run layout and the terminal summary.
//!
//! Port of `SampleStore` (`macos/Sources/HuaweiFitCLI/SampleStore.swift`): every fetch writes one
//! self-contained run directory `<root>/<YYYYMMDD-HHmmss>/` with one pretty, key-sorted JSON file
//! per area, the raw files below `raw/`, and `meta.json` last. The Swift formatter is POSIX in UTC
//! and a second run in the same second gets a `-2`, `-3`, … suffix.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};
use serde_json::{Map, Value};

/// One `<root>/<timestamp>/` run directory.
#[derive(Debug, Clone)]
pub struct SampleStore {
    root: PathBuf,
}

impl SampleStore {
    /// Creates the sample root if it does not exist.
    ///
    /// Port of `SampleStore.init(root:)`.
    ///
    /// # Errors
    ///
    /// The filesystem error from creating the directory.
    pub fn new(root: impl Into<PathBuf>) -> Result<Self, io::Error> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    /// Creates the next free `yyyyMMdd-HHmmss` (UTC) run directory.
    ///
    /// Port of `SampleStore.makeRunDirectory(date:)`, including the `-2` suffix when a run already
    /// exists for that second.
    ///
    /// # Errors
    ///
    /// The filesystem error from creating the directory.
    pub fn make_run_directory(&self, date: DateTime<Utc>) -> Result<PathBuf, io::Error> {
        let stamp = date.format("%Y%m%d-%H%M%S").to_string();
        let mut directory = self.root.join(&stamp);
        let mut suffix = 2_u32;
        while directory.exists() {
            directory = self.root.join(format!("{stamp}-{suffix}"));
            suffix = suffix.saturating_add(1);
        }
        fs::create_dir_all(&directory)?;
        Ok(directory)
    }

    /// Writes one JSON file per area plus `meta.json`, skipping `meta` in the first loop.
    ///
    /// Port of `SampleStore.write(_:to:)`: pretty-printed with sorted keys, like
    /// `JSONSerialization`'s `.prettyPrinted, .sortedKeys`.
    ///
    /// # Errors
    ///
    /// The filesystem error from writing a file.
    pub fn write(&self, output: &Map<String, Value>, directory: &Path) -> Result<(), io::Error> {
        for (area, value) in output {
            if area == "meta" {
                continue;
            }
            write_json(&directory.join(format!("{area}.json")), value)?;
        }
        if let Some(meta) = output.get("meta") {
            write_json(&directory.join("meta.json"), meta)?;
        }
        Ok(())
    }

    /// Writes every raw file the run downloaded below `<directory>/raw/`.
    ///
    /// The Swift file reader writes these while it reads (`HuaweiFetchOptions.rawDirectory`); the
    /// Rust session returns them in [`huabridge_session::FetchReport::raw_files`] instead, so the
    /// CLI owns the layout (`docs/data/samples.md`).
    ///
    /// # Errors
    ///
    /// The filesystem error from creating `raw/` or writing one file.
    pub fn write_raw(
        &self,
        directory: &Path,
        files: &[huabridge_session::areas::files::RawFile],
    ) -> Result<(), io::Error> {
        if files.is_empty() {
            return Ok(());
        }
        let raw = directory.join("raw");
        fs::create_dir_all(&raw)?;
        for file in files {
            let name = safe_file_name(&file.name);
            fs::write(raw.join(name), &file.data)?;
        }
        Ok(())
    }
}

/// Keeps a watch-provided name inside the `raw/` directory.
fn safe_file_name(name: &str) -> String {
    let name = name.replace(['/', '\\'], "_");
    if name.is_empty() || name == "." || name == ".." {
        "file.bin".to_owned()
    } else {
        name
    }
}

/// Writes one value as pretty, key-sorted JSON.
fn write_json(path: &Path, value: &Value) -> Result<(), io::Error> {
    let text = serde_json::to_string_pretty(value).map_err(io::Error::other)?;
    fs::write(path, text)
}

/// Compact terminal summary: no identifiers, only shapes and counts.
///
/// Port of `SampleStore.summary(_:)` (`macos/Sources/HuaweiFitCLI/SampleStore.swift`). Keys ending
/// in `ISO` are skipped (the raw number beside them already carries the date), arrays print their
/// count, booleans print only when true, and nested objects print their key names. The Rust
/// runner reports a capability-gated area as `skipped` where Swift would report only `error`; both
/// print the reason and never a value.
#[must_use]
pub fn summary(output: &Map<String, Value>) -> String {
    let mut lines = Vec::new();
    for (area, value) in output {
        if area == "meta" {
            continue;
        }
        let Some(object) = value.as_object() else {
            continue;
        };
        if let Some(error) = object.get("error").and_then(Value::as_str) {
            lines.push(format!("  {area}: error — {error}"));
            continue;
        }
        if let Some(reason) = object.get("skipped").and_then(Value::as_str) {
            lines.push(format!("  {area}: skipped — {reason}"));
            continue;
        }
        let mut parts = Vec::new();
        for (key, value) in object {
            if key.ends_with("ISO") {
                continue;
            }
            match value {
                Value::Array(items) => parts.push(format!("{key}={}", items.len())),
                Value::Number(number) => {
                    if let Some(integer) = number.as_u64() {
                        parts.push(format!("{key}={integer}"));
                    } else if let Some(integer) = number.as_i64() {
                        parts.push(format!("{key}={integer}"));
                    }
                }
                Value::Bool(true) => parts.push(format!("{key}=true")),
                Value::Object(nested) if key == "areas" => {
                    let supported: Vec<&str> = nested
                        .iter()
                        .filter(|(_, value)| {
                            value
                                .as_object()
                                .and_then(|entry| entry.get("supported"))
                                .and_then(Value::as_bool)
                                == Some(true)
                        })
                        .map(|(name, _)| name.as_str())
                        .collect();
                    parts.push(format!("areas={}", supported.join(",")));
                }
                Value::Object(nested) => {
                    parts.push(format!("{key}={{{}}}", join_keys(nested)));
                }
                _ => {}
            }
        }
        lines.push(format!("  {area}: {}", parts.join(" ")));
    }
    lines.join("\n")
}

/// Sorted keys of a nested object, comma-separated.
fn join_keys(object: &Map<String, Value>) -> String {
    let mut keys: Vec<&str> = object.keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys.join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone as _;
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A unique directory under the system temp root, removed on drop.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            static COUNTER: AtomicU32 = AtomicU32::new(0);
            let id = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "huabridge-fit-test-{}-{id}-{name}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("scratch directory");
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn run_directories_are_utc_stamped_and_never_collide() {
        let root = Scratch::new("run-dirs");
        let store = SampleStore::new(root.path().join("samples")).expect("store");
        let at = Utc
            .with_ymd_and_hms(2026, 11, 22, 13, 5, 9)
            .single()
            .expect("timestamp");
        let first = store.make_run_directory(at).expect("first run");
        let second = store.make_run_directory(at).expect("second run");
        assert_eq!(
            first.file_name().and_then(|name| name.to_str()),
            Some("20261122-130509")
        );
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("20261122-130509-2")
        );
        assert!(first.is_dir() && second.is_dir());
    }

    #[test]
    fn write_puts_one_file_per_area_and_meta() {
        let root = Scratch::new("write");
        let store = SampleStore::new(root.path()).expect("store");
        let directory = store
            .make_run_directory(Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap())
            .expect("run");
        let mut output = Map::new();
        output.insert("activity".to_owned(), json!({"recordCount": 2}));
        output.insert("meta".to_owned(), json!({"connectionsPerArea": true}));
        store.write(&output, &directory).expect("write");
        assert!(directory.join("activity.json").is_file());
        assert!(directory.join("meta.json").is_file());
        assert!(!directory.join("meta").exists());
        let text = fs::read_to_string(directory.join("activity.json")).expect("read");
        assert!(text.contains("\"recordCount\": 2"));
    }

    #[test]
    fn summary_counts_arrays_skips_iso_keys_and_lists_nested_keys() {
        // SampleStore.summary's shape, with a synthetic area dictionary.
        let mut output = Map::new();
        output.insert(
            "activity".to_owned(),
            json!({
                "since": "x",
                "sinceISO": "2026-01-01T00:00:00Z",
                "totals": {"steps": 1},
                "recordCount": 3,
                "recordsTruncated": false,
                "records": [1, 2],
            }),
        );
        output.insert("alarms".to_owned(), json!({"error": "no service"}));
        output.insert(
            "capabilities".to_owned(),
            json!({"areas": {"activity": {"supported": true}, "p2p": {"supported": false}}}),
        );
        output.insert("meta".to_owned(), json!({"device": "watch"}));
        let text = summary(&output);
        assert!(text.contains("  activity: recordCount=3 records=2 totals={steps}"));
        assert!(text.contains("  alarms: error — no service"));
        assert!(text.contains("  capabilities: areas=activity"));
        assert!(!text.contains("meta"), "{text}");
        assert!(!text.contains("sinceISO"), "{text}");
    }

    #[test]
    fn raw_file_names_stay_inside_the_run_directory() {
        assert_eq!(safe_file_name("1_gps.bin"), "1_gps.bin");
        assert_eq!(safe_file_name("../secret"), ".._secret");
        assert_eq!(safe_file_name("a/b"), "a_b");
        assert_eq!(safe_file_name(""), "file.bin");
        assert_eq!(safe_file_name(".."), "file.bin");
    }
}
