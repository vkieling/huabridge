#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end session tests against the virtual Watch Fit 4.
//!
//! Every scenario runs `huabridge_session::connect` over `huabridge_sim::SimTransport`, so the whole
//! sequence from `docs/fit4-connection-flow.md` is exercised offline: link parameters, device
//! status, negotiation, HiChain classic authentication, encrypted capability discovery and the
//! account command. The simulator's policy is narrowed to the intent under test, and
//! `violations()` must stay empty.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::codec::capabilities::ExpandedCapability;
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::{Area, Intent};
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::{
    AccountResponse, AuthenticatedSession, BindConsent, ConnectError, ConnectOptions, ConnectStage,
    PairAttemptFuture, PairConnect, ProgressEvent, ProgressSink, SessionIntent, boxed_pair_attempt,
    connect_with, pair_recovering,
};
use huabridge_session::credentials::{
    ClientIdentity, CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore,
    PromotionEvidence,
};
use huabridge_sim::engine::{AuthPushes, DEFAULT_STORED_TOKEN, SimConfig};
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};
use huabridge_sim::{PeerState, Scenario};
use huabridge_transport::{DynTransport, TransportError};

const ACCOUNT: &str = "12345678901234567890";
const OTHER_ACCOUNT: &str = "98765432109876543210";

/// The Fit 4's negotiated authentication mode (`supportType` 4, auth mode 4).
fn fit4_mode() -> AuthenticationMode {
    AuthenticationMode {
        path: AuthPath::HiChain,
        support_type: 4,
        authentication_mode: 4,
    }
}

/// The HiChain Lite mode: support type 2, auth mode 2.
fn lite_mode() -> AuthenticationMode {
    AuthenticationMode {
        path: AuthPath::HiChainLite,
        support_type: 2,
        authentication_mode: 2,
    }
}

type RecordKey = (String, Option<String>);

/// In-memory credential store, the stand-in for `FileCredentialStore` (the session must not depend
/// on `huabridge-store`). `backups` records the labels the recovery asked for.
#[derive(Default)]
struct MemoryStore {
    records: Mutex<HashMap<RecordKey, Vec<u8>>>,
    backups: Mutex<Vec<String>>,
}

impl MemoryStore {
    fn new() -> Self {
        Self::default()
    }

    fn snapshot(&self) -> HashMap<RecordKey, Vec<u8>> {
        self.records.lock().expect("store lock").clone()
    }

    fn backups(&self) -> Vec<String> {
        self.backups.lock().expect("backup lock").clone()
    }
}

impl CredentialStore for MemoryStore {
    fn read(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<Option<Vec<u8>>, CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        let guard = self
            .records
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
            .records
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
            .records
            .lock()
            .map_err(|_| CredentialError::Storage("poisoned".into()))?;
        guard.remove(&key);
        Ok(())
    }

    fn backup(&self, label: &str) -> Result<Option<String>, CredentialError> {
        self.backups
            .lock()
            .map_err(|_| CredentialError::Storage("poisoned".into()))?
            .push(label.to_owned());
        Ok(Some(format!("credentials.{label}.json")))
    }
}

/// A store with the bound Fit 4's verified credential.
fn store_with_verified() -> MemoryStore {
    let store = MemoryStore::new();
    let lifecycle = CredentialLifecycle::new(&store);
    lifecycle
        .begin_registration(
            &AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&fit4_mode()),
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

/// A store with the interrupted bind's pending credential.
fn store_with_pending() -> MemoryStore {
    let store = MemoryStore::new();
    CredentialLifecycle::new(&store)
        .begin_registration(
            &AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&fit4_mode()),
        )
        .expect("register pending");
    store
}

/// The saved identity every stale-pairing test checks survives a recovery.
fn client_identity() -> ClientIdentity {
    ClientIdentity::make(&[0x11, 0x22, 0x33], &(0..16_u8).collect::<Vec<_>>())
        .expect("valid identity")
}

/// A store whose verified token the sim's bound watch does not hold: the watch forgot this Mac.
fn store_with_stale_verified_token() -> MemoryStore {
    let store = MemoryStore::new();
    let lifecycle = CredentialLifecycle::new(&store);
    lifecycle
        .save_client_identity(&client_identity(), Some(SIM_ADDRESS))
        .expect("save identity");
    lifecycle
        .begin_registration(
            &AuthToken::new(vec![0x11; 32]),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&fit4_mode()),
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

fn simulator(scenario: Scenario, intent: Intent) -> (SimTransport, SimWatchHandle) {
    // The simulator echoes the requested auth mode in its `01/33` reply, like the Fit 4, so the
    // classic-HiChain XOR rule selects the expected path without a test adapter.
    SimTransport::start(SimConfig::for_scenario(scenario).with_intent(intent))
        .expect("start simulator")
}

fn options(intent: SessionIntent) -> ConnectOptions<'static> {
    ConnectOptions::new(intent, clock())
        .with_device_address(SIM_ADDRESS)
        .with_timeout(Duration::from_secs(5))
}

/// The same options with a short per-request deadline, for faults that make the host wait.
fn fast_options(intent: SessionIntent) -> ConnectOptions<'static> {
    ConnectOptions::new(intent, clock())
        .with_device_address(SIM_ADDRESS)
        .with_timeout(Duration::from_millis(200))
}

/// The test's confirmed pair attempt, shared by `pair_recovering`'s two opens.
struct TestPairConnect<'a> {
    profile: &'a DeviceProfile,
    store: &'a MemoryStore,
    account: &'a Account,
}

