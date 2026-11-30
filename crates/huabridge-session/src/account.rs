//! Huawei account id resolution and masking (`HUABRIDGE_USER_ID`, nearest `.env`, app setting).
//!
//! The account id is a secret-ish identifier: [`Account`] has no `Serialize`
//! implementation, redacts itself in `Debug`, and only ever leaves the process in the `1a/05`
//! request payload.
//!
//! The app's value lives in `~/.config/huabridge/account.json` (directory 0700, file 0600) as
//! `{"userId":"<digits>"}`. The CLI keeps its historical order (environment, then the nearest
//! `.env`) and uses the file only as a last fallback, so an existing `.env` keeps working exactly
//! as before. The desktop app prefers the file, then the environment, then `.env`, so a Finder
//! launch works and what the user sets in the app wins.

use std::ffi::OsStr;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use huabridge_proto::codec::account::{is_valid_account_id, masked_account_id};

/// Environment variable that carries the account id.
///
pub const ACCOUNT_ENV: &str = "HUABRIDGE_USER_ID";

/// Pre-rename account variable, still accepted with one deprecation line. It wins over no value
/// but loses to [`ACCOUNT_ENV`].
pub const ACCOUNT_ENV_LEGACY: &str = "HUAWEI_USER_ID";

/// Environment variable that overrides the account setting file location, for tests and advanced
/// setups. Mirrors `HUABRIDGE_CREDENTIALS_FILE`.
pub const ACCOUNT_FILE_ENV: &str = "HUABRIDGE_ACCOUNT_FILE";

/// Pre-rename account-file override, still accepted with one deprecation line.
pub const ACCOUNT_FILE_ENV_LEGACY: &str = "HUAWEI_FIT_ACCOUNT_FILE";

/// Counter that keeps concurrent atomic writes from sharing a temporary name.
static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Where an account id came from.
///
/// [`AccountSource::as_str`] keeps the CLI's historical label: `"environment"` or
/// the `.env` path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountSource {
    /// The process environment.
    Environment,
    /// A `.env` file, in the form Swift prints it (the absolute path).
    DotEnv {
        /// The `.env` file that held the key.
        path: PathBuf,
    },
    /// The desktop app's `account.json`.
    ConfigFile {
        /// The account setting file.
        path: PathBuf,
    },
}

impl AccountSource {
    /// The source family, for the app and the CLI's `sourceKind`.
    #[must_use]
    pub const fn kind(&self) -> AccountSourceKind {
        match self {
            Self::Environment => AccountSourceKind::Environment,
            Self::DotEnv { .. } => AccountSourceKind::DotEnv,
            Self::ConfigFile { .. } => AccountSourceKind::ConfigFile,
        }
    }

    /// The historical CLI `source` string: `"environment"` or the file path.
    #[must_use]
    pub fn as_str(&self) -> String {
        match self {
            Self::Environment => "environment".to_owned(),
            Self::DotEnv { path } | Self::ConfigFile { path } => {
                path.to_string_lossy().into_owned()
            }
        }
    }
}

/// The family of an [`AccountSource`], independent of the file path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountSourceKind {
    /// `HUABRIDGE_USER_ID` in the process environment.
    Environment,
    /// `HUABRIDGE_USER_ID` in the nearest `.env`.
    DotEnv,
    /// The desktop app's `account.json`.
    ConfigFile,
}

impl AccountSourceKind {
    /// The stable machine name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Environment => "environment",
            Self::DotEnv => "dotenv",
            Self::ConfigFile => "configFile",
        }
    }
}

/// A validated Huawei account id.
///
#[derive(Clone, PartialEq, Eq)]
pub struct Account(String);

impl Account {
    /// Validates and wraps an id: 1–64 ASCII decimal digits.
    ///
    /// # Errors
    ///
    /// [`AccountError::InvalidValue`] with the source `"caller"` when the value is not one.
    pub fn new(value: impl Into<String>) -> Result<Self, AccountError> {
        let value = value.into();
        if is_valid_account_id(&value) {
            Ok(Self(value))
        } else {
            Err(AccountError::InvalidValue {
                origin: "caller".to_owned(),
            })
        }
    }

