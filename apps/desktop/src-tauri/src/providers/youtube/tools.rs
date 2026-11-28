//! Tool discovery for the YouTube source (lane **Y1**).
//!
//! The app never bundles or installs anything. It looks for the user's own Homebrew-installed
//! `yt-dlp` and `ffmpeg` in the two Homebrew prefixes and on `PATH`, reads their versions, and
//! reports what it found. A missing tool becomes a [`ToolInfo`] with an install hint; no command
//! tries to run with a partial tool set.
//!
//! Discovery rules (see `docs/desktop-youtube-source.md`):
//!
//! - `/opt/homebrew/bin` (Apple Silicon), `/usr/local/bin` (Intel) and then `PATH`, first match wins;
//! - a candidate must be an executable file, not a directory or a broken symlink;
//! - the version commands are `yt-dlp --version` and `ffmpeg -version` with a 5 s timeout;
//! - an optional user-set path is a later feature; when it arrives it is tried first and is still
//!   validated the same way.
//!
//! Two environment variables exist for tests and for a developer debugging a non-standard prefix,
//! and only in debug or test builds: [`YT_DLP_OVERRIDE_ENV`] and [`FFMPEG_OVERRIDE_ENV`] name one
//! executable each. A set override is `exclusive`: the normal directories are not searched, so a
//! test can also ask for "missing". Release builds ignore both variables. The app's own tests use
//! [`detect_with`] and never touch the process environment.
//!
//! `PATH` entries are searched only when they are non-empty absolute directories: a relative entry
//! such as `.` would let a file in the process working directory impersonate `yt-dlp`.
//!
//! Nothing here touches the network.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use super::types::{ToolInfo, YoutubeToolStatus};

/// Test-only override for the `yt-dlp` executable. When set, it is the only candidate.
pub const YT_DLP_OVERRIDE_ENV: &str = "HUABRIDGE_YT_DLP_OVERRIDE";

/// Pre-rename override, still accepted with one deprecation line.
pub const YT_DLP_OVERRIDE_ENV_LEGACY: &str = "HUAWEI_FIT_YT_DLP_OVERRIDE";
/// Test-only override for the `ffmpeg` executable. When set, it is the only candidate.
pub const FFMPEG_OVERRIDE_ENV: &str = "HUABRIDGE_FFMPEG_OVERRIDE";

/// Pre-rename override, still accepted with one deprecation line.
pub const FFMPEG_OVERRIDE_ENV_LEGACY: &str = "HUAWEI_FIT_FFMPEG_OVERRIDE";

/// How long a version probe may take before the tool is reported as found with a problem.
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// A version line is one short line; anything larger is not a version.
const VERSION_OUTPUT_CAP: u64 = 64 * 1024;

/// The install hint the panel shows for a missing `yt-dlp`.
pub const MISSING_YT_DLP: &str =
    "yt-dlp was not found. Install it with `brew install yt-dlp`, then check again.";
/// The install hint the panel shows for a missing `ffmpeg`.
pub const MISSING_FFMPEG: &str =
    "ffmpeg was not found. Install it with `brew install ffmpeg`, then check again.";

/// The two executables one download needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YoutubeTools {
    /// The `yt-dlp` that will be invoked.
    pub yt_dlp: ToolInfo,
    /// The `ffmpeg` directory or binary passed with `--ffmpeg-location`.
    pub ffmpeg: ToolInfo,
}

impl YoutubeTools {
    /// The status DTO with the stored notice flag.
    #[must_use]
    pub fn status(&self, notice_accepted: bool) -> YoutubeToolStatus {
        YoutubeToolStatus {
            yt_dlp: self.yt_dlp.clone(),
            ffmpeg: self.ffmpeg.clone(),
            notice_accepted,
        }
    }

    /// True when both executables are usable.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.yt_dlp.found && self.ffmpeg.found
    }

    /// The absolute `yt-dlp` path, when it was found.
    #[must_use]
    pub fn yt_dlp_path(&self) -> Option<&Path> {
        self.yt_dlp
            .path
            .as_deref()
            .filter(|_| self.yt_dlp.found)
            .map(Path::new)
    }

    /// The directory passed to `--ffmpeg-location`, when `ffmpeg` was found.
    #[must_use]
    pub fn ffmpeg_directory(&self) -> Option<&Path> {
        self.ffmpeg_path()?.parent()
    }

    /// The absolute `ffmpeg` path, when it was found.
    #[must_use]
    pub fn ffmpeg_path(&self) -> Option<&Path> {
        self.ffmpeg
            .path
            .as_deref()
            .filter(|_| self.ffmpeg.found)
            .map(Path::new)
    }
}

