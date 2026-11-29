//! Process state behind the Tauri commands.
//!
//! One watch is read at a time. The state owns the current mode (demo or live), the open store,
//! the link snapshot the shell polls, the redacted trace ring buffer and the ownership marker of
//! the running sync. The store sits behind a `Mutex<Database>`; every command takes it for the
//! duration of one query and never holds it across an await.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::fs;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::Utc;
use huabridge_devices::{DeviceProfile, Support};
use huabridge_session::account::{Account, resolve_desktop};
use huabridge_session::connect::AuthenticatedSession;
use huabridge_session::credentials::{CredentialSlot, CredentialStore};
use huabridge_store::credential_file::{
    AuthCredentialRecord, FileCredentialStore, account_fingerprint,
};
use huabridge_store::schema::Database;
use tokio::sync::oneshot;

use crate::cache::{AreaCache, CACHE_DIRECTORY};
use crate::demo::{DemoWorkspace, demo_device_name, demo_model, demo_profile};
use crate::dto::{
    AreaState, CANCELLED_SYNC_NOTE, ConnectionPhase, ConnectionSnapshot, DemoStatus, DeviceModel,
    LastSyncOutcome, LastSyncStatus, PairingStatus, StartupPhase, StartupStatus, SyncRun,
    TraceDirection, TraceEvent,
};
use crate::error::{CommandError, CommandResult};
use crate::opener::{Mode, SessionSetup};
use crate::queries;
use crate::startup::{RememberedWatch, RestoreSource, StartupState, StartupStore};
use crate::time;
use huabridge_sim::SimModel;

/// Environment variable that turns the simulator on. The app is live by default; only the exact
/// value `1` selects demo mode.
pub const DEMO_ENV: &str = "HUABRIDGE_DESKTOP_DEMO";

/// Pre-rename demo switch, still accepted with one deprecation line.
pub const DEMO_ENV_LEGACY: &str = "HUAWEI_DESKTOP_DEMO";
/// Optional environment variable that selects the simulator model at startup.
///
/// The app setting (`set_demo_mode`'s `model`) is the normal way; this is for screenshots and
/// tests that start straight in demo mode.
pub const DEMO_MODEL_ENV: &str = "HUABRIDGE_DESKTOP_DEMO_MODEL";

/// Pre-rename demo model switch, still accepted with one deprecation line.
pub const DEMO_MODEL_ENV_LEGACY: &str = "HUAWEI_DESKTOP_DEMO_MODEL";
/// How many trace lines the diagnostics screen can catch up on.
pub const TRACE_LIMIT: usize = 2_000;
/// Pause between live area connections; the simulator does not need one.
pub const LIVE_AREA_PAUSE: Duration = Duration::from_millis(500);

/// Interprets the value of [`DEMO_ENV`].
///
/// Demo mode is opt-in and only the exact value `1` enables it. An unset variable, `0`, `true`,
/// an empty string and every other value mean live: a misspelt flag must never quietly point the
/// app at the simulator when the user expected their watch.
#[must_use]
pub fn demo_from_env(value: Option<&str>) -> bool {
    value == Some("1")
}

/// One redacted line to append to the trace ring.
pub struct TraceLine<'a> {
    /// Direction of the line.
    pub direction: TraceDirection,
    /// Area or stage the line belongs to.
    pub area: &'a str,
    /// Service, when the line is a frame.
    pub service: Option<String>,
    /// Command, when the line is a frame.
    pub command: Option<String>,
    /// Short non-secret label.
    pub label: String,
    /// Bytes on the wire, or `None` for a local event.
    pub length: Option<i64>,
    /// TLV tags only.
    pub tags: Vec<String>,
    /// JSON key names only.
    pub keys: Vec<String>,
}

/// The kind of work that owns the watch's single operation slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WatchOperationKind {
    /// A read run, which also carries the cancel receiver.
    Sync,
    /// One pairing attempt.
    Pair,
    /// One music upload.
    Upload,
    /// One music delete batch.
    Manage,
    /// One watchface activate/delete command.
    WatchfaceManage,
    /// The one read-only authentication check the app runs after launch.
    StartupCheck,
}

/// One operation's ownership of the single watch-operation slot.
///
/// The marker outlives [`AppState::cancel_sync`]: cancelling only drops the sender, so a replacement
/// run cannot start while the old one is still tearing down. [`AppState::finish_sync`] clears a
/// sync; an upload's [`WatchOperationLease`] clears its own marker on every return path.
struct ActiveOperation {
    kind: WatchOperationKind,
    /// Present only for a sync until the user cancels. A cancelled run keeps the marker without a
    /// sender.
    cancel: Option<oneshot::Sender<()>>,
}

/// Releases an upload's operation slot when the command returns, however it returns.
///
/// The upload command has many early returns between opening a session and returning its result;
/// holding a lease means a failed connect, a refused file or a finished transfer all free the slot
/// for the next sync or upload without a hand-written `finish` on each path.
pub struct WatchOperationLease {
    state: Arc<AppState>,
    kind: WatchOperationKind,
}

impl Drop for WatchOperationLease {
    fn drop(&mut self) {
        self.state.finish_operation(self.kind);
    }
}

/// One startup check's ownership of the watch-operation slot.
///
/// Dropping it releases the slot on every return path, including a failed connection and a stale
/// result that is deliberately ignored.
pub struct StartupCheckLease {
    state: Arc<AppState>,
    address: String,
    generation: u64,
}

impl StartupCheckLease {
    /// The uppercase watch address this check was started for.
    #[must_use]
    pub fn address(&self) -> &str {
        &self.address
    }
}

impl Drop for StartupCheckLease {
    fn drop(&mut self) {
        self.state
            .finish_operation(WatchOperationKind::StartupCheck);
    }
}

/// Refuses a second operation while one owns the watch.
///
/// The error names the operation that already holds the slot, so a sync, an upload and a delete
/// all report the honest owner instead of a generic "busy".
fn ensure_operation_slot(inner: &Inner) -> CommandResult<()> {
    match inner.active_operation.as_ref().map(|active| active.kind) {
        None => Ok(()),
        Some(WatchOperationKind::Upload) => Err(CommandError::UploadAlreadyRunning),
        Some(WatchOperationKind::Manage) => Err(CommandError::MusicDeleteAlreadyRunning),
        Some(WatchOperationKind::WatchfaceManage) => Err(CommandError::WatchfaceAlreadyRunning),
        Some(WatchOperationKind::Pair) => Err(CommandError::PairingAlreadyRunning),
        Some(WatchOperationKind::StartupCheck) => Err(CommandError::StartupCheckAlreadyRunning),
        Some(WatchOperationKind::Sync) => Err(CommandError::SyncAlreadyRunning),
    }
}

/// Shared app state.
pub struct AppState {
    inner: Mutex<Inner>,
}

struct Inner {
    mode: Mode,
    demo: Option<DemoWorkspace>,
    /// Simulator model the demo workspace serves; Fit 4 when live.
    demo_model: SimModel,
    database: Option<Arc<Mutex<Database>>>,
    live_credentials: Option<Arc<FileCredentialStore>>,
    device_address: String,
    device_name: String,
    /// Bluetooth names the system list reported, keyed by normalized address. They let the first
    /// pair of a freshly listed watch resolve its own name without another helper query.
    discovered_names: HashMap<String, String>,
    connection: ConnectionSnapshot,
    pairing: PairingStatus,
    last_sync: Option<LastSyncStatus>,
    trace: VecDeque<TraceEvent>,
    trace_seq: u64,
    active_operation: Option<ActiveOperation>,
    battery: Option<u32>,
    charging: bool,
    /// Last live watch that completed a pairing or an authenticated read.
    startup: StartupState,
    /// Persistent startup setting; `None` in demo mode.
    startup_store: Option<StartupStore>,
    /// Incremented whenever the selected watch changes, so a late startup result cannot land on a
    /// newer selection.
    selection_generation: u64,
    /// Model facts for the selected watch, copied into every link snapshot.
    model: Option<DeviceModel>,
    /// Demo-mode command headers per area from the last sync; empty in live mode and tests that do
    /// not read it. Plain `(service, command)` pairs, so no simulator type escapes into the state.
    demo_requests: Vec<(String, Vec<(u8, u8)>)>,
}

impl AppState {
    /// Builds the state from the environment: live mode unless `HUABRIDGE_DESKTOP_DEMO=1`.
    ///
    /// # Errors
    ///
    /// [`CommandError`] when demo mode is requested and its workspace or database cannot be
    /// created. A live build never fails here: when the real store or the credential file cannot
    /// be opened, the state still starts live and the first command reports the error through its
    /// own path. Falling back to the simulator would show demo data as if it were the watch's.
    pub fn new() -> CommandResult<Self> {
        let demo =
            demo_from_env(huabridge_config::env::string(DEMO_ENV, DEMO_ENV_LEGACY).as_deref());
        if demo {
            let model = huabridge_config::env::string(DEMO_MODEL_ENV, DEMO_MODEL_ENV_LEGACY)
                .and_then(|value| SimModel::from_name(&value))
                .unwrap_or_default();
            let workspace = DemoWorkspace::open(model)?;
            let database = workspace.open_database()?;
            let now = time::now_iso();
            let name = demo_device_name(model);
            Ok(Self {
                inner: Mutex::new(Inner {
                    mode: Mode::Demo,
                    demo: Some(workspace),
                    demo_model: model,
                    database: Some(Arc::new(Mutex::new(database))),
                    live_credentials: None,
                    device_address: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                    device_name: name.to_owned(),
                    discovered_names: HashMap::new(),
                    connection: demo_connection(name, &now),
                    pairing: PairingStatus::Paired,
                    last_sync: None,
                    trace: VecDeque::new(),
                    trace_seq: 0,
                    demo_requests: Vec::new(),
                    active_operation: None,
                    battery: None,
                    charging: false,
                    startup: StartupState::disabled(),
                    startup_store: None,
                    selection_generation: 0,
                    model: Some(DeviceModel::from(&demo_profile(model))),
                }),
            })
        } else {
            Ok(Self::live())
        }
    }

    /// The live state: the real store and credential file where they open, and an empty slot where
    /// they do not.
    fn live() -> Self {
        let now = time::now_iso();
        let database = match Database::open_default() {
            Ok(database) => Some(Arc::new(Mutex::new(database))),
            Err(error) => {
                tracing::warn!(%error, "the live store could not be opened; live mode starts without it");
                None
            }
        };
        let credentials = match FileCredentialStore::from_environment() {
            Ok(store) => Some(Arc::new(store)),
            Err(error) => {
                tracing::warn!(%error, "the credential file could not be opened; pairing and reading stay unavailable");
                None
            }
        };
        let startup_store = match StartupStore::from_environment() {
            Ok(store) => Some(store),
            Err(error) => {
                tracing::warn!(%error, "the startup setting could not be opened; no watch is restored");
                None
            }
        };
        let state = Self {
            inner: Mutex::new(Inner {
                mode: Mode::Live,
                demo: None,
                demo_model: SimModel::WatchFit4,
                database,
                live_credentials: credentials,
                device_address: String::new(),
                device_name: "No watch".to_owned(),
                discovered_names: HashMap::new(),
                connection: ConnectionSnapshot {
                    phase: ConnectionPhase::Disconnected,
                    device_id: None,
                    device_name: "No watch".to_owned(),
                    since: now,
                    detail: "No watch selected".to_owned(),
                    battery_percent: None,
                    charging: false,
                    pairing: PairingStatus::Unpaired,
                    last_sync: None,
                    model: None,
                },
                pairing: PairingStatus::Unpaired,
                last_sync: None,
                trace: VecDeque::new(),
                trace_seq: 0,
                demo_requests: Vec::new(),
                active_operation: None,
                battery: None,
                charging: false,
                startup: StartupState::disabled(),
                startup_store,
                selection_generation: 0,
                model: None,
            }),
        };
        state.restore_startup_watch();
        state
    }

    /// A state backed by a fresh simulator workspace, for tests and demo mode.
    ///
    /// # Errors
    ///
    /// [`CommandError`] when the workspace or its database cannot be created.
    pub fn demo() -> CommandResult<Self> {
        let model = SimModel::WatchFit4;
        let workspace = DemoWorkspace::open(model)?;
        let database = workspace.open_database()?;
        let now = time::now_iso();
        Ok(Self {
            inner: Mutex::new(Inner {
                mode: Mode::Demo,
                demo: Some(workspace),
                demo_model: model,
                database: Some(Arc::new(Mutex::new(database))),
                live_credentials: None,
                device_address: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
                device_name: demo_device_name(model).to_owned(),
                discovered_names: HashMap::new(),
                connection: demo_connection(demo_device_name(model), &now),
                pairing: PairingStatus::Paired,
                last_sync: None,
                trace: VecDeque::new(),
                trace_seq: 0,
                demo_requests: Vec::new(),
                active_operation: None,
                battery: None,
                charging: false,
                startup: StartupState::disabled(),
                startup_store: None,
                selection_generation: 0,
                model: Some(DeviceModel::from(&demo_profile(model))),
            }),
        })
    }

