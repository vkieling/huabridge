//! Tool discovery for the Spotify source.
//!
//! The app never bundles or installs anything. It looks for the user's own `spotdl` (Homebrew,
//! `pipx` or a custom prefix), then reuses the YouTube source's discovery for `yt-dlp` and
//! `ffmpeg`. A missing tool is a [`ToolInfo`] with a sentence that names the install command; no
//! command runs with a partial tool set.
//!
//! Search order for `spotdl`:
//!
//! 1. `/opt/homebrew/bin` (Apple Silicon Homebrew),
//! 2. `/usr/local/bin` (Intel Homebrew),
//! 3. `~/.local/bin` (the usual `pipx` location),
//! 4. each `PATH` directory, in order.
//!
//! `HUABRIDGE_SPOTDL_OVERRIDE` names one executable for tests or a non-standard prefix, in debug
//! and test builds only; release builds ignore it. A set override is exclusive, so a test can also
//! ask for the missing state. The version probe is `spotdl --version` with a 5 s timeout. `PATH`
//! entries are searched only when they are non-empty absolute directories. Nothing here touches
//! the network.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command as StdCommand, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::super::youtube::ToolInfo;
use super::super::youtube::tools::{ToolOverrides, YoutubeTools};
use super::isolation::{self, PrivateEnvironment};

/// Test-only override for the `spotdl` executable. When set, it is the only candidate.
pub const SPOTDL_OVERRIDE_ENV: &str = "HUABRIDGE_SPOTDL_OVERRIDE";

/// Pre-rename override, still accepted with one deprecation line.
pub const SPOTDL_OVERRIDE_ENV_LEGACY: &str = "HUAWEI_FIT_SPOTDL_OVERRIDE";

/// How long a version probe may take before the tool is reported as found with a problem.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// A version line is one short line; anything larger is not a version.
const VERSION_OUTPUT_CAP: u64 = 64 * 1024;

/// The install hint the panel shows for a missing `spotdl`.
pub const MISSING_SPOTDL: &str = "spotDL was not found. Install it with `brew install pipx`, then `pipx install spotdl`, then check again.";

/// The three executables one Spotify import needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyTools {
    /// The `spotdl` that reads the Spotify list and resolves the YouTube matches.
    pub spotdl: ToolInfo,
    /// The `yt-dlp` that downloads the matched audio.
    pub yt_dlp: ToolInfo,
    /// The `ffmpeg` used for the MP3 conversion and passed to spotDL.
    pub ffmpeg: ToolInfo,
}

impl SpotifyTools {
    /// The status DTO with the stored notice flag.
    #[must_use]
    pub fn status(&self, notice_accepted: bool) -> super::types::SpotifyToolStatus {
        super::types::SpotifyToolStatus {
            spotdl: self.spotdl.clone(),
            yt_dlp: self.yt_dlp.clone(),
            ffmpeg: self.ffmpeg.clone(),
            notice_accepted,
        }
    }

    /// True when all three executables are usable.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.spotdl.found && self.yt_dlp.found && self.ffmpeg.found
    }

    /// The absolute `spotdl` path, when it was found.
    #[must_use]
    pub fn spotdl_path(&self) -> Option<&Path> {
        self.spotdl
            .path
            .as_deref()
            .filter(|_| self.spotdl.found)
            .map(Path::new)
    }

    /// The YouTube tools, for the shared download runner.
    #[must_use]
    pub fn youtube(&self) -> YoutubeTools {
        YoutubeTools {
            yt_dlp: self.yt_dlp.clone(),
            ffmpeg: self.ffmpeg.clone(),
        }
    }
}

/// Candidates for one discovery pass.
///
/// Production builds it from [`SPOTDL_OVERRIDE_ENV`] and the fixed directories plus `PATH`; the
/// YouTube candidates come from the same environment overrides that source uses. Tests set the
/// fields directly, which keeps them independent of the developer's installed tools.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpotifyToolOverrides {
    /// An explicit `spotdl`; when set it is the only candidate.
    pub spotdl: Option<PathBuf>,
    /// Directories to search for `spotdl` instead of the defaults.
    pub search_directories: Option<Vec<PathBuf>>,
    /// The YouTube tools' candidates (`yt-dlp` and `ffmpeg`).
    pub youtube: ToolOverrides,
}

