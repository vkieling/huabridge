//! Swift-compatible credential file (`~/.config/huabridge/credentials.json`, mode 0600).
//!
//! Port of `FileHuaweiCredentialStore` and `HuaweiCredentialMigration`
//! (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`) plus the record format in
//! `macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`. The format is documented in
//! `docs/fit4-connection-flow.md` (Credentials).
//!
//! The file is a JSON object mapping `slot[:deviceAddress]` to a base64-encoded record. The record
//! bytes themselves are opaque to the store; the typed helpers in this module only exist so a
//! Swift-written file can be decoded and compared semantically (Swift's `JSONEncoder` key order is
//! not stable, so fixtures record key sets and values, never raw bytes).

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use huabridge_proto::crypto::primitives::sha256;
use huabridge_session::{CredentialError, CredentialSlot, CredentialStore};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Environment variable that overrides the credential file location.
///
/// Port of the `HUABRIDGE_CREDENTIALS_FILE` lookup in `FileHuaweiCredentialStore.defaultURL`
/// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`).
pub const CREDENTIALS_FILE_ENV: &str = "HUABRIDGE_CREDENTIALS_FILE";

/// Pre-rename credential-file override, still accepted with one deprecation line.
pub const CREDENTIALS_FILE_ENV_LEGACY: &str = "HUAWEI_CREDENTIALS_FILE";

/// Counter that keeps concurrent atomic writes to one store from sharing a temporary name.
static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors from the credential file and its record encoding.
///
/// The [`CredentialFileError::InvalidFile`] message matches
/// `HuaweiCredentialStoreError.invalidFile` verbatim so fixture descriptions can be compared.
#[derive(Debug, Error)]
pub enum CredentialFileError {
    /// The root value is not a JSON object of base64 strings, or a value is not valid base64.
    ///
    /// Port of `HuaweiCredentialStoreError.invalidFile`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`).
    #[error("The credentials file is not valid JSON; no pairing action was attempted.")]
    InvalidFile,
    /// The bytes are not JSON at all.
    ///
    /// Swift reports Foundation's `NSCocoaErrorDomain` code 3840 here; the message is not part of
    /// the on-disk contract.
    #[error("the credentials file could not be parsed: {0}")]
    Parse(String),
    /// The file or its directory could not be read or written.
    #[error("credential file {} could not be accessed: {source}", path.display())]
    Io {
        /// File that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// No home directory is available for the default location.
    #[error("no home directory is available for the credentials file")]
    NoHomeDirectory,
    /// A typed record could not be encoded or decoded.
    #[error("the credential record is malformed: {0}")]
    InvalidRecord(String),
}

impl From<CredentialFileError> for CredentialError {
    fn from(error: CredentialFileError) -> Self {
        CredentialError::Storage(error.to_string())
    }
}

/// Credentials on disk instead of Keychain, so rebuilding the ad-hoc-signed app never prompts.
///
/// Port of `FileHuaweiCredentialStore`
/// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`). Keys are
/// `slot[:DEVICE_ADDRESS]` with the address upper-cased; values are base64 record bytes. Unknown
/// keys are preserved on every write.
#[derive(Debug, Clone)]
pub struct FileCredentialStore {
    url: PathBuf,
}

impl FileCredentialStore {
    /// Builds a store at an explicit path.
    #[must_use]
    pub fn new(url: impl Into<PathBuf>) -> Self {
        Self { url: url.into() }
    }

    /// Builds the store from `HUABRIDGE_CREDENTIALS_FILE`, else the default location.
    ///
    /// Port of `FileHuaweiCredentialStore.defaultURL`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`).
    ///
    /// # Errors
    ///
    /// [`CredentialFileError::NoHomeDirectory`] when neither the override nor a home directory is
    /// available.
    pub fn from_environment() -> Result<Self, CredentialFileError> {
        Ok(Self::new(default_path()?))
    }

    /// Path of the backing file.
    #[must_use]
    pub fn url(&self) -> &Path {
        &self.url
    }

    /// Reads every entry, keeping unknown keys.
    ///
    /// Port of the private `load` method (`FileHuaweiCredentialStore.swift`). A missing or empty
    /// file is an empty map, exactly as in Swift. Malformed JSON yields
    /// [`CredentialFileError::Parse`]; a valid document with the wrong shape yields
    /// [`CredentialFileError::InvalidFile`].
    ///
    /// # Errors
    ///
    /// [`CredentialFileError::Io`], [`CredentialFileError::Parse`] or
    /// [`CredentialFileError::InvalidFile`].
    pub fn load_entries(&self) -> Result<BTreeMap<String, String>, CredentialFileError> {
        let bytes = match fs::read(&self.url) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
            Err(source) => {
                return Err(CredentialFileError::Io {
                    path: self.url.clone(),
                    source,
                });
            }
        };
        if bytes.is_empty() {
            return Ok(BTreeMap::new());
        }
        let value: serde_json::Value = serde_json::from_slice(&bytes)
            .map_err(|error| CredentialFileError::Parse(error.to_string()))?;
        let serde_json::Value::Object(object) = value else {
            return Err(CredentialFileError::InvalidFile);
        };
        let mut entries = BTreeMap::new();
        for (key, value) in object {
            let serde_json::Value::String(encoded) = value else {
                return Err(CredentialFileError::InvalidFile);
            };
            entries.insert(key, encoded);
        }
        Ok(entries)
    }

    /// Slot names present for a device, in `CredentialSlot::ALL` order.
    ///
    /// Port of `FileHuaweiCredentialStore.presentSlots`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`).
    ///
    /// # Errors
    ///
    /// Whatever [`FileCredentialStore::load_entries`] reports.
    pub fn present_slots(
        &self,
        device_address: Option<&str>,
    ) -> Result<Vec<String>, CredentialFileError> {
        let entries = self.load_entries()?;
        Ok(CredentialSlot::ALL
            .into_iter()
            .filter(|slot| entries.contains_key(&entry_key(*slot, device_address)))
            .map(|slot| slot.as_str().to_owned())
            .collect())
    }

    /// Writes one record, creating the directory (0700) and file (0600) atomically.
    ///
    /// Port of `FileHuaweiCredentialStore.write` and `save`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`).
    fn write_entry(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
        value: &[u8],
    ) -> Result<(), CredentialFileError> {
        let mut entries = self.load_entries()?;
        entries.insert(entry_key(slot, device_address), BASE64.encode(value));
        self.save(&entries)
    }