    /// A live-shaped state over a caller-owned directory, for tests that need to reopen it.
    ///
    /// The credential file and the store live under `directory`, so a second call is the same
    /// machine after a relaunch. It never reads the user's real store or credential file.
    #[cfg(test)]
    pub(crate) fn for_test(directory: &std::path::Path) -> Self {
        let now = time::now_iso();
        let database = Database::open(directory.join("store.sqlite3")).expect("test store");
        let credentials = FileCredentialStore::new(directory.join("credentials.json"));
        let state = Self {
            inner: Mutex::new(Inner {
                mode: Mode::Live,
                demo: None,
                demo_model: SimModel::WatchFit4,
                database: Some(Arc::new(Mutex::new(database))),
                live_credentials: Some(Arc::new(credentials)),
                device_address: String::new(),
                device_name: "No watch".to_owned(),
                discovered_names: HashMap::new(),
                connection: ConnectionSnapshot {
                    phase: ConnectionPhase::Disconnected,
                    device_id: None,
                    device_name: "No watch".to_owned(),
                    since: now,
                    detail: "No watch selected".to_owned(),
                    battery_percent: None,
                    charging: false,
                    pairing: PairingStatus::Unpaired,
                    last_sync: None,
                    model: None,
                },
                pairing: PairingStatus::Unpaired,
                last_sync: None,
                trace: VecDeque::new(),
                trace_seq: 0,
                demo_requests: Vec::new(),
                active_operation: None,
                battery: None,
                charging: false,
                startup: StartupState::disabled(),
                startup_store: Some(StartupStore::at(directory.join("startup.json"))),
                selection_generation: 0,
                model: None,
            }),
        };
        state.restore_startup_watch();
        state
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// True in demo mode.
    #[must_use]
    pub fn is_demo(&self) -> bool {
        self.lock().mode == Mode::Demo
    }

    /// Demo-mode status for the frontend.
    #[must_use]
    pub fn demo_status(&self) -> DemoStatus {
        let inner = self.lock();
        let enabled = inner.mode == Mode::Demo;
        DemoStatus {
            enabled,
            label: if enabled {
                "Simulator · demo data".to_owned()
            } else {
                "Live watch".to_owned()
            },
            directory: inner.demo.as_ref().map_or_else(String::new, |workspace| {
                workspace.directory().to_string_lossy().into_owned()
            }),
            model: inner.demo_model.name().to_owned(),
        }
    }

    /// Replaces the demo command log with the areas one sync served.
    ///
    /// Demo mode only; live opens leave it empty. It carries plain command headers, never payloads.
    pub(crate) fn record_demo_requests(&self, requests: Vec<(String, Vec<(u8, u8)>)>) {
        self.lock().demo_requests = requests;
    }

    /// The command headers the last demo sync's simulator connections served, per area.
    #[must_use]
    pub fn demo_requests(&self) -> Vec<(String, Vec<(u8, u8)>)> {
        self.lock().demo_requests.clone()
    }

    /// Switches mode, creating the stores for the new mode.
    ///
    /// Leaving demo mode is the one path that can fail without changing anything: the caller gets
    /// the store or credential error and the app stays on the mode it was on, so a failed switch is
    /// never displayed as a live app.
    ///
    /// # Errors
    ///
    /// [`CommandError`] when the demo workspace or the live store cannot be opened.
    pub fn set_demo(&self, enabled: bool, model: SimModel) -> CommandResult<()> {
        if enabled {
            let workspace = DemoWorkspace::open(model)?;
            let database = Arc::new(Mutex::new(workspace.open_database()?));
            let name = demo_device_name(model);
            let mut inner = self.lock();
            inner.mode = Mode::Demo;
            inner.demo = Some(workspace);
            inner.demo_model = model;
            inner.database = Some(database);
            inner.live_credentials = None;
            inner.device_address = huabridge_sim::transport::SIM_ADDRESS.to_owned();
            inner.device_name = name.to_owned();
            inner.connection = demo_connection(name, &time::now_iso());
            inner.pairing = PairingStatus::Paired;
            inner.last_sync = None;
            inner.battery = None;
            inner.charging = false;
            inner.startup = StartupState::disabled();
            let model_facts = DeviceModel::from(&demo_profile(model));
            inner.model = Some(model_facts.clone());
            inner.connection.model = Some(model_facts);
            inner.selection_generation = inner.selection_generation.wrapping_add(1);
            Ok(())
        } else {
            let database = Arc::new(Mutex::new(Database::open_default()?));
            let credentials = FileCredentialStore::from_environment()
                .map_err(|error| CommandError::Credentials(error.to_string()))?;
            // Keep a caller-owned test path when there is one; a live app opens the real setting.
            let startup_store = self
                .lock()
                .startup_store
                .clone()
                .or_else(|| StartupStore::from_environment().ok());
            let mut inner = self.lock();
            inner.mode = Mode::Live;
            inner.demo = None;
            inner.database = Some(database);
            inner.live_credentials = Some(Arc::new(credentials));
            inner.startup_store = startup_store;
            inner.device_address.clear();
            inner.device_name = "No watch".to_owned();
            inner.connection = ConnectionSnapshot {
                phase: ConnectionPhase::Disconnected,
                device_id: None,
                device_name: "No watch".to_owned(),
                since: time::now_iso(),
                detail: "No watch selected".to_owned(),
                battery_percent: None,
                charging: false,
                pairing: PairingStatus::Unpaired,
                last_sync: None,
                model: None,
            };
            inner.pairing = PairingStatus::Unpaired;
            inner.last_sync = None;
            inner.battery = None;
            inner.charging = false;
            inner.model = None;
            inner.startup = StartupState::disabled();
            inner.selection_generation = inner.selection_generation.wrapping_add(1);
            drop(inner);
            self.restore_startup_watch();
            Ok(())
        }
    }

    /// Loads the remembered watch and selects it before any Bluetooth helper starts.
    ///
    /// The identity, saved pairing, last sync and cached area documents all come from local files,
    /// so every screen can render while the watch is out of range or the check is still pending.
    ///
    /// When there is no explicit record yet (an older CLI or desktop pairing), a single
    /// unambiguous watch is restored locally: the only verified credential for the configured
    /// account, or, when no persistent credential exists at all, a single watch with a successful
    /// local read. Multiple candidates never select anything, and a watch with a mismatched
    /// credential is left alone. A history-only restore is offline and cannot start the automatic
    /// check. The inferred watch is not written to `startup.json`; the next successful pairing or
    /// authenticated read makes it explicit.
    fn restore_startup_watch(&self) {
        let (mode, store) = {
            let inner = self.lock();
            (inner.mode, inner.startup_store.clone())
        };
        if mode != Mode::Live {
            return;
        }
        let Some(store) = store else {
            return;
        };
        let mut record = store.load();
        let mut source = RestoreSource::Remembered;
        if record.watch.is_none()
            && let Some((watch, inferred)) = self.infer_startup_watch()
        {
            record.watch = Some(watch);
            source = inferred;
        }
        let watch = record.watch.clone();
        let pairing = if let Some(watch) = watch.as_ref() {
            let pairing = self.pairing_for(&watch.address);
            self.select_device(&watch.address, &watch.name);
            pairing
        } else {
            PairingStatus::Unpaired
        };
        let mut inner = self.lock();
        inner.startup = StartupState::from_record_source(record, pairing, source);
    }

    /// Finds one conservative local restore candidate, or none.
    fn infer_startup_watch(&self) -> Option<(RememberedWatch, RestoreSource)> {
        match self.credential_fallback() {
            CredentialFallback::Verified(watch) => {
                return Some((watch, RestoreSource::VerifiedCredential));
            }
            CredentialFallback::NoCredentials => {}
            CredentialFallback::Ambiguous
            | CredentialFallback::AccountMismatch
            | CredentialFallback::Unreadable => return None,
        }
        let candidates = self.history_candidates();
        if candidates.len() != 1 {
            return None;
        }
        Some((
            self.remembered_watch_for(&candidates[0]),
            RestoreSource::History,
        ))
    }

    /// The verified credential state for the configured account.
    fn credential_fallback(&self) -> CredentialFallback {
        let Some(store) = self.lock().live_credentials.clone() else {
            return CredentialFallback::NoCredentials;
        };
        let entries = match store.load_entries() {
            Ok(entries) => entries,
            Err(error) => {
                tracing::warn!(%error, "the credential file could not be read for startup restore");
                return CredentialFallback::Unreadable;
            }
        };
        let Some(expected) = configured_account_fingerprint() else {
            return CredentialFallback::AccountMismatch;
        };
        let mut matched = BTreeSet::new();
        let mut any_persistent = false;
        for key in entries.keys() {
            let Some((slot_name, address)) = key.split_once(':') else {
                continue;
            };
            if CredentialSlot::parse_name(slot_name)
                != Some(CredentialSlot::PersistentAuthCredential)
            {
                continue;
            }
            let address = address.trim();
            if !is_bluetooth_address(address) {
                continue;
            }
            any_persistent = true;
            let record = store
                .read(CredentialSlot::PersistentAuthCredential, Some(address))
                .ok()
                .flatten()
                .and_then(|bytes| AuthCredentialRecord::decode(&bytes).ok());
            if record.is_some_and(|record| record.account_fingerprint == expected) {
                matched.insert(address.to_ascii_uppercase());
            }
        }
        if matched.len() == 1 {
            let address = matched.into_iter().next().unwrap_or_default();
            return CredentialFallback::Verified(self.remembered_watch_for(&address));
        }
        if !matched.is_empty() {
            return CredentialFallback::Ambiguous;
        }
        if any_persistent {
            return CredentialFallback::AccountMismatch;
        }
        CredentialFallback::NoCredentials
    }

    /// Addresses with at least one successful local read, from the desktop cache log.
    ///
    /// This is deliberately not the device row's `last_seen`: a listing or a failed attempt is not
    /// a reliable read. The cache log is only written when a run finished, and only an `ok` run
    /// counts here.
    fn history_candidates(&self) -> Vec<String> {
        let Ok(database) = self.database() else {
            return Vec::new();
        };
        let data_dir = {
            let guard = database
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.data_dir().to_path_buf()
        };
        let Ok(entries) = fs::read_dir(data_dir.join(CACHE_DIRECTORY)) else {
            return Vec::new();
        };
        let mut candidates = BTreeSet::new();
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            let name = entry.file_name();
            let Some(cache_address) = cache_address_from_directory(&name.to_string_lossy()) else {
                continue;
            };
            let cache = AreaCache::new(&data_dir, &cache_address);
            if cache.sync_log().iter().any(|run| run.ok) {
                candidates.insert(cache_address.to_ascii_uppercase());
            }
        }
        candidates.into_iter().collect()
    }

    /// Builds the offline identity for a locally inferred address.
    fn remembered_watch_for(&self, address: &str) -> RememberedWatch {
        RememberedWatch {
            address: address.to_ascii_uppercase(),
            name: self.display_name_for(address),
            last_authenticated_at: String::new(),
        }
    }

    /// The open store.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when SQLite cannot be opened.
    pub fn database(&self) -> CommandResult<Arc<Mutex<Database>>> {
        let existing = self.lock().database.clone();
        if let Some(database) = existing {
            return Ok(database);
        }
        let opened = Arc::new(Mutex::new(Database::open_default()?));
        self.lock().database = Some(Arc::clone(&opened));
        Ok(opened)
    }

    /// Runs one query under the store lock.
    ///
    /// # Errors
    ///
    /// Whatever the query reports.
    pub fn with_database<T>(
        &self,
        query: impl FnOnce(&Database) -> CommandResult<T>,
    ) -> CommandResult<T> {
        let database = self.database()?;
        let guard = database
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        query(&guard)
    }

    /// The cache for one watch.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when the store cannot be opened.
    pub fn cache(&self, device_address: &str) -> CommandResult<AreaCache> {
        let database = self.database()?;
        let data_dir = {
            let guard = database
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.data_dir().to_path_buf()
        };
        Ok(AreaCache::new(&data_dir, device_address))
    }

    /// The last finished run in the watch's own sync log.
    fn cached_last_sync(&self, address: &str) -> Option<LastSyncStatus> {
        let cache = self.cache(address).ok()?;
        queries::sync_log(&cache, 1)
            .into_iter()
            .next()
            .map(|run| last_sync_status(&run))
    }

    /// The watch the dashboard commands read.
    #[must_use]
    pub fn current_device(&self) -> (String, String) {
        let inner = self.lock();
        (inner.device_address.clone(), inner.device_name.clone())
    }

