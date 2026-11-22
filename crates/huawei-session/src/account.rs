//! Huawei account id resolution and masking (`HUAWEI_USER_ID`, nearest `.env`).
//!
//! Port of `HuaweiAccountSource` and `HuaweiAccountSourceError`
//! (`macos/Sources/HuaweiWatchCore/HuaweiAccountSource.swift`). The account id is a secret-ish
//! identifier: [`Account`] has no `Serialize` implementation, redacts itself in `Debug`, and only
//! ever leaves the process in the `1a/05` request payload.

use std::fmt;
use std::path::{Path, PathBuf};

use thiserror::Error;

use huawei_proto::codec::account::{is_valid_account_id, masked_account_id};

/// Environment variable that carries the account id.
///
/// Port of `HuaweiAccountSource.key`.
pub const ACCOUNT_ENV: &str = "HUAWEI_USER_ID";

/// Where an account id came from.
///
/// Port of `HuaweiAccountSource.Resolved.source`: `"environment"` or the `.env` path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountSource {
    /// The process environment.
    Environment,
    /// A `.env` file, in the form Swift prints it (the absolute path).
    DotEnv(PathBuf),
}

impl AccountSource {
    /// The Swift `source` string.
    #[must_use]
    pub fn as_str(&self) -> String {
        match self {
            Self::Environment => "environment".to_owned(),
            Self::DotEnv(path) => path.to_string_lossy().into_owned(),
        }
    }
}

/// A validated Huawei account id.
///
/// Port of `HuaweiAccountID` (`macos/Sources/HuaweiWatchCore/HuaweiAccountCommand.swift`).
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
    /// Port of `HuaweiAccountID.masked(_:)` through the crate-local helper.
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
/// Port of `HuaweiAccountSource.Resolved`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedAccount {
    /// The validated id.
    pub account: Account,
    /// `"environment"` or the `.env` path.
    pub source: String,
}

/// Resolving the account id failed.
///
/// Port of `HuaweiAccountSourceError`; the descriptions match the Swift strings.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum AccountError {
    /// Neither the environment nor any `.env` upward from the current directory has the key.
    #[error(
        "No Huawei user ID found. Set HUAWEI_USER_ID in the environment or in a .env file in the current directory (or a parent)."
    )]
    NotConfigured,
    /// A value was found but is not 1–64 ASCII decimal digits.
    #[error(
        "HUAWEI_USER_ID from {origin} is not 1–64 ASCII decimal digits; no watch command was sent."
    )]
    InvalidValue {
        /// Where the value came from: `"environment"`, `"caller"` or a `.env` path.
        origin: String,
    },
    /// The current working directory could not be determined.
    #[error("the current directory could not be read: {0}")]
    CurrentDirectory(String),
}

impl AccountError {
    /// The Swift enum case name, as the CLI reports it.
    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::NotConfigured => "notConfigured",
            Self::InvalidValue { .. } => "invalidValue",
            Self::CurrentDirectory(_) => "notConfigured",
        }
    }
}

/// Resolves the account id from the process environment and the current directory.
///
/// Port of `HuaweiAccountSource.resolve()` with its default arguments.
///
/// # Errors
///
/// As [`resolve_from`].
pub fn resolve() -> Result<ResolvedAccount, AccountError> {
    let environment: Vec<(String, String)> = std::env::vars_os()
        .filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?)))
        .collect();
    let start = std::env::current_dir()
        .map_err(|error| AccountError::CurrentDirectory(error.to_string()))?;
    resolve_from(&environment, &start)
}

