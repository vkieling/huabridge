//! Process state behind the Tauri commands.
//!
//! One watch is read at a time. The state owns the current mode (demo or live), the open store,
//! the link snapshot the shell polls, the redacted trace ring buffer and the ownership marker of
//! the running sync. The store sits behind a `Mutex<Database>`; every command takes it for the
//! duration of one query and never holds it across an await.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::Utc;
use huawei_devices::DeviceProfile;
use huawei_session::account::{Account, resolve};
use huawei_session::credentials::{CredentialSlot, CredentialStore};
use huawei_store::credential_file::FileCredentialStore;
use huawei_store::schema::Database;
use tokio::sync::oneshot;

use crate::cache::AreaCache;
use crate::demo::{DEMO_DEVICE_NAME, DEMO_MODEL, DemoWorkspace};
use crate::dto::{
    AreaState, CANCELLED_SYNC_NOTE, ConnectionPhase, ConnectionSnapshot, DemoStatus,
    LastSyncOutcome, LastSyncStatus, PairingStatus, SyncRun, TraceDirection, TraceEvent,
};
use crate::error::{CommandError, CommandResult};
use crate::opener::{Mode, SessionSetup};
use crate::queries;
use crate::time;

/// Environment variable that turns the simulator on. The app is live by default; only the exact
/// value `1` selects demo mode.
pub const DEMO_ENV: &str = "HUAWEI_DESKTOP_DEMO";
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

/// One run's ownership of the sync slot.
///
/// The marker outlives [`AppState::cancel_sync`]: cancelling only drops the sender, so a replacement
/// run cannot start while the old one is still tearing down. [`AppState::finish_sync`] clears it.
struct ActiveSync {
    /// Present until the user cancels. A cancelled run keeps the marker without a sender.
    cancel: Option<oneshot::Sender<()>>,
}

/// Shared app state.
pub struct AppState {
    inner: Mutex<Inner>,
}

struct Inner {
    mode: Mode,
    demo: Option<DemoWorkspace>,
    database: Option<Arc<Mutex<Database>>>,
    live_credentials: Option<Arc<FileCredentialStore>>,
    device_address: String,
    device_name: String,
    connection: ConnectionSnapshot,
    pairing: PairingStatus,
    last_sync: Option<LastSyncStatus>,
    trace: VecDeque<TraceEvent>,
    trace_seq: u64,
    active_sync: Option<ActiveSync>,
    battery: Option<u32>,
    charging: bool,
}