    /// Removes one record; deleting an absent record does not touch the file.
    ///
    /// Port of `FileHuaweiCredentialStore.delete`
    /// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`).
    fn delete_entry(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<(), CredentialFileError> {
        let mut entries = self.load_entries()?;
        if entries.remove(&entry_key(slot, device_address)).is_none() {
            return Ok(());
        }
        self.save(&entries)
    }

    /// Copies the whole credential file to a timestamped sibling.
    ///
    /// The stale-pairing recovery in `huabridge-session` calls this before retiring a verified
    /// credential, so the old record can be restored by hand. The copy keeps the original bytes,
    /// is created with mode 0600, and never replaces an existing file: the second backup in the
    /// same second becomes `…-2.json`, then `…-3.json`.
    fn backup_file(&self, label: &str) -> Result<Option<PathBuf>, CredentialFileError> {
        let stamp = chrono::Utc::now().format("%Y%m%d-%H%M%S").to_string();
        self.backup_file_with_stamp(label, &stamp)
    }

    /// [`Self::backup_file`] with an explicit timestamp, for a deterministic test.
    fn backup_file_with_stamp(
        &self,
        label: &str,
        stamp: &str,
    ) -> Result<Option<PathBuf>, CredentialFileError> {
        let bytes = match fs::read(&self.url) {
            Ok(bytes) => bytes,
            Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => {
                return Err(CredentialFileError::Io {
                    path: self.url.clone(),
                    source,
                });
            }
        };
        let directory = self
            .url
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let stem = self
            .url
            .file_stem()
            .map_or_else(|| "credentials".into(), |stem| stem.to_string_lossy());
        let extension = self
            .url
            .extension()
            .map(|extension| extension.to_string_lossy());

        let mut suffix = 1_u32;
        loop {
            let name = backup_name(&stem, label, stamp, suffix, extension.as_deref());
            let path = directory.join(name);
            let mut file = match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(file) => file,
                Err(source) if source.kind() == io::ErrorKind::AlreadyExists => {
                    suffix = suffix.saturating_add(1);
                    continue;
                }
                Err(source) => {
                    return Err(CredentialFileError::Io {
                        path: path.clone(),
                        source,
                    });
                }
            };
            let write_result = file.write_all(&bytes).and_then(|()| file.sync_all());
            drop(file);
            if let Err(source) = write_result {
                let _ = fs::remove_file(&path);
                return Err(CredentialFileError::Io {
                    path: path.clone(),
                    source,
                });
            }
            set_mode(&path, 0o600);
            return Ok(Some(path));
        }
    }

    /// Serialises every entry with sorted keys and replaces the file atomically.
    ///
    /// Port of the private `save` method (`FileHuaweiCredentialStore.swift`), which writes with
    /// `JSONSerialization` sorted keys, `.atomic` and POSIX mode 0600.
    fn save(&self, entries: &BTreeMap<String, String>) -> Result<(), CredentialFileError> {
        let directory = self
            .url
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(directory).map_err(|source| CredentialFileError::Io {
            path: directory.to_path_buf(),
            source,
        })?;
        set_mode(directory, 0o700);

        let bytes = serde_json::to_vec(entries)
            .map_err(|error| CredentialFileError::Parse(error.to_string()))?;
        let temporary = temporary_path(&self.url);
        let write_result = (|| {
            fs::write(&temporary, &bytes).map_err(|source| CredentialFileError::Io {
                path: temporary.clone(),
                source,
            })?;
            set_mode(&temporary, 0o600);
            fs::rename(&temporary, &self.url).map_err(|source| CredentialFileError::Io {
                path: self.url.clone(),
                source,
            })?;
            set_mode(&self.url, 0o600);
            Ok(())
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        write_result
    }
}

impl CredentialStore for FileCredentialStore {
    fn read(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<Option<Vec<u8>>, CredentialError> {
        let entries = self.load_entries()?;
        let Some(encoded) = entries.get(&entry_key(slot, device_address)) else {
            return Ok(None);
        };
        // Swift maps undecodable base64 to `invalidFile`, not to a missing value.
        let bytes = BASE64
            .decode(encoded)
            .map_err(|_| CredentialFileError::InvalidFile)?;
        Ok(Some(bytes))
    }

    fn write(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
        value: &[u8],
    ) -> Result<(), CredentialError> {
        self.write_entry(slot, device_address, value)?;
        Ok(())
    }

    fn delete(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<(), CredentialError> {
        self.delete_entry(slot, device_address)?;
        Ok(())
    }

    fn backup(&self, label: &str) -> Result<Option<String>, CredentialError> {
        Ok(self.backup_file(label)?.map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| path.display().to_string())
        }))
    }
}

/// File name of one backup: `stem.label-YYYYMMDD-HHMMSS[-N].ext`.
fn backup_name(
    stem: &str,
    label: &str,
    stamp: &str,
    suffix: u32,
    extension: Option<&str>,
) -> String {
    let counter = if suffix == 1 {
        String::new()
    } else {
        format!("-{suffix}")
    };
    match extension {
        Some(extension) => format!("{stem}.{label}-{stamp}{counter}.{extension}"),
        None => format!("{stem}.{label}-{stamp}{counter}"),
    }
}

/// Outcome of a Keychain-to-file credential migration.
///
/// Port of `HuaweiCredentialMigration.Result`
/// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MigrationOutcome {
    /// Slot names copied, in `CredentialSlot::ALL` order.
    Migrated(Vec<String>),
    /// The source had no record for the device; the destination was not touched.
    NothingToMigrate,
}

/// Copies every slot that exists in `source` into `destination`, then removes it from `source`.
///
/// Port of `HuaweiCredentialMigration.migrate`
/// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`). The copy happens before any
/// delete, so an interrupted migration leaves the source records intact. Source delete failures
/// are ignored, as in Swift (`try?`).
///
/// # Errors
///
/// Whatever the two stores report through [`CredentialError`].
pub fn migrate(
    device_address: &str,
    source: &dyn CredentialStore,
    destination: &FileCredentialStore,
) -> Result<MigrationOutcome, CredentialError> {
    migrate_slots(device_address, source, destination, &CredentialSlot::ALL)
}