/// Candidates for one discovery pass.
///
/// Production builds it from [`YT_DLP_OVERRIDE_ENV`], [`FFMPEG_OVERRIDE_ENV`] and the fixed
/// Homebrew directories plus `PATH`. Tests set the fields directly, which keeps them independent of
/// a developer's installed tools and of the process environment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolOverrides {
    /// An explicit `yt-dlp`; when set it is the only candidate.
    pub yt_dlp: Option<PathBuf>,
    /// An explicit `ffmpeg`; when set it is the only candidate.
    pub ffmpeg: Option<PathBuf>,
    /// Directories to search instead of the default Homebrew prefixes and `PATH`.
    pub search_directories: Option<Vec<PathBuf>>,
}

impl ToolOverrides {
    /// Reads the two override variables, in debug and test builds only. An empty value counts as
    /// unset.
    ///
    /// Release builds return the defaults, so an attacker-controlled environment variable cannot
    /// choose the executable the app runs.
    #[must_use]
    pub fn from_env() -> Self {
        #[cfg(any(debug_assertions, test))]
        {
            let read = |name: &str, legacy: &str| {
                huabridge_config::env::var(name, legacy).map(PathBuf::from)
            };
            Self {
                yt_dlp: read(YT_DLP_OVERRIDE_ENV, YT_DLP_OVERRIDE_ENV_LEGACY),
                ffmpeg: read(FFMPEG_OVERRIDE_ENV, FFMPEG_OVERRIDE_ENV_LEGACY),
                search_directories: None,
            }
        }
        #[cfg(not(any(debug_assertions, test)))]
        {
            Self::default()
        }
    }
}

/// Discovers the two tools from the production candidate list.
///
/// Makes no network request and starts no download. The only processes are the two short version
/// probes. A missing tool is reported with its install hint.
#[must_use]
pub fn detect() -> YoutubeTools {
    detect_with(&ToolOverrides::from_env())
}

/// Discovers the two tools from explicit candidates.
///
/// This is the testable form of [`detect`]: an override path is exclusive and a
/// [`ToolOverrides::search_directories`] list replaces the Homebrew prefixes and `PATH`.
#[must_use]
pub fn detect_with(overrides: &ToolOverrides) -> YoutubeTools {
    let directories = overrides
        .search_directories
        .clone()
        .unwrap_or_else(default_search_directories);
    YoutubeTools {
        yt_dlp: detect_tool(ToolKind::YtDlp, overrides.yt_dlp.as_deref(), &directories),
        ffmpeg: detect_tool(ToolKind::Ffmpeg, overrides.ffmpeg.as_deref(), &directories),
    }
}

/// `/opt/homebrew/bin`, `/usr/local/bin`, then each usable `PATH` entry in order.
fn default_search_directories() -> Vec<PathBuf> {
    let mut directories = vec![
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ];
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

/// Which executable a discovery pass is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolKind {
    YtDlp,
    Ffmpeg,
}

impl ToolKind {
    fn executable(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp",
            Self::Ffmpeg => "ffmpeg",
        }
    }

    fn version_argument(self) -> &'static str {
        match self {
            Self::YtDlp => "--version",
            Self::Ffmpeg => "-version",
        }
    }

    fn missing_message(self) -> &'static str {
        match self {
            Self::YtDlp => MISSING_YT_DLP,
            Self::Ffmpeg => MISSING_FFMPEG,
        }
    }

    fn unreadable_message(self) -> &'static str {
        match self {
            Self::YtDlp => {
                "yt-dlp was found but its version could not be read. Check that it runs on this Mac."
            }
            Self::Ffmpeg => {
                "ffmpeg was found but its version could not be read. Check that it runs on this Mac."
            }
        }
    }

    fn parse(self, output: &str) -> Option<String> {
        match self {
            Self::YtDlp => parse_yt_dlp_version(output),
            Self::Ffmpeg => parse_ffmpeg_version(output),
        }
    }

    fn stale_problem(self, version: &str) -> Option<String> {
        match self {
            Self::YtDlp => stale_yt_dlp_problem(version, chrono::Local::now().date_naive()),
            Self::Ffmpeg => None,
        }
    }
}