impl SpotifyToolOverrides {
    /// Reads the override variables, in debug and test builds only. An empty value counts as
    /// unset; release builds ignore them.
    #[must_use]
    pub fn from_env() -> Self {
        #[cfg(any(debug_assertions, test))]
        {
            let spotdl =
                huabridge_config::env::var(SPOTDL_OVERRIDE_ENV, SPOTDL_OVERRIDE_ENV_LEGACY)
                    .map(PathBuf::from);
            Self {
                spotdl,
                search_directories: None,
                youtube: ToolOverrides::from_env(),
            }
        }
        #[cfg(not(any(debug_assertions, test)))]
        {
            Self::default()
        }
    }
}

/// Discovers the three tools from the production candidate list.
#[must_use]
pub fn detect() -> SpotifyTools {
    detect_with(&SpotifyToolOverrides::from_env())
}

/// Discovers the three tools from explicit candidates.
#[must_use]
pub fn detect_with(overrides: &SpotifyToolOverrides) -> SpotifyTools {
    let directories = overrides
        .search_directories
        .clone()
        .unwrap_or_else(default_search_directories);
    let youtube = super::super::youtube::tools::detect_with(&overrides.youtube);
    SpotifyTools {
        spotdl: detect_spotdl(overrides.spotdl.as_deref(), &directories),
        yt_dlp: youtube.yt_dlp,
        ffmpeg: youtube.ffmpeg,
    }
}

/// `/opt/homebrew/bin`, `/usr/local/bin`, `~/.local/bin`, then each usable `PATH` entry in order.
fn default_search_directories() -> Vec<PathBuf> {
    let mut directories = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
    if let Some(home) = env::var_os("HOME").filter(|value| !value.is_empty()) {
        directories.push(PathBuf::from(home).join(".local").join("bin"));
    }
    if let Some(path) = env::var_os("PATH") {
        directories.extend(path_directories(&path));
    }
    directories
}

/// The absolute, non-empty `PATH` entries, in order.
///
/// Empty entries mean the current directory in POSIX; relative entries can be changed by whoever
/// can write to that directory. Neither may decide which executable the app runs.
fn path_directories(path: &std::ffi::OsStr) -> Vec<PathBuf> {
    env::split_paths(path)
        .filter(|directory| !directory.as_os_str().is_empty() && directory.is_absolute())
        .collect()
}

fn detect_spotdl(override_path: Option<&Path>, directories: &[PathBuf]) -> ToolInfo {
    let candidate = match override_path {
        Some(path) => usable(path).then(|| absolute(path)),
        None => directories
            .iter()
            .map(|directory| directory.join("spotdl"))
            .find(|path| usable(path)),
    };
    let Some(path) = candidate else {
        return ToolInfo::missing(MISSING_SPOTDL);
    };

    let version = probe_version_cached(&path)
        .as_deref()
        .and_then(parse_version);
    let problem = version.is_none().then(|| {
        "spotDL was found but its version could not be read. Check that it runs on this Mac."
            .to_owned()
    });
    ToolInfo {
        found: true,
        path: Some(path.display().to_string()),
        version,
        problem,
    }
}

/// An existing regular file with any execute bit set. Symlinks are followed.
fn usable(path: &Path) -> bool {
    let Ok(metadata) = fs::metadata(path) else {
        return false;
    };
    metadata.is_file() && is_executable(&metadata)
}