    /// The raw id. Only the account command may send it.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.0
    }

    /// Masked form for output: the last four digits stay visible.
    ///
    #[must_use]
    pub fn masked(&self) -> String {
        masked_account_id(&self.0)
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Account(<redacted>)")
    }
}

/// A resolved account id and where it was found.
///
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAccount {
    /// The validated id.
    pub account: Account,
    /// Where it came from.
    pub source: AccountSource,
}

impl ResolvedAccount {
    /// The historical CLI `source` string.
    #[must_use]
    pub fn source_label(&self) -> String {
        self.source.as_str()
    }

    /// The source family.
    #[must_use]
    pub const fn kind(&self) -> AccountSourceKind {
        self.source.kind()
    }
}

/// Resolving the account id failed.
///
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum AccountError {
    /// None of the sources (app setting, environment or any `.env`) has a value.
    #[error(
        "No Huawei user ID found. Set it in App settings, or set HUABRIDGE_USER_ID in the environment or in a .env file in the current directory (or a parent)."
    )]
    NotConfigured,
    /// A value was found but is not 1–64 ASCII decimal digits.
    #[error(
        "HUABRIDGE_USER_ID from {origin} is not 1–64 ASCII decimal digits; no watch command was sent."
    )]
    InvalidValue {
        /// Where the value came from: `"environment"`, `"caller"` or a `.env` path.
        origin: String,
    },
    /// The current working directory could not be determined.
    #[error("the current directory could not be read: {0}")]
    CurrentDirectory(String),
    /// The app's account file is not the documented shape.
    #[error("the Huawei account file {path} is not valid: {detail}")]
    InvalidFile {
        /// The account setting file.
        path: String,
        /// What is wrong, never the stored id.
        detail: String,
    },
    /// The app's account file could not be read or written.
    #[error("the Huawei account file {path} could not be accessed: {detail}")]
    File {
        /// The account setting file.
        path: String,
        /// The I/O failure text.
        detail: String,
    },
    /// No home directory is available to place the app setting.
    #[error("no home directory is available for the Huawei account file")]
    NoHomeDirectory,
}

impl AccountError {
    /// The Swift enum case name, as the CLI reports it.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::NotConfigured => "notConfigured",
            Self::InvalidValue { .. } | Self::InvalidFile { .. } => "invalidValue",
            Self::CurrentDirectory(_) | Self::File { .. } | Self::NoHomeDirectory => {
                "notConfigured"
            }
        }
    }
}

/// Resolves the account id with the CLI's historical order and the app setting as last fallback:
/// `HUABRIDGE_USER_ID`, then the nearest `.env`, then `account.json`.
///
/// # Errors
///
/// As [`resolve_cli_from`].
pub fn resolve() -> Result<ResolvedAccount, AccountError> {
    let environment = process_environment();
    let start = std::env::current_dir()
        .map_err(|error| AccountError::CurrentDirectory(error.to_string()))?;
    let file = default_account_file_path().ok();
    resolve_cli_from(&environment, &start, file.as_deref())
}

/// Resolves the account id with the desktop app's order: `account.json`, then `HUABRIDGE_USER_ID`,
/// then the nearest `.env`. A Finder launch has no useful working directory, so the app value is
/// the only reliable source there.
///
/// # Errors
///
/// As [`resolve_desktop_from`].
pub fn resolve_desktop() -> Result<ResolvedAccount, AccountError> {
    let environment = process_environment();
    let start = std::env::current_dir()
        .map_err(|error| AccountError::CurrentDirectory(error.to_string()))?;
    let file = default_account_file_path().ok();
    resolve_desktop_from(&environment, &start, file.as_deref())
}

/// Resolves the account id from an explicit environment and start directory, with no app setting.
///
///
/// # Errors
///
/// [`AccountError::NotConfigured`] when no value exists, and [`AccountError::InvalidValue`] when
/// the environment or a `.env` value is not a valid id.
pub fn resolve_from(
    environment: &[(String, String)],
    start_directory: &Path,
) -> Result<ResolvedAccount, AccountError> {
    resolve_cli_from(environment, start_directory, None)
}

