//! The provider token and consent file (`~/.config/huabridge/providers/pocketcasts.json`).
//!
//! One file per provider, created with mode 0600 in a 0700 directory, the same way
//! `huabridge-store::credential_file` writes `credentials.json`. The only contents are the session
//! token and the one-time network-consent flag:
//!
//! ```json
//! { "token": "<opaque>", "consent": true }
//! ```
//!
//! The e-mail address, the password and any account name stay out of the file. A signed-out
//! provider keeps its consent: the notice is asked once, not on every sign-in. Nothing here is
//! logged or returned by a command except `signedIn` and `consentAccepted`.

use std::env;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

/// Directory under the app's config directory.
pub const PROVIDERS_DIRECTORY: &str = "providers";
/// The Pocket Casts record's file name.
pub const POCKET_CASTS_FILE: &str = "pocketcasts.json";
/// The YouTube record's file name. It holds only the one-time notice flag; no account or cookie.
pub const YOUTUBE_FILE: &str = "youtube.json";
/// The Spotify record's file name. It holds only the one-time notice flag; no Spotify account,
/// token or link.
pub const SPOTIFY_FILE: &str = "spotify.json";
/// Environment override, used by tests and by a developer who wants a throwaway store.
pub const PROVIDERS_DIRECTORY_ENV: &str = "HUABRIDGE_PROVIDERS_DIR";

/// Pre-rename provider directory override, still accepted with one deprecation line.
pub const PROVIDERS_DIRECTORY_ENV_LEGACY: &str = "HUAWEI_FIT_PROVIDERS_DIR";

/// Counter that keeps concurrent atomic writes from sharing a temporary name.
static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A provider file failure. Messages name the path, never the contents.
#[derive(Debug, thiserror::Error)]
pub enum ProviderStoreError {
    /// No home directory is available for the default location.
    #[error("no home directory is available for the provider store")]
    NoHomeDirectory,
    /// Reading or writing the file failed.
    #[error("the provider store {} could not be used: {source}", path.display())]
    Io {
        /// File that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The file is not the expected JSON object.
    #[error("the provider store {} is not valid JSON: {source}", path.display())]
    Json {
        /// File that failed.
        path: PathBuf,
        /// Parse error. It never includes the file's contents.
        #[source]
        source: serde_json::Error,
    },
}

/// What one provider's file holds.
///
/// The token is optional because signing out rewrites the file without it; `consent` is the
/// network opt-in and survives a sign-out. `Debug` is written by hand so a token cannot reach a
/// log through a derived formatter.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
    #[serde(default)]
    consent: bool,
}

impl std::fmt::Debug for ProviderRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProviderRecord")
            .field("token", &self.token.as_ref().map(|_| "<redacted>"))
            .field("consent", &self.consent)
            .finish()
    }
}

/// One provider's token file.
#[derive(Debug, Clone)]
pub struct ProviderStore {
    path: Option<PathBuf>,
}