    /// The safe name for one watch, including its source.
    ///
    /// Used by pairing, which knows only the address the user chose. The same-device current name
    /// and the name remembered from the system list are captured under one lock, so a selection
    /// change cannot pair one address's name with another address. It must not borrow the name of
    /// whichever watch happens to be selected.
    #[must_use]
    pub fn identity_for(&self, address: &str) -> queries::DisplayName {
        let (current_name, discovered_name) = {
            let inner = self.lock();
            let same_device =
                !address.trim().is_empty() && inner.device_address.eq_ignore_ascii_case(address);
            let current = same_device.then(|| inner.device_name.clone());
            let discovered = inner.discovered_names.get(&address_key(address)).cloned();
            (current, discovered)
        };
        let record = self
            .with_database(|database| Ok(database.device(address)?))
            .ok()
            .flatten();
        let stored_name = record.as_ref().and_then(|record| record.name.clone());
        let stored_model = record.and_then(|record| record.model);
        queries::resolve_device_name(
            discovered_name.as_deref().or(current_name.as_deref()),
            stored_name.as_deref(),
            stored_model.as_deref(),
            address,
        )
    }

    /// Remembers the Bluetooth name the system list reported for one address.
    ///
    /// This is the one discovery fact pairing cannot derive from the store: a freshly listed watch
    /// has no record and no selection yet. A genuine Bluetooth name is evidence even when it is
    /// identical to a registry label, so only addresses and the shell's placeholders are rejected
    /// here. Whether the name selects a wire profile is decided later by the registry's original
    /// matching rules, not by this cache.
    pub fn remember_discovered_name(&self, address: &str, name: &str) {
        let name = name.trim();
        if address.trim().is_empty() || !queries::is_usable_device_name(name) {
            return;
        }
        self.lock()
            .discovered_names
            .insert(address_key(address), name.to_owned());
    }

    /// The advertised name to use as the profile input for one address, if one was discovered or
    /// stored.
    ///
    /// Kept separate from the display name so a display fallback is never mistaken for discovery.
    /// A genuine name that equals a registry label is still passed through; `profile_for` then uses
    /// the registry's original matching rules, not a display alias.
    #[must_use]
    pub fn profile_name_for(&self, address: &str) -> String {
        let discovered = self
            .lock()
            .discovered_names
            .get(&address_key(address))
            .cloned();
        let record = self
            .with_database(|database| Ok(database.device(address)?))
            .ok()
            .flatten();
        let stored = record.as_ref().and_then(|record| record.name.as_deref());
        queries::profile_input_name(discovered.as_deref(), stored).unwrap_or_default()
    }

    /// The safe display name for one watch.
    #[must_use]
    pub fn display_name_for(&self, address: &str) -> String {
        self.identity_for(address).text
    }

    /// Settles a candidate name for one address against what is already known about it.
    ///
    /// A registry label is a cosmetic fallback, not a learned name: it never outranks a stored last
    /// known name. A name the system list actually reported for this address is different evidence,
    /// even when it is textually identical to a registry label, so that one is not stripped. The
    /// label is still kept when nothing better exists, so a selected model does not lose its label
    /// just because the address has no record yet.
    fn settled_identity(&self, address: &str, candidate: &str) -> queries::DisplayName {
        let record = self
            .with_database(|database| Ok(database.device(address)?))
            .ok()
            .flatten();
        let stored_name = record.as_ref().and_then(|record| record.name.as_deref());
        let stored_model = record.as_ref().and_then(|record| record.model.as_deref());
        let discovered = {
            let inner = self.lock();
            inner
                .discovered_names
                .get(&address_key(address))
                .is_some_and(|remembered| remembered.eq_ignore_ascii_case(candidate.trim()))
        };
        let cosmetic = !discovered
            && queries::is_cosmetic_label(candidate)
            && queries::is_usable_device_name(candidate);
        let identity = queries::resolve_device_name(
            (!cosmetic).then_some(candidate),
            stored_name,
            stored_model,
            address,
        );
        if cosmetic && identity.source == queries::NameSource::Generic {
            queries::DisplayName {
                text: candidate.trim().to_owned(),
                source: queries::NameSource::RegistryModel,
            }
        } else {
            identity
        }
    }

    /// True when `identity` is a better name than the one the sidebar already shows.
    ///
    /// A fresh advertised name always wins, including one textually equal to a registry label. A
    /// last known stored name upgrades a cosmetic label or a placeholder but never replaces another
    /// real name. A registry label or the neutral fallback is adopted only when the current value is
    /// not even usable.
    fn should_adopt_identity(current: &str, identity: &queries::DisplayName) -> bool {
        let resolved_real = queries::is_usable_device_name(&identity.text)
            && (identity.source == queries::NameSource::Bluetooth
                || !queries::is_cosmetic_label(&identity.text));
        let current_real =
            queries::is_usable_device_name(current) && !queries::is_cosmetic_label(current);
        match identity.source {
            queries::NameSource::Bluetooth if resolved_real => true,
            queries::NameSource::LastKnown if resolved_real => !current_real,
            _ => !queries::is_usable_device_name(current),
        }
    }

    /// Chooses the watch the dashboard reads.
    ///
    /// A different watch resets the link, battery and last-sync evidence and reloads the pairing
    /// state stored for that address. Selecting the same watch keeps a known name: a later run may
    /// resolve only a placeholder (an address-like legacy record, or no name at all), and that must
    /// not overwrite the name the sidebar already shows. Only a fresh Bluetooth name replaces it.
    pub fn select_device(&self, address: &str, name: &str) {
        let identity = self.settled_identity(address, name);
        let (same_device, demo) = {
            let inner = self.lock();
            (
                inner.device_address.eq_ignore_ascii_case(address),
                inner.mode == Mode::Demo,
            )
        };
        if same_device {
            let mut inner = self.lock();
            if Self::should_adopt_identity(&inner.device_name, &identity) {
                inner.device_name = identity.text.clone();
                inner.connection.device_name = identity.text;
            }
            return;
        }
        let pairing = if demo {
            PairingStatus::Paired
        } else {
            self.pairing_for(address)
        };
        let last_sync = self.cached_last_sync(address);
        let name = identity.text;
        // Demo resolves exactly like a live watch: the Fit 4 keeps its verified profile and every
        // other simulator model (the MagicWatch 2) gets its own unverified registry row, so the
        // shell can name the model and explain disabled writes.
        let profile = if demo {
            demo_profile(self.lock().demo_model)
        } else {
            self.profile_for(address, &name)
        };
        let model = DeviceModel::from(&profile);
        let mut inner = self.lock();
        inner.selection_generation = inner.selection_generation.wrapping_add(1);
        inner.device_address = address.to_owned();
        inner.device_name = name.clone();
        inner.pairing = pairing;
        inner.last_sync = last_sync.clone();
        inner.battery = None;
        inner.charging = false;
        inner.model = Some(model.clone());
        inner.connection = ConnectionSnapshot {
            phase: ConnectionPhase::Disconnected,
            device_id: Some(address.to_owned()),
            device_name: name,
            since: time::now_iso(),
            detail: idle_detail(pairing).to_owned(),
            battery_percent: None,
            charging: false,
            pairing,
            last_sync,
            model: Some(model),
        };
    }

    /// The current link snapshot.
    #[must_use]
    pub fn connection(&self) -> ConnectionSnapshot {
        self.lock().connection.clone()
    }

    /// The startup setting and this session's check result.
    #[must_use]
    pub fn startup_status(&self) -> StartupStatus {
        self.lock().startup.status()
    }

    /// The watch the startup setting remembers.
    #[must_use]
    pub fn startup_watch(&self) -> Option<RememberedWatch> {
        self.lock().startup.watch().cloned()
    }

