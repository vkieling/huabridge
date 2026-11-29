//! Startup restore and the one authenticated check the desktop app makes when it opens.
//!
//! The last live watch that completed a pairing or authenticated a read is remembered in
//! `~/.config/huabridge/startup.json`, separate from the store's `devices.last_seen` field: that
//! field records a listing or an attempted run, which is not evidence that the watch accepted this
//! Mac's credential. On launch the remembered identity is selected before any Bluetooth helper is
//! started, so every screen can read the cache for that address.
//!
//! With the user's setting on (an explicit opt-in for every newly remembered watch; a value the
//! user already saved is preserved) the app then makes exactly one read-only authenticated check:
//! a single `Intent::Fetch(Device)` connection that submits the
//! account, closes, and never pairs, reads an area, keeps a socket or retries. A failure leaves the
//! watch's history and pairing alone; the UI offers an explicit retry or pairing action.
//!
//! Demo mode never opens this file: the simulator has no relationship with the user's live watch.

use std::fs;
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use huabridge_proto::policy::Area;
use huabridge_session::connect::ConnectError;
use huabridge_session::fetch::SessionOpener as _;

use crate::dto::{PairingStatus, StartupPhase, StartupStatus};
use crate::error::CommandResult;
use crate::opener::{SessionSetup, WatchOpener};
use crate::state::AppState;
use crate::sync::{SyncObserver, TraceEmitter};
use crate::time;

/// File name inside the app's config directory.
pub const STARTUP_FILE: &str = "startup.json";
/// On-disk format version.
const STARTUP_VERSION: u32 = 1;
/// Counter that keeps two writes in one process from sharing a temporary name.
static TEMPORARY_COUNTER: AtomicU64 = AtomicU64::new(0);

/// The watch the app restores and, when enabled, checks once at launch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedWatch {
    /// Bluetooth address. Local-only; never printed by the UI or trace.
    pub address: String,
    /// The safe display name captured at the successful pairing or read.
    #[serde(default)]
    pub name: String,
    /// When the watch last accepted this Mac's credential, ISO 8601.
    #[serde(default)]
    pub last_authenticated_at: String,
}

/// The app's persistent startup setting.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupRecord {
    /// Format version.
    #[serde(default = "startup_version")]
    pub version: u32,
    /// Last watch that actually completed a pairing or authenticated a read.
    #[serde(default)]
    pub watch: Option<RememberedWatch>,
    /// Whether to make the one startup check. On by default for the first remembered watch; the
    /// user can turn it off in App settings.
    ///
    /// An existing record keeps whatever the user saved, and `false` stays off across restarts.
    /// A legacy file that omitted the field is read as `true` too: that was the old behaviour, and
    /// silently changing a saved setting is worse than keeping it.
    #[serde(default = "default_legacy_true")]
    pub check_on_open: bool,
}

impl Default for StartupRecord {
    fn default() -> Self {
        Self {
            version: STARTUP_VERSION,
            watch: None,
            check_on_open: true,
        }
    }
}

impl StartupRecord {
    /// Records a successful pairing/authentication, keeping the user's check setting once a watch
    /// was already remembered. The first remembered watch turns the check on.
    fn remember(&mut self, address: &str, name: &str, at: &str) {
        let first_watch = self.watch.is_none();
        let previous_name = self
            .watch
            .as_ref()
            .filter(|watch| watch.address.eq_ignore_ascii_case(address))
            .map(|watch| watch.name.clone())
            .unwrap_or_default();
        let name = name.trim();
        let name = if name.is_empty() {
            previous_name
        } else {
            name.to_owned()
        };
        self.version = STARTUP_VERSION;
        if first_watch {
            self.check_on_open = true;
        }
        self.watch = Some(RememberedWatch {
            address: address.trim().to_ascii_uppercase(),
            name,
            last_authenticated_at: at.to_owned(),
        });
    }
}

fn startup_version() -> u32 {
    STARTUP_VERSION
}

/// The old serialized default. A record without the field keeps its previous behaviour.
fn default_legacy_true() -> bool {
    true
}

/// Reads and writes [`StartupRecord`] beside the credential file.
///
/// The file is created atomically with mode 0600 in a 0700 directory. A missing, corrupt or
/// future-version file is treated as "no remembered watch"; it must never stop the app from
/// starting or point it at a watch the user did not save.
#[derive(Debug, Clone)]
pub struct StartupStore {
    path: PathBuf,
}

impl StartupStore {
    /// A store at an explicit path, used by tests and by the live app.
    #[must_use]
    pub fn at(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }

    /// The live store beside `credentials.json`.
    ///
    /// # Errors
    ///
    /// [`StartupError::Path`] when no config directory can be resolved.
    pub fn from_environment() -> Result<Self, StartupError> {
        let credentials = huabridge_store::credential_file::default_path()
            .map_err(|error| StartupError::Path(error.to_string()))?;
        Ok(Self::at(credentials.with_file_name(STARTUP_FILE)))
    }