#[cfg(unix)]
fn is_executable(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn is_executable(_metadata: &fs::Metadata) -> bool {
    true
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VersionCacheKey {
    path: PathBuf,
    modified: Option<SystemTime>,
}

fn version_cache() -> &'static Mutex<HashMap<VersionCacheKey, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<VersionCacheKey, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// [`probe_version`] with a path+mtime cache, so the panel's check again stays cheap.
fn probe_version_cached(path: &Path) -> Option<String> {
    let modified = fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok());
    let key = VersionCacheKey {
        path: path.to_path_buf(),
        modified,
    };
    if let Ok(cache) = version_cache().lock()
        && let Some(value) = cache.get(&key)
    {
        return value.clone();
    }
    let value = probe_version(path);
    if let Ok(mut cache) = version_cache().lock() {
        if cache.len() > 32 {
            cache.clear();
        }
        cache.insert(key, value.clone());
    }
    value
}

/// Runs `spotdl --version` in a private environment; stdout is capped and the child is killed after
/// [`VERSION_TIMEOUT`].
///
/// `spotdl --version` still enters `console_entry_point`, which generates `~/.spotdl/config.json`
/// before the parser exits on the version action. The private HOME/XDG tree keeps that away from the
/// user's real state, including on this probe.
fn probe_version(path: &Path) -> Option<String> {
    probe_version_in(path, &std::env::temp_dir())
}

/// The testable probe: creates the private environment under `base` and uses it as the child's cwd.
fn probe_version_in(path: &Path, base: &Path) -> Option<String> {
    let environment = PrivateEnvironment::create(base).ok()?;
    let mut command = StdCommand::new(path);
    command
        .arg("--version")
        .current_dir(base)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    isolation::apply_std(&mut command, &environment);
    let mut child = command.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut limited = stdout.take(VERSION_OUTPUT_CAP);
        let mut buffer = Vec::new();
        let _ = limited.read_to_end(&mut buffer);
        buffer
    });

    let started = Instant::now();
    let exited = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.success(),
            Ok(None) => {
                if started.elapsed() >= VERSION_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    break false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break false;
            }
        }
    };
    let output = reader.join().ok()?;
    exited.then(|| String::from_utf8_lossy(&output).into_owned())
}