    /// Replaces the session-local startup phase for one remembered watch.
    ///
    /// A result for a watch that is no longer remembered is ignored, so a late check cannot
    /// describe a different watch than the one the user last authenticated.
    pub fn set_startup_phase(
        &self,
        address: &str,
        phase: StartupPhase,
        detail: impl Into<String>,
    ) -> bool {
        let mut inner = self.lock();
        if !inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            return false;
        }
        inner.startup.set_phase(phase, detail);
        true
    }

    /// Replaces the link snapshot after a startup transition without clearing the saved history.
    pub fn set_startup_connection(
        &self,
        watch: &RememberedWatch,
        phase: ConnectionPhase,
        detail: impl Into<String>,
    ) {
        let name = if watch.name.trim().is_empty() {
            self.lock().device_name.clone()
        } else {
            watch.name.clone()
        };
        self.set_connection(ConnectionSnapshot {
            phase,
            device_id: Some(watch.address.clone()),
            device_name: name,
            since: time::now_iso(),
            detail: detail.into(),
            battery_percent: self.battery(),
            charging: false,
            pairing: PairingStatus::Unpaired,
            last_sync: None,
            model: None,
        });
    }

    /// Marks the remembered watch as the one being checked.
    pub fn set_startup_checking(&self, address: &str) {
        let _ = self.set_startup_phase(
            address,
            StartupPhase::Checking,
            "Checking the saved watch over one read-only connection. Cached screens stay available.",
        );
        if let Some(watch) = self.startup_watch()
            && watch.address.eq_ignore_ascii_case(address)
        {
            self.set_startup_connection(
                &watch,
                ConnectionPhase::Connecting,
                "Checking the saved watch; the Bluetooth link is only open for this one check",
            );
        }
    }

    /// Marks whether the automatic check may still run for one remembered watch.
    pub fn set_startup_automatic_check(&self, address: &str, allowed: bool) {
        let mut inner = self.lock();
        if inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            inner.startup.set_automatic_check(allowed);
        }
    }

    /// Claims the watch-operation slot for one startup check.
    ///
    /// A manual operation that already owns the watch makes this a no-op: the startup check must
    /// never interrupt a sync, upload, delete or pairing. The returned lease releases the slot on
    /// every return path.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] only if the state cannot be read; expected busy states are `None`.
    pub fn try_begin_startup_check(
        self: &Arc<Self>,
        address: &str,
    ) -> CommandResult<Option<StartupCheckLease>> {
        let mut inner = self.lock();
        if inner.mode != Mode::Live {
            return Ok(None);
        }
        if !inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            return Ok(None);
        }
        if inner.active_operation.is_some() {
            return Ok(None);
        }
        inner.active_operation = Some(ActiveOperation {
            kind: WatchOperationKind::StartupCheck,
            cancel: None,
        });
        Ok(Some(StartupCheckLease {
            state: Arc::clone(self),
            address: address.to_ascii_uppercase(),
            generation: inner.selection_generation,
        }))
    }

    /// Applies a successful startup check atomically, if the lease is still current.
    ///
    /// The marker, the user setting file and the link snapshot are updated under one lock, so a
    /// selection or a newer pairing cannot land between the stale-result check and the write.
    pub fn complete_startup_success(
        &self,
        lease: &StartupCheckLease,
        name: &str,
        at: &str,
    ) -> bool {
        let mut inner = self.lock();
        if !startup_lease_is_current(&inner, lease) {
            return false;
        }
        inner
            .startup
            .remember_authenticated(&lease.address, name, at);
        if let Some(store) = inner.startup_store.clone()
            && let Err(error) = store.save(inner.startup.record())
        {
            tracing::warn!(%error, "the startup setting could not be saved");
        }
        if inner.device_address.eq_ignore_ascii_case(&lease.address) {
            inner.pairing = PairingStatus::Paired;
            inner.connection.pairing = PairingStatus::Paired;
            inner.connection.phase = ConnectionPhase::Disconnected;
            inner.connection.detail = inner.startup.status().detail;
            inner.connection.since = time::now_iso();
        }
        true
    }

    /// Applies a failed startup check atomically, if the lease is still current.
    ///
    /// `rejected` also records the watch's rejection in the link state; the cache marker itself is
    /// written by the caller while the operation lease still excludes another app action.
    pub fn complete_startup_failure(
        &self,
        lease: &StartupCheckLease,
        phase: StartupPhase,
        detail: &str,
        rejected: bool,
    ) -> bool {
        let mut inner = self.lock();
        if !startup_lease_is_current(&inner, lease) {
            return false;
        }
        if rejected {
            inner.startup.set_pairing(PairingStatus::Attention);
        }
        inner.startup.set_phase(phase, detail.to_owned());
        inner.startup.set_automatic_check(false);
        if inner.device_address.eq_ignore_ascii_case(&lease.address) {
            inner.connection.phase = ConnectionPhase::Disconnected;
            inner.connection.detail = detail.to_owned();
            inner.connection.since = time::now_iso();
            if rejected {
                inner.pairing = PairingStatus::Attention;
                inner.connection.pairing = PairingStatus::Attention;
            }
        }
        true
    }

    /// Turns the automatic startup check on or off and persists the choice.
    ///
    /// The current session phase is preserved: toggling the setting is not a new restore, so an
    /// unanswered or failed check keeps its words and a Ready watch stays Ready.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when the setting file cannot be written.
    pub fn set_startup_check_enabled(&self, enabled: bool) -> CommandResult<StartupStatus> {
        let (mode, store, record) = {
            let inner = self.lock();
            (
                inner.mode,
                inner.startup_store.clone(),
                inner.startup.record().clone(),
            )
        };
        let Some(watch) = record.watch.as_ref() else {
            return Ok(self.startup_status());
        };
        if mode != Mode::Live {
            return Ok(self.startup_status());
        }
        let address = watch.address.clone();
        let mut inner = self.lock();
        if inner.mode != Mode::Live
            || !inner
                .startup
                .watch()
                .is_some_and(|current| current.address.eq_ignore_ascii_case(&address))
        {
            return Ok(inner.startup.status());
        }
        inner.startup.set_check_on_open(enabled);
        if let Some(store) = store
            && let Err(error) = store.save(inner.startup.record())
        {
            return Err(CommandError::Store(format!(
                "the startup setting could not be saved: {error}"
            )));
        }
        Ok(inner.startup.status())
    }

    /// Remembers the watch that just completed a pairing or authenticated a read.
    ///
    /// This is the explicit evidence startup uses; it is never written from a device listing, a
    /// selection change or a failed attempt. Demo mode never writes the live setting. The record
    /// and file update happen under one lock so two completions cannot interleave.
    pub fn record_authenticated_watch(&self, address: &str, name: &str, at: &str) {
        let mut inner = self.lock();
        if inner.mode != Mode::Live {
            return;
        }
        inner.startup.remember_authenticated(address, name, at);
        if let Some(store) = inner.startup_store.clone()
            && let Err(error) = store.save(inner.startup.record())
        {
            tracing::warn!(%error, "the startup setting could not be saved");
        }
    }

    /// Recomputes the startup description when the saved pairing state changes.
    fn set_startup_pairing(&self, address: &str, pairing: PairingStatus) {
        let mut inner = self.lock();
        if inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(address))
        {
            inner.startup.set_pairing(pairing);
        }
    }

    /// Replaces the link snapshot, keeping the current pairing and last-sync evidence.
    ///
    /// Callers own the phase, the detail and the device fields; the local credential state and the
    /// last finished sync are cross-cutting and stay in [`AppState`] so a closing link or a failed
    /// attempt cannot silently erase them. The snapshot never changes the selected watch: every
    /// real caller selects first (`select_device`), so a snapshot for another address is stale and
    /// is ignored rather than mixing one watch's name with another watch's battery and pairing.
    /// For the same watch, an address-like legacy name cannot replace a known name.
    pub fn set_connection(&self, mut snapshot: ConnectionSnapshot) {
        let Some(target) = snapshot
            .device_id
            .as_deref()
            .map(str::trim)
            .filter(|address| !address.is_empty())
            .map(str::to_owned)
        else {
            return;
        };
        let (selected_address, current_name) = {
            let inner = self.lock();
            (inner.device_address.clone(), inner.device_name.clone())
        };
        if selected_address.is_empty() || !selected_address.eq_ignore_ascii_case(&target) {
            return;
        }
        let identity = self.settled_identity(&selected_address, &snapshot.device_name);
        let name = if Self::should_adopt_identity(&current_name, &identity) {
            identity.text
        } else {
            current_name.clone()
        };
        snapshot.device_id = Some(selected_address.clone());
        snapshot.device_name = name.clone();
        let mut inner = self.lock();
        if !inner.device_address.eq_ignore_ascii_case(&selected_address) {
            // The selected watch changed while the name was settled.
            return;
        }
        if snapshot.battery_percent.is_none() {
            snapshot.battery_percent = inner.battery;
        }
        if !snapshot.charging {
            snapshot.charging = inner.charging;
        }
        snapshot.pairing = inner.pairing;
        snapshot.last_sync = inner.last_sync.clone();
        snapshot.model = inner.model.clone();
        inner.device_name = name;
        inner.connection = snapshot;
    }

    /// The locally saved pairing state for one watch.
    ///
    /// This reads this app's credential file plus the rejection marker a previous sync, upload or
    /// pair recorded. A device that macOS lists as Bluetooth-paired is still
    /// [`PairingStatus::Unpaired`] until a Huawei bind completed, and a stored credential the watch
    /// rejected is [`PairingStatus::Attention`] even though the slot is still present.
    #[must_use]
    pub fn pairing_for(&self, address: &str) -> PairingStatus {
        if self.pairing_rejection(address).is_some() {
            return PairingStatus::Attention;
        }
        if self.account_mismatch_for(address) {
            // The credential is still on disk, but the configured account cannot use it. Pairing
            // again after setting the right id is the repair, so "attention" is the honest state.
            return PairingStatus::Attention;
        }
        let (demo, credentials) = {
            let inner = self.lock();
            (inner.mode == Mode::Demo, inner.live_credentials.clone())
        };
        if demo {
            return PairingStatus::Paired;
        }
        credentials
            .as_ref()
            .map_or(PairingStatus::Unpaired, |store| {
                store
                    .present_slots(Some(address))
                    .map_or(PairingStatus::Unpaired, |slots| pairing_from_slots(&slots))
            })
    }

    /// The recorded rejection for one watch, if a sync, upload or pair saw one.
    #[must_use]
    pub fn pairing_rejection(&self, address: &str) -> Option<String> {
        let cache = self.cache(address).ok()?;
        cache
            .pairing_rejection()
            .map(|rejection| rejection.rejected_at)
    }

    /// Records that the watch rejected the saved pairing for `address`.
    ///
    /// The marker lives in the watch's cache directory, so the device list and the shell keep
    /// reporting [`PairingStatus::Attention`] after a relaunch. It is cleared by a successful pair
    /// or by any successful authenticated read or upload.
    pub fn mark_credential_rejected(&self, address: &str) -> PairingStatus {
        if let Ok(cache) = self.cache(address)
            && let Err(error) = cache.record_pairing_rejection(&time::now_iso())
        {
            tracing::warn!(%error, "could not record the rejected pairing");
        }
        {
            let mut inner = self.lock();
            if inner.device_address.eq_ignore_ascii_case(address) {
                inner.pairing = PairingStatus::Attention;
                inner.connection.pairing = PairingStatus::Attention;
            }
        }
        self.set_startup_pairing(address, PairingStatus::Attention);
        PairingStatus::Attention
    }

    /// Clears a recorded rejection after the watch accepted this Mac's credential again.
    pub fn clear_credential_rejection(&self, address: &str) {
        if let Ok(cache) = self.cache(address)
            && let Err(error) = cache.clear_pairing_rejection()
        {
            tracing::warn!(%error, "could not clear the rejected pairing");
        }
    }

    /// The pairing state the device list may claim for one watch.
    ///
    /// A recorded rejection is per address, so it already wins in [`pairing_for`]. The in-memory
    /// state is kept as a fallback for an attempt that has not written its marker yet.
    #[must_use]
    pub fn pairing_for_listing(&self, address: &str) -> PairingStatus {
        let (current_address, current_pairing) = {
            let inner = self.lock();
            (inner.device_address.clone(), inner.pairing)
        };
        if current_pairing == PairingStatus::Attention
            && current_address.eq_ignore_ascii_case(address)
        {
            return PairingStatus::Attention;
        }
        self.pairing_for(address)
    }

    /// Sets the current watch's saved pairing state.
    pub fn set_pairing(&self, pairing: PairingStatus) {
        let address = {
            let inner = self.lock();
            inner.device_address.clone()
        };
        {
            let mut inner = self.lock();
            inner.pairing = pairing;
            inner.connection.pairing = pairing;
        }
        if !address.is_empty() {
            self.set_startup_pairing(&address, pairing);
        }
    }

    /// Re-reads the saved pairing state for one watch after a bind attempt.
    pub fn refresh_pairing(&self, address: &str) -> PairingStatus {
        let pairing = self.pairing_for(address);
        {
            let mut inner = self.lock();
            if inner.device_address.eq_ignore_ascii_case(address) {
                inner.pairing = pairing;
                inner.connection.pairing = pairing;
            }
        }
        self.set_startup_pairing(address, pairing);
        pairing
    }

    /// Records that the watch accepted the stored credential again.
    ///
    /// A completed read or upload proves the saved pairing works, so a previous rejection marker is
    /// wrong now. The slot state still decides between paired, pending and unpaired.
    pub fn mark_credential_accepted(&self, address: &str) -> PairingStatus {
        self.clear_credential_rejection(address);
        let pairing = self.refresh_pairing(address);
        let name = {
            let inner = self.lock();
            if inner.device_address.eq_ignore_ascii_case(address) {
                inner.device_name.clone()
            } else {
                inner
                    .startup
                    .watch()
                    .filter(|watch| watch.address.eq_ignore_ascii_case(address))
                    .map(|watch| watch.name.clone())
                    .unwrap_or_default()
            }
        };
        if !name.trim().is_empty() {
            self.record_authenticated_watch(address, &name, &time::now_iso());
        }
        pairing
    }

    /// The last finished sync stored for the current watch.
    #[must_use]
    pub fn last_sync(&self) -> Option<LastSyncStatus> {
        self.lock().last_sync.clone()
    }

    /// Replaces the last-sync evidence kept in the snapshot.
    pub fn set_last_sync(&self, last_sync: Option<LastSyncStatus>) {
        let mut inner = self.lock();
        inner.last_sync = last_sync.clone();
        inner.connection.last_sync = last_sync;
    }

    /// Records a finished run's own finish time and outcome.
    ///
    /// The timestamp comes from the run (which derives it from when the watch work ended), never
    /// from the moment this method is called and never from the next phase's `since`.
    pub fn set_last_sync_from_run(&self, run: &SyncRun) {
        self.set_last_sync(Some(last_sync_status(run)));
    }

    /// Marks a successful pair: the credential is stored, any rejected marker is gone and the link
    /// is closed.
    pub fn mark_paired_idle(&self, device_id: &str, device_name: &str) {
        self.clear_credential_rejection(device_id);
        self.set_pairing(PairingStatus::Paired);
        self.set_connection(ConnectionSnapshot {
            phase: ConnectionPhase::Disconnected,
            device_id: Some(device_id.to_owned()),
            device_name: device_name.to_owned(),
            since: time::now_iso(),
            detail: "Paired; the credential is stored and the link is closed".to_owned(),
            battery_percent: None,
            charging: false,
            pairing: PairingStatus::Paired,
            last_sync: None,
            model: None,
        });
        self.record_authenticated_watch(device_id, device_name, &time::now_iso());
    }

    /// Records the last battery level the watch reported.
    pub fn set_battery(&self, level: Option<u32>, charging: bool) {
        let mut inner = self.lock();
        inner.battery = level;
        inner.charging = charging;
        inner.connection.battery_percent = level;
        inner.connection.charging = charging;
    }

    /// The last known battery level.
    #[must_use]
    pub fn battery(&self) -> Option<u32> {
        self.lock().battery
    }

    /// Appends one redacted trace line and returns it.
    pub fn push_trace(&self, line: TraceLine<'_>) -> TraceEvent {
        let mut inner = self.lock();
        inner.trace_seq += 1;
        let event = TraceEvent {
            seq: inner.trace_seq,
            at: time::now_iso(),
            direction: line.direction,
            area: line.area.to_owned(),
            service: line.service,
            command: line.command,
            label: line.label,
            length: line.length,
            tags: line.tags,
            keys: line.keys,
        };
        inner.trace.push_back(event.clone());
        while inner.trace.len() > TRACE_LIMIT {
            inner.trace.pop_front();
        }
        event
    }

    /// Trace lines with a sequence greater than `after`.
    #[must_use]
    pub fn trace_since(&self, after: u64) -> Vec<TraceEvent> {
        self.lock()
            .trace
            .iter()
            .filter(|event| event.seq > after)
            .cloned()
            .collect()
    }

    /// Marks a sync as running and returns the cancel receiver for it.
    ///
    /// # Errors
    ///
    /// [`CommandError::SyncAlreadyRunning`] when another sync owns the app, and
    /// [`CommandError::UploadAlreadyRunning`] when a music upload does.
    pub fn begin_sync(&self) -> CommandResult<oneshot::Receiver<()>> {
        let mut inner = self.lock();
        ensure_operation_slot(&inner)?;
        let (sender, receiver) = oneshot::channel();
        inner.active_operation = Some(ActiveOperation {
            kind: WatchOperationKind::Sync,
            cancel: Some(sender),
        });
        Ok(receiver)
    }

    /// Claims the watch's one operation slot for a pairing attempt.
    ///
    /// # Errors
    ///
    /// The busy error of whichever operation already owns the watch.
    pub fn begin_pair(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::Pair)
    }

    /// Claims the watch's one operation slot for a music upload.
    ///
    /// The returned lease releases the slot when it is dropped, so every early return in the command
    /// frees it. A sync that is already reading or another upload keeps the caller out before a
    /// Bluetooth connection is opened.
    ///
    /// # Errors
    ///
    /// [`CommandError::SyncAlreadyRunning`] when a sync owns the app,
    /// [`CommandError::UploadAlreadyRunning`] when another upload does, and
    /// [`CommandError::MusicDeleteAlreadyRunning`] when a music delete does.
    pub fn begin_upload(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::Upload)
    }

    /// Claims the watch's one operation slot for one music delete batch.
    ///
    /// Same lease semantics as [`Self::begin_upload`]: every return path frees the slot, and the
    /// claim happens before a Bluetooth connection opens.
    ///
    /// # Errors
    ///
    /// The error of the operation that already owns the slot: [`CommandError::SyncAlreadyRunning`],
    /// [`CommandError::UploadAlreadyRunning`] or [`CommandError::MusicDeleteAlreadyRunning`].
    pub fn begin_manage(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::Manage)
    }

    /// Claims the watch's one operation slot for one watchface activate/delete.
    ///
    /// Same lease semantics as [`Self::begin_manage`]: the command may have many early returns
    /// between the cached checks and the session, and dropping the lease frees the slot each time.
    ///
    /// # Errors
    ///
    /// The error of the operation that already owns the slot: [`CommandError::SyncAlreadyRunning`],
    /// [`CommandError::UploadAlreadyRunning`], [`CommandError::MusicDeleteAlreadyRunning`] or
    /// [`CommandError::WatchfaceAlreadyRunning`].
    pub fn begin_watchface_manage(self: &Arc<Self>) -> CommandResult<WatchOperationLease> {
        self.begin_watch_operation(WatchOperationKind::WatchfaceManage)
    }

    /// Refuses an account-setting change while a sync, upload or delete owns the watch.
    ///
    /// # Errors
    ///
    /// The same busy error the operation commands report, named after the current owner.
    pub fn ensure_watch_idle(&self) -> CommandResult<()> {
        let inner = self.lock();
        ensure_operation_slot(&inner)
    }

    /// How many saved watches have a credential fingerprint that does not match `account_id`.
    ///
    /// Only persistent and pending auth records count; the client identity and peer identity do
    /// not carry an account fingerprint. The result is a watch count, never a credential or id.
    ///
    /// # Errors
    ///
    /// [`CommandError::Credentials`] when the credential file cannot be read.
    pub fn pairings_affected_by(&self, account_id: &str) -> CommandResult<u32> {
        let Some(store) = self.lock().live_credentials.clone() else {
            return Ok(0);
        };
        let expected = account_fingerprint(account_id);
        let affected = mismatched_addresses(&store, &expected)?;
        Ok(u32::try_from(affected.len()).unwrap_or(u32::MAX))
    }

    /// Whether one watch's saved credential belongs to another account than the configured one.
    ///
    /// A malformed record or a missing account id reads as "no mismatch"; the pairing logic still
    /// reports whatever the slots contain.
    #[must_use]
    pub fn account_mismatch_for(&self, address: &str) -> bool {
        if self.is_demo() {
            return false;
        }
        let Some(expected) = configured_account_fingerprint() else {
            return false;
        };
        let Some(store) = self.lock().live_credentials.clone() else {
            return false;
        };
        [
            CredentialSlot::PersistentAuthCredential,
            CredentialSlot::PendingAuthCredential,
        ]
        .into_iter()
        .filter_map(|slot| store.read(slot, Some(address)).ok().flatten())
        .filter_map(|bytes| AuthCredentialRecord::decode(&bytes).ok())
        .any(|record| record.account_fingerprint != expected)
    }

    fn begin_watch_operation(
        self: &Arc<Self>,
        kind: WatchOperationKind,
    ) -> CommandResult<WatchOperationLease> {
        {
            let mut inner = self.lock();
            ensure_operation_slot(&inner)?;
            inner.active_operation = Some(ActiveOperation { kind, cancel: None });
        }
        Ok(WatchOperationLease {
            state: Arc::clone(self),
            kind,
        })
    }

    /// Signals the running sync to stop between areas.
    ///
    /// The ownership marker stays until [`Self::finish_sync`], so replacement work is still rejected
    /// while the old run closes its link and writes its final state.
    ///
    /// # Errors
    ///
    /// Never in this build; an already-cancelled or absent run is a no-op.
    pub fn cancel_sync(&self) -> CommandResult<()> {
        let mut inner = self.lock();
        if let Some(active) = inner.active_operation.as_mut()
            && active.kind == WatchOperationKind::Sync
            && let Some(sender) = active.cancel.take()
        {
            let _ = sender.send(());
        }
        Ok(())
    }

    /// Releases the sync ownership marker after a run.
    pub fn finish_sync(&self) {
        self.finish_operation(WatchOperationKind::Sync);
    }

    fn finish_operation(&self, kind: WatchOperationKind) {
        let mut inner = self.lock();
        if inner
            .active_operation
            .as_ref()
            .is_some_and(|active| active.kind == kind)
        {
            inner.active_operation = None;
        }
    }

    /// Builds the session setup for one watch.
    ///
    /// `profile_name` is the advertised name used to choose a registry profile; it is deliberately
    /// separate from the shell's display name, which may be a cosmetic fallback. Pass the empty
    /// string when no real name was discovered.
    ///
    /// # Errors
    ///
    /// [`CommandError::Account`] when a live build has no `HUABRIDGE_USER_ID`, or a store error.
    pub fn session_setup(
        &self,
        device_address: &str,
        profile_name: &str,
    ) -> CommandResult<SessionSetup> {
        let (mode, demo) = {
            let inner = self.lock();
            (inner.mode, inner.demo.is_some())
        };
        if mode == Mode::Demo && demo {
            let inner = self.lock();
            let workspace = inner
                .demo
                .as_ref()
                .ok_or_else(|| CommandError::Demo("the demo workspace is missing".to_owned()))?;
            return SessionSetup::demo(workspace);
        }
        let account = resolve_account()?;
        let credentials =
            self.lock().live_credentials.clone().ok_or_else(|| {
                CommandError::Helper("the credential file is not open".to_owned())
            })?;
        let account_credentials: Arc<dyn CredentialStore> = credentials;
        let profile = self.profile_for(device_address, profile_name);
        Ok(SessionSetup::live(
            device_address,
            profile,
            account,
            account_credentials,
        ))
    }

    /// The model profile for one live watch, resolved from the same table the shell's model label
    /// uses.
    ///
    /// Precedence, highest first:
    ///
    /// 1. the advertised Bluetooth name, through the registry's original wire matching rules;
    /// 2. a stored model that positively identifies a row: an exact registry id or display label,
    ///    a documented product-model alias (`SYA-B19`), or an advertised name;
    /// 3. `DeviceProfile::unverified` for everything else.
    ///
    /// Step 2 is [`queries::profile_for_model`], the table [`queries::model_label`] also uses, so a
    /// watch's displayed model and its protocol profile cannot disagree. `watch_fit_4()` is only
    /// returned when one of those inputs positively identifies the Fit 4 row; there is no blanket
    /// Fit 4 fallback any more. The stored model is read from this exact address, so a profile for
    /// a watch that has not been selected yet cannot come from the previously selected watch.
    ///
    /// An unrecognised watch keeps pairing, connecting and read-only reads, with `Quirks::NONE`,
    /// and every front end refuses watch writes for it until its registry row is verified.
    fn profile_for(&self, device_address: &str, profile_name: &str) -> DeviceProfile {
        if !profile_name.trim().is_empty()
            && let Some(profile) = huabridge_devices::Registry::global().lookup(profile_name)
        {
            return profile.clone();
        }
        if !profile_name.trim().is_empty()
            && let Some(profile) = queries::profile_for_model(profile_name)
        {
            return profile;
        }
        let stored = self
            .database()
            .ok()
            .and_then(|database| {
                database
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .device(device_address)
                    .ok()
                    .flatten()
            })
            .and_then(|record| record.model);
        if let Some(model) = stored.as_deref()
            && let Some(profile) = queries::profile_for_model(model)
        {
            return profile;
        }
        DeviceProfile::unverified(if !profile_name.trim().is_empty() {
            profile_name
        } else {
            stored.as_deref().unwrap_or_default()
        })
    }

    /// Refuses a watch write the selected model's support tier does not allow.
    ///
    /// Music upload/delete and watchface activation/deletion change the watch. A verified model
    /// writes. An experimental model writes only when the caller passes
    /// `experimental_confirmed`, the value the screen sets after its one-time-per-operation
    /// warning dialog; an unverified or unknown model never writes. Reads stay available. The
    /// front end shows the returned message verbatim.
    ///
    /// # Errors
    ///
    /// [`CommandError::ExperimentalModelConfirmationRequired`] when an experimental model was not
    /// confirmed, or [`CommandError::UnverifiedModel`] when the profile has no write support.
    pub(crate) fn require_write_support(&self, experimental_confirmed: bool) -> CommandResult<()> {
        let (address, name, demo, demo_model) = {
            let inner = self.lock();
            (
                inner.device_address.clone(),
                inner.device_name.clone(),
                inner.mode == Mode::Demo,
                inner.demo_model,
            )
        };
        // Demo is a real simulator model, not a blanket pass: the MagicWatch 2 row is unverified,
        // so its writes stay refused exactly as they would live.
        let profile = if demo {
            demo_profile(demo_model)
        } else {
            self.profile_for(&address, &name)
        };
        match profile.support {
            Support::Verified => Ok(()),
            Support::Experimental if experimental_confirmed => Ok(()),
            Support::Experimental => Err(CommandError::ExperimentalModelConfirmationRequired(
                profile.display_name,
            )),
            Support::Unverified => Err(CommandError::UnverifiedModel),
        }
    }

    /// Applies the support matrix again with the product model the watch reported after connecting.
    ///
    /// The Bluetooth name selected `profile_for`, but any device can advertise a Fit 4-like name.
    /// Every write session enables `ConnectOptions::with_identity_check`, reads `01/07` and passes
    /// the device-reported model to `huabridge_devices::registry::write_identity`, which can only keep or lower
    /// the selected tier. A mismatch to a known experimental row needs the same warning
    /// confirmation; an unknown model blocks the write with the reason the watch gave.
    ///
    /// # Errors
    ///
    /// [`CommandError::ExperimentalModelConfirmationRequired`],
    /// [`CommandError::UnverifiedModel`], or [`CommandError::Session`] with the
    /// device-reported-model reason.
    pub(crate) fn require_session_write_support(
        &self,
        session: &AuthenticatedSession,
        experimental_confirmed: bool,
    ) -> CommandResult<()> {
        let (address, name, demo, demo_model) = {
            let inner = self.lock();
            (
                inner.device_address.clone(),
                inner.device_name.clone(),
                inner.mode == Mode::Demo,
                inner.demo_model,
            )
        };
        let profile = if demo {
            demo_profile(demo_model)
        } else {
            self.profile_for(&address, &name)
        };
        let identity =
            huabridge_devices::registry::write_identity(&profile, session.reported_product_model());
        match identity.support {
            Support::Verified => Ok(()),
            Support::Experimental if experimental_confirmed => Ok(()),
            Support::Experimental => Err(CommandError::ExperimentalModelConfirmationRequired(
                identity.display_name,
            )),
            Support::Unverified => Err(identity
                .reason
                .map_or(CommandError::UnverifiedModel, CommandError::Session)),
        }
    }

    /// The sync log for one watch.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when the store cannot be opened.
    pub fn sync_log(&self, device_address: &str, limit: usize) -> CommandResult<Vec<SyncRun>> {
        let cache = self.cache(device_address)?;
        Ok(queries::sync_log(&cache, limit))
    }

    /// The demo workspace's simulated clock, when in demo mode.
    #[must_use]
    pub fn demo_now(&self) -> Option<chrono::DateTime<Utc>> {
        self.lock().demo.as_ref().map(DemoWorkspace::now)
    }

    /// The model string the device list shows for the demo watch.
    #[must_use]
    pub fn demo_model(&self) -> &'static str {
        demo_model(self.lock().demo_model)
    }

    /// The simulator model the demo workspace serves.
    #[must_use]
    pub fn demo_sim_model(&self) -> SimModel {
        self.lock().demo_model
    }
}

