#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end session tests against the virtual Honor MagicWatch 2.
//!
//! The profile is the registry row, not a Fit 4 profile: `Quirks::HONOR_MAGICWATCH_2`,
//! `verified: true` and `transactions_encrypted: false`. The simulator plays the live watch's link reply (tags 01–05
//! only), so the client defaults the support type to 0 and authenticates with the legacy `01/13`
//! digest; the only difference from the Fit 4 that matters to the session is that path and the
//! missing transaction envelope — the plaintext path a profile with `transactions_encrypted:
//! false` takes.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_devices::quirks::Quirks;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::{Area, Intent};
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::{
    AccountResponse, AuthenticatedSession, BindConsent, ConnectError, ConnectOptions,
    SessionIntent, connect_with,
};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::fetch::{
    AreaOutcome, FetchOptions, FetchReport, FetchWindow, SessionOpener, fetch_areas,
};
use huabridge_sim::SimModel;
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};

const ACCOUNT: &str = "12345678901234567890";

/// The 16-byte credential a legacy `01/13` reconnect carries. The watch never sees it in mode 0:
/// it is the host's own session key, so any obviously fake value works.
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

/// The registry profile a MagicWatch 2 session must use.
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

/// Opens one fresh, already-bound MagicWatch 2 per area.
struct MagicWatch2Opener {
    profile: DeviceProfile,
    store: MemoryStore,
    handles: Vec<SimWatchHandle>,
}

impl MagicWatch2Opener {
    fn new() -> Self {
        Self {
            profile: magicwatch2_profile(),
            store: store_with_verified(),
            handles: Vec::new(),
        }
    }
}

impl SessionOpener for MagicWatch2Opener {
    async fn open(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
            .with_model(SimModel::MagicWatch2)
            .with_intent(Intent::Fetch(area));
        let (transport, watch) = SimTransport::start(config).expect("start the virtual watch");
        self.handles.push(watch);
        connect_with(
            transport,
            &self.profile,
            &self.store,
            &account(),
            ConnectOptions::new(SessionIntent::Fetch(area), clock())
                .with_device_address(SIM_ADDRESS)
                .with_timeout(Duration::from_secs(5)),
        )
        .await
    }
}

fn window(days: i64) -> FetchWindow {
    let now = SimConfig::default().now;
    FetchWindow::new(now - chrono::Duration::days(days), now, 2_000).expect("valid window")
}

fn options() -> FetchOptions {
    FetchOptions::new(window(7)).with_pause(Duration::ZERO)
}

fn area_ok(report: &FetchReport, area: Area) -> &serde_json::Value {
    match report.area(area) {
        Some(AreaOutcome::Ok(value)) => value,
        other => panic!("expected {area:?} to be read, got {other:?}"),
    }
}

fn area_skipped(report: &FetchReport, area: Area) -> String {
    match report.area(area) {
        Some(AreaOutcome::Skipped(reason)) => reason.clone(),
        other => panic!("expected {area:?} to be skipped, got {other:?}"),
    }
}