    /// Path of the backing file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the record, falling back to the default when the file is absent or unusable.
    #[must_use]
    pub fn load(&self) -> StartupRecord {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return StartupRecord::default();
            }
            Err(error) => {
                tracing::warn!(%error, path = %self.path.display(), "the startup setting could not be read");
                return StartupRecord::default();
            }
        };
        let record: StartupRecord = match serde_json::from_slice(&bytes) {
            Ok(record) => record,
            Err(error) => {
                tracing::warn!(%error, path = %self.path.display(), "the startup setting is not valid JSON");
                return StartupRecord::default();
            }
        };
        if record.version != STARTUP_VERSION {
            tracing::warn!(
                version = record.version,
                path = %self.path.display(),
                "the startup setting has an unsupported version"
            );
            return StartupRecord::default();
        }
        record
    }

    /// Replaces the file atomically with mode 0600 in a 0700 directory.
    ///
    /// # Errors
    ///
    /// [`StartupError::Io`] or [`StartupError::Json`].
    pub fn save(&self, record: &StartupRecord) -> Result<(), StartupError> {
        let parent = self
            .path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|source| StartupError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
        set_mode(parent, 0o700);
        let text = serde_json::to_vec_pretty(record).map_err(|error| StartupError::Json {
            path: self.path.clone(),
            detail: error.to_string(),
        })?;
        let temporary = write_private_temporary(&self.path, &text)?;
        if let Err(source) = fs::rename(&temporary, &self.path) {
            // A failed rename must not leave a private temporary behind.
            let _ = fs::remove_file(&temporary);
            return Err(StartupError::Io {
                path: self.path.clone(),
                source,
            });
        }
        Ok(())
    }
}

/// Writes a unique sibling temporary with mode 0600 from its first byte.
fn write_private_temporary(path: &Path, text: &[u8]) -> Result<PathBuf, StartupError> {
    for _ in 0..16 {
        let temporary = temporary_path(path);
        match write_private_new(&temporary, text) {
            Ok(()) => return Ok(temporary),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(source) => {
                return Err(StartupError::Io {
                    path: temporary,
                    source,
                });
            }
        }
    }
    Err(StartupError::Io {
        path: path.to_path_buf(),
        source: io::Error::new(
            io::ErrorKind::AlreadyExists,
            "no unique startup temporary could be created",
        ),
    })
}

#[cfg(unix)]
fn write_private_new(path: &Path, text: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.write_all(text)
}

#[cfg(not(unix))]
fn write_private_new(path: &Path, text: &[u8]) -> io::Result<()> {
    use std::io::Write as _;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(text)
}

/// Runtime view of the saved watch and the session-local check phase.
/// Where the selected watch came from.
///
/// An explicit record is the watch the user last paired or read. A verification fallback is the
/// only persistent credential for the configured account. History is a local successful read with
/// no matching credential: it restores the cached screens offline and never starts a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreSource {
    /// The explicit `startup.json` record.
    Remembered,
    /// The only verified credential for the configured account.
    VerifiedCredential,
    /// A single watch with a successful local read, without a matching credential.
    History,
}

#[derive(Debug, Clone)]
pub struct StartupState {
    record: StartupRecord,
    phase: StartupPhase,
    detail: String,
    source: RestoreSource,
    /// Whether the automatic check may run for this restore. A history-only restore is offline.
    automatic_check: bool,
}