impl PairConnect for TestPairConnect<'_> {
    fn connect<'b>(
        &'b mut self,
        transport: DynTransport,
        progress: &'b mut dyn ProgressSink,
    ) -> PairAttemptFuture<'b> {
        let options = ConnectOptions::new(SessionIntent::Pair(BindConsent::Confirmed), clock())
            .with_device_address(SIM_ADDRESS)
            .with_timeout(Duration::from_secs(5))
            .with_progress(progress);
        boxed_pair_attempt(connect_with(
            transport,
            self.profile,
            self.store,
            self.account,
            options,
        ))
    }
}

#[tokio::test]
async fn default_scenario_reconnects_and_submits_the_account() {
    let (transport, watch) = simulator(Scenario::Default, Intent::Pair);
    let store = store_with_verified();
    let mut progress = Vec::new();
    let options = ConnectOptions::new(SessionIntent::Pair(BindConsent::Confirmed), clock())
        .with_device_address(SIM_ADDRESS)
        .with_timeout(Duration::from_secs(5))
        .with_progress(&mut progress);
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options,
    )
    .await
    .expect("reconnect succeeds");

    assert_eq!(session.pairing_intent_name(), "reconnect");
    assert_eq!(session.authentication_path(), AuthPath::HiChain);
    assert_eq!(session.support_type(), 0x04);
    assert_eq!(session.authentication_mode(), 0x04);
    assert_eq!(session.authentication_version(), 1);
    assert_eq!(session.encryption_method(), 0x00);
    assert_eq!(session.device_status(), Some(0x00));
    assert_eq!(
        session.account_report().map(|report| report.response),
        Some(AccountResponse::ReceivedButUnclassified)
    );
    assert!(!session.settings_or_time_written());
    assert!(!session.time_set());
    assert!(
        !watch.served_commands().contains(&(0x01, 0x05)),
        "a Fit 4 pair never sets the time: {:?}",
        watch.served_commands()
    );

    let capabilities = session.capabilities();
    assert!(capabilities.capabilities.supports_service(0x17));
    assert!(capabilities.capabilities.supports_service(0x1a));
    assert!(capabilities.capabilities.supports_same_account_pairing());
    assert!(
        capabilities
            .capabilities
            .has_bit(ExpandedCapability::EMOTION)
    );
    assert_eq!(
        capabilities.quirks,
        huabridge_devices::quirks::Quirks::WATCH_FIT_4
    );

    // The stage sequence is what the CLI prints.
    let stages: Vec<ProgressEvent> = progress;
    assert_eq!(
        stages,
        vec![
            ProgressEvent::Started(ConnectStage::LinkParameters),
            ProgressEvent::Finished(ConnectStage::LinkParameters),
            ProgressEvent::Started(ConnectStage::DeviceStatus),
            ProgressEvent::Finished(ConnectStage::DeviceStatus),
            ProgressEvent::Started(ConnectStage::Negotiation),
            ProgressEvent::Finished(ConnectStage::Negotiation),
            ProgressEvent::Started(ConnectStage::Authenticating),
            ProgressEvent::Finished(ConnectStage::Authenticating),
            ProgressEvent::Started(ConnectStage::Capabilities),
            ProgressEvent::Finished(ConnectStage::Capabilities),
            ProgressEvent::Started(ConnectStage::AccountSubmission),
            ProgressEvent::Finished(ConnectStage::AccountSubmission),
        ]
    );

    // The pairing state machine's own discovery entry point, over the authenticated channel.
    session
        .channel_mut()
        .wire_mut()
        .set_allows_repeated_requests(true);
    let profile = session.profile().clone();
    let pairing_capabilities =
        huabridge_session::capabilities::discover_for_pairing(session.channel_mut(), &profile)
            .await
            .expect("pairing discovery");
    assert!(
        pairing_capabilities
            .capabilities
            .supports_same_account_pairing()
    );
    assert_eq!(
        pairing_capabilities.requested_command_services,
        vec![0x01, 0x1a]
    );

    assert!(watch.violations().is_empty());
    assert_eq!(watch.state(), PeerState::Bound);
    session.close().await;
}