#[tokio::test]
async fn magicwatch2_reconnects_plaintext_with_its_registry_profile() {
    let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_model(SimModel::MagicWatch2)
        .with_intent(Intent::Fetch(Area::Device));
    let (transport, watch) = SimTransport::start(config).expect("start the virtual watch");
    let profile = magicwatch2_profile();
    assert_eq!(profile.id, "honor-magic-watch-2");
    assert_eq!(profile.quirks, Quirks::HONOR_MAGICWATCH_2);
    assert!(profile.verified());
    assert!(!profile.transactions_encrypted);

    let mut session = connect_with(
        transport,
        &profile,
        &store_with_verified(),
        &account(),
        ConnectOptions::new(SessionIntent::Fetch(Area::Device), clock())
            .with_device_address(SIM_ADDRESS)
            .with_timeout(Duration::from_secs(5)),
    )
    .await
    .expect("the plaintext model connects");

    assert_eq!(session.pairing_intent_name(), "reconnect");
    assert_eq!(session.authentication_path(), AuthPath::Legacy);
    assert_eq!(session.support_type(), 0);
    assert_eq!(session.authentication_mode(), 0);
    assert_eq!(session.authentication_version(), 1);
    assert_eq!(session.encryption_method(), 0x00);
    assert!(
        !session.channel().transactions_encrypted(),
        "the channel follows the profile"
    );
    assert!(
        !watch.account_submitted(),
        "the watch advertises neither account command"
    );
    assert!(!session.time_set());
    assert!(
        !watch.time_set() && !watch.served_commands().contains(&(0x01, 0x05)),
        "a fetch never sets the time: {:?}",
        watch.served_commands()
    );
    assert!(
        session.account_report().is_none(),
        "a read connection sends nothing when the account commands are unadvertised"
    );
    assert_eq!(watch.account_pushes_sent(), 0);
    assert!(watch.violations().is_empty());
    assert!(!watch.sealed_on_plaintext_model());
    assert_eq!(session.capabilities().quirks, Quirks::HONOR_MAGICWATCH_2);
    session.close().await;
}

/// A first `pair` on the legacy path proves the watch, so the credential it registered as pending
/// must become verified; without that promotion the following `fetch` is refused
/// (`ConnectError::CredentialRequired`). The watch advertises neither account command, so `pair`
/// reports `NotAdvertised` instead of failing on a command the watch cannot answer.
#[tokio::test]
async fn a_first_legacy_pair_promotes_its_credential_and_the_next_read_reconnects() {
    let store = MemoryStore::default();
    let (transport, pair_watch) = SimTransport::start(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_model(SimModel::MagicWatch2),
    )
    .expect("start the virtual watch");
    let mut paired = connect_with(
        transport,
        &magicwatch2_profile(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::Pair(BindConsent::Confirmed), clock())
            .with_device_address(SIM_ADDRESS)
            .with_timeout(Duration::from_secs(5)),
    )
    .await
    .expect("the legacy first bind succeeds on a watch without the account service");

    assert_eq!(paired.pairing_intent_name(), "firstBind");
    assert_eq!(paired.authentication_path(), AuthPath::Legacy);
    assert_eq!(
        paired.account_report().map(|report| report.response),
        Some(AccountResponse::NotAdvertised)
    );
    assert!(!pair_watch.account_submitted());
    assert!(
        paired.time_set(),
        "a legacy pair sets the time once before the account step"
    );
    assert!(pair_watch.time_set());
    assert_eq!(
        pair_watch
            .served_commands()
            .iter()
            .filter(|command| **command == (0x01, 0x05))
            .count(),
        1,
        "exactly one set-time: {:?}",
        pair_watch.served_commands()
    );
    assert!(
        !pair_watch.served_commands().contains(&(0x1a, 0x05)),
        "no account command may be sent: {:?}",
        pair_watch.served_commands()
    );
    assert!(pair_watch.violations().is_empty());

    let lifecycle = CredentialLifecycle::new(&store);
    let verified = lifecycle
        .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
        .expect("verified credential")
        .expect("the legacy digest promoted the pending credential");
    assert_eq!(verified.len(), 16, "the legacy credential is 16 bytes");
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending credential")
            .is_none(),
        "promotion leaves no pending record"
    );
    paired.close().await;

    // The next connection has a verified credential and reconnects instead of binding again.
    let (transport, fetch_watch) = SimTransport::start(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default)
            .with_model(SimModel::MagicWatch2)
            .with_intent(Intent::Fetch(Area::Device)),
    )
    .expect("start the virtual watch");
    let mut fetched = connect_with(
        transport,
        &magicwatch2_profile(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::Fetch(Area::Device), clock())
            .with_device_address(SIM_ADDRESS)
            .with_timeout(Duration::from_secs(5)),
    )
    .await
    .expect("the promoted credential reconnects");
    assert_eq!(fetched.pairing_intent_name(), "reconnect");
    assert_eq!(fetched.authentication_path(), AuthPath::Legacy);
    assert!(!fetch_watch.account_submitted());
    assert!(
        !fetched.time_set() && !fetch_watch.time_set(),
        "only a pair sets the time"
    );
    assert!(!fetch_watch.served_commands().contains(&(0x01, 0x05)));
    assert!(fetch_watch.violations().is_empty());
    fetched.close().await;
}