/// Resolves with the CLI order: environment, nearest `.env`, then the app setting file.
///
/// # Errors
///
/// As [`resolve_from`], plus [`AccountError::InvalidFile`] when the fallback file exists but is
/// malformed.
pub fn resolve_cli_from(
    environment: &[(String, String)],
    start_directory: &Path,
    account_file: Option<&Path>,
) -> Result<ResolvedAccount, AccountError> {
    if let Some(resolved) = resolve_environment_then_dotenv(environment, start_directory)? {
        return Ok(resolved);
    }
    let Some(path) = account_file else {
        return Err(AccountError::NotConfigured);
    };
    read_account_file_at(path)?.map_or(Err(AccountError::NotConfigured), |account| {
        Ok(ResolvedAccount {
            account,
            source: AccountSource::ConfigFile {
                path: path.to_path_buf(),
            },
        })
    })
}

/// Resolves with the desktop order: app setting file, environment, nearest `.env`.
///
/// # Errors
///
/// As [`resolve_from`], plus [`AccountError::InvalidFile`] when the app setting file exists but is
/// malformed. An invalid app value never silently falls through to another source.
pub fn resolve_desktop_from(
    environment: &[(String, String)],
    start_directory: &Path,
    account_file: Option<&Path>,
) -> Result<ResolvedAccount, AccountError> {
    if let Some(path) = account_file
        && let Some(account) = read_account_file_at(path)?
    {
        return Ok(ResolvedAccount {
            account,
            source: AccountSource::ConfigFile {
                path: path.to_path_buf(),
            },
        });
    }
    resolve_environment_then_dotenv(environment, start_directory)?
        .ok_or(AccountError::NotConfigured)
}

/// The account id in an explicit environment: the current name wins, the pre-rename one is the
/// fallback and logs one deprecation line.
fn environment_account(environment: &[(String, String)]) -> Option<&str> {
    for key in [ACCOUNT_ENV, ACCOUNT_ENV_LEGACY] {
        if let Some((_, value)) = environment
            .iter()
            .find(|(name, value)| name == key && !value.is_empty())
        {
            if key == ACCOUNT_ENV_LEGACY {
                huabridge_config::env::warn_deprecated(ACCOUNT_ENV_LEGACY, ACCOUNT_ENV);
            }
            return Some(value);
        }
    }
    None
}

/// The environment-then-`.env` part shared by both orders.
fn resolve_environment_then_dotenv(
    environment: &[(String, String)],
    start_directory: &Path,
) -> Result<Option<ResolvedAccount>, AccountError> {
    if let Some(value) = environment_account(environment) {
        return validated(value, AccountSource::Environment).map(Some);
    }
    let mut directory = start_directory.to_path_buf();
    loop {
        let candidate = directory.join(".env");
        if let Ok(contents) = std::fs::read_to_string(&candidate)
            && let Some(value) = value_in(&contents)
        {
            return validated(
                &value,
                AccountSource::DotEnv {
                    path: candidate.clone(),
                },
            )
            .map(Some);
        }
        let Some(parent) = directory.parent() else {
            break;
        };
        let parent = parent.to_path_buf();
        if parent == directory {
            break;
        }
        directory = parent;
    }
    Ok(None)
}