/// The fingerprint of the configured Huawei account, or `None` when none is configured.
///
/// Unit tests never read the machine's account (app setting, `HUABRIDGE_USER_ID` or `.env`): they
/// see [`TEST_ACCOUNT_ID`], so their result is the same on a developer Mac and on CI.
fn configured_account_fingerprint() -> Option<String> {
    #[cfg(test)]
    {
        Some(account_fingerprint(TEST_ACCOUNT_ID))
    }
    #[cfg(not(test))]
    {
        resolve_desktop()
            .ok()
            .map(|resolved| account_fingerprint(resolved.account.id()))
    }
}

/// The account id unit tests treat as configured; obviously fake.
#[cfg(test)]
pub(crate) const TEST_ACCOUNT_ID: &str = "12345678901234567890";

/// Resolves the Huawei account id for a live session with the desktop order: the app setting,
/// then `HUABRIDGE_USER_ID`, then the nearest `.env`.
///
/// # Errors
///
/// [`CommandError::Account`] with the resolver's message (never the id).
pub fn resolve_account() -> CommandResult<Account> {
    resolve_desktop()
        .map(|resolved| resolved.account)
        .map_err(|error| CommandError::Account(error.to_string()))
}

/// The uppercase addresses of watches whose persistent or pending credential belongs to another
/// fingerprint than `expected`.
fn mismatched_addresses(
    store: &FileCredentialStore,
    expected: &str,
) -> CommandResult<BTreeSet<String>> {
    let entries = store
        .load_entries()
        .map_err(|error| CommandError::Credentials(error.to_string()))?;
    let mut addresses = BTreeSet::new();
    for key in entries.keys() {
        let Some((slot_name, address)) = key.split_once(':') else {
            continue;
        };
        let Some(slot) = CredentialSlot::parse_name(slot_name) else {
            continue;
        };
        if !matches!(
            slot,
            CredentialSlot::PersistentAuthCredential | CredentialSlot::PendingAuthCredential
        ) {
            continue;
        }
        let record = store
            .read(slot, Some(address))
            .ok()
            .flatten()
            .and_then(|bytes| AuthCredentialRecord::decode(&bytes).ok());
        if record.is_some_and(|record| record.account_fingerprint != expected) {
            addresses.insert(address.to_ascii_uppercase());
        }
    }
    Ok(addresses)
}

