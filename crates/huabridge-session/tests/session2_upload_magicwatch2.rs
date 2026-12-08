#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! Music upload against the virtual Honor MagicWatch 2: `0x25/04` but no `0x28`.
//!
//! The live watch advertises `0x25` with commands `02` and `04`; the `01/02` answer has no `0x28`
//! bit to consult at all (`0x28` is not one of its 43 known service ids). The reference client's
//! gate is `HuaweiState.supportsMusicUploading()` = `0x25/04`; its install path sends `28/02`
//! without a `0x28` capability check (`HuaweiSupportProvider.onInstallApp`). This host keeps that
//! decision, so the upload must start anyway. The profile has `transactions_encrypted: false`, so
//! every frame — including the raw `28/06` chunks — must go out without the envelope.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::Intent;
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::connect_with;
use huabridge_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, SessionIntent,
};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::music_upload::{
    MusicUploadMetadata, MusicUploadOutcome, UploadOptions, UploadProgress, UploadSessions,
    read_upload_capabilities, upload_music, upload_problem,
};
use huabridge_sim::SimModel;
use huabridge_sim::engine::{MusicStoredName, SimConfig};
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};

const ACCOUNT: &str = "12345678901234567890";

/// The 16-byte credential the legacy `01/13` reconnect carries.
const LEGACY_TOKEN: [u8; 16] = [0x5a; 16];

type RecordKey = (String, Option<String>);

/// In-memory credential store; the session must not depend on `huabridge-store`.
#[derive(Default)]
struct MemoryStore(Mutex<HashMap<RecordKey, Vec<u8>>>);

impl CredentialStore for MemoryStore {
    fn read(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<Option<Vec<u8>>, CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        let guard = self
            .0
            .lock()
            .map_err(|_| CredentialError::Storage("poisoned".into()))?;
        Ok(guard.get(&key).cloned())
    }

    fn write(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
        value: &[u8],
    ) -> Result<(), CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        let mut guard = self
            .0
            .lock()
            .map_err(|_| CredentialError::Storage("poisoned".into()))?;
        guard.insert(key, value.to_vec());
        Ok(())
    }

    fn delete(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<(), CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        let mut guard = self
            .0
            .lock()
            .map_err(|_| CredentialError::Storage("poisoned".into()))?;
        guard.remove(&key);
        Ok(())
    }
}

/// The registry profile the MagicWatch 2 session must use.
fn magicwatch2_profile() -> DeviceProfile {
    huabridge_devices::Registry::global()
        .lookup(SimModel::MagicWatch2.device_name())
        .expect("the virtual MagicWatch 2 name matches its registry row")
        .clone()
}

/// The legacy digest mode the observed link reply selects (no support type, no `01/33`).
fn magicwatch2_mode() -> AuthenticationMode {
    AuthenticationMode {
        path: AuthPath::Legacy,
        support_type: 0,
        authentication_mode: 0,
    }
}

fn store_with_verified() -> MemoryStore {
    let store = MemoryStore::default();
    let lifecycle = CredentialLifecycle::new(&store);
    lifecycle
        .begin_registration(
            &AuthToken::new(LEGACY_TOKEN.to_vec()),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&magicwatch2_mode()),
        )
        .expect("register pending");
    lifecycle
        .promote_pending(
            ACCOUNT,
            Some(SIM_ADDRESS),
            PromotionEvidence::LegacyAuthenticationVerified,
        )
        .expect("promote");
    store
}

fn account() -> Account {
    Account::new(ACCOUNT).expect("valid account id")
}

struct FixedClock(DateTime<Utc>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

fn clock() -> &'static FixedClock {
    static CLOCK: std::sync::OnceLock<FixedClock> = std::sync::OnceLock::new();
    CLOCK.get_or_init(|| {
        FixedClock(DateTime::from_timestamp(1_700_000_000, 0).expect("fixed clock"))
    })
}

/// A deterministic fake track large enough for several chunk requests.
fn track() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(20_000);
    bytes.extend_from_slice(b"ID3\x04\x00\x00\x00\x00\x00\x00");
    for index in 0..20_000_u32 {
        bytes.push((index % 251) as u8);
    }
    bytes
}

fn metadata() -> MusicUploadMetadata {
    MusicUploadMetadata {
        file_name: "glass_harbour.mp3".to_owned(),
        title: "Glass Harbour".to_owned(),
        artist: "Neon Ferry".to_owned(),
    }
}

/// One video watch per connection, all playing the same MagicWatch 2 scenario.
struct SimSessions {
    config: SimConfig,
    profile: DeviceProfile,
    store: MemoryStore,
    account: Account,
    watches: Vec<SimWatchHandle>,
    session: Option<AuthenticatedSession>,
}