impl AppState {
    /// Builds the state from the environment: live mode unless `HUAWEI_DESKTOP_DEMO=1`.
    ///
    /// # Errors
    ///
    /// [`CommandError`] when demo mode is requested and its workspace or database cannot be
    /// created. A live build never fails here: when the real store or the credential file cannot
    /// be opened, the state still starts live and the first command reports the error through its
    /// own path. Falling back to the simulator would show demo data as if it were the watch's.
    pub fn new() -> CommandResult<Self> {
        let demo = demo_from_env(std::env::var(DEMO_ENV).ok().as_deref());
        if demo {
            let workspace = DemoWorkspace::open()?;
            let database = workspace.open_database()?;
            let now = time::now_iso();
            Ok(Self {
                inner: Mutex::new(Inner {
                    mode: Mode::Demo,
                    demo: Some(workspace),
                    database: Some(Arc::new(Mutex::new(database))),
                    live_credentials: None,
                    device_address: huawei_sim::transport::SIM_ADDRESS.to_owned(),
                    device_name: DEMO_DEVICE_NAME.to_owned(),
                    connection: demo_connection(DEMO_DEVICE_NAME, &now),
                    pairing: PairingStatus::Paired,
                    last_sync: None,
                    trace: VecDeque::new(),
                    trace_seq: 0,
                    active_sync: None,
                    battery: None,
                    charging: false,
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
        Self {
            inner: Mutex::new(Inner {
                mode: Mode::Live,
                demo: None,
                database,
                live_credentials: credentials,
                device_address: String::new(),
                device_name: "No watch".to_owned(),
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
                },
                pairing: PairingStatus::Unpaired,
                last_sync: None,
                trace: VecDeque::new(),
                trace_seq: 0,
                active_sync: None,
                battery: None,
                charging: false,
            }),
        }
    }

    /// A state backed by a fresh simulator workspace, for tests and demo mode.
    ///
    /// # Errors
    ///
    /// [`CommandError`] when the workspace or its database cannot be created.
    pub fn demo() -> CommandResult<Self> {
        let workspace = DemoWorkspace::open()?;
        let database = workspace.open_database()?;
        let now = time::now_iso();
        Ok(Self {
            inner: Mutex::new(Inner {
                mode: Mode::Demo,
                demo: Some(workspace),
                database: Some(Arc::new(Mutex::new(database))),
                live_credentials: None,
                device_address: huawei_sim::transport::SIM_ADDRESS.to_owned(),
                device_name: DEMO_DEVICE_NAME.to_owned(),
                connection: demo_connection(DEMO_DEVICE_NAME, &now),
                pairing: PairingStatus::Paired,
                last_sync: None,
                trace: VecDeque::new(),
                trace_seq: 0,
                active_sync: None,
                battery: None,
                charging: false,
            }),
        })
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
        }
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
    pub fn set_demo(&self, enabled: bool) -> CommandResult<()> {
        if enabled {
            let workspace = DemoWorkspace::open()?;
            let database = Arc::new(Mutex::new(workspace.open_database()?));
            let mut inner = self.lock();
            inner.mode = Mode::Demo;
            inner.demo = Some(workspace);
            inner.database = Some(database);
            inner.live_credentials = None;
            inner.device_address = huawei_sim::transport::SIM_ADDRESS.to_owned();
            inner.device_name = DEMO_DEVICE_NAME.to_owned();
            inner.connection = demo_connection(DEMO_DEVICE_NAME, &time::now_iso());
            inner.pairing = PairingStatus::Paired;
            inner.last_sync = None;
            inner.battery = None;
            inner.charging = false;
            Ok(())
        } else {
            let database = Arc::new(Mutex::new(Database::open_default()?));
            let credentials = FileCredentialStore::from_environment()
                .map_err(|error| CommandError::Credentials(error.to_string()))?;
            let mut inner = self.lock();
            inner.mode = Mode::Live;
            inner.demo = None;
            inner.database = Some(database);
            inner.live_credentials = Some(Arc::new(credentials));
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
            };
            inner.pairing = PairingStatus::Unpaired;
            inner.last_sync = None;
            inner.battery = None;
            inner.charging = false;
            Ok(())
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

    /// Chooses the watch the dashboard reads.
    ///
    /// A different watch resets the link, battery and last-sync evidence and reloads the pairing
    /// state stored for that address. Selecting the same watch only keeps its name current, so the
    /// flow that selected it can set the next phase without losing what this Mac already knows.
    pub fn select_device(&self, address: &str, name: &str) {
        let (same_device, demo) = {
            let inner = self.lock();
            (
                inner.device_address.eq_ignore_ascii_case(address),
                inner.mode == Mode::Demo,
            )
        };
        if same_device {
            self.lock().device_name = name.to_owned();
            return;
        }
        let pairing = if demo {
            PairingStatus::Paired
        } else {
            self.pairing_for(address)
        };
        let last_sync = self.cached_last_sync(address);
        let mut inner = self.lock();
        inner.device_address = address.to_owned();
        inner.device_name = name.to_owned();
        inner.pairing = pairing;
        inner.last_sync = last_sync.clone();
        inner.battery = None;
        inner.charging = false;
        inner.connection = ConnectionSnapshot {
            phase: ConnectionPhase::Disconnected,
            device_id: Some(address.to_owned()),
            device_name: name.to_owned(),
            since: time::now_iso(),
            detail: idle_detail(pairing).to_owned(),
            battery_percent: None,
            charging: false,
            pairing,
            last_sync,
        };
    }

    /// The current link snapshot.
    #[must_use]
    pub fn connection(&self) -> ConnectionSnapshot {
        self.lock().connection.clone()
    }

    /// Replaces the link snapshot, keeping the current pairing and last-sync evidence.
    ///
    /// Callers own the phase, the detail and the device fields; the local credential state and the
    /// last finished sync are cross-cutting and stay in [`AppState`] so a closing link or a failed
    /// attempt cannot silently erase them.
    pub fn set_connection(&self, mut snapshot: ConnectionSnapshot) {
        let mut inner = self.lock();
        if snapshot.battery_percent.is_none() {
            snapshot.battery_percent = inner.battery;
        }
        if !snapshot.charging {
            snapshot.charging = inner.charging;
        }
        snapshot.pairing = inner.pairing;
        snapshot.last_sync = inner.last_sync.clone();
        inner.device_name = snapshot.device_name.clone();
        inner.device_address = snapshot.device_id.clone().unwrap_or_default();
        inner.connection = snapshot;
    }

    /// The locally saved pairing state for one watch.
    ///
    /// This reads only this app's credential file. A device that macOS lists as Bluetooth-paired
    /// is still [`PairingStatus::Unpaired`] until a Huawei bind completed.
    #[must_use]
    pub fn pairing_for(&self, address: &str) -> PairingStatus {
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

    /// The pairing state the device list may claim for one watch.
    ///
    /// The list's boolean cannot express "needs attention", so the current watch's explicit
    /// rejection wins over the still-present credential slot: reporting it as paired would directly
    /// contradict the shell. Other watches fall back to their stored slot.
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
        let mut inner = self.lock();
        inner.pairing = pairing;
        inner.connection.pairing = pairing;
    }

    /// Re-reads the saved pairing state for one watch after a bind attempt.
    pub fn refresh_pairing(&self, address: &str) -> PairingStatus {
        let pairing = self.pairing_for(address);
        let mut inner = self.lock();
        if inner.device_address.eq_ignore_ascii_case(address) {
            inner.pairing = pairing;
            inner.connection.pairing = pairing;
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

    /// Marks a successful pair: the credential is stored and the pairing link is closed.
    pub fn mark_paired_idle(&self, device_id: &str, device_name: &str) {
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
        });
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
    /// [`CommandError::SyncAlreadyRunning`] when another run owns the app.
    pub fn begin_sync(&self) -> CommandResult<oneshot::Receiver<()>> {
        let mut inner = self.lock();
        if inner.active_sync.is_some() {
            return Err(CommandError::SyncAlreadyRunning);
        }
        let (sender, receiver) = oneshot::channel();
        inner.active_sync = Some(ActiveSync {
            cancel: Some(sender),
        });
        Ok(receiver)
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
        if let Some(active) = inner.active_sync.as_mut()
            && let Some(sender) = active.cancel.take()
        {
            let _ = sender.send(());
        }
        Ok(())
    }

    /// Releases the sync ownership marker after a run.
    pub fn finish_sync(&self) {
        self.lock().active_sync = None;
    }

    /// Builds the session setup for one watch.
    ///
    /// # Errors
    ///
    /// [`CommandError::Account`] when a live build has no `HUAWEI_USER_ID`, or a store error.
    pub fn session_setup(
        &self,
        device_address: &str,
        device_name: &str,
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
        let profile = self.profile_for(device_name);
        Ok(SessionSetup::live(
            device_address,
            profile,
            account,
            account_credentials,
        ))
    }

    /// The model profile for a live watch: the stored model, else the registry, else the Fit 4.
    fn profile_for(&self, device_name: &str) -> DeviceProfile {
        if let Some(profile) = huawei_devices::Registry::global().lookup(device_name) {
            return profile.clone();
        }
        if let Ok(database) = self.database()
            && let Ok(Some(record)) = database
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .device(&self.lock().device_address)
            && let Some(model) = record.model
            && let Some(profile) = huawei_devices::Registry::global().lookup(&model)
        {
            return profile.clone();
        }
        DeviceProfile::watch_fit_4()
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
        DEMO_MODEL
    }
}

/// Resolves the Huawei account id for a live session.
///
/// # Errors
///
/// [`CommandError::Account`] with the resolver's message (never the id).
pub fn resolve_account() -> CommandResult<Account> {
    resolve()
        .map(|resolved| resolved.account)
        .map_err(|error| CommandError::Account(error.to_string()))
}

fn demo_connection(device_name: &str, since: &str) -> ConnectionSnapshot {
    ConnectionSnapshot {
        phase: ConnectionPhase::Connected,
        device_id: Some(huawei_sim::transport::SIM_ADDRESS.to_owned()),
        device_name: device_name.to_owned(),
        since: since.to_owned(),
        detail: "Demo mode · in-process simulator".to_owned(),
        battery_percent: Some(93),
        charging: false,
        pairing: PairingStatus::Paired,
        last_sync: None,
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
    let outcome = if run.note.as_deref() == Some(CANCELLED_SYNC_NOTE) {
        // A cancellation is not a failed session: the areas read before it stay stored.
        LastSyncOutcome::Cancelled
    } else if run.ok {
        LastSyncOutcome::Ok
    } else if failed == 0 {
        // The only run that answers every area and still fails is the store rejecting the write.
        LastSyncOutcome::StoreFailed
    } else if failed == total {
        LastSyncOutcome::Failed
    } else {
        LastSyncOutcome::Partial
    };
    LastSyncStatus {
        finished_at: run.finished_at.clone(),
        outcome,
        failed_areas: u32::try_from(failed).unwrap_or(u32::MAX),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{AreaProgress, SyncTrigger};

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
        }
    }

    fn snapshot(phase: ConnectionPhase, since: &str) -> ConnectionSnapshot {
        ConnectionSnapshot {
            phase,
            device_id: Some(huawei_sim::transport::SIM_ADDRESS.to_owned()),
            device_name: DEMO_DEVICE_NAME.to_owned(),
            since: since.to_owned(),
            detail: "test".to_owned(),
            battery_percent: None,
            charging: false,
            pairing: PairingStatus::Unpaired,
            last_sync: None,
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

        let failed = last_sync_status(&run(false, &[AreaState::Failed, AreaState::Failed]));
        assert_eq!(failed.outcome, LastSyncOutcome::Failed);
        assert_eq!(failed.failed_areas, 2);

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
            state.pairing_for_listing(huawei_sim::transport::SIM_ADDRESS),
            PairingStatus::Attention
        );
        assert_ne!(
            state.pairing_for_listing(huawei_sim::transport::SIM_ADDRESS),
            PairingStatus::Paired,
            "the list's boolean must stay conservative for an explicit rejection"
        );
        assert_eq!(
            state.pairing_for_listing("FF:FF:FF:00:00:01"),
            PairingStatus::Paired,
            "another demo watch is unaffected"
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

        let key = huawei_store::credential_file::entry_key(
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

        state.mark_paired_idle(huawei_sim::transport::SIM_ADDRESS, "Watch Fit 4");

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
}
