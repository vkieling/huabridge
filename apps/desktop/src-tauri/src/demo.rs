//! Demo mode: the simulator, a throwaway store and a synthetic credential.
//!
//! Demo mode exists so every screen can be used and screenshotted without a watch. It is the
//! healthy `default` scenario of `huawei-sim` — a bound Fit 4 that reconnects with a stored
//! authToken — with a credential file and a SQLite database in a per-process temporary directory.
//! Nothing in this module touches `~/.config/huawei-fit`, the user's real store or Bluetooth.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};

use huawei_proto::auth::path::{AuthPath, AuthenticationMode};
use huawei_proto::crypto::primitives::AuthToken;
use huawei_session::account::Account;
use huawei_session::credentials::{CredentialLifecycle, CredentialStore, PromotionEvidence};
use huawei_sim::engine::DEFAULT_STORED_TOKEN;
use huawei_sim::transport::SIM_ADDRESS;
use huawei_store::credential_file::FileCredentialStore;
use huawei_store::schema::Database;

use crate::error::{CommandError, CommandResult};

/// Account id the synthetic credential is scoped to. Obviously fake (privacy rules).
pub const DEMO_ACCOUNT: &str = "12345678901234567890";
/// Name the demo list and shell show, so the UI is labelled as a simulator.
pub const DEMO_DEVICE_NAME: &str = "SIM Fit 4 (demo)";
/// Model string the demo list shows.
pub const DEMO_MODEL: &str = "Watch Fit 4 SIM";
/// Firmware string the demo list shows; the simulator reports the same value.
pub const DEMO_FIRMWARE: &str = "SIM-1.0.0.1";

/// Counter that keeps two workspaces created in the same nanosecond apart.
static WORKSPACE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// One demo workspace: a temporary directory with a database and a credential file.
#[derive(Debug)]
pub struct DemoWorkspace {
    directory: PathBuf,
    database: PathBuf,
    credentials: FileCredentialStore,
    now: DateTime<Utc>,
}

impl DemoWorkspace {
    /// Creates the workspace, its credential file and the verified synthetic credential.
    ///
    /// # Errors
    ///
    /// [`CommandError::Demo`] when the directory, credential file or credential record cannot be
    /// created.
    pub fn open() -> CommandResult<Self> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let sequence = WORKSPACE_COUNTER.fetch_add(1, Ordering::Relaxed);
        let directory = std::env::temp_dir().join(format!(
            "huawei-desktop-demo-{}-{stamp}-{sequence}",
            std::process::id()
        ));
        fs::create_dir_all(&directory).map_err(|error| CommandError::Demo(error.to_string()))?;
        set_mode(&directory, 0o700);

        let database = directory.join("store.sqlite3");
        let credentials = FileCredentialStore::new(directory.join("credentials.json"));
        seed_credential(&credentials)?;

        Ok(Self {
            directory,
            database,
            credentials,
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
fn seed_credential(store: &FileCredentialStore) -> CommandResult<()> {
    let mode = AuthenticationMode {
        path: AuthPath::HiChain,
        support_type: 4,
        authentication_mode: 4,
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