/// Reads the account setting file at its default location.
///
/// A missing file is `Ok(None)`; a missing home directory is also `None`, because the app can
/// still fall back to the environment.
///
/// # Errors
///
/// [`AccountError::InvalidFile`] or [`AccountError::File`].
pub fn read_account_file() -> Result<Option<Account>, AccountError> {
    match default_account_file_path() {
        Ok(path) => read_account_file_at(&path),
        Err(AccountError::NoHomeDirectory) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Reads `{"userId":"<digits>"}` from `path`.
///
/// Missing or blank files are `Ok(None)`.
///
/// # Errors
///
/// [`AccountError::InvalidFile`] when the document or id is malformed, and [`AccountError::File`]
/// when it cannot be read.
pub fn read_account_file_at(path: &Path) -> Result<Option<Account>, AccountError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(AccountError::File {
                path: path.display().to_string(),
                detail: error.to_string(),
            });
        }
    };
    if bytes.iter().all(u8::is_ascii_whitespace) {
        return Ok(None);
    }
    let document: AccountFile =
        serde_json::from_slice(&bytes).map_err(|_| AccountError::InvalidFile {
            path: path.display().to_string(),
            detail: "expected {\"userId\":\"<digits>\"}".to_owned(),
        })?;
    let account = Account::new(document.user_id).map_err(|_| AccountError::InvalidFile {
        path: path.display().to_string(),
        detail: "userId must be 1–64 ASCII digits".to_owned(),
    })?;
    Ok(Some(account))
}

/// Writes the app's account setting to its default location, replacing any previous value.
///
/// Creates `~/.config/huabridge` with mode 0700 and the file with 0600, then moves it into place
/// (atomically on Unix).
///
/// # Errors
///
/// [`AccountError::NoHomeDirectory`] without a home directory, or [`AccountError::File`].
pub fn save_account(account: &Account) -> Result<PathBuf, AccountError> {
    let path = default_account_file_path()?;
    save_account_to(&path, account)?;
    Ok(path)
}

/// Writes the app's account setting to an explicit path.
///
/// # Errors
///
/// [`AccountError::File`] when the directory or file cannot be written.
pub fn save_account_to(path: &Path, account: &Account) -> Result<(), AccountError> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| AccountError::File {
        path: parent.display().to_string(),
        detail: error.to_string(),
    })?;
    set_mode(parent, 0o700);

    let bytes = serde_json::to_vec(&AccountFile {
        user_id: account.id().to_owned(),
    })
    .map_err(|error| AccountError::File {
        path: path.display().to_string(),
        detail: error.to_string(),
    })?;

    let temporary = temporary_path(path);
    let write = (|| -> io::Result<()> {
        let mut file = create_private(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()
    })();
    if let Err(error) = write {
        let _ = fs::remove_file(&temporary);
        return Err(AccountError::File {
            path: path.display().to_string(),
            detail: error.to_string(),
        });
    }
    set_mode(&temporary, 0o600);
    if let Err(error) = replace_file(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(AccountError::File {
            path: path.display().to_string(),
            detail: error.to_string(),
        });
    }
    set_mode(path, 0o600);
    Ok(())
}

/// Moves `staged` over `target`, replacing an existing file.
///
/// `fs::rename` replaces the destination on Unix but refuses an existing one on Windows, where
/// saving the account a second time would otherwise fail.
fn replace_file(staged: &Path, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    match fs::remove_file(target) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::rename(staged, target)
}

/// Removes the app's account setting from its default location.
///
/// Returns whether a file was removed. A missing home directory or file is not an error.
///
/// # Errors
///
/// [`AccountError::File`] when the file exists and cannot be removed.
pub fn clear_account_file() -> Result<bool, AccountError> {
    match default_account_file_path() {
        Ok(path) => clear_account_file_at(&path),
        Err(AccountError::NoHomeDirectory) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Removes the app's account setting at an explicit path.
///
/// # Errors
///
/// [`AccountError::File`] when the file exists and cannot be removed.
pub fn clear_account_file_at(path: &Path) -> Result<bool, AccountError> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(AccountError::File {
            path: path.display().to_string(),
            detail: error.to_string(),
        }),
    }
}

/// Default account setting location: `HUABRIDGE_ACCOUNT_FILE`, else
/// `~/.config/huabridge/account.json`.
///
/// # Errors
///
/// [`AccountError::NoHomeDirectory`] when neither the override nor a home directory is available.
pub fn default_account_file_path() -> Result<PathBuf, AccountError> {
    let home = home_directory();
    resolve_account_file_path(
        huabridge_config::env::var(ACCOUNT_FILE_ENV, ACCOUNT_FILE_ENV_LEGACY).as_deref(),
        home.as_deref(),
    )
}

