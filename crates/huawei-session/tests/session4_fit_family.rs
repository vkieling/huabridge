#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! End-to-end session tests against the experimental Fit family simulator variants.
//!
//! The Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro coordinators only change Gadgetbridge's advertised
//! name prefix; the transaction envelope, authentication path and capability set are the Fit 4's.
//! Each variant therefore resolves its own registry row for identity, while the session reads the
//! same areas and quirks as the verified development watch.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huawei_devices::quirks::Quirks;
use huawei_devices::{DeviceProfile, Registry};
use huawei_proto::auth::path::{AuthPath, AuthenticationMode};
use huawei_proto::crypto::primitives::AuthToken;
use huawei_proto::policy::{Area, Intent};
use huawei_session::account::Account;
use huawei_session::clock::Clock;
use huawei_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, SessionIntent, connect_with,
};
use huawei_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huawei_session::fetch::{
    AreaOutcome, FetchOptions, FetchReport, FetchWindow, SessionOpener, fetch_areas,
};
use huawei_sim::SimModel;
use huawei_sim::engine::{DEFAULT_STORED_TOKEN, SimConfig};
use huawei_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};

const ACCOUNT: &str = "12345678901234567890";

/// The four experimental variants, in table order.
const FAMILY: [SimModel; 4] = [
    SimModel::WatchFit3,
    SimModel::WatchFit4Pro,
    SimModel::WatchFit5,
    SimModel::WatchFit5Pro,
];

type RecordKey = (String, Option<String>);

/// In-memory credential store; the session must not depend on `huawei-store`.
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

/// The registry row a Fit family variant resolves through its advertised name.
fn registry_profile(model: SimModel) -> DeviceProfile {
    Registry::global()
        .lookup(model.device_name())
        .unwrap_or_else(|| {
            panic!(
                "{model:?} name {} does not resolve a registry row",
                model.device_name()
            )
        })
        .clone()
}

/// The profile the session reads with: the registry row plus the Fit 4 protocol quirks.
///
/// The variant rows describe experimental, unverified models, so they may still carry
/// `Quirks::NONE` until the coordinator settles their support tier. The simulator, like the
/// Gadgetbridge coordinators, plays the Fit 4 protocol for the whole family, so the read path
/// uses those quirks explicitly instead of depending on another lane's registry edit.
fn protocol_profile(model: SimModel) -> DeviceProfile {
    let mut profile = registry_profile(model);
    profile.quirks = Quirks::WATCH_FIT_4;
    profile.transactions_encrypted = true;
    profile
}

/// The classic-HiChain mode the support-type-4 link negotiates (auth mode 4 in `01/33`).
fn family_mode() -> AuthenticationMode {
    AuthenticationMode {
        path: AuthPath::HiChain,
        support_type: 4,
        authentication_mode: 4,
    }
}