#[tokio::test]
async fn default_quirks_authenticate_and_stay_off() {
    // An unverified model uses Quirks::NONE. The changed auth handling (NUL-tolerant JSON and
    // operation-code matching for the result frame) is deliberately general, so this path still
    // authenticates without any Fit 4 profile flag.
    let (transport, watch) = simulator(Scenario::Default, Intent::Pair);
    let store = store_with_verified();
    let mut profile = DeviceProfile::watch_fit_4();
    profile.quirks = huabridge_devices::quirks::Quirks::NONE;
    let session = huabridge_session::connect::connect_with(
        transport,
        &profile,
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect("a default-quirks profile authenticates");

    assert_eq!(
        session.capabilities().quirks,
        huabridge_devices::quirks::Quirks::NONE
    );
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn first_bind_with_confirmation_uses_the_pin_and_promotes() {
    let (transport, watch) = simulator(Scenario::FirstBind, Intent::Pair);
    let store = MemoryStore::new();
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect("first bind succeeds");

    assert_eq!(session.pairing_intent_name(), "firstBind");
    assert_eq!(session.authentication_path(), AuthPath::HiChain);
    assert_eq!(watch.state(), PeerState::Bound);
    assert!(watch.violations().is_empty());

    let lifecycle = CredentialLifecycle::new(&store);
    // Op 1 issues the authToken; the watch drew it, so only its shape is known here.
    let verified = lifecycle
        .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
        .expect("verified")
        .expect("a promoted credential");
    assert_eq!(verified.len(), 32);
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending")
            .is_none()
    );
    assert_eq!(
        lifecycle
            .verified_authentication_mode(ACCOUNT, Some(SIM_ADDRESS))
            .expect("mode"),
        Some(fit4_mode())
    );
    session.close().await;
}

#[tokio::test]
async fn hichain_lite_first_bind_promotes_the_bonded_credential_and_reconnects() {
    let store = MemoryStore::new();
    let (transport, watch) = SimTransport::start(
        SimConfig::for_scenario(Scenario::HiChainLite).with_intent(Intent::Pair),
    )
    .expect("start simulator");
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect("first Lite bind succeeds");

    assert_eq!(session.pairing_intent_name(), "firstBind");
    assert_eq!(session.authentication_path(), AuthPath::HiChainLite);
    assert_eq!(session.support_type(), 0x02);
    assert_eq!(session.authentication_mode(), 0x02);
    assert_eq!(watch.state(), PeerState::Bound);
    assert!(watch.violations().is_empty());

    let lifecycle = CredentialLifecycle::new(&store);
    // The Lite credential is the 16-byte value the client generated and the watch accepted in
    // `01/0e`; it must be promoted, and nothing may remain pending.
    let verified = lifecycle
        .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
        .expect("verified")
        .expect("a promoted credential");
    assert_eq!(verified.len(), 16);
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending")
            .is_none()
    );
    assert_eq!(
        lifecycle
            .verified_authentication_mode(ACCOUNT, Some(SIM_ADDRESS))
            .expect("mode"),
        Some(lite_mode())
    );
    session.close().await;

    // The same store reconnects: the natural second connection of a paired watch.
    let (transport, watch) = SimTransport::start(
        SimConfig::for_scenario(Scenario::HiChainLite)
            .with_bonded(true)
            .with_intent(Intent::Pair),
    )
    .expect("start simulator");
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect("Lite reconnect succeeds");
    assert_eq!(session.pairing_intent_name(), "reconnect");
    assert_eq!(session.authentication_path(), AuthPath::HiChainLite);
    assert_eq!(watch.state(), PeerState::Bound);
    assert!(watch.violations().is_empty());
    session.close().await;
}

#[tokio::test]
async fn an_interrupted_lite_bind_is_replaced_instead_of_blocking_the_retry() {
    let store = MemoryStore::new();
    let lifecycle = CredentialLifecycle::new(&store);
    // A first Lite bind that stopped after the pending credential was saved but before the bond.
    lifecycle
        .begin_registration(
            &AuthToken::new(vec![0x11; 16]),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&lite_mode()),
        )
        .expect("pending Lite record");

    let (transport, watch) = SimTransport::start(
        SimConfig::for_scenario(Scenario::HiChainLite).with_intent(Intent::Pair),
    )
    .expect("start simulator");
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect("the retry restarts the Lite bind");
    assert_eq!(session.pairing_intent_name(), "firstBind");
    let verified = lifecycle
        .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
        .expect("verified")
        .expect("the fresh credential is promoted");
    assert_ne!(verified, AuthToken::new(vec![0x11; 16]));
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending")
            .is_none()
    );
    assert_eq!(watch.state(), PeerState::Bound);
    session.close().await;
}

#[tokio::test]
async fn resume_bind_promotes_the_pending_token_only_after_the_proofs() {
    let (transport, watch) = simulator(Scenario::ResumeBind, Intent::Pair);
    let store = store_with_pending();
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect("resume succeeds");

    assert_eq!(session.pairing_intent_name(), "resumeBind");
    assert!(watch.violations().is_empty());
    let lifecycle = CredentialLifecycle::new(&store);
    assert_eq!(
        lifecycle
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("verified"),
        Some(AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()))
    );
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending")
            .is_none()
    );
    session.close().await;
}

#[tokio::test]
async fn bad_proof_stops_before_anything_is_promoted() {
    let (transport, watch) = simulator(Scenario::BadProof, Intent::Pair);
    let store = MemoryStore::new();
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect_err("the corrupt peer proof fails the bind");

    assert_eq!(
        error,
        ConnectError::Authentication(huabridge_session::connect::AuthError::Classic(
            huabridge_proto::auth::hichain_classic::ClassicError::PeerProofRejected
        )),
        "got {error:?}"
    );
    assert!(watch.violations().is_empty());
    let lifecycle = CredentialLifecycle::new(&store);
    assert!(
        lifecycle
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("read")
            .is_none()
    );
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("read")
            .is_none()
    );
}

#[tokio::test]
async fn a_failed_resume_keeps_the_pending_record() {
    // The bad-proof watch still holds the PIN, so the pending token cannot be used: the point is
    // that the failure never promotes anything and leaves the pending record byte-identical.
    let (transport, watch) = simulator(Scenario::BadProof, Intent::Pair);
    let store = store_with_pending();
    let before = store
        .read(CredentialSlot::PendingAuthCredential, Some(SIM_ADDRESS))
        .expect("read")
        .expect("pending record");
    let result = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await;
    assert!(result.is_err());
    assert!(watch.violations().is_empty());
    assert_eq!(
        store
            .read(CredentialSlot::PendingAuthCredential, Some(SIM_ADDRESS))
            .expect("read"),
        Some(before)
    );
    assert!(
        CredentialLifecycle::new(&store)
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("read")
            .is_none()
    );
}