impl StartupState {
    /// The demo-mode state. It never reads or writes the live file.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            record: StartupRecord {
                check_on_open: false,
                ..StartupRecord::default()
            },
            phase: StartupPhase::Off,
            detail: "Demo mode does not read or write the live startup setting.".to_owned(),
            source: RestoreSource::Remembered,
            automatic_check: false,
        }
    }

    /// Builds the state from a stored record and this Mac's saved pairing state.
    #[must_use]
    pub fn from_record(record: StartupRecord, pairing: PairingStatus) -> Self {
        Self::from_record_source(record, pairing, RestoreSource::Remembered)
    }

    /// Builds the state from a record that may have been inferred locally.
    #[must_use]
    pub fn from_record_source(
        record: StartupRecord,
        pairing: PairingStatus,
        source: RestoreSource,
    ) -> Self {
        if record.watch.is_none() {
            return Self {
                record,
                phase: StartupPhase::Off,
                detail: "No watch has completed a pairing on this Mac yet.".to_owned(),
                source,
                automatic_check: false,
            };
        }
        let automatic_check = record.check_on_open
            && pairing == PairingStatus::Paired
            && source != RestoreSource::History;
        let (phase, detail) = if pairing == PairingStatus::Attention {
            (StartupPhase::CredentialRejected, rejected_detail(source))
        } else if pairing != PairingStatus::Paired {
            (StartupPhase::CredentialMissing, missing_detail(source))
        } else if !record.check_on_open {
            (
                StartupPhase::Ready,
                "Saved watch restored. The automatic startup check is off; cached screens stay available.".to_owned(),
            )
        } else if source == RestoreSource::VerifiedCredential {
            (
                StartupPhase::Ready,
                "Saved watch restored from the only verified credential for the configured account. Cached screens stay available; the Bluetooth link is closed.".to_owned(),
            )
        } else {
            (
                StartupPhase::Ready,
                "Saved watch restored from its last authenticated session. Cached screens stay available; the Bluetooth link is closed.".to_owned(),
            )
        };
        Self {
            record,
            phase,
            detail,
            source,
            automatic_check,
        }
    }

    /// The record as persisted.
    #[must_use]
    pub fn record(&self) -> &StartupRecord {
        &self.record
    }

    /// The remembered watch, if any.
    #[must_use]
    pub fn watch(&self) -> Option<&RememberedWatch> {
        self.record.watch.as_ref()
    }

    /// The frontend status.
    #[must_use]
    pub fn status(&self) -> StartupStatus {
        StartupStatus {
            known_watch: self.record.watch.is_some(),
            check_on_open: self.record.check_on_open,
            automatic_check: self.automatic_check,
            phase: self.phase,
            detail: self.detail.clone(),
            checked_at: self
                .record
                .watch
                .as_ref()
                .map(|watch| watch.last_authenticated_at.clone())
                .filter(|at| !at.is_empty()),
        }
    }

    /// Records the session-local phase without changing the persisted watch.
    pub fn set_phase(&mut self, phase: StartupPhase, detail: impl Into<String>) {
        self.phase = phase;
        self.detail = detail.into();
    }

    /// Marks whether this launch may still run the automatic check.
    pub fn set_automatic_check(&mut self, allowed: bool) {
        self.automatic_check = allowed;
    }

    /// Replaces the persisted check setting without resetting the current session phase.
    ///
    /// A toggle is not a new restore: a failed or unanswered check keeps its words, and a Ready
    /// watch stays Ready instead of being sent back through a fresh-looking restore.
    pub fn set_check_on_open(&mut self, enabled: bool) {
        self.record.check_on_open = enabled;
        // A settings toggle is not a launch: it must never schedule another automatic check in
        // this session. The saved setting still applies to the next launch.
        self.automatic_check = false;
        if self.phase == StartupPhase::Ready {
            self.detail = if source_has_verified_credential(self.source) {
                if enabled {
                    "Saved watch restored. The one automatic check is on; cached screens stay available.".to_owned()
                } else {
                    "Saved watch restored. The automatic startup check is off; cached screens stay available.".to_owned()
                }
            } else {
                missing_detail(self.source)
            };
        }
    }

    /// Records a watch that just completed a pairing or an authenticated read.
    pub fn remember_authenticated(&mut self, address: &str, name: &str, at: &str) {
        self.record.remember(address, name, at);
        self.source = RestoreSource::Remembered;
        self.phase = StartupPhase::Ready;
        // A pairing or read already authenticated this watch in this session; a later automatic
        // check would be a duplicate.
        self.automatic_check = false;
        self.detail =
            "Ready; the watch accepted the saved credential and the link is closed.".to_owned();
    }

    /// Recomputes the phase after the saved pairing state changed.
    pub fn set_pairing(&mut self, pairing: PairingStatus) {
        let record = self.record.clone();
        *self = Self::from_record_source(record, pairing, self.source);
    }
}

fn source_has_verified_credential(source: RestoreSource) -> bool {
    source != RestoreSource::History
}

fn rejected_detail(source: RestoreSource) -> String {
    match source {
        RestoreSource::History => {
            "Restored offline from this Mac's last successful read, but its saved pairing was rejected. Pair the watch to read it again.".to_owned()
        }
        RestoreSource::VerifiedCredential => {
            "The only verified credential for the configured account was rejected. Pair the watch again to restore access.".to_owned()
        }
        RestoreSource::Remembered => {
            "The watch rejected the saved credential. Pair again to restore access.".to_owned()
        }
    }
}

fn missing_detail(source: RestoreSource) -> String {
    match source {
        RestoreSource::History => {
            "Restored offline from this Mac's last successful read. No saved credential matches the configured account; pair the watch to read it again.".to_owned()
        }
        RestoreSource::VerifiedCredential => {
            "The verified credential for the configured account is incomplete. Pair the watch again.".to_owned()
        }
        RestoreSource::Remembered => {
            "No complete saved credential for the restored watch. Pair it to read the watch.".to_owned()
        }
    }
}

/// One startup check's result for the UI and the trace ring.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckOutcome {
    /// Demo mode, no remembered watch, the setting is off, or another operation owns the watch.
    Skipped,
    /// The watch authenticated and the link was closed.
    Ready,
    /// The watch did not answer the Bluetooth connection.
    Unreachable,
    /// The watch rejected the saved credential.
    CredentialRejected,
    /// No complete credential is saved for the remembered watch.
    CredentialMissing,
    /// Another failure (account, helper, protocol or store).
    Failed,
}

impl CheckOutcome {
    /// The phase the status shows after this outcome.
    #[must_use]
    pub const fn phase(self) -> Option<StartupPhase> {
        match self {
            Self::Skipped => None,
            Self::Ready => Some(StartupPhase::Ready),
            Self::Unreachable => Some(StartupPhase::Unreachable),
            Self::CredentialRejected => Some(StartupPhase::CredentialRejected),
            Self::CredentialMissing => Some(StartupPhase::CredentialMissing),
            Self::Failed => Some(StartupPhase::Failed),
        }
    }
}