impl SimSessions {
    fn new(config: SimConfig) -> Self {
        Self {
            config,
            profile: magicwatch2_profile(),
            store: store_with_verified(),
            account: account(),
            watches: Vec::new(),
            session: None,
        }
    }

    fn last_watch(&self) -> &SimWatchHandle {
        self.watches.last().expect("at least one connection")
    }
}

impl UploadSessions for SimSessions {
    fn session(&mut self) -> &mut AuthenticatedSession {
        self.session.as_mut().expect("an open upload session")
    }

    async fn connect(&mut self) -> Result<(), ConnectError> {
        let (transport, watch) =
            SimTransport::start(self.config.clone()).map_err(ConnectError::Transport)?;
        let session = connect_with(
            transport,
            &self.profile,
            &self.store,
            &self.account,
            ConnectOptions::new(SessionIntent::UploadMusic, clock())
                .with_device_address(SIM_ADDRESS),
        )
        .await?;
        self.watches.push(watch);
        self.session = Some(session);
        Ok(())
    }
}

/// Waits until the virtual watch has recorded the finished upload.
async fn stored_music(
    watch: &SimWatchHandle,
) -> Option<huabridge_sim::areas::other::UploadedMusic> {
    for _ in 0..100 {
        if let Some(upload) = watch.uploaded_music() {
            return Some(upload);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    watch.uploaded_music()
}

fn config() -> SimConfig {
    SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_model(SimModel::MagicWatch2)
        .with_intent(Intent::UploadMusic)
        // The live upload stores the announced name on this model is not observed; use the
        // announced name so the metadata exchange is part of the plaintext coverage.
        .with_music_stored_name(MusicStoredName::Announced)
}

/// The watch advertises `0x25/04` but not the file-upload service, and the upload still runs.
///
/// This is the decision the reference client makes: the music-management gate is `0x25/04`, and
/// `HuaweiSupportProvider.onInstallApp` sends `28/02` without asking whether `0x28` is advertised.
/// A regression that refuses on the missing `0x28`, or that seals the plaintext transactions,
/// fails here.
#[tokio::test]
async fn magicwatch2_uploads_over_plaintext_without_advertising_0x28() {
    let file = track();
    let metadata = metadata();
    let mut sessions = SimSessions::new(config());
    sessions.connect().await.expect("first connection");

    let (advertises_music, supports_music_upload, advertises_upload_service) = {
        let capabilities = &sessions.session().capabilities().capabilities;
        (
            capabilities.supports_service(0x25),
            capabilities.supports_command(0x25, 0x04),
            capabilities.supports_service(0x28),
        )
    };
    assert!(advertises_music, "the live watch advertises 0x25");
    assert!(
        supports_music_upload,
        "the live watch advertises the music-upload command 0x25/04"
    );
    assert!(
        !advertises_upload_service,
        "the capability map cannot report 0x28, so the gate must not consult it"
    );
    assert!(
        !sessions.session().channel().transactions_encrypted(),
        "the MagicWatch 2 profile sends plaintext transactions"
    );

    let capabilities = read_upload_capabilities(sessions.session())
        .await
        .expect("the pre-upload read uses 0x25/04 on this watch");
    assert!(capabilities.synced);
    assert_eq!(
        upload_problem(&metadata.file_name, file.len() as u64, &capabilities),
        None,
        "an mp3 inside the reported limits passes the shared check"
    );

    let mut events: Vec<UploadProgress> = Vec::new();
    let outcome: MusicUploadOutcome = upload_music(
        &mut sessions,
        &UploadOptions::new(),
        &file,
        &metadata,
        &mut |progress| events.push(progress),
    )
    .await
    .expect("the upload starts and finishes even without an advertised 0x28");

    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(outcome.connections, 1);
    assert!(outcome.metadata_sent, "the announced name is answered");
    assert_eq!(outcome.title, metadata.title);
    assert_eq!(outcome.artist, metadata.artist);

    let watch = sessions.last_watch();
    assert!(
        !watch.sealed_on_plaintext_model(),
        "no frame may carry the transaction envelope on this model"
    );
    assert!(watch.violations().is_empty(), "{:?}", watch.violations());
    let served = watch.served_commands();
    assert!(
        served.contains(&(0x25, 0x04)),
        "the pre-upload capabilities are read on the upload connection: {served:?}"
    );
    assert!(
        served.contains(&(0x28, 0x02)),
        "the upload attempts 28/02 without an advertised 0x28: {served:?}"
    );

    let uploaded = stored_music(watch)
        .await
        .expect("the watch stored the track");
    assert_eq!(uploaded.file_name, metadata.file_name);
    assert_eq!(uploaded.bytes, file);
    assert_eq!(uploaded.title, metadata.title);
    assert_eq!(uploaded.artist, metadata.artist);
}