#[tokio::test]
async fn every_supported_area_reads_and_the_unsupported_ones_skip() {
    let mut opener = MagicWatch2Opener::new();
    let requested = [
        Area::Capabilities,
        Area::Device,
        Area::Activity,
        Area::Sleep,
        Area::Workouts,
        Area::Alarms,
        Area::Apps,
        Area::Music,
        Area::Contacts,
        Area::P2p,
        Area::Watchfaces,
        Area::Files,
    ];
    let mut progress = Vec::new();
    let report = fetch_areas(&mut opener, &requested, &options(), &mut progress).await;

    for area in [
        Area::Capabilities,
        Area::Device,
        Area::Activity,
        Area::Sleep,
        Area::Workouts,
        Area::Alarms,
        Area::Apps,
        Area::Music,
        Area::Watchfaces,
    ] {
        area_ok(&report, area);
    }

    // The capability answer, not a Fit 4 constant, decides these. The live watch advertises
    // music and watchfaces, so those read; it does not advertise P2P `0x34`, and it has no `0x2C`
    // and no dictionary-sleep bit, so the files area must skip itself instead of sending a `2C/01`
    // the watch never answers.
    assert!(area_skipped(&report, Area::Contacts).contains("03/02"));
    assert!(area_skipped(&report, Area::P2p).contains("0x34"));
    assert!(
        area_skipped(&report, Area::Files)
            .to_ascii_lowercase()
            .contains("0x2c")
    );

    let activity = area_ok(&report, Area::Activity);
    assert!(
        activity["records"]
            .as_array()
            .is_some_and(|records| !records.is_empty()),
        "the shorter MagicWatch 2 dataset still has activity: {activity}"
    );
    let workouts = area_ok(&report, Area::Workouts);
    assert!(
        workouts["workouts"]
            .as_array()
            .is_some_and(|records| !records.is_empty()),
        "the shorter MagicWatch 2 dataset still has workouts: {workouts}"
    );

    assert_eq!(opener.handles.len(), requested.len());
    for handle in &opener.handles {
        assert!(handle.violations().is_empty(), "{:?}", handle.violations());
        assert!(!handle.is_encrypted());
        assert!(!handle.sealed_on_plaintext_model());
    }

    // The files connection is the last one; it may authenticate, but it must not send the
    // `2C/01` init the live watch never answers (that wait is the desktop's 10 s timeout).
    let files = opener.handles.last().expect("files connection");
    assert!(
        !files.served_commands().contains(&(0x2c, 0x01)),
        "the files area probed 0x2C on a watch without it: {:?}",
        files.served_commands()
    );
    assert!(
        !files
            .served_commands()
            .iter()
            .any(|(service, _)| *service == 0x0a),
        "the skipped files area still sent an old-sync request: {:?}",
        files.served_commands()
    );
}

#[tokio::test]
async fn the_virtual_magicwatch2_has_no_fit4_quirks_in_its_profile() {
    let profile = magicwatch2_profile();
    // Its own four observations, none of the Fit 4's eleven.
    assert_eq!(profile.quirks, Quirks::HONOR_MAGICWATCH_2);
    assert!(!profile.transactions_encrypted);

    let mut opener = MagicWatch2Opener::new();
    let report = fetch_areas(
        &mut opener,
        &[Area::Device, Area::Activity],
        &options(),
        &mut Vec::new(),
    )
    .await;
    // Device reads are plaintext on this model, so `01/07`/`01/08` succeed.
    area_ok(&report, Area::Device);
    let device = opener.handles.first().expect("device connection");
    assert!(
        device.served_commands().contains(&(0x01, 0x07)),
        "{:?}",
        device.served_commands()
    );
    for handle in &opener.handles {
        assert!(!handle.is_encrypted());
    }
}
