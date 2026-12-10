#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end session tests against the experimental Fit family simulator variants.
//!
//! The Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro profiles only change the advertised name prefix; the
//! transaction envelope, authentication path and capability set are the Fit 4's.
//! Each variant therefore resolves its own registry row for identity, while the session reads the
//! same areas and quirks as the verified development watch.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::quirks::Quirks;
use huabridge_devices::{DeviceProfile, Registry};
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::{Area, Intent};
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, SessionIntent, connect_with,
};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::fetch::{
    AreaOutcome, FetchOptions, FetchReport, FetchWindow, SessionOpener, fetch_areas,
};
use huabridge_sim::SimModel;
use huabridge_sim::engine::{DEFAULT_STORED_TOKEN, SimConfig};
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};

const ACCOUNT: &str = "12345678901234567890";

/// The four non-Fit-4 variants, in table order.
const FAMILY: [SimModel; 4] = [
    SimModel::WatchFit3,
    SimModel::WatchFit4Pro,
    SimModel::WatchFit5,
    SimModel::WatchFit5Pro,
];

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

/// The profile the session reads with: exactly the registry row.
///
/// The rows carry the inherited `Quirks::WATCH_FIT_4` set themselves, so this test
/// fails if the registry stops providing the encrypted device reads the simulator requires. No
/// override here: the read path must work from the profile a front end receives.
fn protocol_profile(model: SimModel) -> DeviceProfile {
    registry_profile(model)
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
        let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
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
                // The Fit 4 Pro shares the Fit 4's protocol behaviour but keeps a separate row so
                // the Pro never claims the Fit 4's measurements.
                assert_eq!(profile.id, "huawei-watch-fit-4-pro");
                assert_eq!(
                    profile.name_patterns,
                    vec!["huawei watch fit 4 pro-".to_owned()]
                );
            }
            other => panic!("{other:?} is not a Fit family variant"),
        }
        // Experimental until verified on hardware; the quirk source below records the borrowing.
        assert_eq!(
            profile.support,
            huabridge_devices::Support::Experimental,
            "{model:?}"
        );
        assert_eq!(
            profile.family,
            huabridge_devices::ModelFamily::HarmonyFit,
            "{model:?}"
        );
        assert_eq!(
            profile.quirks_source,
            huabridge_devices::QuirksSource::InheritedFrom("watch-fit-4".to_owned()),
            "{model:?}"
        );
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
        let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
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

/// An unverified row with no quirks still seals `01/07`/`01/08`.
///
/// Packets are sealed whenever the profile's `transactions_encrypted` is set; nothing else
/// decides. The Fit
/// 4 simulator, like the real watch, refuses a plaintext device read with `7F = 0x000186AA`, so a
/// `Quirks::NONE` profile that relied on the removed quirk would fail here.
#[tokio::test]
async fn an_unverified_encrypted_profile_reads_device_info_without_fit4_quirks() {
    let profile = DeviceProfile::unverified("HUAWEI WATCH FIT 4-0BAD");
    assert_eq!(profile.quirks, Quirks::NONE);
    assert!(profile.transactions_encrypted);
    assert!(!profile.verified());

    let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_model(SimModel::WatchFit4)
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
    .expect("the unverified encrypted profile connects");

    assert!(session.channel().transactions_encrypted());
    assert!(watch.is_encrypted());
    let device = huabridge_session::areas::device::read(&mut session)
        .await
        .expect("device area");
    let info = device
        .product_information
        .expect("01/07 product information");
    assert_eq!(
        info.product_model.as_deref(),
        Some(SimModel::WatchFit4.product_model())
    );
    assert!(device.product_information_error.is_none());
    assert!(device.battery.is_some());
    assert!(device.battery_error.is_none());
    for command in [0x07, 0x08] {
        assert!(
            watch.served_commands().contains(&(0x01, command)),
            "01/{command:02x} must reach the watch: {:?}",
            watch.served_commands()
        );
    }
    assert!(watch.violations().is_empty(), "{:?}", watch.violations());
    session.close().await;
}