#[tokio::test]
async fn phone_busy_is_a_typed_timeout_at_link_parameters() {
    let (transport, watch) = simulator(Scenario::PhoneBusy, Intent::Fetch(Area::Capabilities));
    let store = store_with_verified();
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("the watch drops the link");
    assert_eq!(
        error,
        ConnectError::Timeout {
            stage: ConnectStage::LinkParameters
        }
    );
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn slow_link_still_reaches_an_authenticated_session() {
    let (transport, watch) = simulator(Scenario::SlowLink, Intent::Fetch(Area::Capabilities));
    let store = store_with_verified();
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect("reconnect over a chunked link");
    assert_eq!(session.pairing_intent_name(), "reconnect");
    assert_eq!(
        session.account_report().map(|report| report.response),
        Some(AccountResponse::ReceivedButUnclassified),
        "the slow link still submits the account"
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

#[tokio::test]
async fn fetch_without_a_verified_credential_fails_before_authentication() {
    let (transport, watch) = simulator(Scenario::Default, Intent::Fetch(Area::Capabilities));
    let store = MemoryStore::new();
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("fetch never binds");
    assert_eq!(error, ConnectError::CredentialRequired);
    // Nothing authenticated: no PIN, no `01/28`, no account command.
    assert!(watch.violations().is_empty());
    assert_eq!(watch.commands_served(), 0);
}

#[tokio::test]
async fn fetch_with_a_pending_bind_never_finishes_it() {
    let (transport, watch) = simulator(Scenario::ResumeBind, Intent::Fetch(Area::Capabilities));
    let store = store_with_pending();
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("fetch never resumes a bind");
    assert_eq!(error, ConnectError::CredentialRequired);
    assert!(watch.violations().is_empty());
    assert_eq!(watch.commands_served(), 0);
    assert!(
        CredentialLifecycle::new(&store)
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("read")
            .is_none()
    );
}

#[tokio::test]
async fn a_refused_bind_consent_stops_before_authentication() {
    let (transport, watch) = simulator(Scenario::Default, Intent::Pair);
    let store = MemoryStore::new();
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Refused)),
    )
    .await
    .expect_err("consent is required");
    assert_eq!(error, ConnectError::BindNotConfirmed);
    assert!(watch.violations().is_empty());
    assert_eq!(watch.commands_served(), 0);
}

#[tokio::test]
async fn a_changed_account_id_stops_the_reconnect() {
    let (transport, watch) = simulator(Scenario::Default, Intent::Pair);
    let store = store_with_verified();
    let other = Account::new(OTHER_ACCOUNT).expect("valid account");
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &other,
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect_err("account mismatch");
    assert_eq!(
        error,
        ConnectError::Credential(
            huabridge_session::credentials::CredentialLifecycleError::AccountMismatch
        )
    );
    assert!(watch.violations().is_empty());
    assert_eq!(watch.commands_served(), 0);
}

#[tokio::test]
async fn a_stored_mode_that_differs_from_the_negotiated_one_stops_the_reconnect() {
    let (transport, watch) = simulator(Scenario::Default, Intent::Pair);
    let store = MemoryStore::new();
    let lifecycle = CredentialLifecycle::new(&store);
    let stale_mode = AuthenticationMode {
        path: AuthPath::HiChain,
        support_type: 4,
        authentication_mode: 2,
    };
    lifecycle
        .begin_registration(
            &AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&stale_mode),
        )
        .expect("register");
    lifecycle
        .promote_pending(
            ACCOUNT,
            Some(SIM_ADDRESS),
            PromotionEvidence::ClassicHiChainBindProofsVerified,
        )
        .expect("promote");
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect_err("mode mismatch");
    assert_eq!(
        error,
        ConnectError::Credential(
            huabridge_session::credentials::CredentialLifecycleError::CredentialModeMismatch
        )
    );
    assert!(watch.violations().is_empty());
    assert_eq!(watch.commands_served(), 0);
}

#[tokio::test]
async fn an_unknown_model_reports_fewer_capabilities() {
    let (transport, watch) = simulator(Scenario::UnknownModel, Intent::Fetch(Area::Capabilities));
    let store = store_with_verified();
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect("reconnect to the unknown model");
    assert!(!session.capabilities().capabilities.supports_service(0x17));
    assert!(!session.capabilities().capabilities.supports_service(0x25));
    assert!(
        !session
            .capabilities()
            .capabilities
            .has_bit(ExpandedCapability::EMOTION)
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// The Fit 4 sends `37/01`/`37/02` between HiChain steps once it treats this host as its phone
/// (`docs/data/fit4-observed.md` quirk 14). Authentication must skip them and succeed.
#[tokio::test]
async fn datasync_pushes_between_hichain_steps_do_not_fail_authentication() {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_intent(Intent::Fetch(Area::Device))
        .with_auth_pushes(AuthPushes::FIT4);
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let store = store_with_verified();
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Device)),
    )
    .await
    .expect("authentication survives the pushes");

    assert_eq!(session.pairing_intent_name(), "reconnect");
    assert!(session.account_report().is_some());
    // The pushes really were on the wire, before the session key.
    assert!(
        watch.auth_pushes_sent() > 0,
        "the virtual watch sent no auth-time pushes"
    );
    assert!(watch.violations().is_empty());
    assert_eq!(watch.state(), PeerState::Bound);
    session.close().await;
}