/// Resolves an optional override against a home directory, expanding a leading `~`.
fn resolve_account_file_path(
    override_path: Option<&OsStr>,
    home: Option<&Path>,
) -> Result<PathBuf, AccountError> {
    match override_path.filter(|value| !value.is_empty()) {
        Some(value) => {
            let path = PathBuf::from(value);
            match (path.to_str(), home) {
                (Some(text), Some(home)) if text == "~" || text.starts_with("~/") => {
                    let rest = text.strip_prefix('~').unwrap_or(text);
                    let rest = rest.strip_prefix('/').unwrap_or(rest);
                    Ok(home.join(rest))
                }
                (Some(text), None) if text == "~" || text.starts_with("~/") => {
                    Err(AccountError::NoHomeDirectory)
                }
                _ => Ok(path),
            }
        }
        None => home
            .map(|home| huabridge_config::adopt_config_directory(home).join("account.json"))
            .ok_or(AccountError::NoHomeDirectory),
    }
}

/// The user's home directory without pulling in another dependency.
fn home_directory() -> Option<PathBuf> {
    ["HOME", "USERPROFILE"]
        .into_iter()
        .find_map(std::env::var_os)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Reads `HUABRIDGE_USER_ID` out of `.env` text.
///
#[must_use]
pub fn value_in(contents: &str) -> Option<String> {
    if let Some(value) = value_for_key(contents, ACCOUNT_ENV) {
        return Some(value);
    }
    let value = value_for_key(contents, ACCOUNT_ENV_LEGACY)?;
    huabridge_config::env::warn_deprecated(ACCOUNT_ENV_LEGACY, ACCOUNT_ENV);
    Some(value)
}

/// The value of one explicit key in `.env` text.
fn value_for_key(contents: &str, key_name: &str) -> Option<String> {
    for raw_line in contents.split('\n') {
        let mut line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("export ") {
            line = rest.trim();
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != key_name {
            continue;
        }
        let value = value.trim();
        let quoted = value.len() >= 2
            && (value.starts_with('"') || value.starts_with('\''))
            && value.ends_with(value.chars().next().unwrap_or_default());
        if quoted {
            return Some(value[1..value.len() - 1].to_owned());
        }
        let value = value.split(" #").next().unwrap_or(value).trim();
        return Some(value.to_owned());
    }
    None
}

/// The app setting file's JSON shape.
#[derive(Debug, Serialize, Deserialize)]
struct AccountFile {
    #[serde(rename = "userId")]
    user_id: String,
}

/// Validates one found value against its source.
fn validated(value: &str, source: AccountSource) -> Result<ResolvedAccount, AccountError> {
    if !is_valid_account_id(value) {
        return Err(AccountError::InvalidValue {
            origin: source.as_str(),
        });
    }
    Ok(ResolvedAccount {
        account: Account(value.to_owned()),
        source,
    })
}

/// The process environment as pairs, skipping non-UTF-8 entries.
fn process_environment() -> Vec<(String, String)> {
    std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect()
}

/// Temporary sibling of `path`, unique per process and write.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "account.json".into(), |name| name.to_string_lossy());
    let counter = TEMPORARY_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}.{counter}.tmp", std::process::id()))
}