fn detect_tool(kind: ToolKind, override_path: Option<&Path>, directories: &[PathBuf]) -> ToolInfo {
    let candidate = match override_path {
        Some(path) => usable(path).then(|| absolute(path)),
        None => directories
            .iter()
            .map(|directory| directory.join(kind.executable()))
            .find(|path| usable(path)),
    };
    let Some(path) = candidate else {
        return ToolInfo::missing(kind.missing_message());
    };

    let version = probe_version_cached(&path, kind.version_argument())
        .as_deref()
        .and_then(|output| kind.parse(output));
    let problem = match version.as_deref() {
        Some(version) => kind.stale_problem(version),
        None => Some(kind.unreadable_message().to_owned()),
    };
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

/// The absolute form of a candidate, for the panel's `path`.
fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf())
}

/// One cached version probe. The path's modification time is part of the key, so a Homebrew
/// upgrade invalidates the answer without restarting the app.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct VersionCacheKey {
    path: PathBuf,
    argument: &'static str,
    modified: Option<SystemTime>,
}

fn version_cache() -> &'static Mutex<HashMap<VersionCacheKey, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<VersionCacheKey, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// [`probe_version`] with a path+mtime cache, so `youtube_tool_status` stays a cheap re-read.
///
/// A poisoned lock only costs the cache: the probe still runs and the caller still gets an answer.
fn probe_version_cached(path: &Path, argument: &'static str) -> Option<String> {
    let modified = fs::metadata(path)
        .ok()
        .and_then(|metadata| metadata.modified().ok());
    let key = VersionCacheKey {
        path: path.to_path_buf(),
        argument,
        modified,
    };
    if let Ok(cache) = version_cache().lock()
        && let Some(value) = cache.get(&key)
    {
        return value.clone();
    }

    let value = probe_version(path, argument);
    if let Ok(mut cache) = version_cache().lock() {
        // The panel only ever asks about two executables; the cap covers a handful of prefixes
        // while keeping a long-running debug session bounded.
        if cache.len() > 32 {
            cache.clear();
        }
        cache.insert(key, value.clone());
    }
    value
}