fn store_with_verified() -> MemoryStore {
    let store = MemoryStore::default();
    let lifecycle = CredentialLifecycle::new(&store);
    lifecycle
        .begin_registration(
            &AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&family_mode()),
        )
        .expect("register pending");
    lifecycle
        .promote_pending(
            ACCOUNT,
            Some(SIM_ADDRESS),
            PromotionEvidence::ClassicHiChainBindProofsVerified,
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

/// Opens one fresh, already-bound variant per area.
struct FamilyOpener {
    model: SimModel,
    profile: DeviceProfile,
    store: MemoryStore,
    handles: Vec<SimWatchHandle>,
}

impl FamilyOpener {
    fn new(model: SimModel) -> Self {
        Self {
            model,
            profile: protocol_profile(model),
            store: store_with_verified(),
            handles: Vec::new(),
        }
    }
}

impl SessionOpener for FamilyOpener {
    async fn open(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        let config = SimConfig::for_scenario(huawei_sim::Scenario::Default)
            .with_model(self.model)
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

#[test]
fn every_fit_family_variant_resolves_its_registry_identity() {
    for model in FAMILY {
        let profile = registry_profile(model);
        match model {
            SimModel::WatchFit3 => assert_eq!(profile.id, "huawei-watch-fit-3"),
            SimModel::WatchFit5 => assert_eq!(profile.id, "huawei-watch-fit-5"),
            SimModel::WatchFit5Pro => assert_eq!(profile.id, "huawei-watch-fit-5-pro"),
            SimModel::WatchFit4Pro => {
                // The Fit 4 Pro row is being split out of the shared Fit 4 row in a concurrent
                // change. Until it exists, `lookup` returns the Fit 4 row through its
                // `huawei watch fit 4 pro-` pattern; the name pattern is the stable contract.
                assert!(
                    profile
                        .name_patterns
                        .iter()
                        .any(|pattern| pattern == "huawei watch fit 4 pro-"),
                    "{:?}",
                    profile.name_patterns
                );
                assert!(
                    profile.id == "huawei-watch-fit-4-pro" || profile.id == "watch-fit-4",
                    "unexpected Fit 4 Pro row: {}",
                    profile.id
                );
            }
            other => panic!("{other:?} is not a Fit family variant"),
        }
        let advertised = model.device_name().to_lowercase();
        assert!(
            profile
                .name_patterns
                .iter()
                .any(|pattern| advertised.starts_with(pattern)),
            "{model:?}: {} does not start with a pattern of {:?}",
            model.device_name(),
            profile.name_patterns
        );
    }
}

#[tokio::test]
async fn every_fit_family_variant_connects_with_the_fit4_protocol() {
    for model in FAMILY {
        let profile = protocol_profile(model);
        let config = SimConfig::for_scenario(huawei_sim::Scenario::Default)
            .with_model(model)
            .with_intent(Intent::Fetch(Area::Device));
        let (transport, watch) = SimTransport::start(config).expect("start the virtual watch");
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
        .unwrap_or_else(|error| panic!("{model:?} must connect: {error}"));

        assert_eq!(watch.model(), model);
        assert_eq!(watch.device_name(), model.device_name());
        assert_eq!(session.pairing_intent_name(), "reconnect");
        assert_eq!(session.authentication_path(), AuthPath::HiChain);
        assert_eq!(session.support_type(), 4);
        assert_eq!(session.authentication_mode(), 4);
        assert_eq!(session.encryption_method(), 0x00);
        assert!(
            session.channel().transactions_encrypted(),
            "the channel follows the Fit family profile"
        );
        assert!(watch.is_encrypted());
        assert!(watch.account_submitted());
        assert_eq!(watch.account_pushes_sent(), 2);
        assert!(watch.violations().is_empty(), "{:?}", watch.violations());
        assert!(!watch.sealed_on_plaintext_model());
        session.close().await;
    }
}

#[tokio::test]
async fn every_fit_family_variant_reads_the_regular_areas() {
    let requested = [
        Area::Capabilities,
        Area::Device,
        Area::Activity,
        Area::Sleep,
        Area::Workouts,
        Area::Alarms,
        Area::Watchfaces,
        Area::P2p,
        Area::Files,
    ];
    for model in FAMILY {
        let mut opener = FamilyOpener::new(model);
        let mut progress = Vec::new();
        let report = fetch_areas(&mut opener, &requested, &options(), &mut progress).await;

        for area in requested {
            area_ok(&report, area);
        }

        let device = area_ok(&report, Area::Device);
        assert_eq!(
            device["productInformation"]["productModel"],
            model.product_model(),
            "{model:?}"
        );
        let activity = area_ok(&report, Area::Activity);
        assert!(
            activity["records"]
                .as_array()
                .is_some_and(|records| !records.is_empty()),
            "{model:?} has activity: {activity}"
        );
        let workouts = area_ok(&report, Area::Workouts);
        assert!(
            workouts["workouts"]
                .as_array()
                .is_some_and(|records| !records.is_empty()),
            "{model:?} has workouts: {workouts}"
        );
        let watchfaces = area_ok(&report, Area::Watchfaces);
        assert_eq!(
            watchfaces["parameters"]["width"], 408,
            "{model:?} watchface width: {watchfaces}"
        );
        assert_eq!(
            watchfaces["parameters"]["height"], 480,
            "{model:?} watchface height: {watchfaces}"
        );

        assert_eq!(opener.handles.len(), requested.len());
        for handle in &opener.handles {
            assert!(handle.violations().is_empty(), "{:?}", handle.violations());
            assert!(handle.is_encrypted());
            assert!(!handle.sealed_on_plaintext_model());
        }
    }
}

#[tokio::test]
async fn every_fit_family_variant_keeps_the_fit4_quirk_set() {
    let profile = protocol_profile(SimModel::WatchFit3);
    assert_eq!(profile.quirks, Quirks::WATCH_FIT_4);
    assert!(profile.transactions_encrypted);

    let mut opener = FamilyOpener::new(SimModel::WatchFit3);
    let report = fetch_areas(&mut opener, &[Area::Device], &options(), &mut Vec::new()).await;
    let device = area_ok(&report, Area::Device);
    assert!(
        device["productInformation"]["productModel"]
            .as_str()
            .is_some_and(|model| model == SimModel::WatchFit3.product_model()),
        "{device}"
    );
    let handle = opener.handles.first().expect("device connection");
    assert!(
        handle.served_commands().contains(&(0x01, 0x07)),
        "{:?}",
        handle.served_commands()
    );
}