/// The skip limit still stops a watch that floods pushes during the handshake.
#[tokio::test]
async fn a_flood_of_pushes_during_authentication_stops_the_session_safely() {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_intent(Intent::Fetch(Area::Device))
        .with_auth_pushes(AuthPushes::FLOOD);
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let error = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        options(SessionIntent::Fetch(Area::Device)),
    )
    .await
    .expect_err("the flood hits the skip limit");

    assert_eq!(
        error,
        ConnectError::Channel {
            stage: ConnectStage::LinkParameters,
            detail: huabridge_session::channel::ChannelError::TooManyUnmatchedMessages,
        }
    );
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn a_truncated_reply_reaches_the_request_deadline_instead_of_hanging() {
    let (transport, watch) = simulator(Scenario::TruncatedReply, Intent::Fetch(Area::Capabilities));
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        fast_options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("the half frame is never completed");
    assert_eq!(
        error,
        ConnectError::Timeout {
            stage: ConnectStage::LinkParameters
        }
    );
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn a_duplicated_reply_stops_the_session_with_the_duplicate_error() {
    let (transport, watch) =
        simulator(Scenario::DuplicatedReply, Intent::Fetch(Area::Capabilities));
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        fast_options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("two copies of the awaited reply cannot be correlated");
    assert_eq!(
        error,
        ConnectError::Channel {
            stage: ConnectStage::LinkParameters,
            detail: huabridge_session::channel::ChannelError::DuplicateResponse,
        }
    );
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn a_link_dropped_after_link_parameters_names_the_next_stage() {
    let (transport, watch) = simulator(
        Scenario::DropAfterLinkParameters,
        Intent::Fetch(Area::Capabilities),
    );
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        fast_options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("the link is gone before device status");
    assert_eq!(
        error,
        ConnectError::Channel {
            stage: ConnectStage::DeviceStatus,
            detail: huabridge_session::channel::ChannelError::Transport(
                huabridge_transport::TransportError::Closed
            ),
        }
    );
    assert!(error.is_unreachable());
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn a_link_dropped_mid_handshake_fails_at_authentication() {
    let (transport, watch) = simulator(Scenario::DropMidHandshake, Intent::Pair);
    let store = MemoryStore::new();
    let error = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        fast_options(SessionIntent::Pair(BindConsent::Confirmed)),
    )
    .await
    .expect_err("700 bytes cannot finish the bind");
    assert_eq!(error.stage(), ConnectStage::Authenticating);
    assert!(error.is_unreachable(), "{error:?}");
    // A partial bind must not leave a verified credential behind.
    let lifecycle = CredentialLifecycle::new(&store);
    assert!(
        lifecycle
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("verified")
            .is_none()
    );
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn a_data_request_goes_through_the_encrypted_channel() {
    // The product-information read is one of the checks the Fit 4 only answers inside the
    // envelope (`docs/data/fit4-observed.md`).
    let (transport, watch) = simulator(Scenario::Default, Intent::Fetch(Area::Device));
    let store = store_with_verified();
    let mut session = huabridge_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Device)),
    )
    .await
    .expect("reconnect");
    let payload = huabridge_proto::codec::device::product_information_request_payload();
    let reply = session
        .request(huabridge_session::channel::EncryptedRequest::new(
            huabridge_proto::codec::device::SERVICE,
            huabridge_proto::codec::device::PRODUCT_INFORMATION_COMMAND,
            &payload,
        ))
        .await
        .expect("product information reply");
    let information =
        huabridge_proto::codec::device::parse_product_information(&reply.payload).expect("parse");
    assert!(information.product_model.is_some());
    assert!(watch.violations().is_empty());
    session.close().await;
}

#[tokio::test]
async fn a_stale_verified_token_is_a_typed_rejection_on_fetch() {
    let (transport, watch) = simulator(Scenario::Default, Intent::Fetch(Area::Capabilities));
    let store = store_with_stale_verified_token();
    let before = store.snapshot();
    let error = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("the watch rejects the stale token");

    assert_eq!(
        error,
        ConnectError::StoredCredentialRejected {
            stage: ConnectStage::Authenticating
        }
    );
    // A read never repairs the store: same bytes, no backup, credential still verified.
    assert_eq!(store.snapshot(), before);
    assert!(store.backups().is_empty());
    assert_eq!(
        CredentialLifecycle::new(&store)
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("verified"),
        Some(AuthToken::new(vec![0x11; 32]))
    );
    assert_eq!(watch.state(), PeerState::Bound);
    assert!(watch.violations().is_empty());
}

/// Live 2026-11-23: after the phone reconnected, the watch answered the first op-2 step with
/// `errorCode` -1. A read must report a stale pairing, not a malformed reply, and leave the store.
#[tokio::test]
async fn a_step_one_refusal_on_fetch_is_a_stored_credential_rejection() {
    let (transport, watch) = simulator(Scenario::ForgottenStep1, Intent::Fetch(Area::Capabilities));
    let store = store_with_verified();
    CredentialLifecycle::new(&store)
        .save_client_identity(&client_identity(), Some(SIM_ADDRESS))
        .expect("save identity");
    let before = store.snapshot();
    let error = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect_err("the watch refused the first op-2 step");

    assert_eq!(
        error,
        ConnectError::StoredCredentialRejected {
            stage: ConnectStage::Authenticating
        }
    );
    assert!(
        error
            .to_string()
            .contains("Huawei Health on your phone reconnected"),
        "{error}"
    );
    // A read never repairs the store: same bytes, no backup, credential still verified.
    assert_eq!(store.snapshot(), before);
    assert!(store.backups().is_empty());
    // The virtual watch forgot the token, as the live one did.
    assert_eq!(watch.state(), PeerState::Unbound);
    assert!(watch.violations().is_empty());
}