/// Runs `<path> <argument>` and returns stdout, or `None` for a spawn failure, a non-zero exit or a
/// probe that stays alive past [`VERSION_TIMEOUT`].
///
/// The reader runs on a thread so a chatty child can never block on a full pipe while the main
/// thread waits for the exit status.
fn probe_version(path: &Path, argument: &str) -> Option<String> {
    let mut child = Command::new(path)
        .arg(argument)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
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

/// `2026.11.23` or `2026.11.23.123456`, as `yt-dlp --version` prints it.
fn parse_yt_dlp_version(output: &str) -> Option<String> {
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

/// `ffmpeg version 8.0.1 Copyright …`, as `ffmpeg -version` prints it.
fn parse_ffmpeg_version(output: &str) -> Option<String> {
    let line = output
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    let mut tokens = line.split_whitespace();
    if tokens.next()? != "ffmpeg" || tokens.next()? != "version" {
        return None;
    }
    let version = tokens.next()?;
    let acceptable = !version.is_empty()
        && version.len() <= 64
        && version
            .chars()
            .all(|character| character.is_ascii_graphic());
    acceptable.then(|| version.to_owned())
}

/// A date-based `yt-dlp` version older than one year is a hint, never a block.
///
/// `today` is a parameter so the test does not depend on the wall clock.
fn stale_yt_dlp_problem(version: &str, today: chrono::NaiveDate) -> Option<String> {
    let released = version_date(version)?;
    let cutoff = today - chrono::Duration::days(366);
    (released < cutoff).then(|| {
        "This yt-dlp is more than a year old. If a playlist will not load, update it with \
         `brew upgrade yt-dlp`."
            .to_owned()
    })
}

/// The `YYYY.MM.DD` prefix of a date-based `yt-dlp` version.
fn version_date(version: &str) -> Option<chrono::NaiveDate> {
    let mut parts = version.split('.');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if !(2000..=2100).contains(&year) {
        return None;
    }
    chrono::NaiveDate::from_ymd_opt(year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stub() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/yt-dlp-stub.sh")
    }

    fn overrides(path: &Path) -> ToolOverrides {
        ToolOverrides {
            yt_dlp: Some(path.to_path_buf()),
            ffmpeg: Some(path.to_path_buf()),
            search_directories: None,
        }
    }

    #[test]
    fn a_missing_tool_carries_its_install_hint() {
        let missing = PathBuf::from("/nonexistent/youtube-lane/yt-dlp");
        let tools = detect_with(&overrides(&missing));
        assert!(!tools.ready());
        assert_eq!(tools.yt_dlp.problem.as_deref(), Some(MISSING_YT_DLP));
        assert_eq!(tools.ffmpeg.problem.as_deref(), Some(MISSING_FFMPEG));
        assert!(tools.yt_dlp.path.is_none());
        assert_eq!(
            MISSING_YT_DLP,
            "yt-dlp was not found. Install it with `brew install yt-dlp`, then check again."
        );
        assert_eq!(
            MISSING_FFMPEG,
            "ffmpeg was not found. Install it with `brew install ffmpeg`, then check again."
        );
    }

    #[test]
    fn the_stub_is_found_with_parsed_versions_and_no_problem() {
        let tools = detect_with(&overrides(&stub()));
        assert!(tools.ready());
        assert_eq!(tools.yt_dlp.version.as_deref(), Some("2026.11.23"));
        assert_eq!(tools.ffmpeg.version.as_deref(), Some("8.0.1-stub"));
        assert_eq!(tools.yt_dlp.problem, None);
        assert_eq!(tools.ffmpeg.problem, None);
        assert_eq!(tools.yt_dlp_path(), Some(stub().as_path()));
        assert_eq!(
            tools.ffmpeg_directory(),
            Some(
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("tests/fixtures")
                    .as_path()
            )
        );
    }

    #[test]
    fn versions_parse_the_way_the_tools_print_them() {
        assert_eq!(
            parse_yt_dlp_version("2026.11.23\n").as_deref(),
            Some("2026.11.23")
        );
        assert_eq!(
            parse_yt_dlp_version("\n  2026.11.23.123456  \n").as_deref(),
            Some("2026.11.23.123456")
        );
        assert_eq!(parse_yt_dlp_version(""), None);
        assert_eq!(
            parse_ffmpeg_version(
                "ffmpeg version 8.0.1 Copyright (c) 2000-2026 the FFmpeg developers\n"
            )
            .as_deref(),
            Some("8.0.1")
        );
        assert_eq!(parse_ffmpeg_version("ffmpeg 8.0.1"), None);
        assert_eq!(parse_ffmpeg_version("nonsense"), None);
    }

    #[test]
    fn an_old_yt_dlp_is_a_hint_not_a_refusal() {
        let today = chrono::NaiveDate::from_ymd_opt(2026, 11, 24).expect("a date");
        assert!(stale_yt_dlp_problem("2020.01.01", today).is_some());
        assert!(stale_yt_dlp_problem("2025.01.01", today).is_some());
        assert!(stale_yt_dlp_problem("2026.11.23", today).is_none());
        assert!(stale_yt_dlp_problem("nightly", today).is_none());
        assert_eq!(
            version_date("2026.11.23.123456"),
            chrono::NaiveDate::from_ymd_opt(2026, 11, 23)
        );
        assert_eq!(version_date("not-a-date"), None);
    }

    #[cfg(unix)]
    #[test]
    fn directories_non_executables_and_broken_symlinks_are_skipped() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let root = tempfile::tempdir().expect("a temporary directory");

        // A directory named like the tool.
        fs::create_dir(root.path().join("yt-dlp")).expect("create the directory");
        // A non-executable regular file.
        fs::write(root.path().join("ffmpeg"), b"#!/bin/sh\n").expect("write the file");
        fs::set_permissions(
            root.path().join("ffmpeg"),
            fs::Permissions::from_mode(0o644),
        )
        .expect("chmod");
        // A broken symlink.
        symlink(
            root.path().join("missing-target"),
            root.path().join("yt-dlp-link"),
        )
        .expect("symlink");

        let tools = detect_with(&ToolOverrides {
            yt_dlp: None,
            ffmpeg: None,
            search_directories: Some(vec![root.path().to_path_buf()]),
        });
        assert!(!tools.yt_dlp.found);
        assert!(!tools.ffmpeg.found);
        assert_eq!(tools.yt_dlp.problem.as_deref(), Some(MISSING_YT_DLP));
    }

    #[cfg(unix)]
    #[test]
    fn the_first_search_directory_wins() {
        use std::os::unix::fs::PermissionsExt as _;

        let first = tempfile::tempdir().expect("first directory");
        let second = tempfile::tempdir().expect("second directory");
        for directory in [first.path(), second.path()] {
            let target = directory.join("yt-dlp");
            fs::copy(stub(), &target).expect("copy the stub");
            fs::set_permissions(&target, fs::Permissions::from_mode(0o755)).expect("chmod");
        }

        let tools = detect_with(&ToolOverrides {
            yt_dlp: None,
            ffmpeg: None,
            search_directories: Some(vec![
                first.path().to_path_buf(),
                second.path().to_path_buf(),
            ]),
        });
        assert_eq!(
            tools.yt_dlp_path(),
            Some(first.path().join("yt-dlp").as_path())
        );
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
}
