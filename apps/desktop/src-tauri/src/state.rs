//! Process state behind the Tauri commands.
//!
//! One watch is read at a time. The state owns the current mode (demo or live), the open store,
//! the link snapshot the shell polls, the redacted trace ring buffer and the cancel channel of the
//! running sync. The store sits behind a `Mutex<Database>`; every command takes it for the duration
//! of one query and never holds it across an await.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use chrono::Utc;
use huawei_devices::DeviceProfile;
use huawei_session::account::{Account, resolve};
use huawei_session::credentials::CredentialStore;
use huawei_store::credential_file::FileCredentialStore;
use huawei_store::schema::Database;
use tokio::sync::oneshot;

use crate::cache::AreaCache;
use crate::demo::{DEMO_DEVICE_NAME, DEMO_MODEL, DemoWorkspace};
use crate::dto::{
    ConnectionPhase, ConnectionSnapshot, DemoStatus, SyncRun, TraceDirection, TraceEvent,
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
    trace: VecDeque<TraceEvent>,
    trace_seq: u64,
    cancel: Option<oneshot::Sender<()>>,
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
                    trace: VecDeque::new(),
                    trace_seq: 0,
                    cancel: None,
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
                    detail: "No Bluetooth link".to_owned(),
                    battery_percent: None,
                    charging: false,
                },
                trace: VecDeque::new(),
                trace_seq: 0,
                cancel: None,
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
                trace: VecDeque::new(),
                trace_seq: 0,
                cancel: None,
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
                detail: "No Bluetooth link".to_owned(),
                battery_percent: None,
                charging: false,
            };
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

    /// The watch the dashboard commands read.
    #[must_use]
    pub fn current_device(&self) -> (String, String) {
        let inner = self.lock();
        (inner.device_address.clone(), inner.device_name.clone())
    }

    /// Chooses the watch the dashboard reads.
    pub fn select_device(&self, address: &str, name: &str) {
        let mut inner = self.lock();
        inner.device_address = address.to_owned();
        inner.device_name = name.to_owned();
    }

    /// The current link snapshot.
    #[must_use]
    pub fn connection(&self) -> ConnectionSnapshot {
        self.lock().connection.clone()
    }

    /// Replaces the link snapshot.
    pub fn set_connection(&self, mut snapshot: ConnectionSnapshot) {
        let mut inner = self.lock();
        if snapshot.battery_percent.is_none() {
            snapshot.battery_percent = inner.battery;
        }
        if !snapshot.charging {
            snapshot.charging = inner.charging;
        }
        inner.device_name = snapshot.device_name.clone();
        inner.device_address = snapshot.device_id.clone().unwrap_or_default();
        inner.connection = snapshot;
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
        if inner.cancel.is_some() {
            return Err(CommandError::SyncAlreadyRunning);
        }
        let (sender, receiver) = oneshot::channel();
        inner.cancel = Some(sender);
        Ok(receiver)
    }

    /// Stops the running sync.
    ///
    /// # Errors
    ///
    /// [`CommandError::SyncCancelled`] when no run is active; the UI treats it as already stopped.
    pub fn cancel_sync(&self) -> CommandResult<()> {
        let sender = self.lock().cancel.take();
        match sender {
            Some(sender) => {
                let _ = sender.send(());
                Ok(())
            }
            None => Ok(()),
        }
    }

    /// Releases the cancel slot after a run.
    pub fn finish_sync(&self) {
        let mut inner = self.lock();
        inner.cancel = None;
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
    }
}

#[cfg(test)]
mod tests {
    use super::demo_from_env;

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
}
