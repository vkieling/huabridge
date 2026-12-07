//! Shared helpers for the `--sim` CLI tests.
//!
//! Every test gets its own temp HOME and credential file and runs with `current_dir` inside it,
//! so the account resolver never walks up into the repository's `.env` and the credential file
//! never touches `~/.config/huabridge`. The credential is seeded through the real
//! `FileCredentialStore`, exactly as `pair` writes it.
#![allow(dead_code, reason = "shared helpers are not used by every test binary")]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use huabridge_config::env::{HUABRIDGE_CREDENTIALS_FILE, HUABRIDGE_TRACE, HUABRIDGE_USER_ID};
use huabridge_session::{CredentialSlot, CredentialStore};
use huabridge_store::credential_file::{
    AuthCredentialRecord, FileCredentialStore, StoredAuthenticationMode, account_fingerprint,
};

/// The obviously fake account id every test uses.
pub const ACCOUNT: &str = "12345678901234567890";
/// The virtual watch's address (`docs/sim.md`).
pub const ADDRESS: &str = "AA:BB:CC:DD:EE:FF";
/// The simulator's verified `authToken` (32 bytes of `0x5a`, `huabridge_sim::engine`).
pub const STORED_TOKEN: [u8; 32] = [0x5a; 32];

/// A unique temporary directory, removed on drop.
pub struct TempHome {
    path: PathBuf,
}

impl TempHome {
    /// Creates an empty temp directory.
    pub fn new(name: &str) -> Self {
        static COUNTER: AtomicU32 = AtomicU32::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "huabridge-cli-test-{}-{id}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("temp home");
        Self { path }
    }

    /// The directory itself.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `HUABRIDGE_CREDENTIALS_FILE` for this test.
    pub fn credentials_path(&self) -> PathBuf {
        self.path.join("credentials.json")
    }

    /// A sample root inside the temp home.
    pub fn samples(&self) -> PathBuf {
        self.path.join("samples")
    }

    /// Writes the verified Fit 4 credential the reconnect scenarios accept.
    pub fn seed_credential(&self) {
        seed_credential_at(&self.credentials_path());
    }

    /// Writes the verified MagicWatch 2 credential: the legacy `01/13` digest path (support type
    /// 0). Mode 0 carries the host's own 16-byte credential as the session key, so the token is
    /// 16 bytes here, not the Fit 4's 32.
    pub fn seed_magicwatch2_credential(&self) {
        let store = FileCredentialStore::new(self.credentials_path());
        let record = AuthCredentialRecord {
            version: 1,
            account_fingerprint: account_fingerprint(ACCOUNT),
            credential: vec![0x5a; 16],
            authentication_mode: Some(StoredAuthenticationMode {
                path: "legacy".to_owned(),
                support_type: 0,
                authentication_mode: 0,
            }),
        };
        store
            .write(
                CredentialSlot::PersistentAuthCredential,
                Some(ADDRESS),
                &record.encode().expect("encode credential"),
            )
            .expect("write credential");
    }

    /// Writes a verified credential the virtual watch will not accept: the watch forgot this Mac.
    pub fn seed_stale_credential(&self) {
        seed_credential_token_at(&self.credentials_path(), &[0x11; 32]);
    }
}

impl Drop for TempHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Writes a verified credential for `ADDRESS` and `ACCOUNT` into `path`.
pub fn seed_credential_at(path: &Path) {
    seed_credential_token_at(path, &STORED_TOKEN);
}

/// Writes a verified credential with an explicit token into `path`.
pub fn seed_credential_token_at(path: &Path, token: &[u8]) {
    let store = FileCredentialStore::new(path);
    let record = AuthCredentialRecord {
        version: 1,
        account_fingerprint: account_fingerprint(ACCOUNT),
        credential: token.to_vec(),
        authentication_mode: Some(StoredAuthenticationMode {
            path: "hiChain".to_owned(),
            support_type: 4,
            authentication_mode: 4,
        }),
    };
    store
        .write(
            CredentialSlot::PersistentAuthCredential,
            Some(ADDRESS),
            &record.encode().expect("encode credential"),
        )
        .expect("write credential");
}

/// A CLI command with this test's environment.
pub fn command(home: &TempHome) -> assert_cmd::Command {
    let mut command =
        assert_cmd::Command::cargo_bin("huabridge-cli").expect("the CLI binary builds");
    command
        .current_dir(home.path())
        .env("HOME", home.path())
        // `directories` resolves the home from USERPROFILE on Windows, not HOME.
        .env("USERPROFILE", home.path())
        .env(HUABRIDGE_CREDENTIALS_FILE, home.credentials_path())
        .env(HUABRIDGE_USER_ID, ACCOUNT)
        .env_remove(HUABRIDGE_TRACE);
    command
}

/// Parses a command's stdout as one JSON value.
pub fn stdout_json(output: &std::process::Output) -> serde_json::Value {
    let text = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&text).unwrap_or_else(|error| {
        panic!("stdout is not JSON ({error}):\n{text}");
    })
}

/// The single run directory below a sample root.
pub fn only_run(root: &Path) -> PathBuf {
    let mut runs: Vec<PathBuf> = std::fs::read_dir(root)
        .expect("sample root")
        .map(|entry| entry.expect("entry").path())
        .filter(|path| path.is_dir())
        .collect();
    runs.sort();
    assert_eq!(runs.len(), 1, "expected one sample run, got {runs:?}");
    runs.remove(0)
}

/// Reads one pretty JSON file.
pub fn read_json(path: &Path) -> serde_json::Value {
    let text = std::fs::read_to_string(path).expect("json file");
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// The sorted keys of a JSON object.
pub fn keys(value: &serde_json::Value) -> Vec<String> {
    value
        .as_object()
        .unwrap_or_else(|| panic!("expected an object, got {value}"))
        .keys()
        .cloned()
        .collect()
}

/// The suite names under `fixtures/sim/` that back the JSON key comparison.
pub fn sim_fixture_suite(area: &str) -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures/sim")
        .join(format!("{area}.json"));
    read_json(&path)
}