/// Runs the one startup check and returns the resulting status.
///
/// `manual` is an explicit recovery action from the UI, so it runs even when the automatic
/// setting is off. It still needs a complete saved credential and still never binds.
///
/// # Errors
///
/// Only when the status cannot be read back; expected connection, credential and transport
/// failures are represented in the returned status.
pub async fn check_saved_watch(
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
    manual: bool,
) -> CommandResult<StartupStatus> {
    check_saved_watch_with(Arc::clone(&state), observer, manual, |setup| async move {
        let mut opener = WatchOpener::new(setup);
        let mut session = opener.open(Area::Device).await?;
        session.close().await;
        Ok(())
    })
    .await?;
    Ok(state.startup_status())
}

/// The testable body of [`check_saved_watch`].
///
/// The connector owns the one connection; tests substitute a closure that succeeds or fails
/// without Bluetooth. The state transitions, operation guard and stale-result fences are the same.
///
/// # Errors
///
/// As [`check_saved_watch`].
pub async fn check_saved_watch_with<F, Fut>(
    state: Arc<AppState>,
    observer: Arc<dyn SyncObserver>,
    manual: bool,
    connect: F,
) -> CommandResult<CheckOutcome>
where
    F: FnOnce(SessionSetup) -> Fut,
    Fut: Future<Output = Result<(), ConnectError>>,
{
    if state.is_demo() {
        return Ok(CheckOutcome::Skipped);
    }
    let Some(watch) = state.startup_watch() else {
        return Ok(CheckOutcome::Skipped);
    };
    let status = state.startup_status();
    if !manual && !status.check_on_open {
        return Ok(CheckOutcome::Skipped);
    }
    let pairing = state.pairing_for(&watch.address);
    if pairing != PairingStatus::Paired {
        let (phase, detail, outcome) = if pairing == PairingStatus::Attention {
            (
                StartupPhase::CredentialRejected,
                "The watch rejected the saved credential. Pair again to restore access.",
                CheckOutcome::CredentialRejected,
            )
        } else {
            (
                StartupPhase::CredentialMissing,
                "No complete saved credential for the restored watch. Pair it to read the watch.",
                CheckOutcome::CredentialMissing,
            )
        };
        state.set_startup_phase(&watch.address, phase, detail);
        state.set_startup_automatic_check(&watch.address, false);
        return Ok(outcome);
    }
    if !manual && !status.automatic_check {
        return Ok(CheckOutcome::Skipped);
    }
    let Some(lease) = state.try_begin_startup_check(&watch.address)? else {
        return Ok(CheckOutcome::Skipped);
    };
    let trace = TraceEmitter::new(Arc::clone(&state), Arc::clone(&observer));
    let profile_name = state.profile_name_for(&watch.address);
    let setup = match state.session_setup(&watch.address, &profile_name) {
        Ok(setup) => setup,
        Err(error) => {
            let detail = format!("The saved watch could not be checked: {error}");
            if state.complete_startup_failure(&lease, StartupPhase::Failed, &detail, false) {
                publish(&state, &observer);
            }
            trace.event("startup", "saved watch check could not prepare a session");
            return Ok(CheckOutcome::Failed);
        }
    };

    state.set_startup_checking(&watch.address);
    publish(&state, &observer);
    trace.event(
        "startup",
        "saved watch check opened one read-only connection",
    );

    let result = connect(setup).await;
    match result {
        Ok(()) => {
            let name = if watch.name.trim().is_empty() {
                state.display_name_for(&watch.address)
            } else {
                watch.name.clone()
            };
            if !state.complete_startup_success(&lease, &name, &time::now_iso()) {
                trace.event("startup", "saved watch check result was stale");
                return Ok(CheckOutcome::Skipped);
            }
            // The operation lease still excludes another app action, so clearing the old rejection
            // cannot race a newer rejection for this watch.
            state.clear_credential_rejection(&watch.address);
            trace.event("startup", "saved watch check succeeded; the link is closed");
            publish(&state, &observer);
            Ok(CheckOutcome::Ready)
        }
        Err(error) => {
            let (phase, detail, outcome) = classify_failure(&error);
            let rejected = outcome == CheckOutcome::CredentialRejected;
            if !state.complete_startup_failure(&lease, phase, &detail, rejected) {
                trace.event("startup", "saved watch check result was stale");
                return Ok(CheckOutcome::Skipped);
            }
            if rejected {
                state.mark_credential_rejected(&watch.address);
            }
            trace.event("startup", format!("saved watch check failed: {outcome:?}"));
            publish(&state, &observer);
            Ok(outcome)
        }
    }
}

/// The status phase and user-facing sentence for one failed check.
fn classify_failure(error: &ConnectError) -> (StartupPhase, String, CheckOutcome) {
    match error {
        ConnectError::StoredCredentialRejected { .. } => (
            StartupPhase::CredentialRejected,
            "The watch rejected the saved credential. Pair again to restore access.".to_owned(),
            CheckOutcome::CredentialRejected,
        ),
        ConnectError::Transport(_) | ConnectError::Timeout { .. } => (
            StartupPhase::Unreachable,
            "The saved watch did not answer the Bluetooth connection. Cached screens stay available; bring the watch close and try again.".to_owned(),
            CheckOutcome::Unreachable,
        ),
        _ => (
            StartupPhase::Failed,
            "The saved watch could not be checked. Cached screens stay available; try again or pair the watch.".to_owned(),
            CheckOutcome::Failed,
        ),
    }
}

