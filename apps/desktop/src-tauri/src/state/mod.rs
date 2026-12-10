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
pub const DEMO_ENV: &str = huabridge_config::env::HUABRIDGE_DESKTOP_DEMO;
/// Optional environment variable that selects the simulator model at startup.
///
/// The app setting (`set_demo_mode`'s `model`) is the normal way; this is for screenshots and
/// tests that start straight in demo mode.
pub const DEMO_MODEL_ENV: &str = huabridge_config::env::HUABRIDGE_DESKTOP_DEMO_MODEL;
/// How many trace lines the diagnostics screen can catch up on.
pub const TRACE_LIMIT: usize = 2_000;
/// Pause between live area connections for a writable row without a slower observation (the
/// HarmonyOS Fit family); the simulator needs none.
pub const LIVE_AREA_PAUSE: Duration = Duration::from_millis(500);

/// Pause between live area connections for `profile`.
///
/// The short [`LIVE_AREA_PAUSE`] is earned, not assumed: only a verified or experimental
/// row without [`huabridge_devices::Quirks::long_pause_between_area_connections`] gets it (the
/// experimental Fit rows inherit the Fit 4's observed behaviour). Every other row
/// keeps the session's [`huabridge_session::fetch::DEFAULT_PAUSE_BETWEEN_AREAS`] — the Honor
/// MagicWatch 2 refused every new link 0.5 s after the previous one closed and accepted each one
/// after 1.5 s (`docs/devices/honor-magicwatch-2.md`), and an unverified row has no measurement
/// that would justify retrying sooner.
#[must_use]
pub fn live_area_pause(profile: &huabridge_devices::DeviceProfile) -> Duration {
    if profile.support.can_write() && !profile.quirks.long_pause_between_area_connections {
        LIVE_AREA_PAUSE
    } else {
        huabridge_session::fetch::DEFAULT_PAUSE_BETWEEN_AREAS
    }
}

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
    /// One event-alarm update.
    AlarmManage,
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
        Some(WatchOperationKind::AlarmManage) => Err(CommandError::AlarmAlreadyRunning),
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
        let demo = demo_from_env(huabridge_config::env::string(DEMO_ENV).as_deref());
        if demo {
            let model = huabridge_config::env::string(DEMO_MODEL_ENV)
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
    pub(super) fn live() -> Self {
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
}
mod connection;
mod database;
mod identity;
mod operations;
mod pairing;
mod session;
mod startup;
mod telemetry;

#[cfg(test)]
mod tests;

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
        battery_percent: Some(76),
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
        PairingStatus::Nearby => "No Bluetooth link; the search found this watch nearby",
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