/// The key for the per-address in-memory name map.
fn address_key(address: &str) -> String {
    address.trim().to_ascii_uppercase()
}

/// True while a startup lease still owns the same selection and remembered watch.
fn startup_lease_is_current(inner: &Inner, lease: &StartupCheckLease) -> bool {
    inner
        .active_operation
        .as_ref()
        .is_some_and(|active| active.kind == WatchOperationKind::StartupCheck)
        && inner.selection_generation == lease.generation
        && inner
            .startup
            .watch()
            .is_some_and(|watch| watch.address.eq_ignore_ascii_case(&lease.address))
}

/// One conservative answer to "which watch can be restored without a startup record?".
enum CredentialFallback {
    /// Exactly one verified credential belongs to the configured account.
    Verified(RememberedWatch),
    /// Multiple verified credentials belong to the configured account.
    Ambiguous,
    /// Persistent credentials exist, but none belongs to the configured account.
    AccountMismatch,
    /// No persistent credential exists at all, so reliable local history may be used.
    NoCredentials,
    /// The credential file or record could not be read; do not guess.
    Unreadable,
}

/// A strict six-group Bluetooth address, as stored in credentials and cache directory names.
pub(crate) fn is_bluetooth_address(address: &str) -> bool {
    let parts = address.split(':').collect::<Vec<_>>();
    parts.len() == 6
        && parts.iter().all(|part| {
            part.len() == 2 && part.chars().all(|character| character.is_ascii_hexdigit())
        })
}

/// Recovers the cache key from an `AreaCache` directory name (`AA-BB-…` after sanitising `:`).
///
/// The original case is kept so [`AreaCache::new`] resolves the same directory again.
fn cache_address_from_directory(name: &str) -> Option<String> {
    let address = name.replace('-', ":");
    is_bluetooth_address(&address).then_some(address)
}

fn demo_connection(device_name: &str, since: &str) -> ConnectionSnapshot {
    ConnectionSnapshot {
        phase: ConnectionPhase::Connected,
        device_id: Some(huabridge_sim::transport::SIM_ADDRESS.to_owned()),
        device_name: device_name.to_owned(),
        since: since.to_owned(),
        detail: "Demo mode · in-process simulator".to_owned(),
        battery_percent: Some(93),
        charging: false,
        pairing: PairingStatus::Paired,
        last_sync: None,
        model: Some(DeviceModel::from(&DeviceProfile::watch_fit_4())),
    }
}

/// The idle sentence for the saved pairing state. It never claims a pairing the state lacks.
fn idle_detail(pairing: PairingStatus) -> &'static str {
    match pairing {
        PairingStatus::Paired => "No Bluetooth link; the saved pairing stays available",
        PairingStatus::Pending => "No Bluetooth link; the saved pairing is incomplete",
        PairingStatus::Attention => "No Bluetooth link; pairing needs attention",
        PairingStatus::Unpaired => "No Bluetooth link; this Mac has no saved pairing",
    }
}

/// The saved pairing state from the credential slot names present for one watch.
fn pairing_from_slots(slots: &[String]) -> PairingStatus {
    let has = |slot: CredentialSlot| {
        slots
            .iter()
            .any(|present| present.as_str() == slot.as_str())
    };
    if has(CredentialSlot::PersistentAuthCredential) {
        PairingStatus::Paired
    } else if has(CredentialSlot::PendingAuthCredential) {
        PairingStatus::Pending
    } else {
        PairingStatus::Unpaired
    }
}