/// Resolves the account id from an explicit environment and start directory.
///
/// Port of `HuaweiAccountSource.resolve(environment:startDirectory:)`: the environment wins, then
/// the nearest `.env` walking up to the filesystem root.
///
/// # Errors
///
/// [`AccountError::NotConfigured`] when no value exists, and [`AccountError::InvalidValue`] when
/// the environment or a `.env` value is not a valid id.
pub fn resolve_from(
    environment: &[(String, String)],
    start_directory: &Path,
) -> Result<ResolvedAccount, AccountError> {
    if let Some((_, value)) = environment
        .iter()
        .find(|(key, value)| key == ACCOUNT_ENV && !value.is_empty())
    {
        return validated(value, "environment");
    }
    let mut directory = start_directory.to_path_buf();
    loop {
        let candidate = directory.join(".env");
        if let Ok(contents) = std::fs::read_to_string(&candidate)
            && let Some(value) = value_in(&contents)
        {
            return validated(&value, &candidate.to_string_lossy());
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
    Err(AccountError::NotConfigured)
}

/// Reads `HUAWEI_USER_ID` out of `.env` text.
///
/// Port of `HuaweiAccountSource.value(in:)`: `KEY=value` or `export KEY=value`, optional matching
/// quotes, `#` comment lines and ` #` trailing comments ignored, every other line skipped.
#[must_use]
pub fn value_in(contents: &str) -> Option<String> {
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
        if key.trim() != ACCOUNT_ENV {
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

/// Validates one found value against its source.
fn validated(value: &str, source: &str) -> Result<ResolvedAccount, AccountError> {
    if !is_valid_account_id(value) {
        return Err(AccountError::InvalidValue {
            origin: source.to_owned(),
        });
    }
    Ok(ResolvedAccount {
        account: Account(value.to_owned()),
        source: source.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn reads_the_key_and_ignores_comment_and_bare_lines() {
        // AccountSourceTests.testReadsKeyAndIgnoresCommentAndBareLines.
        let contents =
            "HUAWEI_USER_ID=1234567890123\n\n# userId:\"9999999999999\"\n9999999999999\n";
        assert_eq!(value_in(contents), Some("1234567890123".to_owned()));
    }

    #[test]
    fn quotes_export_and_trailing_comment() {
        // AccountSourceTests.testQuotesExportAndTrailingComment.
        assert_eq!(
            value_in("export HUAWEI_USER_ID=\"42\""),
            Some("42".to_owned())
        );
        assert_eq!(value_in("HUAWEI_USER_ID='42'"), Some("42".to_owned()));
        assert_eq!(
            value_in("HUAWEI_USER_ID = 42 # mine"),
            Some("42".to_owned())
        );
        assert_eq!(value_in("OTHER=1\n# HUAWEI_USER_ID=42"), None);
        assert_eq!(value_in("HUAWEI_USER_ID="), Some(String::new()));
    }

    #[test]
    fn environment_wins_and_invalid_values_are_rejected() {
        // AccountSourceTests.testEnvironmentWinsAndInvalidValuesAreRejected.
        let empty = std::env::temp_dir().join(format!("huawei-account-{}", std::process::id()));
        fs::create_dir_all(&empty).expect("temp dir");
        let resolved = resolve_from(&[(ACCOUNT_ENV.to_owned(), "777".to_owned())], &empty)
            .expect("environment value");
        assert_eq!(resolved.account.id(), "777");
        assert_eq!(resolved.source, "environment");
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
        let root = std::env::temp_dir().join(format!("huawei-dotenv-{}", std::process::id()));
        let child = root.join("a/b");
        fs::create_dir_all(&child).expect("child dir");
        fs::write(root.join(".env"), "HUAWEI_USER_ID=555\n").expect("write .env");
        let resolved = resolve_from(&[], &child).expect("dotenv value");
        assert_eq!(resolved.account.id(), "555");
        assert!(resolved.source.ends_with("/.env"));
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
        let empty = std::env::temp_dir().join(format!("huawei-empty-{}", std::process::id()));
        fs::create_dir_all(&empty).expect("temp dir");
        assert_eq!(
            resolve_from(&[], &empty).map(|_| ()),
            Err(AccountError::NotConfigured)
        );
        let _ = fs::remove_dir_all(&empty);
    }
}