/// Opens a new file with mode 0600 where the platform has POSIX permissions.
fn create_private(path: &Path) -> io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options.open(path)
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
    use super::*;
    use std::fs;

    fn temp_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("huawei-account-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("temp dir");
        path
    }

    #[test]
    fn reads_the_key_and_ignores_comment_and_bare_lines() {
        // AccountSourceTests.testReadsKeyAndIgnoresCommentAndBareLines.
        let contents =
            "HUABRIDGE_USER_ID=1234567890123\n\n# userId:\"9999999999999\"\n9999999999999\n";
        assert_eq!(value_in(contents), Some("1234567890123".to_owned()));
    }

    #[test]
    fn quotes_export_and_trailing_comment() {
        // AccountSourceTests.testQuotesExportAndTrailingComment.
        assert_eq!(
            value_in("export HUABRIDGE_USER_ID=\"42\""),
            Some("42".to_owned())
        );
        assert_eq!(value_in("HUABRIDGE_USER_ID='42'"), Some("42".to_owned()));
        assert_eq!(
            value_in("HUABRIDGE_USER_ID = 42 # mine"),
            Some("42".to_owned())
        );
        assert_eq!(value_in("OTHER=1\n# HUABRIDGE_USER_ID=42"), None);
        assert_eq!(value_in("HUABRIDGE_USER_ID="), Some(String::new()));
    }

    #[test]
    fn environment_wins_and_invalid_values_are_rejected() {
        // AccountSourceTests.testEnvironmentWinsAndInvalidValuesAreRejected.
        let empty = temp_dir("env");
        let resolved = resolve_from(&[(ACCOUNT_ENV.to_owned(), "777".to_owned())], &empty)
            .expect("environment value");
        assert_eq!(resolved.account.id(), "777");
        assert_eq!(resolved.source.kind(), AccountSourceKind::Environment);
        assert_eq!(resolved.source_label(), "environment");
        assert_eq!(
            resolve_from(&[(ACCOUNT_ENV.to_owned(), "12ab".to_owned())], &empty).map(|_| ()),
            Err(AccountError::InvalidValue {
                origin: "environment".to_owned()
            })
        );
        let _ = fs::remove_dir_all(&empty);
    }

    #[test]
    fn nested_dotenv_is_found_walking_up() {
        // AccountSourceTests.testFindsNearestDotEnvWalkingUp.
        let root = temp_dir("dotenv");
        let child = root.join("a/b");
        fs::create_dir_all(&child).expect("child dir");
        fs::write(root.join(".env"), "HUABRIDGE_USER_ID=555\n").expect("write .env");
        let resolved = resolve_from(&[], &child).expect("dotenv value");
        assert_eq!(resolved.account.id(), "555");
        assert_eq!(resolved.source.kind(), AccountSourceKind::DotEnv);
        assert!(resolved.source_label().ends_with("/.env"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn desktop_prefers_the_app_value_then_environment_then_dotenv() {
        let root = temp_dir("desktop-order");
        let start = root.join("work");
        fs::create_dir_all(&start).expect("start dir");
        let file = root.join("account.json");
        save_account_to(&file, &Account::new("1111111111111").expect("valid")).expect("save");
        fs::write(root.join(".env"), "HUABRIDGE_USER_ID=3333333333333\n").expect(".env");
        let environment = vec![(ACCOUNT_ENV.to_owned(), "2222222222222".to_owned())];

        let app = resolve_desktop_from(&environment, &start, Some(&file)).expect("app value");
        assert_eq!(app.account.id(), "1111111111111");
        assert_eq!(app.kind(), AccountSourceKind::ConfigFile);

        fs::remove_file(&file).expect("remove app value");
        let env = resolve_desktop_from(&environment, &start, Some(&file)).expect("env value");
        assert_eq!(env.account.id(), "2222222222222");
        assert_eq!(env.kind(), AccountSourceKind::Environment);

        let dotenv = resolve_desktop_from(&[], &start, Some(&file)).expect("dotenv value");
        assert_eq!(dotenv.account.id(), "3333333333333");
        assert_eq!(dotenv.kind(), AccountSourceKind::DotEnv);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cli_keeps_environment_then_dotenv_and_uses_the_file_last() {
        let root = temp_dir("cli-order");
        let start = root.join("work");
        fs::create_dir_all(&start).expect("start dir");
        let file = root.join("account.json");
        save_account_to(&file, &Account::new("1111111111111").expect("valid")).expect("save");
        fs::write(root.join(".env"), "HUABRIDGE_USER_ID=3333333333333\n").expect(".env");
        let environment = vec![(ACCOUNT_ENV.to_owned(), "2222222222222".to_owned())];

        let env = resolve_cli_from(&environment, &start, Some(&file)).expect("env value");
        assert_eq!(env.account.id(), "2222222222222");
        assert_eq!(env.kind(), AccountSourceKind::Environment);
        assert_eq!(env.source_label(), "environment");

        let dotenv = resolve_cli_from(&[], &start, Some(&file)).expect("dotenv value");
        assert_eq!(dotenv.account.id(), "3333333333333");
        assert_eq!(dotenv.kind(), AccountSourceKind::DotEnv);

        fs::remove_file(root.join(".env")).expect("remove .env");
        let app = resolve_cli_from(&[], &start, Some(&file)).expect("app fallback");
        assert_eq!(app.account.id(), "1111111111111");
        assert_eq!(app.kind(), AccountSourceKind::ConfigFile);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn the_app_file_round_trips_and_clears() {
        let root = temp_dir("file");
        let file = root.join("config/account.json");
        let account = Account::new("1234567890123").expect("valid");
        save_account_to(&file, &account).expect("save");
        assert_eq!(
            read_account_file_at(&file)
                .expect("read")
                .expect("value")
                .id(),
            account.id()
        );
        assert!(clear_account_file_at(&file).expect("clear"));
        assert!(!clear_account_file_at(&file).expect("clear twice"));
        assert!(read_account_file_at(&file).expect("read missing").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn saving_the_app_file_replaces_the_previous_value() {
        let root = temp_dir("replace");
        let file = root.join("config/account.json");
        save_account_to(&file, &Account::new("1234567890123").expect("valid")).expect("first save");
        save_account_to(&file, &Account::new("9876543210987").expect("valid"))
            .expect("second save");
        assert_eq!(
            read_account_file_at(&file)
                .expect("read")
                .expect("value")
                .id(),
            "9876543210987"
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn the_app_directory_is_0700_and_the_file_0600() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = temp_dir("modes");
        let file = root.join("huabridge/account.json");
        save_account_to(&file, &Account::new("1234567890123").expect("valid")).expect("save");
        let directory_mode = fs::metadata(file.parent().expect("parent"))
            .expect("dir metadata")
            .permissions()
            .mode()
            & 0o777;
        let file_mode = fs::metadata(&file)
            .expect("file metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(directory_mode, 0o700);
        assert_eq!(file_mode, 0o600);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn an_invalid_or_malformed_app_value_is_refused() {
        let root = temp_dir("invalid");
        let file = root.join("account.json");
        fs::write(&file, "{\"userId\":\"12ab\"}").expect("write");
        assert!(matches!(
            read_account_file_at(&file),
            Err(AccountError::InvalidFile { .. })
        ));
        fs::write(&file, "not json").expect("write");
        assert!(matches!(
            read_account_file_at(&file),
            Err(AccountError::InvalidFile { .. })
        ));
        fs::write(&file, "").expect("write");
        assert!(read_account_file_at(&file).expect("blank").is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn masking_and_validation_match_the_swift_helpers() {
        // AuthenticationAndAccountTests.testAccountIDMaskingNeverReturnsTheFullID.
        assert!(Account::new("12345678901234567").is_ok());
        assert!(Account::new("12345678901234567890").is_ok());
        assert!(Account::new("").is_err());
        assert!(Account::new("1234x").is_err());
        assert!(Account::new("1".repeat(65)).is_err());
        assert_eq!(
            Account::new("12345678901234567").expect("valid").masked(),
            "•••••••••••••4567"
        );
        assert_eq!(
            Account::new("12345678901234567890")
                .expect("valid")
                .masked(),
            "••••••••••••••••7890"
        );
        assert_eq!(Account::new("1234").expect("valid").masked(), "••••");
        assert_eq!(
            format!("{:?}", Account::new("12345678901234567").expect("valid")),
            "Account(<redacted>)"
        );
    }

    #[test]
    fn a_missing_key_is_not_configured() {
        let empty = temp_dir("empty");
        assert_eq!(
            resolve_from(&[], &empty).map(|_| ()),
            Err(AccountError::NotConfigured)
        );
        let _ = fs::remove_dir_all(&empty);
    }
}