/// The new signature recovers exactly like the peer-proof one: back up, retire, one first bind.
#[tokio::test]
async fn pair_recovers_from_a_step_one_refusal() {
    let store = store_with_verified();
    CredentialLifecycle::new(&store)
        .save_client_identity(&client_identity(), Some(SIM_ADDRESS))
        .expect("save identity");
    let handles = Arc::new(Mutex::new(Vec::<SimWatchHandle>::new()));
    let opens = Arc::new(AtomicU32::new(0));
    let handles_for_open = Arc::clone(&handles);
    let opens_for_open = Arc::clone(&opens);
    let mut open = move || {
        let attempt = opens_for_open.fetch_add(1, Ordering::SeqCst) + 1;
        let scenario = if attempt == 1 {
            Scenario::ForgottenStep1
        } else {
            Scenario::FirstBind
        };
        let handles = Arc::clone(&handles_for_open);
        async move {
            let (transport, handle) =
                SimTransport::start(SimConfig::for_scenario(scenario).with_intent(Intent::Pair))?;
            handles.lock().expect("handles").push(handle);
            Ok(huabridge_transport::boxed(transport))
        }
    };
    let profile = DeviceProfile::watch_fit_4();
    let account = account();
    let mut progress = Vec::new();
    let mut notices = Vec::new();
    let mut attempt = TestPairConnect {
        profile: &profile,
        store: &store,
        account: &account,
    };
    let mut announce = |message: &str| notices.push(message.to_owned());

    let mut session = pair_recovering(
        &mut open,
        &store,
        &account,
        Some(SIM_ADDRESS),
        &mut progress,
        &mut attempt,
        &mut announce,
    )
    .await
    .expect("the one rebind succeeds");

    assert_eq!(opens.load(Ordering::SeqCst), 2, "never a third attempt");
    assert_eq!(store.backups(), vec!["stale".to_owned()]);
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("backing up the old record"));
    assert_eq!(session.pairing_intent_name(), "firstBind");
    assert!(watch_is_bound(&handles, 1));
    assert_eq!(
        handles.lock().expect("handles")[0].state(),
        PeerState::Unbound,
        "the first watch refused and forgot the token"
    );

    let lifecycle = CredentialLifecycle::new(&store);
    let verified = lifecycle
        .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
        .expect("verified")
        .expect("a new verified credential");
    // The simulator issues its documented fixed test token on a first bind, so the recovery
    // replaces the stale record with that token rather than a random one.
    assert_eq!(verified, AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()));
    assert_eq!(verified.as_bytes().len(), 32);
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending")
            .is_none()
    );
    assert_eq!(
        lifecycle
            .client_identity(Some(SIM_ADDRESS))
            .expect("identity"),
        Some(client_identity()),
        "the recovery keeps the client identity"
    );
    session.close().await;
}

/// Without a verified credential the same refusal is not a stale pairing: nothing is backed up.
#[tokio::test]
async fn a_step_one_refusal_with_a_pending_credential_is_not_stale() {
    let store = store_with_pending();
    let before = store
        .read(CredentialSlot::PendingAuthCredential, Some(SIM_ADDRESS))
        .expect("read pending");
    let opens = Arc::new(AtomicU32::new(0));
    let opens_for_open = Arc::clone(&opens);
    let mut open = move || {
        opens_for_open.fetch_add(1, Ordering::SeqCst);
        async move {
            let (transport, _watch) = SimTransport::start(
                SimConfig::for_scenario(Scenario::ForgottenStep1).with_intent(Intent::Pair),
            )?;
            Ok(huabridge_transport::boxed(transport))
        }
    };
    let profile = DeviceProfile::watch_fit_4();
    let account = account();
    let mut progress = Vec::new();
    let mut attempt = TestPairConnect {
        profile: &profile,
        store: &store,
        account: &account,
    };
    let mut announce = |_message: &str| {};

    let error = pair_recovering(
        &mut open,
        &store,
        &account,
        Some(SIM_ADDRESS),
        &mut progress,
        &mut attempt,
        &mut announce,
    )
    .await
    .expect_err("the watch refused the pending token");

    assert_eq!(
        error,
        ConnectError::Authentication(huabridge_session::connect::AuthError::Classic(
            huabridge_proto::auth::hichain_classic::ClassicError::PeerRefused {
                step: 1,
                code: -1,
                reason: None,
            }
        ))
    );
    assert_eq!(
        opens.load(Ordering::SeqCst),
        1,
        "pending-only never retries"
    );
    assert!(store.backups().is_empty());
    assert_eq!(
        store
            .read(CredentialSlot::PendingAuthCredential, Some(SIM_ADDRESS))
            .expect("read pending"),
        before
    );
}