/// A spotDL version is one short token: `4.2.11` (or a pip development version).
fn parse_version(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let version = line.split_whitespace().next()?;
    let acceptable = !version.is_empty()
        && version.len() <= 64
        && version
            .chars()
            .all(|character| character.is_ascii_graphic());
    acceptable.then(|| version.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stub() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/spotdl-stub.sh")
    }

    fn overrides(path: &Path) -> SpotifyToolOverrides {
        SpotifyToolOverrides {
            spotdl: Some(path.to_path_buf()),
            search_directories: None,
            youtube: ToolOverrides {
                yt_dlp: Some(
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/yt-dlp-stub.sh"),
                ),
                ffmpeg: Some(
                    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/yt-dlp-stub.sh"),
                ),
                search_directories: None,
            },
        }
    }

    #[test]
    fn a_missing_spotdl_carries_its_install_hint() {
        let missing = PathBuf::from("/nonexistent/spotify-lane/spotdl");
        let tools = detect_with(&overrides(&missing));
        assert!(!tools.ready());
        assert_eq!(tools.spotdl.problem.as_deref(), Some(MISSING_SPOTDL));
        assert!(tools.spotdl.path.is_none());
        assert_eq!(
            MISSING_SPOTDL,
            "spotDL was not found. Install it with `brew install pipx`, then `pipx install spotdl`, then check again."
        );
        // The YouTube tools still resolve independently.
        assert!(tools.yt_dlp.found);
        assert!(tools.ffmpeg.found);
    }

    #[test]
    fn the_stub_is_found_with_a_parsed_version() {
        let tools = detect_with(&overrides(&stub()));
        assert!(tools.ready());
        assert_eq!(tools.spotdl.version.as_deref(), Some("4.2.11"));
        assert_eq!(tools.spotdl.problem, None);
        assert_eq!(tools.spotdl_path(), Some(stub().as_path()));
    }

    fn env_value(text: &str, name: &str) -> String {
        text.lines()
            .find_map(|line| line.strip_prefix(&format!("{name}=")))
            .unwrap_or_else(|| panic!("{name} is missing from {text}"))
            .to_owned()
    }

    #[test]
    fn the_version_probe_gets_a_private_home_and_no_injected_state() {
        let base = tempfile::tempdir().expect("a temporary directory");
        std::fs::write(base.path().join(".spotdl-stub-record"), b"").expect("marker");
        let version = probe_version_in(&stub(), base.path())
            .as_deref()
            .and_then(parse_version);
        assert_eq!(version.as_deref(), Some("4.2.11"));

        let text = std::fs::read_to_string(base.path().join(".spotdl-stub-env"))
            .expect("the stub environment");
        for name in [
            "HOME",
            "XDG_CONFIG_HOME",
            "XDG_CACHE_HOME",
            "XDG_DATA_HOME",
            "TMPDIR",
        ] {
            let value = env_value(&text, name);
            assert!(
                Path::new(&value).starts_with(base.path()),
                "{name} escaped the private tree: {value}"
            );
        }
        assert_eq!(env_value(&text, "PYTHONPATH"), "<unset>");
        assert_eq!(env_value(&text, "PYTHONHOME"), "<unset>");
        assert_eq!(env_value(&text, "SPOTIPY_CLIENT_ID"), "<unset>");
        assert_eq!(env_value(&text, "SPOTIPY_CACHE_PATH"), "<unset>");
        assert_eq!(env_value(&text, "PRIVATE_CONFIG"), "yes");
        assert!(
            env_value(&text, "HOME").ends_with("/home"),
            "the date probe must use the generated private home"
        );
    }

    #[test]
    fn versions_parse_the_way_spotdl_prints_them() {
        assert_eq!(parse_version("4.2.11\n").as_deref(), Some("4.2.11"));
        assert_eq!(
            parse_version("\n  4.2.11.dev1  \n").as_deref(),
            Some("4.2.11.dev1")
        );
        assert_eq!(parse_version(""), None);
    }

    #[cfg(unix)]
    #[test]
    fn directories_non_executables_and_broken_symlinks_are_skipped() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let root = tempfile::tempdir().expect("a temporary directory");
        fs::create_dir(root.path().join("spotdl")).expect("create the directory");
        fs::write(root.path().join("spotdl-alt"), b"#!/bin/sh\n").expect("write the file");
        fs::set_permissions(
            root.path().join("spotdl-alt"),
            fs::Permissions::from_mode(0o644),
        )
        .expect("chmod");
        symlink(
            root.path().join("missing-target"),
            root.path().join("spotdl-link"),
        )
        .expect("symlink");

        let tools = detect_with(&SpotifyToolOverrides {
            spotdl: None,
            search_directories: Some(vec![root.path().to_path_buf()]),
            youtube: ToolOverrides {
                yt_dlp: None,
                ffmpeg: None,
                search_directories: Some(vec![root.path().to_path_buf()]),
            },
        });
        assert!(!tools.spotdl.found);
        assert!(!tools.yt_dlp.found);
        assert_eq!(tools.spotdl.problem.as_deref(), Some(MISSING_SPOTDL));
    }

    #[cfg(unix)]
    #[test]
    fn relative_and_empty_path_entries_are_never_searched() {
        use std::ffi::OsStr;

        let parsed = path_directories(OsStr::new("relative-dir::/usr/bin:/opt/homebrew/bin"));
        assert_eq!(
            parsed,
            vec![
                PathBuf::from("/usr/bin"),
                PathBuf::from("/opt/homebrew/bin")
            ],
            "only absolute, non-empty entries survive"
        );
        assert!(path_directories(OsStr::new("")).is_empty());
        assert!(path_directories(OsStr::new(".:..:bin")).is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn the_first_search_directory_wins() {
        use std::os::unix::fs::PermissionsExt as _;

        let first = tempfile::tempdir().expect("first directory");
        let second = tempfile::tempdir().expect("second directory");
        for directory in [first.path(), second.path()] {
            let target = directory.join("spotdl");
            fs::copy(stub(), &target).expect("copy the stub");
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).expect("chmod");
        }
        let tools = detect_with(&SpotifyToolOverrides {
            spotdl: None,
            search_directories: Some(vec![
                first.path().to_path_buf(),
                second.path().to_path_buf(),
            ]),
            youtube: ToolOverrides::default(),
        });
        assert_eq!(
            tools.spotdl_path(),
            Some(first.path().join("spotdl").as_path())
        );
    }
}