/// [`migrate`] over an explicit slot list.
///
/// # Errors
///
/// Whatever the two stores report through [`CredentialError`].
pub fn migrate_slots(
    device_address: &str,
    source: &dyn CredentialStore,
    destination: &FileCredentialStore,
    slots: &[CredentialSlot],
) -> Result<MigrationOutcome, CredentialError> {
    let mut migrated = Vec::new();
    for slot in slots {
        let Some(value) = source.read(*slot, Some(device_address))? else {
            continue;
        };
        destination.write(*slot, Some(device_address), &value)?;
        migrated.push((*slot).as_str().to_owned());
    }
    if migrated.is_empty() {
        return Ok(MigrationOutcome::NothingToMigrate);
    }
    for slot in slots {
        if migrated.iter().any(|name| name == slot.as_str()) {
            let _ = source.delete(*slot, Some(device_address));
        }
    }
    Ok(MigrationOutcome::Migrated(migrated))
}

/// The `slot` or `slot:DEVICE_ADDRESS` key used by the file.
///
/// Port of the private `key` method (`FileHuaweiCredentialStore.swift`): an absent or empty
/// address yields the plain slot name.
#[must_use]
pub fn entry_key(slot: CredentialSlot, device_address: Option<&str>) -> String {
    match device_address {
        Some(address) if !address.is_empty() => {
            format!("{}:{}", slot.as_str(), address.to_uppercase())
        }
        _ => slot.as_str().to_owned(),
    }
}

/// Default credential file location.
///
/// Port of `FileHuaweiCredentialStore.defaultURL`
/// (`macos/Sources/HuaweiWatchCore/HuaweiFileCredentialStore.swift`).
///
/// # Errors
///
/// [`CredentialFileError::NoHomeDirectory`] when no home directory is available.
pub fn default_path() -> Result<PathBuf, CredentialFileError> {
    let home = directories::BaseDirs::new().map(|base| base.home_dir().to_path_buf());
    let override_path =
        huabridge_config::env::var(CREDENTIALS_FILE_ENV, CREDENTIALS_FILE_ENV_LEGACY);
    resolve_path(override_path.as_deref(), home.as_deref())
}

/// Resolves an optional `HUABRIDGE_CREDENTIALS_FILE` value against a home directory.
///
/// A `~` prefix expands like `NSString.expandingTildeInPath`; without an override the default is
/// `<home>/.config/huabridge/credentials.json`.
fn resolve_path(
    override_path: Option<&std::ffi::OsStr>,
    home: Option<&Path>,
) -> Result<PathBuf, CredentialFileError> {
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
                    Err(CredentialFileError::NoHomeDirectory)
                }
                _ => Ok(path),
            }
        }
        None => home
            .map(|home| huabridge_config::adopt_config_directory(home).join("credentials.json"))
            .ok_or(CredentialFileError::NoHomeDirectory),
    }
}

/// Temporary sibling of `path`, unique per process and write.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "credentials.json".into(), |name| name.to_string_lossy());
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

/// The `client-identity` record stored by the Swift client.
///
/// Port of `HuaweiClientIdentity` (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`). Key
/// names match `JSONEncoder`: `syntheticAddress`, `serial`, `androidID`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientIdentityRecord {
    /// Synthetic `FF:FF:FF:xx:xx:xx` Bluetooth address used for HiChain.
    pub synthetic_address: String,
    /// Six upper-case hex digits derived from the address suffix.
    pub serial: String,
    /// 32 upper-case hex digits used as the HiChain self auth id.
    #[serde(rename = "androidID")]
    pub android_id: String,
}

impl ClientIdentityRecord {
    /// Encodes the record exactly like `JSONEncoder().encode(HuaweiClientIdentity)`.
    ///
    /// # Errors
    ///
    /// [`CredentialFileError::InvalidRecord`] when serialisation fails.
    pub fn encode(&self) -> Result<Vec<u8>, CredentialFileError> {
        serde_json::to_vec(self)
            .map_err(|error| CredentialFileError::InvalidRecord(error.to_string()))
    }

    /// Decodes a record written by the Swift client.
    ///
    /// # Errors
    ///
    /// [`CredentialFileError::InvalidRecord`] when the bytes are not a client identity.
    pub fn decode(bytes: &[u8]) -> Result<Self, CredentialFileError> {
        serde_json::from_slice(bytes)
            .map_err(|error| CredentialFileError::InvalidRecord(error.to_string()))
    }
}

/// Authentication mode stored beside a credential.
///
/// Port of `HuaweiStoredAuthenticationMode`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`). `path` is the
/// `HuaweiAuthenticationPath` raw value (`hiChain` or `legacy`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredAuthenticationMode {
    /// Authentication path raw value.
    pub path: String,
    /// HiChain support type byte.
    pub support_type: u8,
    /// HiChain authentication mode byte.
    pub authentication_mode: u8,
}

/// A pending or persistent auth-credential record.
///
/// Port of the private `HuaweiCredentialRecord`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`). Swift encodes `credential: Data` as
/// a base64 string and omits a nil `authenticationMode`; both are reproduced here.
///
/// `Debug` redacts the credential: it is the op-1 authToken and must never reach a log.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthCredentialRecord {
    /// Record version; Swift only accepts 1.
    pub version: i64,
    /// Lower-case SHA-256 hex of the configured Huawei account id.
    pub account_fingerprint: String,
    /// The op-1 authToken, base64 on disk.
    #[serde(with = "credential_base64")]
    pub credential: Vec<u8>,
    /// Authentication mode the credential was registered with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authentication_mode: Option<StoredAuthenticationMode>,
}

impl std::fmt::Debug for AuthCredentialRecord {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthCredentialRecord")
            .field("version", &self.version)
            .field("account_fingerprint", &self.account_fingerprint)
            .field(
                "credential",
                &format_args!("<redacted, {} bytes>", self.credential.len()),
            )
            .field("authentication_mode", &self.authentication_mode)
            .finish()
    }
}

impl AuthCredentialRecord {
    /// Encodes the record exactly like `JSONEncoder().encode(HuaweiCredentialRecord)`.
    ///
    /// # Errors
    ///
    /// [`CredentialFileError::InvalidRecord`] when serialisation fails.
    pub fn encode(&self) -> Result<Vec<u8>, CredentialFileError> {
        serde_json::to_vec(self)
            .map_err(|error| CredentialFileError::InvalidRecord(error.to_string()))
    }