/// The status a finished run reports, using that run's own finish time.
fn last_sync_status(run: &SyncRun) -> LastSyncStatus {
    let total = run.areas.len();
    let failed = run
        .areas
        .iter()
        .filter(|area| area.state == AreaState::Failed)
        .count();
    let read = run
        .areas
        .iter()
        .filter(|area| area.state == AreaState::Done)
        .count();
    let outcome = if run.note.as_deref() == Some(CANCELLED_SYNC_NOTE) {
        // A cancellation is not a failed session: the areas read before it stay stored.
        LastSyncOutcome::Cancelled
    } else if run.ok {
        LastSyncOutcome::Ok
    } else if failed == 0 {
        // The only run that answers every area and still fails is the store rejecting the write.
        LastSyncOutcome::StoreFailed
    } else if read == 0 {
        // Nothing was read: a dead link is a failed run even when the areas after it are skipped
        // rather than failed (`unreachable` carries the typed reason for the shell).
        LastSyncOutcome::Failed
    } else if failed == total {
        LastSyncOutcome::Failed
    } else {
        LastSyncOutcome::Partial
    };
    LastSyncStatus {
        finished_at: run.finished_at.clone(),
        outcome,
        failed_areas: u32::try_from(failed).unwrap_or(u32::MAX),
        read_areas: u32::try_from(read).unwrap_or(u32::MAX),
        total_areas: u32::try_from(total).unwrap_or(u32::MAX),
        unreachable: run.unreachable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{AreaProgress, DeviceSupport, SyncTrigger};
    use huabridge_sim::SimModel;

    fn run(ok: bool, states: &[AreaState]) -> SyncRun {
        SyncRun {
            id: "sync-test".to_owned(),
            started_at: "2026-11-23T09:58:00+01:00".to_owned(),
            finished_at: "2026-11-23T10:00:00+01:00".to_owned(),
            ok,
            trigger: SyncTrigger::Manual,
            device_name: "Watch Fit 4".to_owned(),
            areas: states
                .iter()
                .enumerate()
                .map(|(index, state)| AreaProgress {
                    area: format!("area-{index}"),
                    label: format!("Area {index}"),
                    state: *state,
                    records: None,
                    message: None,
                })
                .collect(),
            records: 0,
            duration_ms: 120_000,
            note: None,
            unreachable: false,
        }
    }

    fn snapshot(phase: ConnectionPhase, since: &str) -> ConnectionSnapshot {
        ConnectionSnapshot {
            phase,
            device_id: Some(huabridge_sim::transport::SIM_ADDRESS.to_owned()),
            device_name: demo_device_name(SimModel::WatchFit4).to_owned(),
            since: since.to_owned(),
            detail: "test".to_owned(),
            battery_percent: None,
            charging: false,
            pairing: PairingStatus::Unpaired,
            last_sync: None,
            model: None,
        }
    }

    #[test]
    fn only_the_exact_value_one_starts_demo_mode() {
        // The app is live by default: an unset variable and every other spelling mean the watch.
        assert!(!demo_from_env(None));
        assert!(!demo_from_env(Some("0")));
        assert!(!demo_from_env(Some("true")));
        assert!(!demo_from_env(Some("")));
        assert!(!demo_from_env(Some("yes")));
        assert!(!demo_from_env(Some(" 1")));

        assert!(demo_from_env(Some("1")));
    }

    #[test]
    fn a_pending_token_is_not_a_verified_pairing() {
        assert_eq!(pairing_from_slots(&[]), PairingStatus::Unpaired);
        assert_eq!(
            pairing_from_slots(&["client-identity".to_owned()]),
            PairingStatus::Unpaired
        );
        assert_eq!(
            pairing_from_slots(&["pending-auth-credential".to_owned()]),
            PairingStatus::Pending
        );
        assert_eq!(
            pairing_from_slots(&[
                "pending-auth-credential".to_owned(),
                "persistent-auth-credential".to_owned(),
            ]),
            PairingStatus::Paired
        );
    }

    #[test]
    fn the_last_sync_keeps_its_own_finish_time_and_outcome() {
        let ok = last_sync_status(&run(true, &[AreaState::Done]));
        assert_eq!(ok.finished_at, "2026-11-23T10:00:00+01:00");
        assert_eq!(ok.outcome, LastSyncOutcome::Ok);
        assert_eq!(ok.failed_areas, 0);

        let partial = last_sync_status(&run(
            false,
            &[AreaState::Done, AreaState::Failed, AreaState::Skipped],
        ));
        assert_eq!(partial.outcome, LastSyncOutcome::Partial);
        assert_eq!(partial.failed_areas, 1);
        assert_eq!(partial.read_areas, 1);
        assert_eq!(partial.total_areas, 3);

        let failed = last_sync_status(&run(false, &[AreaState::Failed, AreaState::Failed]));
        assert_eq!(failed.outcome, LastSyncOutcome::Failed);
        assert_eq!(failed.failed_areas, 2);

        // The 10:03/10:05 shape: one area failed on a dead link, the rest were never started.
        let mut unreachable = run(
            false,
            &[
                AreaState::Failed,
                AreaState::Skipped,
                AreaState::Skipped,
                AreaState::Skipped,
            ],
        );
        unreachable.unreachable = true;
        let unreachable = last_sync_status(&unreachable);
        assert_eq!(unreachable.outcome, LastSyncOutcome::Failed);
        assert_eq!(unreachable.read_areas, 0);
        assert_eq!(unreachable.total_areas, 4);
        assert!(unreachable.unreachable);

        let mut cancelled = run(false, &[AreaState::Done, AreaState::Failed]);
        cancelled.note = Some(CANCELLED_SYNC_NOTE.to_owned());
        let cancelled = last_sync_status(&cancelled);
        assert_eq!(cancelled.outcome, LastSyncOutcome::Cancelled);

        let mut store_failed = run(false, &[AreaState::Done, AreaState::Done]);
        store_failed.note = Some("The store rejected the read: disk full".to_owned());
        let store_failed = last_sync_status(&store_failed);
        assert_eq!(store_failed.outcome, LastSyncOutcome::StoreFailed);
        assert_eq!(store_failed.failed_areas, 0);
    }

    #[test]
    fn the_idle_sentence_matches_the_pairing_evidence() {
        assert!(idle_detail(PairingStatus::Paired).contains("saved pairing stays available"));
        assert!(idle_detail(PairingStatus::Pending).contains("incomplete"));
        assert!(idle_detail(PairingStatus::Attention).contains("needs attention"));
        assert!(idle_detail(PairingStatus::Unpaired).contains("no saved pairing"));
        assert!(
            !idle_detail(PairingStatus::Unpaired).contains("stays available"),
            "an unpaired watch must not claim a saved pairing"
        );
    }

    #[test]
    fn the_device_list_does_not_call_a_rejected_pairing_paired() {
        let state = AppState::demo().expect("demo state");
        state.set_pairing(PairingStatus::Attention);

        assert_eq!(
            state.pairing_for_listing(huabridge_sim::transport::SIM_ADDRESS),
            PairingStatus::Attention
        );
        assert_ne!(
            state.pairing_for_listing(huabridge_sim::transport::SIM_ADDRESS),
            PairingStatus::Paired,
            "the list's boolean must stay conservative for an explicit rejection"
        );
        assert_eq!(
            state.pairing_for_listing("FF:FF:FF:00:00:01"),
            PairingStatus::Paired,
            "another demo watch is unaffected"
        );
    }

    /// Writes a verified credential for `address`, as a completed pair would.
    fn pair_in_file(directory: &std::path::Path, address: &str) {
        FileCredentialStore::new(directory.join("credentials.json"))
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(address),
                b"verified",
            )
            .expect("verified credential");
    }

    /// Writes a real version-1 record for one account fingerprint.
    fn pair_in_file_for_account(directory: &std::path::Path, address: &str, account_id: &str) {
        let record = AuthCredentialRecord {
            version: 1,
            account_fingerprint: account_fingerprint(account_id),
            credential: vec![0x5a; 32],
            authentication_mode: None,
        };
        FileCredentialStore::new(directory.join("credentials.json"))
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(address),
                &record.encode().expect("encode credential"),
            )
            .expect("verified credential");
    }

    #[test]
    fn saved_pairings_for_another_account_are_counted_once_per_watch() {
        let directory = tempfile::tempdir().expect("temp dir");
        let address = "AA:BB:CC:DD:EE:FF";
        pair_in_file_for_account(directory.path(), address, "1111111111111");
        let store = FileCredentialStore::new(directory.path().join("credentials.json"));

        assert_eq!(
            mismatched_addresses(&store, &account_fingerprint("1111111111111"))
                .expect("matching fingerprint")
                .len(),
            0
        );
        let affected = mismatched_addresses(&store, &account_fingerprint("2222222222222"))
            .expect("other fingerprint");
        assert_eq!(affected.len(), 1);
        assert!(affected.contains(address));

        let state = AppState::for_test(directory.path());
        assert_eq!(
            state
                .pairings_affected_by("2222222222222")
                .expect("pairings affected"),
            1
        );
        assert_eq!(
            state
                .pairings_affected_by("1111111111111")
                .expect("pairings affected"),
            0
        );
    }

    #[test]
    fn the_account_change_is_refused_while_an_operation_owns_the_watch() {
        let directory = tempfile::tempdir().expect("temp dir");
        let state = Arc::new(AppState::for_test(directory.path()));
        state.ensure_watch_idle().expect("idle");
        let _receiver = state.begin_sync().expect("sync claim");
        assert!(matches!(
            state.ensure_watch_idle(),
            Err(CommandError::SyncAlreadyRunning)
        ));
        state.finish_sync();
        state.ensure_watch_idle().expect("idle again");
    }

    #[test]
    fn a_rejected_pairing_survives_a_relaunch_and_a_pair_clears_it() {
        let directory = tempfile::tempdir().expect("temp dir");
        let address = "AA:BB:CC:DD:EE:FF";
        pair_in_file(directory.path(), address);

        {
            let state = AppState::for_test(directory.path());
            assert_eq!(state.pairing_for(address), PairingStatus::Paired);
            assert_eq!(
                state.mark_credential_rejected(address),
                PairingStatus::Attention
            );
            assert_eq!(
                state.pairing_for_listing(address),
                PairingStatus::Attention,
                "the device list reports the rejection"
            );

            state.select_device(address, "Watch Fit 4");
            assert_eq!(
                state.connection().pairing,
                PairingStatus::Attention,
                "selecting the watch loads the persisted rejection"
            );
        }

        let reopened = AppState::for_test(directory.path());
        assert_eq!(
            reopened.pairing_for(address),
            PairingStatus::Attention,
            "a fresh app state still knows the watch rejected the credential"
        );

        reopened.mark_paired_idle(address, "Watch Fit 4");
        assert_eq!(reopened.pairing_for(address), PairingStatus::Paired);

        let after_pair = AppState::for_test(directory.path());
        assert_eq!(
            after_pair.pairing_for(address),
            PairingStatus::Paired,
            "a successful pair removes the marker for good"
        );
    }

    #[test]
    fn a_successful_read_clears_only_its_own_rejection() {
        let directory = tempfile::tempdir().expect("temp dir");
        let rejected = "AA:BB:CC:DD:EE:FF";
        let other = "11:22:33:44:55:66";
        pair_in_file(directory.path(), rejected);
        pair_in_file(directory.path(), other);

        let state = AppState::for_test(directory.path());
        state.mark_credential_rejected(rejected);

        assert_eq!(
            state.pairing_for(other),
            PairingStatus::Paired,
            "another watch keeps its own saved pairing"
        );
        assert_eq!(
            state.pairing_for_listing(other),
            PairingStatus::Paired,
            "rejections are per address, not per app"
        );

        assert_eq!(
            state.mark_credential_accepted(rejected),
            PairingStatus::Paired
        );
        assert_eq!(
            AppState::for_test(directory.path()).pairing_for(rejected),
            PairingStatus::Paired,
            "a successful read clears the marker for a relaunch too"
        );
    }

    #[test]
    fn a_new_phase_does_not_erase_the_pairing_or_the_last_sync() {
        let state = AppState::demo().expect("demo state");
        state.set_pairing(PairingStatus::Attention);
        state.set_last_sync_from_run(&run(true, &[AreaState::Done]));

        state.set_connection(snapshot(
            ConnectionPhase::Connecting,
            "2026-11-23T10:05:00+01:00",
        ));

        let connection = state.connection();
        assert_eq!(connection.pairing, PairingStatus::Attention);
        assert_eq!(
            connection
                .last_sync
                .as_ref()
                .map(|last| last.finished_at.as_str()),
            Some("2026-11-23T10:00:00+01:00")
        );
    }

    #[test]
    fn a_new_watch_resets_the_link_and_its_previous_sync_evidence() {
        let state = AppState::demo().expect("demo state");
        state.set_last_sync_from_run(&run(true, &[AreaState::Done]));
        state.set_battery(Some(88), false);
        state.set_connection(snapshot(
            ConnectionPhase::Connected,
            "2026-11-23T10:02:00+01:00",
        ));
        assert_eq!(state.connection().phase, ConnectionPhase::Connected);

        state.select_device("FF:FF:FF:00:00:01", "Another watch");

        let connection = state.connection();
        assert_eq!(connection.phase, ConnectionPhase::Disconnected);
        assert_eq!(
            connection.device_id.as_deref(),
            Some("FF:FF:FF:00:00:01"),
            "the snapshot follows the new watch"
        );
        assert_eq!(connection.device_name, "Another watch");
        assert_eq!(
            connection.last_sync, None,
            "another watch's history is not borrowed"
        );
        assert_eq!(connection.battery_percent, None);
        assert_eq!(connection.pairing, PairingStatus::Paired, "demo pairing");
    }

    #[test]
    fn selecting_a_watch_loads_the_last_sync_from_its_own_log() {
        let state = AppState::demo().expect("demo state");
        let history = run(true, &[AreaState::Done]);
        state
            .cache("FF:FF:FF:00:00:01")
            .expect("cache")
            .append_sync_run(&history)
            .expect("sync log");

        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

        let last = state.connection().last_sync.expect("the stored run");
        assert_eq!(last.finished_at, history.finished_at);
        assert_eq!(last.outcome, LastSyncOutcome::Ok);
    }

    #[test]
    fn a_sync_and_an_upload_exclude_each_other() {
        let state = Arc::new(AppState::demo().expect("demo state"));

        let _sync = state.begin_sync().expect("a sync claims the slot");
        assert!(matches!(
            state.begin_upload(),
            Err(CommandError::SyncAlreadyRunning)
        ));
        assert!(matches!(
            state.begin_sync(),
            Err(CommandError::SyncAlreadyRunning)
        ));
        state.finish_sync();

        let upload = state
            .begin_upload()
            .expect("an upload claims the free slot");
        assert!(matches!(
            state.begin_sync(),
            Err(CommandError::UploadAlreadyRunning)
        ));
        assert!(matches!(
            state.begin_upload(),
            Err(CommandError::UploadAlreadyRunning)
        ));
        drop(upload);

        let _sync = state
            .begin_sync()
            .expect("the finished upload released the slot");
        state.finish_sync();

        let manage = state.begin_manage().expect("a delete claims the free slot");
        assert!(matches!(
            state.begin_sync(),
            Err(CommandError::MusicDeleteAlreadyRunning)
        ));
        assert!(matches!(
            state.begin_upload(),
            Err(CommandError::MusicDeleteAlreadyRunning)
        ));
        assert!(matches!(
            state.begin_manage(),
            Err(CommandError::MusicDeleteAlreadyRunning)
        ));
        drop(manage);

        let upload = state
            .begin_upload()
            .expect("the delete lease released the slot");
        assert!(matches!(
            state.begin_manage(),
            Err(CommandError::UploadAlreadyRunning)
        ));
        drop(upload);
        let _manage = state.begin_manage().expect("an upload released the slot");
    }

    #[test]
    fn a_cancelled_sync_keeps_ownership_until_it_finishes() {
        let state = AppState::demo().expect("demo state");
        let mut cancel = state.begin_sync().expect("first claim");

        state.cancel_sync().expect("cancel the running sync");

        assert!(cancel.try_recv().is_ok(), "the cancel signal was sent");
        assert!(
            matches!(state.begin_sync(), Err(CommandError::SyncAlreadyRunning)),
            "a replacement run cannot start during teardown"
        );
        state.finish_sync();
        let _next = state
            .begin_sync()
            .expect("the finished run releases the slot");
        state.finish_sync();
    }

    #[test]
    fn file_backed_verified_evidence_uses_the_persistent_slot_key() {
        let directory = tempfile::tempdir().expect("temp dir");
        let address = "AA:BB:CC:DD:EE:FF";
        let store = FileCredentialStore::new(directory.path().join("credentials.json"));

        let slots = |store: &FileCredentialStore| {
            store
                .present_slots(Some(address))
                .expect("credential slots")
        };

        assert_eq!(pairing_from_slots(&slots(&store)), PairingStatus::Unpaired);
        store
            .write(
                CredentialSlot::PendingAuthCredential,
                Some(address),
                b"pending",
            )
            .expect("pending record");
        assert_eq!(pairing_from_slots(&slots(&store)), PairingStatus::Pending);
        store
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(address),
                b"verified",
            )
            .expect("verified record");
        assert_eq!(pairing_from_slots(&slots(&store)), PairingStatus::Paired);

        let key = huabridge_store::credential_file::entry_key(
            CredentialSlot::PersistentAuthCredential,
            Some(address),
        );
        assert_eq!(key, format!("persistent-auth-credential:{address}"));
        assert!(
            store.load_entries().expect("entries").contains_key(&key),
            "the file store writes the address-scoped persistent slot"
        );
    }

    #[test]
    fn a_successful_pair_ends_idle_with_the_link_closed() {
        let state = AppState::demo().expect("demo state");
        state.set_pairing(PairingStatus::Attention);
        state.set_last_sync_from_run(&run(true, &[AreaState::Done]));

        state.mark_paired_idle(huabridge_sim::transport::SIM_ADDRESS, "Watch Fit 4");

        let connection = state.connection();
        assert_eq!(connection.phase, ConnectionPhase::Disconnected);
        assert_eq!(connection.pairing, PairingStatus::Paired);
        assert_eq!(
            connection.detail,
            "Paired; the credential is stored and the link is closed"
        );
        assert!(
            connection.last_sync.is_some(),
            "pairing does not erase the last sync"
        );
    }

    #[test]
    fn a_placeholder_cannot_replace_a_known_name_for_the_same_watch() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

        state.select_device("FF:FF:FF:00:00:01", "AA:BB:CC:xx:xx:xx");
        assert_eq!(
            state.current_device().1,
            "HUAWEI WATCH FIT 4-EXAMPLE",
            "a legacy masked address never replaces a known name"
        );

        state.select_device("FF:FF:FF:00:00:01", "Huawei watch");
        assert_eq!(state.current_device().1, "HUAWEI WATCH FIT 4-EXAMPLE");

        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4");
        assert_eq!(
            state.current_device().1,
            "HUAWEI WATCH FIT 4-EXAMPLE",
            "a registry label is a cosmetic fallback, not a fresh name"
        );

        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-RENAMED");
        assert_eq!(state.current_device().1, "HUAWEI WATCH FIT 4-RENAMED");
    }

    #[test]
    fn a_placeholder_snapshot_cannot_replace_a_known_name_for_the_same_watch() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

        let mut next = snapshot(ConnectionPhase::Connecting, "2026-11-23T10:05:00+01:00");
        next.device_id = Some("FF:FF:FF:00:00:01".to_owned());
        next.device_name = "FF:FF:FF:xx:xx:xx".to_owned();
        state.set_connection(next);

        let connection = state.connection();
        assert_eq!(connection.device_name, "HUAWEI WATCH FIT 4-EXAMPLE");
        assert_eq!(connection.device_id.as_deref(), Some("FF:FF:FF:00:00:01"));
    }

    #[test]
    fn one_watch_name_does_not_cross_to_another_address() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

        assert_eq!(
            state.display_name_for("FF:FF:FF:00:00:02"),
            "Huawei watch",
            "a different address borrows neither the selected name nor an address"
        );

        state.select_device("FF:FF:FF:00:00:02", "AA:BB:CC:xx:xx:xx");
        assert_eq!(state.current_device().1, "Huawei watch");
        assert_ne!(state.current_device().1, "HUAWEI WATCH FIT 4-EXAMPLE");
    }

    #[test]
    fn the_stored_name_of_the_same_address_is_the_last_known_name() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");
        let mut record = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:02");
        record.name = Some("Saved Fit 4".to_owned());
        state
            .with_database(|database| Ok(database.upsert_device(&record)?))
            .expect("device record");

        assert_eq!(state.display_name_for("FF:FF:FF:00:00:02"), "Saved Fit 4");
        state.select_device("FF:FF:FF:00:00:02", "AA:BB:CC:xx:xx:xx");
        assert_eq!(state.current_device().1, "Saved Fit 4");
    }

    #[test]
    fn a_stored_last_known_name_upgrades_a_registry_label() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4");
        assert_eq!(state.current_device().1, "HUAWEI WATCH FIT 4");

        let mut record = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:01");
        record.name = Some("Saved Fit 4".to_owned());
        state
            .with_database(|database| Ok(database.upsert_device(&record)?))
            .expect("device record");

        // The next run resolves the masked legacy value and the stored name; the real name wins
        // over the cosmetic registry label already on screen.
        state.select_device("FF:FF:FF:00:00:01", "AA:BB:CC:xx:xx:xx");
        assert_eq!(state.current_device().1, "Saved Fit 4");
    }

    #[test]
    fn a_listed_name_resolves_the_first_pair_for_that_exact_address() {
        let state = AppState::demo().expect("demo state");
        state.remember_discovered_name("ff:ff:ff:00:00:01", "HUAWEI WATCH FIT 3-EXAMPLE");

        // The demo watch stays selected; the listed watch has no store record and no selection.
        assert_eq!(
            state.display_name_for("FF:FF:FF:00:00:01"),
            "HUAWEI WATCH FIT 3-EXAMPLE"
        );
        assert_eq!(
            state.profile_name_for("FF:FF:FF:00:00:01"),
            "HUAWEI WATCH FIT 3-EXAMPLE"
        );
        let profile = state.profile_for(
            "FF:FF:FF:00:00:01",
            &state.profile_name_for("FF:FF:FF:00:00:01"),
        );
        assert_eq!(
            profile.id, "huawei-watch-fit-3",
            "the advertised model keeps its own registry profile instead of the Fit 4 default"
        );

        // An address is never remembered as a discovered name.
        state.remember_discovered_name("FF:FF:FF:00:00:02", "AA:BB:CC:xx:xx:xx");
        assert_eq!(state.display_name_for("FF:FF:FF:00:00:02"), "Huawei watch");
        assert_eq!(state.profile_name_for("FF:FF:FF:00:00:02"), "");
    }

    #[test]
    fn a_display_exact_name_resolves_its_own_registry_row() {
        let state = AppState::demo().expect("demo state");

        // A genuine Bluetooth name may be textually identical to a registry label. It stays in the
        // display/identity, and the shared model table now maps it to that row instead of letting
        // the old blanket Fit 4 fallback claim it.
        state.remember_discovered_name("FF:FF:FF:00:00:03", "Huawei Watch Fit 3");
        assert_eq!(
            state.display_name_for("FF:FF:FF:00:00:03"),
            "Huawei Watch Fit 3"
        );
        let exact_name = state.profile_name_for("FF:FF:FF:00:00:03");
        assert_eq!(exact_name, "Huawei Watch Fit 3");
        assert_eq!(
            state.profile_for("FF:FF:FF:00:00:03", &exact_name).id,
            "huawei-watch-fit-3",
            "an exact display label resolves through the same table as the model label"
        );

        // A real advertised name with the registry's own suffix is still interpreted by that lookup.
        state.remember_discovered_name("FF:FF:FF:00:00:04", "HUAWEI WATCH FIT 3-EXAMPLE");
        assert_eq!(
            state.display_name_for("FF:FF:FF:00:00:04"),
            "HUAWEI WATCH FIT 3-EXAMPLE"
        );
        assert_eq!(
            state
                .profile_for(
                    "FF:FF:FF:00:00:04",
                    &state.profile_name_for("FF:FF:FF:00:00:04"),
                )
                .id,
            "huawei-watch-fit-3"
        );
    }

    #[test]
    fn a_stored_model_resolves_through_the_display_label_table() {
        let state = AppState::demo().expect("demo state");
        let mut record = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:01");
        record.model = Some("Huawei Watch Fit 3".to_owned());
        state
            .with_database(|database| Ok(database.upsert_device(&record)?))
            .expect("device record");

        assert_eq!(
            state.profile_for("FF:FF:FF:00:00:01", "").id,
            "huawei-watch-fit-3",
            "a stored display label resolves to its own row, not the Fit 4"
        );

        // A stored genuine advertised name is still read with the original registry rules.
        let mut named = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:02");
        named.name = Some("HUAWEI WATCH FIT 3-EXAMPLE".to_owned());
        state
            .with_database(|database| Ok(database.upsert_device(&named)?))
            .expect("named record");
        let profile_name = state.profile_name_for("FF:FF:FF:00:00:02");
        assert_eq!(profile_name, "HUAWEI WATCH FIT 3-EXAMPLE");
        assert_eq!(
            state.profile_for("FF:FF:FF:00:00:02", &profile_name).id,
            "huawei-watch-fit-3"
        );
    }

    /// Stores one model string for a fake address.
    fn store_model(state: &AppState, address: &str, model: &str) {
        let mut record = huabridge_store::records::DeviceRecord::new(address);
        record.model = Some(model.to_owned());
        state
            .with_database(|database| Ok(database.upsert_device(&record)?))
            .expect("device record");
    }

    #[test]
    fn every_positive_fit4_identity_resolves_the_verified_profile() {
        let state = AppState::demo().expect("demo state");
        // The stored hardware product model (device document tag `0a`).
        store_model(&state, "FF:FF:FF:00:00:10", "SYA-B19");
        // The profile's display name (what a pair records).
        store_model(&state, "FF:FF:FF:00:00:11", "HUAWEI WATCH FIT 4");
        // The registry id itself.
        store_model(&state, "FF:FF:FF:00:00:12", "watch-fit-4");
        // A real advertised name with a serial suffix.
        state.remember_discovered_name("FF:FF:FF:00:00:13", "HUAWEI WATCH FIT 4-A1B2");

        for address in [
            "FF:FF:FF:00:00:10",
            "FF:FF:FF:00:00:11",
            "FF:FF:FF:00:00:12",
        ] {
            let profile = state.profile_for(address, "");
            assert_eq!(profile.id, "watch-fit-4", "{address}");
            assert!(profile.verified(), "{address}");
        }
        let advertised = state.profile_name_for("FF:FF:FF:00:00:13");
        let profile = state.profile_for("FF:FF:FF:00:00:13", &advertised);
        assert_eq!(profile.id, "watch-fit-4");
        assert!(profile.verified());
    }

    #[test]
    fn a_known_non_fit4_model_keeps_its_own_unverified_row() {
        let state = AppState::demo().expect("demo state");
        store_model(&state, "FF:FF:FF:00:00:20", "Honor MagicWatch 2");

        let profile = state.profile_for("FF:FF:FF:00:00:20", "");
        assert_eq!(profile.id, "honor-magic-watch-2");
        assert_eq!(profile.display_name, "Honor MagicWatch 2");
        assert!(!profile.verified());
        assert_eq!(profile.quirks, huabridge_devices::Quirks::NONE);

        // The advertised name still wins over a stale stored label.
        state.remember_discovered_name("FF:FF:FF:00:00:20", "HONOR MagicWatch 2-C0FF");
        let advertised = state.profile_name_for("FF:FF:FF:00:00:20");
        assert_eq!(
            state.profile_for("FF:FF:FF:00:00:20", &advertised).id,
            "honor-magic-watch-2"
        );
    }

    #[test]
    fn an_unknown_watch_gets_a_truthful_unverified_profile() {
        let state = AppState::demo().expect("demo state");
        store_model(&state, "FF:FF:FF:00:00:30", "SIM-XYZZY-9");

        let profile = state.profile_for("FF:FF:FF:00:00:30", "SIM Mystery Watch-1234");
        assert_eq!(profile.id, "unverified");
        assert_eq!(profile.display_name, "SIM Mystery Watch-1234");
        assert!(!profile.verified());
        assert_eq!(profile.quirks, huabridge_devices::Quirks::NONE);

        // With no advertised name the stored model is the best honest name.
        let stored_only = state.profile_for("FF:FF:FF:00:00:30", "");
        assert_eq!(stored_only.id, "unverified");
        assert_eq!(stored_only.display_name, "SIM-XYZZY-9");

        // No metadata at all stays neutral instead of becoming a Fit 4.
        let bare = state.profile_for("FF:FF:FF:00:00:31", "");
        assert_eq!(bare.id, "unverified");
        assert_eq!(bare.display_name, "Huawei watch");
        assert!(!bare.verified());
    }

    #[test]
    fn an_unverified_model_refuses_watch_writes_even_when_confirmed() {
        // A live state: demo mode is the simulator's verified Fit 4 by construction.
        let directory = tempfile::tempdir().expect("temp dir");
        let state = AppState::for_test(directory.path());
        store_model(&state, "FF:FF:FF:00:00:40", "SIM-XYZZY-9");
        state.select_device("FF:FF:FF:00:00:40", "SIM Mystery Watch-1234");
        for confirmed in [false, true] {
            assert!(matches!(
                state.require_write_support(confirmed),
                Err(CommandError::UnverifiedModel)
            ));
        }

        store_model(&state, "FF:FF:FF:00:00:41", "SYA-B19");
        state.select_device("FF:FF:FF:00:00:41", "HUAWEI WATCH FIT 4-A1B2");
        assert!(state.require_write_support(false).is_ok());
    }

    #[test]
    fn an_experimental_model_writes_only_after_the_warning_confirmation() {
        let directory = tempfile::tempdir().expect("temp dir");
        let state = AppState::for_test(directory.path());
        state.select_device("FF:FF:FF:00:00:42", "HUAWEI WATCH FIT 3-EXAMPLE");

        let profile = state.profile_for("FF:FF:FF:00:00:42", "HUAWEI WATCH FIT 3-EXAMPLE");
        assert_eq!(profile.id, "huawei-watch-fit-3");
        assert_eq!(profile.support, Support::Experimental);

        match state.require_write_support(false) {
            Err(CommandError::ExperimentalModelConfirmationRequired(model)) => {
                assert_eq!(model, "Huawei Watch Fit 3");
            }
            other => panic!("expected the experimental confirmation gate, got {other:?}"),
        }
        assert!(state.require_write_support(true).is_ok());
    }

    #[test]
    fn the_demo_watch_stays_a_verified_fit4() {
        let state = AppState::demo().expect("demo state");
        assert!(state.require_write_support(false).is_ok());
    }

    #[test]
    fn a_magicwatch2_demo_watch_is_unverified_and_refuses_writes() {
        let state = AppState::demo().expect("demo state");
        state
            .set_demo(true, SimModel::MagicWatch2)
            .expect("switch demo model");

        assert_eq!(state.demo_status().model, "magicwatch2");
        assert_eq!(state.demo_model(), "MagicWatch 2 SIM");
        let model = state
            .connection()
            .model
            .expect("the connection snapshot names the model");
        assert_eq!(model.id, "honor-magic-watch-2");
        assert!(!model.verified);
        assert_eq!(model.support, Some(DeviceSupport::Unverified));
        assert!(!model.transactions_encrypted);
        assert!(state.require_write_support(false).is_err());
    }

    #[test]
    fn a_stale_snapshot_for_another_watch_is_ignored() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");
        state.set_pairing(PairingStatus::Attention);
        state.set_last_sync_from_run(&run(true, &[AreaState::Done]));
        state.set_battery(Some(88), false);

        let mut stale = snapshot(ConnectionPhase::Connected, "2026-11-23T10:05:00+01:00");
        stale.device_id = Some("FF:FF:FF:00:00:02".to_owned());
        stale.device_name = "Another watch".to_owned();
        stale.battery_percent = Some(5);
        stale.pairing = PairingStatus::Unpaired;
        state.set_connection(stale);

        let (address, name) = state.current_device();
        assert_eq!(address, "FF:FF:FF:00:00:01");
        assert_eq!(name, "HUAWEI WATCH FIT 4-EXAMPLE");
        let connection = state.connection();
        assert_eq!(
            connection.device_id.as_deref(),
            Some("FF:FF:FF:00:00:01"),
            "the selected watch does not follow a stale snapshot"
        );
        assert_eq!(connection.device_name, "HUAWEI WATCH FIT 4-EXAMPLE");
        assert_eq!(connection.pairing, PairingStatus::Attention);
        assert_eq!(connection.battery_percent, Some(88));
        assert!(connection.last_sync.is_some());
    }

    #[test]
    fn a_snapshot_without_a_watch_does_not_clear_the_selection() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

        let mut detached = snapshot(ConnectionPhase::Disconnected, "2026-11-23T10:05:00+01:00");
        detached.device_id = None;
        detached.device_name = "No watch".to_owned();
        state.set_connection(detached);

        let (address, name) = state.current_device();
        assert_eq!(address, "FF:FF:FF:00:00:01");
        assert_eq!(name, "HUAWEI WATCH FIT 4-EXAMPLE");
        assert_eq!(state.connection().device_name, "HUAWEI WATCH FIT 4-EXAMPLE");
    }

    #[test]
    fn switching_modes_starts_a_new_selection_not_the_old_name() {
        let state = AppState::demo().expect("demo state");
        state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

        state
            .set_demo(true, SimModel::WatchFit4)
            .expect("stay in demo");
        let (address, name) = state.current_device();
        assert_eq!(address, huabridge_sim::transport::SIM_ADDRESS);
        assert_eq!(name, demo_device_name(SimModel::WatchFit4));
        assert_ne!(name, "HUAWEI WATCH FIT 4-EXAMPLE");
    }
}