/// Sends the latest link snapshot after a startup check transition.
fn publish(state: &Arc<AppState>, observer: &Arc<dyn SyncObserver>) {
    observer.connection(&state.connection());
}

/// A startup setting file failed.
#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    /// The file or directory could not be read or written.
    #[error("{} could not be accessed: {source}", path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The record could not be encoded.
    #[error("{} could not be encoded: {detail}", path.display())]
    Json {
        /// Path that failed.
        path: PathBuf,
        /// Serde error.
        detail: String,
    },
    /// No config directory could be resolved.
    #[error("the app config directory could not be resolved: {0}")]
    Path(String),
}

/// A unique sibling temporary for one atomic write.
fn temporary_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| STARTUP_FILE.into(), |name| name.to_string_lossy());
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
    use crate::dto::{ConnectionPhase, StartupPhase};
    use crate::state::AppState;
    use crate::time;

    fn record(address: &str, name: &str) -> StartupRecord {
        let mut record = StartupRecord::default();
        record.remember(address, name, "2026-11-25T10:00:00+01:00");
        record
    }

    #[test]
    fn a_missing_file_has_no_watch_and_defaults_the_check_on() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = StartupStore::at(directory.path().join("startup.json"));
        let loaded = store.load();
        assert!(loaded.watch.is_none());
        assert!(loaded.check_on_open);
    }

    #[test]
    fn a_legacy_record_without_the_field_keeps_the_old_default() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = StartupStore::at(directory.path().join("startup.json"));
        fs::write(
            store.path(),
            r#"{"version":1,"watch":{"address":"AA:BB:CC:DD:EE:FF","name":"Watch Fit 4"}}"#,
        )
        .expect("legacy record");
        assert!(store.load().check_on_open);
    }

    #[test]
    fn a_saved_record_round_trips_with_private_permissions() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = StartupStore::at(directory.path().join("startup.json"));
        store
            .save(&record("aa:bb:cc:dd:ee:ff", "Watch Fit 4"))
            .expect("save");
        let loaded = store.load();
        let watch = loaded.watch.expect("watch");
        assert_eq!(watch.address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(watch.name, "Watch Fit 4");
        assert!(loaded.check_on_open, "a newly remembered watch defaults on");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = fs::metadata(store.path())
                .expect("metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }
        let leftovers = fs::read_dir(directory.path())
            .expect("directory")
            .flatten()
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".startup.json.")
            })
            .count();
        assert_eq!(leftovers, 0, "a successful rename leaves no temporary");
    }

    #[cfg(unix)]
    #[test]
    fn the_temporary_is_private_from_its_first_byte() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = tempfile::tempdir().expect("temp dir");
        let target = directory.path().join("startup.json");
        let temporary = write_private_temporary(&target, b"{}").expect("temporary");
        let mode = fs::metadata(&temporary)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        fs::remove_file(temporary).expect("cleanup");
    }

    #[test]
    fn a_corrupt_file_reads_as_no_watch() {
        let directory = tempfile::tempdir().expect("temp dir");
        let store = StartupStore::at(directory.path().join("startup.json"));
        fs::write(store.path(), "{not json").expect("write");
        assert!(store.load().watch.is_none());
    }

    #[test]
    fn a_first_remembered_watch_turns_the_check_on() {
        let mut record = StartupRecord {
            check_on_open: false,
            ..StartupRecord::default()
        };
        record.remember(
            "AA:BB:CC:DD:EE:FF",
            "Watch Fit 4",
            "2026-11-25T10:00:00+01:00",
        );
        assert!(record.check_on_open);
    }

    #[test]
    fn a_second_watch_keeps_an_explicit_off_setting() {
        let mut record = record("AA:BB:CC:DD:EE:FF", "First watch");
        record.check_on_open = false;
        record.remember(
            "11:22:33:44:55:66",
            "Second watch",
            "2026-11-25T11:00:00+01:00",
        );
        assert!(!record.check_on_open);
        let watch = record.watch.expect("watch");
        assert_eq!(watch.address, "11:22:33:44:55:66");
    }

    #[test]
    fn a_second_watch_keeps_an_explicit_on_setting() {
        let mut record = record("AA:BB:CC:DD:EE:FF", "First watch");
        record.check_on_open = true;
        record.remember(
            "11:22:33:44:55:66",
            "Second watch",
            "2026-11-25T11:00:00+01:00",
        );
        assert!(
            record.check_on_open,
            "an explicit opt-in survives a watch change"
        );
    }

    #[test]
    fn the_status_never_claims_connected() {
        let mut record = record("AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        record.check_on_open = true;
        let state = StartupState::from_record(record, PairingStatus::Paired);
        let status = state.status();
        assert_eq!(status.phase, StartupPhase::Ready);
        assert!(status.detail.contains("link is closed"));
        assert!(!status.detail.to_ascii_lowercase().contains("connected"));
    }

    #[test]
    fn a_rejected_credential_keeps_the_watch_and_names_the_repair() {
        let state = StartupState::from_record(
            record("AA:BB:CC:DD:EE:FF", "Watch Fit 4"),
            PairingStatus::Attention,
        );
        let status = state.status();
        assert!(status.known_watch);
        assert_eq!(status.phase, StartupPhase::CredentialRejected);
        assert!(status.detail.contains("Pair again"));
    }

    #[test]
    fn demo_state_is_off_and_does_not_describe_a_watch() {
        let status = StartupState::disabled().status();
        assert!(!status.known_watch);
        assert_eq!(status.phase, StartupPhase::Off);
    }

    #[test]
    fn a_restart_offline_restores_the_identity_and_last_sync_without_bluetooth() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        StartupStore::at(directory.path().join("startup.json"))
            .save(&record("AA:BB:CC:DD:EE:FF", "Watch Fit 4"))
            .expect("startup record");

        let second = AppState::for_test(directory.path());
        let (address, name) = second.current_device();
        assert_eq!(address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(name, "Watch Fit 4");
        assert_eq!(second.connection().phase, ConnectionPhase::Disconnected);
        assert_eq!(second.startup_status().phase, StartupPhase::Ready);
    }

    #[test]
    fn last_seen_is_not_evidence_and_does_not_select_a_watch() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_database_device(directory.path(), "11:22:33:44:55:66", "A seen watch");
        let state = AppState::for_test(directory.path());
        let (address, _) = state.current_device();
        assert!(address.is_empty());
        assert!(!state.startup_status().known_watch);
    }

    #[test]
    fn one_verified_credential_restores_without_a_startup_file() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        let state = AppState::for_test(directory.path());
        let (address, name) = state.current_device();
        assert_eq!(address, "AA:BB:CC:DD:EE:FF");
        assert_eq!(name, "Watch Fit 4");
        let status = state.startup_status();
        assert!(status.known_watch);
        assert_eq!(status.phase, StartupPhase::Ready);
        assert!(
            status.check_on_open,
            "the startup check defaults on for the first remembered watch"
        );
        assert!(status.automatic_check);
        assert!(!directory.path().join("startup.json").exists());
    }

    #[test]
    fn multiple_verified_credentials_are_ambiguous_and_select_nothing() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "First watch");
        seed_paired_state(directory.path(), "11:22:33:44:55:66", "Second watch");
        let state = AppState::for_test(directory.path());
        assert!(state.current_device().0.is_empty());
        assert!(!state.startup_status().known_watch);
    }

    #[test]
    fn an_account_mismatched_credential_selects_nothing() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state_with_account(
            directory.path(),
            "AA:BB:CC:DD:EE:FF",
            "Other account watch",
            "99999999999999999999",
        );
        let state = AppState::for_test(directory.path());
        assert!(state.current_device().0.is_empty());
        assert!(!state.startup_status().known_watch);
    }

    #[test]
    fn one_reliable_history_restores_offline_and_never_checks() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_successful_history(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        let state = AppState::for_test(directory.path());
        assert_eq!(state.current_device().0, "AA:BB:CC:DD:EE:FF");
        let status = state.startup_status();
        assert!(status.known_watch);
        assert_eq!(status.phase, StartupPhase::CredentialMissing);
        assert!(!status.automatic_check);
        assert!(status.detail.contains("offline"));
        assert!(status.detail.contains("No saved credential"));
    }

    #[test]
    fn multiple_histories_are_ambiguous_and_select_nothing() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_successful_history(directory.path(), "AA:BB:CC:DD:EE:FF", "First watch");
        seed_successful_history(directory.path(), "11:22:33:44:55:66", "Second watch");
        let state = AppState::for_test(directory.path());
        assert!(state.current_device().0.is_empty());
        assert!(!state.startup_status().known_watch);
    }

    #[test]
    fn a_fallback_preserves_an_explicit_off_setting() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        let saved = StartupRecord {
            check_on_open: false,
            ..StartupRecord::default()
        };
        StartupStore::at(directory.path().join("startup.json"))
            .save(&saved)
            .expect("setting file");
        let state = AppState::for_test(directory.path());
        let status = state.startup_status();
        assert_eq!(state.current_device().0, "AA:BB:CC:DD:EE:FF");
        assert!(!status.check_on_open);
        assert!(!status.automatic_check);
        assert!(status.detail.contains("automatic startup check is off"));
    }

    #[test]
    fn toggling_the_setting_keeps_the_current_phase_instead_of_resetting_it() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        StartupStore::at(directory.path().join("startup.json"))
            .save(&record("AA:BB:CC:DD:EE:FF", "Watch Fit 4"))
            .expect("startup record");
        let state = AppState::for_test(directory.path());
        assert!(state.set_startup_phase(
            "AA:BB:CC:DD:EE:FF",
            StartupPhase::Unreachable,
            "The saved watch did not answer.",
        ));
        let off = state.set_startup_check_enabled(false).expect("off");
        assert_eq!(off.phase, StartupPhase::Unreachable);
        assert!(!off.check_on_open);
        let on = state.set_startup_check_enabled(true).expect("on");
        assert_eq!(on.phase, StartupPhase::Unreachable);
        assert!(on.check_on_open);
        // The toggle never schedules another automatic check in this session.
        assert!(!on.automatic_check);
    }

    #[test]
    fn the_atomic_completion_rejects_a_stale_lease_without_writing() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "First watch");
        let state = std::sync::Arc::new(AppState::for_test(directory.path()));
        state.record_authenticated_watch(
            "AA:BB:CC:DD:EE:FF",
            "First watch",
            "2026-11-25T10:00:00+01:00",
        );
        let lease = state
            .try_begin_startup_check("AA:BB:CC:DD:EE:FF")
            .expect("begin")
            .expect("lease");
        state.select_device("11:22:33:44:55:66", "Second watch");
        assert!(!state.complete_startup_success(
            &lease,
            "Stale watch",
            "2026-11-25T12:00:00+01:00"
        ));
        assert!(
            !state.complete_startup_failure(&lease, StartupPhase::Unreachable, "stale", false,)
        );
        assert_eq!(state.current_device().0, "11:22:33:44:55:66");
        assert_eq!(
            state.startup_watch().expect("remembered").address,
            "AA:BB:CC:DD:EE:FF"
        );
        assert!(!state.connection().detail.contains("stale"));
    }

    #[test]
    fn the_last_authenticated_watch_wins_over_a_newer_selection() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "First watch");
        let state = AppState::for_test(directory.path());
        state.record_authenticated_watch(
            "AA:BB:CC:DD:EE:FF",
            "First watch",
            "2026-11-25T10:00:00+01:00",
        );
        // Choosing another watch is not an authentication and must not move the startup marker.
        state.select_device("11:22:33:44:55:66", "Second watch");
        assert_eq!(
            state.startup_watch().expect("watch").address,
            "AA:BB:CC:DD:EE:FF"
        );
        drop(state);

        let restarted = AppState::for_test(directory.path());
        assert_eq!(restarted.current_device().0, "AA:BB:CC:DD:EE:FF");
    }

    #[test]
    fn a_stale_check_result_cannot_replace_a_newer_watch() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "First watch");
        let state = std::sync::Arc::new(AppState::for_test(directory.path()));
        state.record_authenticated_watch(
            "AA:BB:CC:DD:EE:FF",
            "First watch",
            "2026-11-25T10:00:00+01:00",
        );
        let lease = state
            .try_begin_startup_check("AA:BB:CC:DD:EE:FF")
            .expect("begin")
            .expect("lease");
        state.select_device("11:22:33:44:55:66", "Second watch");
        // The completion methods repeat the fence under the state lock; the old result is refused
        // without touching the newer selection or the remembered watch.
        assert!(!state.complete_startup_success(
            &lease,
            "Stale watch",
            "2026-11-25T12:00:00+01:00"
        ));
        assert_eq!(state.current_device().0, "11:22:33:44:55:66");
        assert_eq!(
            state.startup_watch().expect("remembered").address,
            "AA:BB:CC:DD:EE:FF"
        );
    }

    struct SilentObserver;

    impl crate::sync::SyncObserver for SilentObserver {
        fn sync_progress(&self, _progress: &crate::dto::SyncProgress) {}
        fn connection(&self, _snapshot: &crate::dto::ConnectionSnapshot) {}
        fn trace(&self, _event: &crate::dto::TraceEvent) {}
    }

    #[tokio::test]
    async fn a_missing_credential_stops_before_any_connection() {
        let directory = tempfile::tempdir().expect("temp dir");
        StartupStore::at(directory.path().join("startup.json"))
            .save(&record("AA:BB:CC:DD:EE:FF", "Watch Fit 4"))
            .expect("startup record");
        let state = std::sync::Arc::new(AppState::for_test(directory.path()));
        let observer: std::sync::Arc<dyn crate::sync::SyncObserver> =
            std::sync::Arc::new(SilentObserver);
        let outcome = check_saved_watch_with(state.clone(), observer, true, |_setup| async move {
            Err(ConnectError::MissingSecretKey)
        })
        .await
        .expect("check");
        assert_eq!(outcome, CheckOutcome::CredentialMissing);
        assert_eq!(
            state.startup_status().phase,
            StartupPhase::CredentialMissing
        );
        assert_eq!(state.connection().phase, ConnectionPhase::Disconnected);
    }

    #[tokio::test]
    async fn a_busy_watch_makes_the_startup_check_a_no_op() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        let state = std::sync::Arc::new(AppState::for_test(directory.path()));
        state.record_authenticated_watch(
            "AA:BB:CC:DD:EE:FF",
            "Watch Fit 4",
            "2026-11-25T10:00:00+01:00",
        );
        let _sync = state.begin_sync().expect("manual sync owns the watch");
        let observer: std::sync::Arc<dyn crate::sync::SyncObserver> =
            std::sync::Arc::new(SilentObserver);
        let outcome = check_saved_watch_with(state.clone(), observer, true, |_setup| async move {
            Err(ConnectError::MissingSecretKey)
        })
        .await
        .expect("check");
        assert_eq!(outcome, CheckOutcome::Skipped);
    }

    #[test]
    fn a_manual_operation_and_the_startup_check_never_own_the_watch_together() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        let state = std::sync::Arc::new(AppState::for_test(directory.path()));
        state.record_authenticated_watch(
            "AA:BB:CC:DD:EE:FF",
            "Watch Fit 4",
            "2026-11-25T10:00:00+01:00",
        );
        let lease = state
            .try_begin_startup_check("AA:BB:CC:DD:EE:FF")
            .expect("begin")
            .expect("lease");
        assert!(matches!(
            state.begin_sync(),
            Err(crate::error::CommandError::StartupCheckAlreadyRunning)
        ));
        drop(lease);
        let _sync = state.begin_sync().expect("sync after the check");
        assert!(
            state
                .try_begin_startup_check("AA:BB:CC:DD:EE:FF")
                .expect("begin")
                .is_none()
        );
    }

    #[test]
    fn an_unanswered_or_rejected_check_has_one_honest_outcome() {
        let transport = ConnectError::Transport(huabridge_transport::TransportError::Failed(
            "offline".to_owned(),
        ));
        let (phase, detail, outcome) = classify_failure(&transport);
        assert_eq!(phase, StartupPhase::Unreachable);
        assert_eq!(outcome, CheckOutcome::Unreachable);
        assert!(detail.contains("Cached screens"));

        let rejected = ConnectError::StoredCredentialRejected {
            stage: huabridge_session::connect::ConnectStage::Authenticating,
        };
        let (phase, _, outcome) = classify_failure(&rejected);
        assert_eq!(phase, StartupPhase::CredentialRejected);
        assert_eq!(outcome, CheckOutcome::CredentialRejected);
    }

    #[test]
    fn the_setting_persists_off_across_a_restart() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_paired_state(directory.path(), "AA:BB:CC:DD:EE:FF", "Watch Fit 4");
        let first = AppState::for_test(directory.path());
        first.record_authenticated_watch(
            "AA:BB:CC:DD:EE:FF",
            "Watch Fit 4",
            time::now_iso().as_str(),
        );
        let disabled = first.set_startup_check_enabled(false).expect("save");
        assert!(!disabled.check_on_open);
        drop(first);
        let second = AppState::for_test(directory.path());
        assert!(!second.startup_status().check_on_open);
        assert!(second.startup_status().known_watch);
    }

    /// The account id the state treats as configured under test, so the test credential's
    /// fingerprint matches it on every machine. Tests never read the machine's real account.
    fn test_account_id() -> String {
        crate::state::TEST_ACCOUNT_ID.to_owned()
    }

    /// Writes a verified credential into the test directory's file store.
    fn seed_paired_state(directory: &Path, address: &str, name: &str) {
        seed_paired_state_with_account(directory, address, name, &test_account_id());
    }

    /// Writes a verified credential for an explicit account fingerprint.
    fn seed_paired_state_with_account(
        directory: &Path,
        address: &str,
        name: &str,
        account_id: &str,
    ) {
        use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
        use huabridge_proto::crypto::primitives::AuthToken;
        use huabridge_session::credentials::{CredentialLifecycle, PromotionEvidence};
        use huabridge_store::credential_file::FileCredentialStore;

        let store = FileCredentialStore::new(directory.join("credentials.json"));
        let mode = AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 4,
            authentication_mode: 4,
        };
        let lifecycle = CredentialLifecycle::new(&store);
        lifecycle
            .begin_registration(
                &AuthToken::new(vec![0x11; 32]),
                account_id,
                Some(address),
                Some(&mode),
            )
            .expect("pending credential");
        lifecycle
            .promote_pending(
                account_id,
                Some(address),
                PromotionEvidence::ClassicHiChainBindProofsVerified,
            )
            .expect("persistent credential");
        seed_database_device(directory, address, name);
    }

    /// Writes a successful sync log entry under the watch's desktop cache.
    fn seed_successful_history(directory: &Path, address: &str, name: &str) {
        use huabridge_store::schema::Database;
        let database = Database::open(directory.join("store.sqlite3")).expect("store");
        let cache = crate::cache::AreaCache::new(database.data_dir(), address);
        cache
            .append_sync_run(&crate::dto::SyncRun {
                id: "sync-history".to_owned(),
                started_at: "2026-11-25T09:00:00+01:00".to_owned(),
                finished_at: "2026-11-25T09:05:00+01:00".to_owned(),
                ok: true,
                trigger: crate::dto::SyncTrigger::Manual,
                device_name: name.to_owned(),
                areas: Vec::new(),
                records: 1,
                duration_ms: 300_000,
                note: None,
                unreachable: false,
            })
            .expect("sync log");
        seed_database_device(directory, address, name);
    }

    fn seed_database_device(directory: &Path, address: &str, name: &str) {
        use huabridge_store::records::DeviceRecord;
        use huabridge_store::schema::Database;
        let database = Database::open(directory.join("store.sqlite3")).expect("store");
        let mut record = DeviceRecord::new(address.to_owned());
        record.name = Some(name.to_owned());
        record.last_seen = Some(1_700_000_000);
        database.upsert_device(&record).expect("device");
    }
}