    /// Decodes a record written by the Swift client.
    ///
    /// # Errors
    ///
    /// [`CredentialFileError::InvalidRecord`] when the bytes are not a credential record.
    pub fn decode(bytes: &[u8]) -> Result<Self, CredentialFileError> {
        serde_json::from_slice(bytes)
            .map_err(|error| CredentialFileError::InvalidRecord(error.to_string()))
    }
}

/// Lower-case SHA-256 hex of the Huawei account id.
///
/// Port of the digest half of `HuaweiCredentialLifecycle.fingerprint`
/// (`macos/Sources/HuaweiWatchCore/HuaweiCredentials.swift`). The account-id validity check lives
/// with the lifecycle in `huabridge-session`; this helper only fixes the on-disk fingerprint format.
#[must_use]
pub fn account_fingerprint(account_id: &str) -> String {
    use std::fmt::Write as _;
    sha256(account_id.as_bytes())
        .iter()
        .fold(String::with_capacity(64), |mut text, byte| {
            // Writing into a `String` cannot fail.
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// Serde adapter that stores record bytes as base64, like Swift's `Data` encoding.
mod credential_base64 {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use serde::{Deserialize as _, Deserializer, Serializer};

    pub fn serialize<S>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&BASE64.encode(bytes))
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<u8>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let encoded = String::deserialize(deserializer)?;
        BASE64.decode(encoded).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn test_store(directory: &tempfile::TempDir) -> FileCredentialStore {
        FileCredentialStore::new(directory.path().join("credentials.json"))
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn write_hex_file(path: &Path, hex_text: &str) {
        let bytes: Vec<u8> = (0..hex_text.len())
            .step_by(2)
            .map(|index| u8::from_str_radix(&hex_text[index..index + 2], 16).expect("fixture hex"))
            .collect();
        fs::write(path, bytes).expect("write fixture file");
    }

    #[test]
    fn default_path_prefers_the_override_and_falls_back_to_the_config_directory() {
        let root = tempfile::tempdir().expect("temp dir");
        let home = root.path();
        assert_eq!(
            resolve_path(None, Some(home)).expect("default path"),
            home.join(".config/huabridge/credentials.json")
        );
        assert_eq!(
            resolve_path(Some(OsStr::new("")), Some(home)).expect("empty override"),
            home.join(".config/huabridge/credentials.json")
        );
        assert_eq!(
            resolve_path(Some(OsStr::new("/tmp/credentials.json")), Some(home))
                .expect("absolute override"),
            PathBuf::from("/tmp/credentials.json")
        );
        assert_eq!(
            resolve_path(Some(OsStr::new("~/credentials.json")), Some(home))
                .expect("tilde override"),
            home.join("credentials.json")
        );
        assert_eq!(
            resolve_path(Some(OsStr::new("~")), Some(home)).expect("bare tilde"),
            home
        );
        assert_eq!(
            resolve_path(Some(OsStr::new("relative/credentials.json")), Some(home))
                .expect("relative override"),
            PathBuf::from("relative/credentials.json")
        );
        assert!(matches!(
            resolve_path(None, None),
            Err(CredentialFileError::NoHomeDirectory)
        ));
        assert!(matches!(
            resolve_path(Some(OsStr::new("~/credentials.json")), None),
            Err(CredentialFileError::NoHomeDirectory)
        ));
        assert_eq!(
            resolve_path(Some(OsStr::new("/tmp/credentials.json")), None)
                .expect("absolute override without a home"),
            PathBuf::from("/tmp/credentials.json")
        );
    }

    #[test]
    fn the_default_path_adopts_the_pre_rename_config_directory() {
        let root = tempfile::tempdir().expect("temp dir");
        let legacy = root.path().join(".config/huawei-fit");
        fs::create_dir_all(&legacy).expect("legacy config");
        fs::write(legacy.join("credentials.json"), "{}").expect("legacy credential");

        let path = resolve_path(None, Some(root.path())).expect("default path");
        assert_eq!(path, root.path().join(".config/huabridge/credentials.json"));
        assert!(path.is_file(), "the credential file is copied");
        assert!(
            legacy.join("credentials.json").is_file(),
            "the old tree stays"
        );
    }

    #[test]
    fn reads_a_swift_style_file_whatever_its_key_order() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        let address = "AA:BB:CC:DD:EE:FF";
        let identity = br#"{"androidID":"44444444444444444444444444444444","serial":"112233","syntheticAddress":"FF:FF:FF:11:22:33"}"#;
        let record = format!(
            concat!(
                r#"{{"credential":"{}","version":1,"#,
                r#""authenticationMode":{{"supportType":1,"authenticationMode":2,"path":"hiChain"}},"#,
                r#""accountFingerprint":"6ed645ef0e1abea1bf1e4e935ff04f9e18d39812387f63cda3415b46240f0405"}}"#
            ),
            BASE64.encode([0x5a; 32])
        );
        // JSONSerialization writes compact, sorted-key JSON; this fixture deliberately uses a
        // different key order so the reader cannot depend on it.
        let file = format!(
            r#"{{"persistent-auth-credential:{address}":"{}","client-identity:{address}":"{}"}}"#,
            BASE64.encode(record.as_bytes()),
            BASE64.encode(identity)
        );
        fs::write(store.url(), file).expect("seed swift file");

        let identity_bytes = store
            .read(CredentialSlot::ClientIdentity, Some(address))
            .expect("read identity")
            .expect("identity");
        assert_eq!(
            ClientIdentityRecord::decode(&identity_bytes).expect("decode identity"),
            ClientIdentityRecord {
                synthetic_address: "FF:FF:FF:11:22:33".to_owned(),
                serial: "112233".to_owned(),
                android_id: "44".repeat(16),
            }
        );
        let record_bytes = store
            .read(CredentialSlot::PersistentAuthCredential, Some(address))
            .expect("read record")
            .expect("record");
        let decoded = AuthCredentialRecord::decode(&record_bytes).expect("decode record");
        assert_eq!(decoded.version, 1);
        assert_eq!(decoded.credential, vec![0x5a; 32]);
        assert_eq!(
            decoded.authentication_mode,
            Some(StoredAuthenticationMode {
                path: "hiChain".to_owned(),
                support_type: 1,
                authentication_mode: 2,
            })
        );
        assert_eq!(
            store.present_slots(Some(address)).expect("slots"),
            vec![
                "client-identity".to_owned(),
                "persistent-auth-credential".to_owned()
            ]
        );

        // Writing another slot keeps the Swift-written entries byte-for-byte.
        let before = store.load_entries().expect("entries before");
        store
            .write(CredentialSlot::PeerAuthIdentity, None, b"peer")
            .expect("write global slot");
        let after = store.load_entries().expect("entries after");
        assert_eq!(
            after.get(&entry_key(
                CredentialSlot::PersistentAuthCredential,
                Some(address)
            )),
            before.get(&entry_key(
                CredentialSlot::PersistentAuthCredential,
                Some(address)
            ))
        );
        assert_eq!(
            after.get(&entry_key(CredentialSlot::ClientIdentity, Some(address))),
            before.get(&entry_key(CredentialSlot::ClientIdentity, Some(address)))
        );
        assert_eq!(
            after.get("peer-auth-identity").map(String::as_str),
            Some(BASE64.encode(b"peer").as_str())
        );

        // A record without `authenticationMode` stays readable.
        let legacy = r#"{"version":1,"accountFingerprint":"00","credential":"AQID"}"#;
        let decoded =
            AuthCredentialRecord::decode(legacy.as_bytes()).expect("decode legacy record");
        assert_eq!(decoded.credential, vec![1, 2, 3]);
        assert_eq!(decoded.authentication_mode, None);
    }

    #[test]
    fn slot_keys_use_upper_case_addresses_and_plain_names_for_global_records() {
        let address = Some("aa:bb:cc:dd:ee:ff");
        assert_eq!(
            entry_key(CredentialSlot::ClientIdentity, address),
            "client-identity:AA:BB:CC:DD:EE:FF"
        );
        assert_eq!(
            entry_key(CredentialSlot::PeerAuthIdentity, None),
            "peer-auth-identity"
        );
        assert_eq!(
            entry_key(CredentialSlot::PeerAuthIdentity, Some("")),
            "peer-auth-identity"
        );
    }

    #[test]
    fn writes_round_trip_with_file_and_directory_permissions() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        let address = "AA:BB:CC:DD:EE:FF";

        assert!(
            store
                .read(CredentialSlot::PersistentAuthCredential, Some(address))
                .expect("read missing file")
                .is_none()
        );
        store
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(address),
                &[1, 2, 3],
            )
            .expect("write record");
        assert_eq!(
            store
                .read(CredentialSlot::PersistentAuthCredential, Some(address))
                .expect("read record"),
            Some(vec![1, 2, 3])
        );
        assert_eq!(
            store.present_slots(Some(address)).expect("present slots"),
            vec!["persistent-auth-credential".to_owned()]
        );

        let entries = store.load_entries().expect("load entries");
        assert!(
            BASE64
                .decode(
                    &entries[&entry_key(CredentialSlot::PersistentAuthCredential, Some(address))]
                )
                .is_ok()
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let file_mode = fs::metadata(store.url())
                .expect("file metadata")
                .permissions()
                .mode()
                & 0o777;
            let directory_mode = fs::metadata(directory.path())
                .expect("directory metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(file_mode, 0o600);
            assert_eq!(directory_mode, 0o700);
        }

        store
            .delete(CredentialSlot::PersistentAuthCredential, Some(address))
            .expect("delete record");
        assert!(
            store
                .read(CredentialSlot::PersistentAuthCredential, Some(address))
                .expect("read deleted record")
                .is_none()
        );
    }

    #[test]
    fn backup_copies_the_bytes_with_mode_0600_and_never_overwrites() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        store
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some("AA:BB:CC:DD:EE:FF"),
                b"old-record",
            )
            .expect("write record");
        let original = fs::read(store.url()).expect("original bytes");

        let first = store
            .backup_file_with_stamp("stale", "20261122-164212")
            .expect("first backup")
            .expect("a backup file");
        assert_eq!(
            first.file_name().and_then(|name| name.to_str()),
            Some("credentials.stale-20261122-164212.json")
        );
        assert_eq!(fs::read(&first).expect("backup bytes"), original);

        let second = store
            .backup_file_with_stamp("stale", "20261122-164212")
            .expect("second backup")
            .expect("a second backup file");
        assert_eq!(
            second.file_name().and_then(|name| name.to_str()),
            Some("credentials.stale-20261122-164212-2.json")
        );
        assert_eq!(fs::read(&second).expect("second backup bytes"), original);
        // The original is untouched.
        assert_eq!(
            fs::read(store.url()).expect("original after backup"),
            original
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            for path in [&first, &second] {
                let mode = fs::metadata(path)
                    .expect("backup metadata")
                    .permissions()
                    .mode()
                    & 0o777;
                assert_eq!(mode, 0o600, "{}", path.display());
            }
        }
    }

    #[test]
    fn backup_of_a_missing_file_is_absent_and_creates_nothing() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        assert_eq!(store.backup("stale").expect("backup"), None);
        assert!(!store.url().exists());
        let siblings: Vec<PathBuf> = fs::read_dir(directory.path())
            .expect("directory")
            .map(|entry| entry.expect("entry").path())
            .collect();
        assert!(siblings.is_empty(), "{siblings:?}");
    }

    #[test]
    fn unknown_keys_and_other_devices_survive_a_write() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        let path = store.url().to_path_buf();
        fs::create_dir_all(path.parent().expect("parent")).expect("create directory");
        fs::write(
            &path,
            r#"{"future-slot": "AAAA", "persistent-auth-credential:FF:FF:FF:00:00:01": "AQID"}"#,
        )
        .expect("seed file");

        store
            .write(
                CredentialSlot::ClientIdentity,
                Some("aa:bb:cc:dd:ee:ff"),
                b"identity",
            )
            .expect("write record");

        let entries = store.load_entries().expect("load entries");
        assert_eq!(entries.get("future-slot").map(String::as_str), Some("AAAA"));
        assert_eq!(
            entries
                .get("persistent-auth-credential:FF:FF:FF:00:00:01")
                .map(String::as_str),
            Some("AQID")
        );
        assert_eq!(
            entries
                .get("client-identity:AA:BB:CC:DD:EE:FF")
                .map(String::as_str),
            Some(BASE64.encode(b"identity").as_str())
        );
    }

    #[test]
    fn deleting_an_absent_record_does_not_create_the_file() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        store
            .delete(CredentialSlot::PeerAuthIdentity, Some("AA:BB:CC:DD:EE:FF"))
            .expect("delete absent record");
        assert!(!store.url().exists());
    }

    #[test]
    fn invalid_json_and_wrong_root_shape_are_distinct_errors() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        fs::write(store.url(), b"not-json").expect("seed invalid file");
        let parse_error = store.load_entries().expect_err("must not parse");
        assert!(matches!(parse_error, CredentialFileError::Parse(_)));
        assert!(matches!(
            store.read(CredentialSlot::PersistentAuthCredential, None),
            Err(CredentialError::Storage(_))
        ));

        fs::write(store.url(), b"[]").expect("seed array file");
        let shape_error = store.load_entries().expect_err("must reject array");
        assert!(matches!(shape_error, CredentialFileError::InvalidFile));
        assert_eq!(
            shape_error.to_string(),
            "The credentials file is not valid JSON; no pairing action was attempted."
        );

        fs::write(store.url(), b"{\"client-identity\": 7}").expect("seed non-string value");
        assert!(matches!(
            store.load_entries(),
            Err(CredentialFileError::InvalidFile)
        ));
    }

    #[test]
    fn invalid_base64_in_a_record_is_an_invalid_file() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = test_store(&directory);
        fs::write(store.url(), br#"{"client-identity":"!!!!"}"#).expect("seed file");
        assert!(matches!(
            store.read(CredentialSlot::ClientIdentity, None),
            Err(CredentialError::Storage(_))
        ));
    }

    #[test]
    fn client_identity_and_auth_records_encode_like_the_swift_records() {
        let identity = ClientIdentityRecord {
            synthetic_address: "FF:FF:FF:11:22:33".to_owned(),
            serial: "112233".to_owned(),
            android_id: "44".repeat(16),
        };
        let text = String::from_utf8(identity.encode().expect("encode identity")).expect("utf-8");
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(value["syntheticAddress"], "FF:FF:FF:11:22:33");
        assert_eq!(value["serial"], "112233");
        assert_eq!(value["androidID"], "44".repeat(16));
        assert_eq!(
            ClientIdentityRecord::decode(text.as_bytes()).expect("decode identity"),
            identity
        );

        let record = AuthCredentialRecord {
            version: 1,
            account_fingerprint: "00".repeat(32),
            credential: vec![0x5a; 32],
            authentication_mode: Some(StoredAuthenticationMode {
                path: "hiChain".to_owned(),
                support_type: 1,
                authentication_mode: 2,
            }),
        };
        let text = String::from_utf8(record.encode().expect("encode record")).expect("utf-8");
        let value: serde_json::Value = serde_json::from_str(&text).expect("json");
        assert_eq!(value["version"], 1);
        assert_eq!(value["accountFingerprint"], "00".repeat(32));
        assert_eq!(value["credential"], BASE64.encode([0x5a; 32]));
        assert_eq!(value["authenticationMode"]["path"], "hiChain");
        assert_eq!(value["authenticationMode"]["supportType"], 1);
        assert_eq!(value["authenticationMode"]["authenticationMode"], 2);
        assert_eq!(
            AuthCredentialRecord::decode(text.as_bytes()).expect("decode record"),
            record
        );
    }

    #[test]
    fn credential_records_redact_the_token_in_debug() {
        let record = AuthCredentialRecord {
            version: 1,
            account_fingerprint: "00".repeat(32),
            credential: vec![0x11, 0x22, 0x33, 0x44],
            authentication_mode: None,
        };
        let text = format!("{record:?}");
        assert!(text.contains("<redacted, 4 bytes>"), "{text}");
        assert!(!text.contains("1122"), "{text}");
    }

    #[test]
    fn account_fingerprint_is_lower_case_sha256_hex() {
        assert_eq!(
            account_fingerprint("12345678901234567890"),
            "6ed645ef0e1abea1bf1e4e935ff04f9e18d39812387f63cda3415b46240f0405"
        );
    }

    #[test]
    fn migration_copies_then_removes_and_a_missing_source_leaves_the_destination_alone() {
        let source_directory = tempfile::tempdir().expect("temp dir");
        let destination_directory = tempfile::tempdir().expect("temp dir");
        let source = test_store(&source_directory);
        let destination = test_store(&destination_directory);
        let address = "AA:BB:CC:DD:EE:FF";

        source
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(address),
                b"synthetic-token",
            )
            .expect("source token");
        source
            .write(
                CredentialSlot::ClientIdentity,
                Some(address),
                b"synthetic-identity",
            )
            .expect("source identity");

        assert_eq!(
            migrate(address, &source, &destination).expect("migrate"),
            MigrationOutcome::Migrated(vec![
                "client-identity".to_owned(),
                "persistent-auth-credential".to_owned()
            ])
        );
        assert_eq!(
            destination
                .read(CredentialSlot::PersistentAuthCredential, Some(address))
                .expect("destination token"),
            Some(b"synthetic-token".to_vec())
        );
        assert!(
            source
                .read(CredentialSlot::ClientIdentity, Some(address))
                .expect("source identity after migration")
                .is_none()
        );

        let empty_destination = FileCredentialStore::new(
            tempfile::tempdir()
                .expect("temp dir")
                .path()
                .join("credentials.json"),
        );
        let empty_address = "FF:FF:FF:00:00:01";
        assert_eq!(
            migrate(
                empty_address,
                &test_store(&source_directory),
                &empty_destination
            )
            .expect("migrate empty"),
            MigrationOutcome::NothingToMigrate
        );
        assert!(!empty_destination.url().exists());
    }

    /// Every case of `fixtures/credentials/file-store.json`.
    ///
    /// The fixture records semantic values (key sets, permissions, decoded records) because
    /// Swift's `JSONEncoder` key order is not stable (as the fixtures show).
    #[test]
    fn credential_file_fixture_cases() {
        let suite = huabridge_test_fixtures::load("credentials", "file-store");
        suite.assert_all(|case| match case.name.as_str() {
            "file-with-all-three-slots" => check_all_slots(case),
            "migration-copies-then-removes-source" => check_migration(case),
            "migration-with-nothing-to-copy" => check_nothing_to_migrate(case),
            "non-json-file-throws-foundation-error" => check_non_json(case),
            "json-with-wrong-root-shape-is-invalid-file" => check_wrong_root(case),
            other => Err(format!("unhandled fixture case {other}")),
        });
    }

    fn check_all_slots(case: &huabridge_test_fixtures::Case) -> Result<(), String> {
        let address = case.str_in("deviceAddress");
        let account_id = case.str_in("accountID");
        let verified = case.hex_in("verifiedCredentialHex");
        let pending = case.hex_in("pendingCredentialHex");
        let identity = case.json_in("clientIdentity");
        let mode = case.json_in("authenticationMode");
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let store = test_store(&directory);

        let identity_record = ClientIdentityRecord {
            synthetic_address: identity["syntheticAddress"]
                .as_str()
                .ok_or("clientIdentity.syntheticAddress")?
                .to_owned(),
            serial: identity["serial"]
                .as_str()
                .ok_or("clientIdentity.serial")?
                .to_owned(),
            android_id: identity["androidID"]
                .as_str()
                .ok_or("clientIdentity.androidID")?
                .to_owned(),
        };
        let stored_mode = StoredAuthenticationMode {
            path: mode["path"]
                .as_str()
                .ok_or("authenticationMode.path")?
                .to_owned(),
            support_type: u8::try_from(
                mode["supportType"]
                    .as_u64()
                    .ok_or("authenticationMode.supportType")?,
            )
            .map_err(|error| error.to_string())?,
            authentication_mode: u8::try_from(
                mode["authenticationMode"]
                    .as_u64()
                    .ok_or("authenticationMode.authenticationMode")?,
            )
            .map_err(|error| error.to_string())?,
        };
        let phase_fingerprint = account_fingerprint(account_id);

        store
            .write(
                CredentialSlot::ClientIdentity,
                Some(address),
                &identity_record
                    .encode()
                    .map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        let persistent = AuthCredentialRecord {
            version: 1,
            account_fingerprint: phase_fingerprint.clone(),
            credential: verified.clone(),
            authentication_mode: Some(stored_mode.clone()),
        };
        store
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(address),
                &persistent.encode().map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;
        let pending_record = AuthCredentialRecord {
            version: 1,
            account_fingerprint: phase_fingerprint.clone(),
            credential: pending.clone(),
            authentication_mode: Some(stored_mode),
        };
        store
            .write(
                CredentialSlot::PendingAuthCredential,
                Some(address),
                &pending_record.encode().map_err(|error| error.to_string())?,
            )
            .map_err(|error| error.to_string())?;

        let entries = store.load_entries().map_err(|error| error.to_string())?;
        let expected_keys: Vec<&str> = case
            .json_out("fileKeys")
            .as_array()
            .ok_or("fileKeys")?
            .iter()
            .map(|value| value.as_str().ok_or("fileKeys entry"))
            .collect::<Result<_, _>>()?;
        let keys: Vec<&str> = entries.keys().map(String::as_str).collect();
        if keys != expected_keys {
            return Err(format!("file keys {keys:?} != {expected_keys:?}"));
        }
        if entries.len() as u64 != case.u64_out("fileSlotCount") {
            return Err(format!("{} entries", entries.len()));
        }
        if case.str_out("fileValueKind") != "base64-record" {
            return Err("unexpected fileValueKind".to_owned());
        }
        for encoded in entries.values() {
            BASE64
                .decode(encoded)
                .map_err(|error| format!("value is not base64: {error}"))?;
        }

        let present = store
            .present_slots(Some(address))
            .map_err(|error| error.to_string())?;
        let expected_present: Vec<&str> = case
            .json_out("presentSlots")
            .as_array()
            .ok_or("presentSlots")?
            .iter()
            .map(|value| value.as_str().ok_or("presentSlots entry"))
            .collect::<Result<_, _>>()?;
        if present != expected_present {
            return Err(format!("present slots {present:?} != {expected_present:?}"));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let file_mode = fs::metadata(store.url())
                .map_err(|error| error.to_string())?
                .permissions()
                .mode()
                & 0o777;
            let directory_mode = fs::metadata(directory.path())
                .map_err(|error| error.to_string())?
                .permissions()
                .mode()
                & 0o777;
            if u64::from(file_mode) != case.u64_out("filePermissions") {
                return Err(format!("file mode {file_mode:o}"));
            }
            if u64::from(directory_mode) != case.u64_out("directoryPermissions") {
                return Err(format!("directory mode {directory_mode:o}"));
            }
        }

        let expected_records = case.json_out("records");
        let identity_bytes = store
            .read(CredentialSlot::ClientIdentity, Some(address))
            .map_err(|error| error.to_string())?
            .ok_or("missing client identity")?;
        let decoded_identity =
            ClientIdentityRecord::decode(&identity_bytes).map_err(|error| error.to_string())?;
        let expected_identity = &expected_records["clientIdentity"];
        if decoded_identity.synthetic_address != expected_identity["syntheticAddress"] {
            return Err("synthetic address mismatch".to_owned());
        }
        if decoded_identity.serial != expected_identity["serial"] {
            return Err("serial mismatch".to_owned());
        }
        if decoded_identity.android_id != expected_identity["androidID"] {
            return Err("android id mismatch".to_owned());
        }

        for (slot, key) in [
            (
                CredentialSlot::PersistentAuthCredential,
                "persistent-auth-credential",
            ),
            (
                CredentialSlot::PendingAuthCredential,
                "pending-auth-credential",
            ),
        ] {
            let bytes = store
                .read(slot, Some(address))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| format!("missing {key}"))?;
            let record = AuthCredentialRecord::decode(&bytes).map_err(|error| error.to_string())?;
            let expected = &expected_records[key];
            if record.version != expected["version"].as_i64().ok_or("version")? {
                return Err(format!("{key}: version mismatch"));
            }
            if record.account_fingerprint != expected["accountFingerprint"] {
                return Err(format!("{key}: fingerprint mismatch"));
            }
            if hex(&record.credential) != expected["credentialHex"] {
                return Err(format!("{key}: credential mismatch"));
            }
            let mode = record.authentication_mode.ok_or("missing mode")?;
            let expected_mode = &expected["authenticationMode"];
            if mode.path != expected_mode["path"] {
                return Err(format!("{key}: path mismatch"));
            }
            if u64::from(mode.support_type)
                != expected_mode["supportType"].as_u64().ok_or("supportType")?
            {
                return Err(format!("{key}: support type mismatch"));
            }
            if u64::from(mode.authentication_mode)
                != expected_mode["authenticationMode"]
                    .as_u64()
                    .ok_or("authenticationMode")?
            {
                return Err(format!("{key}: auth mode mismatch"));
            }
        }

        let verified_bytes = AuthCredentialRecord::decode(
            &store
                .read(CredentialSlot::PersistentAuthCredential, Some(address))
                .map_err(|error| error.to_string())?
                .ok_or("missing persistent record")?,
        )
        .map_err(|error| error.to_string())?;
        if hex(&verified_bytes.credential) != case.str_out("verifiedCredentialHex") {
            return Err("verified credential mismatch".to_owned());
        }
        let pending_bytes = AuthCredentialRecord::decode(
            &store
                .read(CredentialSlot::PendingAuthCredential, Some(address))
                .map_err(|error| error.to_string())?
                .ok_or("missing pending record")?,
        )
        .map_err(|error| error.to_string())?;
        if hex(&pending_bytes.credential) != case.str_out("pendingCredentialHex") {
            return Err("pending credential mismatch".to_owned());
        }
        Ok(())
    }

    fn check_migration(case: &huabridge_test_fixtures::Case) -> Result<(), String> {
        let address = case.str_in("deviceAddress");
        let source_directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let destination_directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let source = test_store(&source_directory);
        let destination = test_store(&destination_directory);
        let source_slots = case.json_in("sourceSlots");
        let object = source_slots.as_object().ok_or("sourceSlots")?;
        for (name, value) in object {
            let slot =
                CredentialSlot::parse_name(name).ok_or_else(|| format!("unknown slot {name}"))?;
            let text = value.as_str().ok_or("sourceSlots value")?;
            let bytes = (0..text.len())
                .step_by(2)
                .map(|index| u8::from_str_radix(&text[index..index + 2], 16))
                .collect::<Result<Vec<u8>, _>>()
                .map_err(|error| error.to_string())?;
            source
                .write(slot, Some(address), &bytes)
                .map_err(|error| error.to_string())?;
        }

        let outcome = migrate(address, &source, &destination).map_err(|error| error.to_string())?;
        let MigrationOutcome::Migrated(migrated) = outcome else {
            return Err("expected a migration".to_owned());
        };
        let expected_migrated: Vec<&str> = case
            .json_out("migratedSlots")
            .as_array()
            .ok_or("migratedSlots")?
            .iter()
            .map(|value| value.as_str().ok_or("migratedSlots entry"))
            .collect::<Result<_, _>>()?;
        if migrated != expected_migrated {
            return Err(format!("migrated {migrated:?} != {expected_migrated:?}"));
        }

        let destination_slots = destination
            .present_slots(Some(address))
            .map_err(|error| error.to_string())?;
        let expected_destination: Vec<&str> = case
            .json_out("destinationSlots")
            .as_array()
            .ok_or("destinationSlots")?
            .iter()
            .map(|value| value.as_str().ok_or("destinationSlots entry"))
            .collect::<Result<_, _>>()?;
        if destination_slots != expected_destination {
            return Err(format!(
                "destination slots {destination_slots:?} != {expected_destination:?}"
            ));
        }

        let source_remaining = source
            .present_slots(Some(address))
            .map_err(|error| error.to_string())?;
        let expected_source: Vec<&str> = case
            .json_out("sourceSlots")
            .as_array()
            .ok_or("sourceSlots expected")?
            .iter()
            .map(|value| value.as_str().ok_or("sourceSlots entry"))
            .collect::<Result<_, _>>()?;
        if source_remaining != expected_source {
            return Err(format!(
                "source slots {source_remaining:?} != {expected_source:?}"
            ));
        }

        let persistent = destination
            .read(CredentialSlot::PersistentAuthCredential, Some(address))
            .map_err(|error| error.to_string())?
            .ok_or("missing persistent record")?;
        if hex(&persistent) != case.str_out("destinationPersistentHex") {
            return Err("destination persistent value mismatch".to_owned());
        }
        Ok(())
    }

    fn check_nothing_to_migrate(case: &huabridge_test_fixtures::Case) -> Result<(), String> {
        let address = case.str_in("deviceAddress");
        let source_directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let destination_directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let source = test_store(&source_directory);
        let destination =
            FileCredentialStore::new(destination_directory.path().join("credentials.json"));

        let outcome = migrate(address, &source, &destination).map_err(|error| error.to_string())?;
        let expected = match outcome {
            MigrationOutcome::NothingToMigrate => "nothingToMigrate",
            MigrationOutcome::Migrated(_) => "migrated",
        };
        if expected != case.str_out("result") {
            return Err(format!("result {expected}"));
        }
        if destination.url().exists() != case.bool_out("fileExists") {
            return Err("destination file state mismatch".to_owned());
        }
        Ok(())
    }

    fn check_non_json(case: &huabridge_test_fixtures::Case) -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let store = test_store(&directory);
        let hex_text = case.str_in("fileContentsHex");
        write_hex_file(store.url(), hex_text);
        match store.load_entries() {
            Err(CredentialFileError::Parse(_)) => Ok(()),
            Err(other) => Err(format!("expected a parse error, got {other:?}")),
            Ok(_) => Err("expected a parse error".to_owned()),
        }
    }

    fn check_wrong_root(case: &huabridge_test_fixtures::Case) -> Result<(), String> {
        let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
        let store = test_store(&directory);
        write_hex_file(store.url(), case.str_in("fileContentsHex"));
        let error = store.load_entries().expect_err("must reject the shape");
        if !matches!(error, CredentialFileError::InvalidFile) {
            return Err(format!("expected InvalidFile, got {error:?}"));
        }
        let expected = &case.json_out("error")["description"];
        if serde_json::Value::String(error.to_string()) != *expected {
            return Err(format!("description {} != {expected}", error));
        }
        Ok(())
    }
}