#[tokio::test]
async fn pair_backs_up_and_rebinds_a_watch_that_forgot_the_token() {
    let store = store_with_stale_verified_token();
    let handles = Arc::new(Mutex::new(Vec::<SimWatchHandle>::new()));
    let opens = Arc::new(AtomicU32::new(0));
    let handles_for_open = Arc::clone(&handles);
    let opens_for_open = Arc::clone(&opens);
    let mut open = move || {
        let attempt = opens_for_open.fetch_add(1, Ordering::SeqCst) + 1;
        // The first link is the bound watch that rejects us; the watch a reset leaves behind is
        // unbound, which the simulator models with `first-bind`.
        let scenario = if attempt == 1 {
            Scenario::Default
        } else {
            Scenario::FirstBind
        };
        let handles = Arc::clone(&handles_for_open);
        async move {
            let (transport, handle) =
                SimTransport::start(SimConfig::for_scenario(scenario).with_intent(Intent::Pair))?;
            handles.lock().expect("handles").push(handle);
            Ok(huabridge_transport::boxed(transport))
        }
    };
    let profile = DeviceProfile::watch_fit_4();
    let account = account();
    let mut progress = Vec::new();
    let mut notices = Vec::new();
    let mut attempt = TestPairConnect {
        profile: &profile,
        store: &store,
        account: &account,
    };
    let mut announce = |message: &str| notices.push(message.to_owned());

    let mut session = pair_recovering(
        &mut open,
        &store,
        &account,
        Some(SIM_ADDRESS),
        &mut progress,
        &mut attempt,
        &mut announce,
    )
    .await
    .expect("the one rebind succeeds");

    assert_eq!(opens.load(Ordering::SeqCst), 2);
    assert_eq!(store.backups(), vec!["stale".to_owned()]);
    assert_eq!(notices.len(), 1);
    assert!(notices[0].contains("backing up the old record"));
    assert_eq!(session.pairing_intent_name(), "firstBind");
    assert!(watch_is_bound(&handles, 1));
    assert!(watch_is_bound(&handles, 0));

    let lifecycle = CredentialLifecycle::new(&store);
    let verified = lifecycle
        .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
        .expect("verified")
        .expect("a new verified credential");
    assert_ne!(verified, AuthToken::new(vec![0x11; 32]));
    assert_eq!(verified.as_bytes().len(), 32);
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending")
            .is_none()
    );
    assert_eq!(
        lifecycle
            .client_identity(Some(SIM_ADDRESS))
            .expect("identity"),
        Some(client_identity())
    );

    // The new token is the one this watch accepts: a following read reconnects with it.
    let mut token = [0_u8; 32];
    token.copy_from_slice(verified.as_bytes());
    let config = SimConfig {
        stored_token: token,
        ..SimConfig::for_scenario(Scenario::Default)
    }
    .with_intent(Intent::Fetch(Area::Capabilities));
    let (transport, follow_watch) = SimTransport::start(config).expect("start follow-up watch");
    let mut follow = connect_with(
        transport,
        &profile,
        &store,
        &account,
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect("reconnect with the new credential");
    assert_eq!(follow.pairing_intent_name(), "reconnect");
    assert!(follow_watch.violations().is_empty());
    follow.close().await;
    session.close().await;
}

fn watch_is_bound(handles: &Mutex<Vec<SimWatchHandle>>, index: usize) -> bool {
    handles
        .lock()
        .expect("handles")
        .get(index)
        .is_some_and(|handle| handle.state() == PeerState::Bound)
}

#[tokio::test]
async fn a_failed_rebind_ends_after_the_second_attempt() {
    let store = store_with_stale_verified_token();
    let opens = Arc::new(AtomicU32::new(0));
    let opens_for_open = Arc::clone(&opens);
    let mut open = move || {
        let attempt = opens_for_open.fetch_add(1, Ordering::SeqCst) + 1;
        async move {
            if attempt == 1 {
                let (transport, _watch) = SimTransport::start(
                    SimConfig::for_scenario(Scenario::Default).with_intent(Intent::Pair),
                )?;
                Ok(huabridge_transport::boxed(transport))
            } else {
                Err(TransportError::Failed("no second link".to_owned()))
            }
        }
    };
    let profile = DeviceProfile::watch_fit_4();
    let account = account();
    let mut progress = Vec::new();
    let mut attempt = TestPairConnect {
        profile: &profile,
        store: &store,
        account: &account,
    };
    let mut announce = |_message: &str| {};

    let error = pair_recovering(
        &mut open,
        &store,
        &account,
        Some(SIM_ADDRESS),
        &mut progress,
        &mut attempt,
        &mut announce,
    )
    .await
    .expect_err("the second open fails");

    assert_eq!(
        error,
        ConnectError::Transport(TransportError::Failed("no second link".to_owned()))
    );
    assert_eq!(opens.load(Ordering::SeqCst), 2, "never a third attempt");
    assert_eq!(store.backups(), vec!["stale".to_owned()]);
    let lifecycle = CredentialLifecycle::new(&store);
    assert!(
        lifecycle
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("verified")
            .is_none()
    );
    assert!(
        lifecycle
            .pending_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("pending")
            .is_none()
    );
    // The backup stays and the identity is untouched, so the next `pair` starts a first bind.
    assert_eq!(
        lifecycle
            .client_identity(Some(SIM_ADDRESS))
            .expect("identity"),
        Some(client_identity())
    );
}