impl ProviderStore {
    /// A store at an explicit path. Tests use a temporary directory.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: Some(path.into()),
        }
    }

    /// A store with no backing file.
    ///
    /// Used when no home directory exists. Reads and writes report
    /// [`ProviderStoreError::NoHomeDirectory`] instead of resolving a relative path against the
    /// process working directory, where a notice file would otherwise appear.
    #[must_use]
    pub fn unavailable() -> Self {
        Self { path: None }
    }

    /// The default Pocket Casts store, honouring `HUABRIDGE_PROVIDERS_DIR`.
    ///
    /// Without that override the path is `<home>/.config/huabridge/providers/pocketcasts.json`.
    /// A missing home directory is kept as `None` and reported by the first read or write.
    #[must_use]
    pub fn default_pocketcasts() -> Self {
        Self {
            path: default_path(POCKET_CASTS_FILE),
        }
    }

    /// The default YouTube notice store, honouring [`PROVIDERS_DIRECTORY_ENV`].
    ///
    /// Without that override the path is `<home>/.config/huabridge/providers/youtube.json`.
    /// Only `consent` is ever written: YouTube needs no account, password, cookie or token here.
    #[must_use]
    pub fn default_youtube() -> Self {
        Self {
            path: default_path(YOUTUBE_FILE),
        }
    }

    /// The default Spotify notice store, honouring [`PROVIDERS_DIRECTORY_ENV`].
    ///
    /// Without that override the path is `<home>/.config/huabridge/providers/spotify.json`.
    /// Only `consent` is ever written: the app never signs in to Spotify and stores no link.
    #[must_use]
    pub fn default_spotify() -> Self {
        Self {
            path: default_path(SPOTIFY_FILE),
        }
    }

    /// The backing path, when one is available.
    #[must_use]
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// The signed-in token, if any.
    ///
    /// # Errors
    ///
    /// [`ProviderStoreError`] when the file cannot be read or parsed.
    pub fn token(&self) -> Result<Option<String>, ProviderStoreError> {
        Ok(self.read()?.token)
    }

    /// Whether the one-time network notice was accepted.
    ///
    /// # Errors
    ///
    /// [`ProviderStoreError`] when the file cannot be read or parsed.
    pub fn consent(&self) -> Result<bool, ProviderStoreError> {
        Ok(self.read()?.consent)
    }

    /// Stores a new token and keeps the consent flag.
    ///
    /// # Errors
    ///
    /// [`ProviderStoreError`] when the file cannot be written.
    pub fn set_token(&self, token: &str) -> Result<(), ProviderStoreError> {
        let mut record = self.read()?;
        record.token = Some(token.to_owned());
        self.write(&record)
    }

    /// Forgets the token but keeps the consent flag.
    ///
    /// # Errors
    ///
    /// [`ProviderStoreError`] when the file cannot be written.
    pub fn clear_token(&self) -> Result<(), ProviderStoreError> {
        let mut record = self.read()?;
        if record.token.is_none() {
            return Ok(());
        }
        record.token = None;
        self.write(&record)
    }

    /// Records the one-time network consent.
    ///
    /// # Errors
    ///
    /// [`ProviderStoreError`] when the file cannot be written.
    pub fn set_consent(&self, accepted: bool) -> Result<(), ProviderStoreError> {
        let mut record = self.read()?;
        record.consent = accepted;
        self.write(&record)
    }

    fn read(&self) -> Result<ProviderRecord, ProviderStoreError> {
        let Some(path) = self.path.as_ref() else {
            return Err(ProviderStoreError::NoHomeDirectory);
        };
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => {
                return Ok(ProviderRecord::default());
            }
            Err(source) => {
                return Err(ProviderStoreError::Io {
                    path: path.clone(),
                    source,
                });
            }
        };
        if bytes.is_empty() {
            return Ok(ProviderRecord::default());
        }
        serde_json::from_slice(&bytes).map_err(|source| ProviderStoreError::Json {
            path: path.clone(),
            source,
        })
    }

    /// Replaces the file atomically with mode 0600 in a 0700 directory.
    fn write(&self, record: &ProviderRecord) -> Result<(), ProviderStoreError> {
        let Some(path) = self.path.as_ref() else {
            return Err(ProviderStoreError::NoHomeDirectory);
        };
        let directory = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(directory).map_err(|source| ProviderStoreError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
        set_mode(directory, 0o700);

        let bytes = serde_json::to_vec(record).map_err(|source| ProviderStoreError::Json {
            path: path.clone(),
            source,
        })?;
        let temporary = temporary_path(path);
        let result = (|| {
            let mut file =
                fs::File::create(&temporary).map_err(|source| ProviderStoreError::Io {
                    path: temporary.clone(),
                    source,
                })?;
            file.write_all(&bytes)
                .and_then(|()| file.sync_all())
                .map_err(|source| ProviderStoreError::Io {
                    path: temporary.clone(),
                    source,
                })?;
            drop(file);
            set_mode(&temporary, 0o600);
            fs::rename(&temporary, path).map_err(|source| ProviderStoreError::Io {
                path: path.clone(),
                source,
            })?;
            set_mode(path, 0o600);
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}

/// The default provider directory, honouring [`PROVIDERS_DIRECTORY_ENV`].
fn default_directory() -> Option<PathBuf> {
    if let Some(override_path) =
        huabridge_config::env::var(PROVIDERS_DIRECTORY_ENV, PROVIDERS_DIRECTORY_ENV_LEGACY)
    {
        return Some(PathBuf::from(override_path));
    }
    env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .map(|home| huabridge_config::adopt_config_directory(Path::new(&home)))
        .map(|config| config.join(PROVIDERS_DIRECTORY))
}

fn default_path(file_name: &str) -> Option<PathBuf> {
    default_directory().map(|directory| directory.join(file_name))
}

/// Temporary sibling of `path`, unique per process and write.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "provider.json".into(), |name| name.to_string_lossy());
    let counter = TEMPORARY_COUNTER.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(".{name}.{}.{counter}.tmp", std::process::id()))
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

    #[test]
    fn a_missing_file_is_signed_out_and_not_consented() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = ProviderStore::new(directory.path().join(POCKET_CASTS_FILE));
        assert_eq!(store.token().expect("token"), None);
        assert!(!store.consent().expect("consent"));
    }

    #[test]
    fn a_store_without_a_home_never_uses_a_relative_path() {
        let store = ProviderStore::unavailable();
        assert!(store.path().is_none());
        assert!(matches!(
            store.consent(),
            Err(ProviderStoreError::NoHomeDirectory)
        ));
        assert!(matches!(
            store.set_consent(true),
            Err(ProviderStoreError::NoHomeDirectory)
        ));
    }

    #[test]
    fn the_token_round_trips_and_signing_out_keeps_consent() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = ProviderStore::new(directory.path().join(POCKET_CASTS_FILE));
        store.set_consent(true).expect("consent");
        store.set_token("token-example").expect("token");

        assert_eq!(
            store.token().expect("token").as_deref(),
            Some("token-example")
        );
        assert!(store.consent().expect("consent"));

        store.clear_token().expect("sign out");
        assert_eq!(store.token().expect("token"), None);
        assert!(
            store.consent().expect("consent"),
            "the one-time notice stays accepted after signing out"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_file_is_0600_in_a_0700_directory_and_holds_no_password() {
        use std::os::unix::fs::PermissionsExt as _;

        let directory = tempfile::tempdir().expect("temp dir");
        let providers = directory.path().join(PROVIDERS_DIRECTORY);
        let store = ProviderStore::new(providers.join(POCKET_CASTS_FILE));
        store.set_consent(true).expect("consent");
        store.set_token("token-example").expect("token");

        let file_mode = fs::metadata(providers.join(POCKET_CASTS_FILE))
            .expect("file")
            .permissions()
            .mode()
            & 0o777;
        let directory_mode = fs::metadata(&providers)
            .expect("directory")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(file_mode, 0o600);
        assert_eq!(directory_mode, 0o700);

        let text = fs::read_to_string(providers.join(POCKET_CASTS_FILE)).expect("text");
        assert!(text.contains("token-example"));
        assert!(
            !text.contains("password") && !text.contains("@"),
            "the file must hold only the token and consent flag: {text}"
        );
    }

    #[test]
    fn a_malformed_file_is_an_error_not_an_empty_store() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join(POCKET_CASTS_FILE);
        fs::write(&path, "not json").expect("write");
        let store = ProviderStore::new(&path);
        assert!(matches!(
            store.token(),
            Err(ProviderStoreError::Json { .. })
        ));
    }

    #[test]
    fn the_debug_form_redacts_the_token() {
        let record = ProviderRecord {
            token: Some("secret-example".to_owned()),
            consent: true,
        };
        let text = format!("{record:?}");
        assert!(!text.contains("secret-example"));
        assert!(text.contains("redacted"));
    }
}
