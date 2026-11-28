//! Demo mode: the simulator, a throwaway store and a synthetic credential.
//!
//! Demo mode exists so every screen can be used and screenshotted without a watch. It is the
//! healthy `default` scenario of `huabridge-sim` for the selected model — a bound watch that
//! reconnects with a stored authToken — with a credential file and a SQLite database in a
//! per-process temporary directory.
//! Nothing in this module touches `~/.config/huabridge`, the user's real store or Bluetooth.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_session::account::Account;
use huabridge_session::credentials::{CredentialLifecycle, CredentialStore, PromotionEvidence};
use huabridge_sim::SimModel;
use huabridge_sim::engine::DEFAULT_STORED_TOKEN;
use huabridge_sim::transport::SIM_ADDRESS;
use huabridge_store::credential_file::FileCredentialStore;
use huabridge_store::schema::Database;

use crate::error::{CommandError, CommandResult};

/// Account id the synthetic credential is scoped to. Obviously fake (privacy rules).
pub const DEMO_ACCOUNT: &str = "12345678901234567890";
/// Name the demo list and shell show for `model`, so the UI is labelled as a simulator.
#[must_use]
pub fn demo_device_name(model: SimModel) -> &'static str {
    match model {
        SimModel::WatchFit4 => "SIM Fit 4 (demo)",
        SimModel::WatchFit3 => "SIM Fit 3 (demo)",
        SimModel::WatchFit4Pro => "SIM Fit 4 Pro (demo)",
        SimModel::WatchFit5 => "SIM Fit 5 (demo)",
        SimModel::WatchFit5Pro => "SIM Fit 5 Pro (demo)",
        SimModel::MagicWatch2 => "SIM MagicWatch 2 (demo)",
    }
}

/// Model string the demo list shows for `model`.
#[must_use]
pub fn demo_model(model: SimModel) -> &'static str {
    model.product_model()
}

/// Firmware string the demo list shows for `model`; the simulator reports the same value.
#[must_use]
pub fn demo_firmware(model: SimModel) -> &'static str {
    match model {
        SimModel::WatchFit4 => "SIM-1.0.0.1",
        SimModel::WatchFit3 => "SIM-1.0.0.3",
        SimModel::WatchFit4Pro => "SIM-1.0.0.4",
        SimModel::WatchFit5 => "SIM-1.0.0.5",
        SimModel::WatchFit5Pro => "SIM-1.0.0.6",
        SimModel::MagicWatch2 => "SIM-9.0.0.2",
    }
}

/// The protocol profile the demo session uses for `model`.
///
/// The Fit 4 keeps its verified profile. Every other simulator model resolves through the same
/// registry lookup a live watch uses, so the demo shows each Fit family variant's own
/// experimental row (inherited `Quirks::WATCH_FIT_4`) and the MagicWatch 2's `Quirks::NONE`,
/// plaintext-transaction row. The writes gate therefore applies exactly as it does live.
#[must_use]
pub fn demo_profile(model: SimModel) -> DeviceProfile {
    match model {
        SimModel::WatchFit4 => DeviceProfile::watch_fit_4(),
        _ => huabridge_devices::Registry::global()
            .lookup(model.device_name())
            .cloned()
            .unwrap_or_else(|| DeviceProfile::unverified(model.device_name())),
    }
}

/// Counter that keeps two workspaces created in the same nanosecond apart.
static WORKSPACE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One demo workspace: a temporary directory with a database and a credential file.
#[derive(Debug)]
pub struct DemoWorkspace {
    directory: PathBuf,
    database: PathBuf,
    credentials: FileCredentialStore,
    model: SimModel,
    now: DateTime<Utc>,
}

impl DemoWorkspace {
    /// Creates the workspace, its credential file and the verified synthetic credential.
    ///
    /// # Errors
    ///
    /// [`CommandError::Demo`] when the directory, credential file or credential record cannot be
    /// created.
    pub fn open(model: SimModel) -> CommandResult<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let sequence = WORKSPACE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "huabridge-desktop-demo-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&directory).map_err(|error| CommandError::Demo(error.to_string()))?;
        set_mode(&directory, 0o700);

        let database = directory.join("store.sqlite3");
        let credentials = FileCredentialStore::new(directory.join("credentials.json"));
        seed_credential(&credentials, model)?;

        Ok(Self {
            directory,
            database,
            credentials,
            model,
            now: Utc::now(),
        })
    }

    /// Directory holding the database and credential file.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Credential store behind the session trait.
    #[must_use]
    pub fn credential_store(&self) -> Arc<dyn CredentialStore> {
        Arc::new(self.credentials.clone())
    }

    /// Simulator model this workspace seeds and serves.
    #[must_use]
    pub const fn model(&self) -> SimModel {
        self.model
    }

    /// Simulated wall clock the dataset is dated against.
    #[must_use]
    pub fn now(&self) -> DateTime<Utc> {
        self.now
    }

    /// Opens the throwaway database.
    ///
    /// # Errors
    ///
    /// [`CommandError::Store`] when SQLite cannot open or migrate it.
    pub fn open_database(&self) -> CommandResult<Database> {
        Ok(Database::open(&self.database)?)
    }

    /// The synthetic account every demo credential belongs to.
    ///
    /// # Errors
    ///
    /// Never in practice; the constant is a valid account id.
    pub fn account(&self) -> CommandResult<Account> {
        Account::new(DEMO_ACCOUNT).map_err(|error| CommandError::Account(error.to_string()))
    }
}

impl Drop for DemoWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

/// Writes the verified credential the `default` scenario expects.
fn seed_credential(store: &FileCredentialStore, model: SimModel) -> CommandResult<()> {
    // The Fit 4 and the experimental Fit family negotiate support type 4/auth mode 4; the
    // MagicWatch 2 plays the older support-type-1 classic path (`docs/sim.md`). Both are classic
    // HiChain, so both credentials promote through the same lifecycle.
    let mode = match model {
        SimModel::MagicWatch2 => AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 1,
            authentication_mode: 2,
        },
        _ => AuthenticationMode {
            path: AuthPath::HiChain,
            support_type: 4,
            authentication_mode: 4,
        },
    };
    let lifecycle = CredentialLifecycle::new(store);
    lifecycle
        .begin_registration(
            &AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()),
            DEMO_ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&mode),
        )
        .map_err(|error| CommandError::Demo(error.to_string()))?;
    lifecycle
        .promote_pending(
            DEMO_ACCOUNT,
            Some(SIM_ADDRESS),
            PromotionEvidence::ClassicHiChainBindProofsVerified,
        )
        .map_err(|error| CommandError::Demo(error.to_string()))?;
    Ok(())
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