#[tokio::test]
async fn a_reconnect_timeout_never_backs_up_or_deletes() {
    let store = store_with_verified();
    let opens = Arc::new(AtomicU32::new(0));
    let opens_for_open = Arc::clone(&opens);
    let mut open = move || {
        opens_for_open.fetch_add(1, Ordering::SeqCst);
        async move {
            let (transport, _watch) = SimTransport::start(
                SimConfig::for_scenario(Scenario::PhoneBusy).with_intent(Intent::Pair),
            )?;
            Ok(huabridge_transport::boxed(transport))
        }
    };
    let profile = DeviceProfile::watch_fit_4();
    let account = account();
    let mut progress = Vec::new();
    let mut attempt = TestPairConnect {
        profile: &profile,
        store: &store,
        account: &account,
    };
    let mut announce = |_message: &str| {};

    let error = pair_recovering(
        &mut open,
        &store,
        &account,
        Some(SIM_ADDRESS),
        &mut progress,
        &mut attempt,
        &mut announce,
    )
    .await
    .expect_err("the watch never answers");

    assert_eq!(
        error,
        ConnectError::Timeout {
            stage: ConnectStage::LinkParameters
        }
    );
    assert_eq!(opens.load(Ordering::SeqCst), 1);
    assert!(store.backups().is_empty());
    assert_eq!(
        CredentialLifecycle::new(&store)
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("verified"),
        Some(AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()))
    );
}

#[tokio::test]
async fn a_rejected_pending_credential_is_never_retired() {
    let store = MemoryStore::new();
    CredentialLifecycle::new(&store)
        .begin_registration(
            &AuthToken::new(vec![0x11; 32]),
            ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&fit4_mode()),
        )
        .expect("register pending");
    let before = store
        .read(CredentialSlot::PendingAuthCredential, Some(SIM_ADDRESS))
        .expect("read pending");
    let opens = Arc::new(AtomicU32::new(0));
    let opens_for_open = Arc::clone(&opens);
    let mut open = move || {
        opens_for_open.fetch_add(1, Ordering::SeqCst);
        async move {
            let (transport, _watch) = SimTransport::start(
                SimConfig::for_scenario(Scenario::ResumeBind).with_intent(Intent::Pair),
            )?;
            Ok(huabridge_transport::boxed(transport))
        }
    };
    let profile = DeviceProfile::watch_fit_4();
    let account = account();
    let mut progress = Vec::new();
    let mut attempt = TestPairConnect {
        profile: &profile,
        store: &store,
        account: &account,
    };
    let mut announce = |_message: &str| {};

    let error = pair_recovering(
        &mut open,
        &store,
        &account,
        Some(SIM_ADDRESS),
        &mut progress,
        &mut attempt,
        &mut announce,
    )
    .await
    .expect_err("the watch holds a different pending token");

    assert_eq!(
        error,
        ConnectError::Authentication(huabridge_session::connect::AuthError::Classic(
            huabridge_proto::auth::hichain_classic::ClassicError::PeerProofRejected
        ))
    );
    assert_eq!(
        opens.load(Ordering::SeqCst),
        1,
        "pending-only never retries"
    );
    assert!(store.backups().is_empty());
    assert_eq!(
        store
            .read(CredentialSlot::PendingAuthCredential, Some(SIM_ADDRESS))
            .expect("read pending"),
        before
    );
    assert!(
        CredentialLifecycle::new(&store)
            .verified_credential(ACCOUNT, Some(SIM_ADDRESS))
            .expect("verified")
            .is_none()
    );
}

/// The observed Fit 4 capability map for one intent.
fn fit4_config(intent: Intent) -> SimConfig {
    SimConfig::for_scenario(Scenario::Default).with_intent(intent)
}

/// Runs one connect with the options the closure adjusts.
async fn connect_session<F>(
    config: SimConfig,
    intent: SessionIntent,
    configure: F,
) -> (Result<AuthenticatedSession, ConnectError>, SimWatchHandle)
where
    F: FnOnce(ConnectOptions<'static>) -> ConnectOptions<'static>,
{
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let result = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        configure(options(intent)),
    )
    .await;
    (result, watch)
}

/// Every authenticated connection submits `1a/05` after capability discovery and before the
/// intent's first command; that is what keeps the Fit 4 from cutting it at about 26 s
/// (`docs/data/fit4-observed.md` quirk 8).
#[tokio::test]
async fn the_account_is_submitted_by_default_after_discovery() {
    let (result, watch) = connect_session(
        fit4_config(Intent::Fetch(Area::Capabilities)),
        SessionIntent::Fetch(Area::Capabilities),
        |options| options,
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    assert_eq!(
        watch.served_commands(),
        &[(0x01, 0x02), (0x01, 0x03), (0x01, 0x37), (0x1a, 0x05)],
        "discovery, then the account command"
    );
    assert_eq!(
        session.account_report().map(|report| report.response),
        Some(AccountResponse::ReceivedButUnclassified)
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// The diagnostic switch turns the submission off; a read connection then sends discovery only.
#[tokio::test]
async fn the_account_submission_can_be_turned_off_for_diagnostics() {
    let (result, watch) = connect_session(
        fit4_config(Intent::Fetch(Area::Capabilities)),
        SessionIntent::Fetch(Area::Capabilities),
        |options| options.with_submit_account(false),
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    assert_eq!(
        watch.served_commands(),
        &[(0x01, 0x02), (0x01, 0x03), (0x01, 0x37)],
        "no account command when the switch is off"
    );
    assert_eq!(session.account_report(), None);
    session.close().await;
}
