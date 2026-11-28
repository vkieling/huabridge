#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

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

use huabridge_devices::{DeviceProfile, Support};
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
use huabridge_sim::engine::{AuthPushes, DEFAULT_STORED_TOKEN, MainDeviceModel, SimConfig};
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
async fn gadgetbridge_default_quirks_authenticate_and_stay_off() {
    // An unverified model uses Quirks::NONE. The changed auth handling (NUL-tolerant JSON and
    // operation-code matching for the result frame) is deliberately general, so the Gadgetbridge
    // path still authenticates without any Fit 4 profile flag.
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
    .expect("a Gadgetbridge-default profile authenticates");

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
    assert_ne!(verified, AuthToken::new(DEFAULT_STORED_TOKEN.to_vec()));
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

/// The main-device model the live watch showed: both gates set, ready to accept the declaration.
fn main_device_config(intent: Intent) -> SimConfig {
    SimConfig::for_scenario(Scenario::Default)
        .with_intent(intent)
        .with_main_device(MainDeviceModel::FIT4)
}

async fn connect_main_device(
    config: SimConfig,
    intent: SessionIntent,
    switch: bool,
) -> (Result<AuthenticatedSession, ConnectError>, SimWatchHandle) {
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let result = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        options(intent).with_experiment_main_device(switch),
    )
    .await;
    (result, watch)
}

/// Waits until the virtual watch has processed the fire-and-forget `01/3e`.
///
/// The declaration is sent without a reply, so `connect_with` returns before the engine has
/// necessarily read those bytes; the watch's own record is the fence the ordering assertions need.
async fn await_phone_info(watch: &SimWatchHandle) {
    for _ in 0..200 {
        if watch.phone_info_answer().is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the phone-info answer never reached the virtual watch");
}

async fn await_declaration(watch: &SimWatchHandle) {
    for _ in 0..200 {
        if watch.main_device_declaration().is_some() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the main-device declaration never reached the virtual watch");
}

/// With the switch off, a watch that advertises bits 109/182 still receives no declaration: the
/// experiment changes nothing by accident.
#[tokio::test]
async fn the_main_device_switch_off_sends_no_declaration() {
    let (result, watch) = connect_main_device(
        main_device_config(Intent::Fetch(Area::Capabilities)),
        SessionIntent::Fetch(Area::Capabilities),
        false,
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    assert!(
        session
            .capabilities()
            .capabilities
            .has_bit(ExpandedCapability::MULTI_DEVICE),
        "the virtual watch advertises bit 109 with the model armed"
    );
    assert!(
        session
            .capabilities()
            .capabilities
            .has_bit(ExpandedCapability::REVERSE_CAPABILITIES)
    );
    assert_eq!(
        watch.served_commands(),
        &[(0x01, 0x02), (0x01, 0x03), (0x01, 0x37), (0x1a, 0x05)],
        "capability discovery and the account submission only"
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// With the switch on, `01/3f` then `01/3e` follow capability discovery, in Gadgetbridge's order.
#[tokio::test]
async fn the_main_device_declaration_follows_capability_discovery() {
    let (result, watch) = connect_main_device(
        main_device_config(Intent::Fetch(Area::Capabilities)),
        SessionIntent::Fetch(Area::Capabilities),
        true,
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    await_declaration(&watch).await;
    assert_eq!(
        watch.served_commands(),
        &[
            (0x01, 0x02),
            (0x01, 0x03),
            (0x01, 0x37),
            (0x1a, 0x05),
            (0x01, 0x3f),
            (0x01, 0x3e),
        ],
        "discovery, the account, then reverse capabilities, then the main-device declaration"
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// Each declaration is gated by its own discovered bit.
#[tokio::test]
async fn a_watch_without_the_multi_device_bit_gets_no_set_up_device_status() {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_intent(Intent::Fetch(Area::Capabilities))
        .with_main_device(MainDeviceModel::FIT4.without_multi_device());
    let (result, watch) =
        connect_main_device(config, SessionIntent::Fetch(Area::Capabilities), true).await;
    let mut session = result.expect("reconnect succeeds");
    assert_eq!(
        watch.served_commands(),
        &[
            (0x01, 0x02),
            (0x01, 0x03),
            (0x01, 0x37),
            (0x1a, 0x05),
            (0x01, 0x3f),
        ],
        "bit 182 is set, bit 109 is not"
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// The reverse-capabilities gate works on its own too.
#[tokio::test]
async fn a_watch_without_the_reverse_capabilities_bit_gets_no_reverse_capabilities() {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_intent(Intent::Fetch(Area::Capabilities))
        .with_main_device(MainDeviceModel::FIT4.without_reverse_capabilities());
    let (result, watch) =
        connect_main_device(config, SessionIntent::Fetch(Area::Capabilities), true).await;
    let mut session = result.expect("reconnect succeeds");
    await_declaration(&watch).await;
    assert_eq!(
        watch.served_commands(),
        &[
            (0x01, 0x02),
            (0x01, 0x03),
            (0x01, 0x37),
            (0x1a, 0x05),
            (0x01, 0x3e),
        ],
        "bit 109 is set, bit 182 is not"
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// The experiment sends the name the caller passes through `with_watch_name`, not the profile.
#[tokio::test]
async fn the_declaration_carries_the_caller_supplied_watch_name() {
    let (transport, watch) = SimTransport::start(main_device_config(Intent::Fetch(Area::Device)))
        .expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        options(SessionIntent::Fetch(Area::Device))
            .with_experiment_main_device(true)
            .with_watch_name("SIM WATCH FIT 4-TEST"),
    )
    .await
    .expect("reconnect succeeds");
    await_declaration(&watch).await;
    let declaration = watch
        .main_device_declaration()
        .expect("the declaration reached the watch");
    assert_eq!(declaration.relationship, 1, "1 = main device");
    assert_eq!(declaration.name, "SIM WATCH FIT 4-TEST");
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// Without a caller-supplied name the declaration falls back to the profile's display name.
#[tokio::test]
async fn the_declaration_falls_back_to_the_profile_name() {
    let (transport, watch) = SimTransport::start(main_device_config(Intent::Fetch(Area::Device)))
        .expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        options(SessionIntent::Fetch(Area::Device)).with_experiment_main_device(true),
    )
    .await
    .expect("reconnect succeeds");
    await_declaration(&watch).await;
    assert_eq!(
        watch
            .main_device_declaration()
            .map(|declaration| declaration.name),
        Some(DeviceProfile::watch_fit_4().display_name)
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// The `01/10` answer Gadgetbridge sends for [`huabridge_sim::engine::PHONE_INFO_TAGS`].
///
/// Hand-computed from `DeviceConfig.PhoneInfo.Request`: `02`/`04` empty, `08` = "14", `11` = the
/// int 1600103320, `15` empty, `16` = `00`; `00` and `0f` are skipped.
const PHONE_INFO_REPLY: [u8; 19] = [
    0x02, 0x00, 0x04, 0x00, 0x08, 0x02, 0x31, 0x34, 0x11, 0x04, 0x5f, 0x5f, 0xa3, 0x98, 0x15, 0x00,
    0x16, 0x01, 0x00,
];

/// The watch asks for phone information after the declaration; the host answers with Gadgetbridge's
/// forced values while its own device request is still outstanding.
#[tokio::test]
async fn the_phone_info_request_is_answered_while_a_request_waits() {
    let (result, watch) = connect_main_device(
        main_device_config(Intent::Fetch(Area::Device)),
        SessionIntent::Fetch(Area::Device),
        true,
    )
    .await;
    let mut session = result.expect("reconnect succeeds");

    // Reading the watch's messages is what lets the answer happen: the push batch follows the
    // declaration, and the channel answers `01/10` inside this wait.
    let payload = huabridge_proto::codec::device::product_information_request_payload();
    let reply = session
        .request(huabridge_session::channel::EncryptedRequest::new(
            huabridge_proto::codec::device::SERVICE,
            huabridge_proto::codec::device::PRODUCT_INFORMATION_COMMAND,
            &payload,
        ))
        .await
        .expect("the device read still answers");
    assert!(reply.payload.len() > 3);

    await_phone_info(&watch).await;
    let answer = watch
        .phone_info_answer()
        .expect("the host answered the watch's phone-info request");
    assert_eq!(answer.payload, PHONE_INFO_REPLY);
    assert!(watch.served_commands().contains(&(0x01, 0x10)));
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// An ack-only `01/10` needs no answer: the host stays silent and the session continues.
#[tokio::test]
async fn an_ack_only_phone_info_gets_no_reply() {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_intent(Intent::Fetch(Area::Device))
        .with_main_device(MainDeviceModel::FIT4.with_phone_info_ack());
    let (result, watch) =
        connect_main_device(config, SessionIntent::Fetch(Area::Device), true).await;
    let mut session = result.expect("reconnect succeeds");
    let payload = huabridge_proto::codec::device::product_information_request_payload();
    session
        .request(huabridge_session::channel::EncryptedRequest::new(
            huabridge_proto::codec::device::SERVICE,
            huabridge_proto::codec::device::PRODUCT_INFORMATION_COMMAND,
            &payload,
        ))
        .await
        .expect("the device read still answers");
    assert!(
        watch.phone_info_answer().is_none(),
        "an ack is not a request"
    );
    assert!(!watch.served_commands().contains(&(0x01, 0x10)));
    assert!(watch.violations().is_empty());
    session.close().await;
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

/// The observed Fit 4 map plus the main-device bits, so the init queue's gates can be exercised.
fn gb_init_config(intent: Intent) -> SimConfig {
    SimConfig::for_scenario(Scenario::Default)
        .with_intent(intent)
        .with_main_device(MainDeviceModel::FIT4.without_phone_info())
}

/// Runs one connect with the experiment switches the closure sets.
async fn connect_experiment<F>(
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

/// With the init switch off, the watch gets capability discovery and the default account
/// submission: nothing else changes by accident.
#[tokio::test]
async fn the_init_switch_off_sends_discovery_and_the_account_only() {
    let (result, watch) = connect_experiment(
        gb_init_config(Intent::Fetch(Area::Capabilities)),
        SessionIntent::Fetch(Area::Capabilities),
        |options| options,
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    assert_eq!(
        watch.served_commands(),
        &[(0x01, 0x02), (0x01, 0x03), (0x01, 0x37), (0x1a, 0x05)],
        "capability discovery, then the account submission"
    );
    assert!(watch.account_submitted());
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// Every authenticated connection submits `1a/05` after capability discovery and before the
/// intent's first command; that is what keeps the Fit 4 from cutting it at about 26 s
/// (`docs/data/fit4-observed.md` quirk 8).
#[tokio::test]
async fn the_account_is_submitted_by_default_after_discovery() {
    let (result, watch) = connect_experiment(
        gb_init_config(Intent::Fetch(Area::Capabilities)),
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
    let (result, watch) = connect_experiment(
        gb_init_config(Intent::Fetch(Area::Capabilities)),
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

/// The init queue keeps Gadgetbridge's order and its gates on the observed map (no bit 56, no
/// service `0x03`, no bit 52).
#[tokio::test]
async fn the_init_experiment_runs_gadgetbridges_queue_in_order() {
    let (result, watch) = connect_experiment(
        gb_init_config(Intent::Fetch(Area::Capabilities)).with_experiment_gb_init(true),
        SessionIntent::Fetch(Area::Capabilities),
        |options| options.with_experiment_gb_init(true),
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    await_declaration(&watch).await;
    assert_eq!(
        watch.served_commands(),
        &[
            (0x01, 0x02),
            (0x01, 0x03),
            (0x01, 0x37),
            (0x1a, 0x05),
            (0x01, 0x31),
            (0x01, 0x30),
            (0x01, 0x3f),
            (0x01, 0x3e),
            (0x01, 0x12),
            (0x01, 0x3d),
            (0x01, 0x35),
            (0x01, 0x1d),
            (0x02, 0x02),
            (0x27, 0x01),
            (0x2a, 0x06),
            (0x01, 0x21),
            (0x25, 0x04),
            (0x25, 0x0d),
            (0x17, 0x15),
            (0x08, 0x03),
            (0x08, 0x04),
        ],
        "Gadgetbridge's initializeDynamicServices order, gated"
    );
    assert!(
        !watch.served_commands().contains(&(0x01, 0x3c)),
        "bit 56 is not set, so the dual-channel probe is skipped"
    );
    assert!(
        !watch.served_commands().contains(&(0x02, 0x05)),
        "Gadgetbridge's prompt-push gate reads a byte only that reply stores, so a first run skips it"
    );
    assert!(
        !watch.served_commands().contains(&(0x03, 0x02)),
        "the observed watch does not advertise service 0x03"
    );
    assert!(
        !watch.served_commands().contains(&(0x09, 0x15)),
        "bit 52 and an OTA software version are both required"
    );
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// A watch without the account commands or the declaration bits gets neither, and the reads that
/// pass their gates still run.
#[tokio::test]
async fn the_init_experiment_skips_the_steps_whose_gates_fail() {
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_intent(Intent::Fetch(Area::Capabilities))
        .with_experiment_gb_init(true);
    let (result, watch) = connect_experiment(
        config,
        SessionIntent::Fetch(Area::Capabilities),
        |options| options.with_experiment_gb_init(true),
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    for command in [(0x01, 0x3f), (0x01, 0x3e), (0x01, 0x3d), (0x01, 0x3c)] {
        assert!(
            !watch.served_commands().contains(&command),
            "{:02x}/{:02x} needs an expanded bit this watch does not set",
            command.0,
            command.1
        );
    }
    for command in [(0x01, 0x31), (0x01, 0x30), (0x01, 0x12), (0x01, 0x35)] {
        assert!(
            watch.served_commands().contains(&command),
            "{:02x}/{:02x} is advertised and must be sent",
            command.0,
            command.1
        );
    }
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// With the init queue on, the default submission stays the only account command: the chain does
/// not send it twice.
#[tokio::test]
async fn the_init_experiment_uses_the_default_account_submission() {
    let (result, watch) = connect_experiment(
        gb_init_config(Intent::Fetch(Area::Capabilities)).with_experiment_gb_init(true),
        SessionIntent::Fetch(Area::Capabilities),
        |options| options.with_experiment_gb_init(true),
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    await_declaration(&watch).await;
    assert_eq!(
        watch
            .served_commands()
            .iter()
            .filter(|command| **command == (0x1a, 0x05))
            .count(),
        1,
        "exactly one account submission"
    );
    session.close().await;
}

/// With the main-device switch on too, the declaration is sent once, by that experiment.
#[tokio::test]
async fn the_init_experiment_does_not_repeat_the_declaration() {
    let (result, watch) = connect_experiment(
        gb_init_config(Intent::Fetch(Area::Capabilities)).with_experiment_gb_init(true),
        SessionIntent::Fetch(Area::Capabilities),
        |options| {
            options
                .with_experiment_main_device(true)
                .with_experiment_gb_init(true)
        },
    )
    .await;
    let mut session = result.expect("reconnect succeeds");
    await_declaration(&watch).await;
    for command in [(0x01, 0x3f), (0x01, 0x3e)] {
        assert_eq!(
            watch
                .served_commands()
                .iter()
                .filter(|served| **served == command)
                .count(),
            1,
            "{:02x}/{:02x} must be sent once",
            command.0,
            command.1
        );
    }
    session.close().await;
}

/// `pair` submits the account itself, so neither the default submission nor the init switch adds
/// a second copy.
#[tokio::test]
async fn the_init_experiment_leaves_the_pairs_account_submission_alone() {
    let (result, watch) = connect_experiment(
        gb_init_config(Intent::Pair).with_experiment_gb_init(true),
        SessionIntent::Pair(BindConsent::Confirmed),
        |options| options.with_experiment_gb_init(true),
    )
    .await;
    let mut session = result.expect("pair succeeds");
    await_declaration(&watch).await;
    assert_eq!(
        watch
            .served_commands()
            .iter()
            .filter(|command| **command == (0x1a, 0x05))
            .count(),
        1,
        "pair's own account submission stays the only one"
    );
    session.close().await;
}

/// A step the watch never answers costs the 2 s init timeout and nothing else: the channel stays
/// open and the chain continues.
#[tokio::test]
async fn a_timed_out_init_step_keeps_the_connection_and_the_chain() {
    let config = gb_init_config(Intent::Fetch(Area::Capabilities))
        .with_experiment_gb_init(true)
        .without_answer(0x01, 0x30);
    let (result, watch) = connect_experiment(
        config,
        SessionIntent::Fetch(Area::Capabilities),
        |options| options.with_experiment_gb_init(true),
    )
    .await;
    let mut session = result.expect("the connection survives the unanswered step");
    await_declaration(&watch).await;
    let served = watch.served_commands();
    let position = served
        .iter()
        .position(|command| *command == (0x01, 0x30))
        .expect("01/30 was sent");
    assert_eq!(
        served.get(position + 1),
        Some(&(0x01, 0x3f)),
        "the chain moves on after the timeout"
    );
    assert!(served.contains(&(0x08, 0x04)), "the last step still runs");
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// Opens one write session with the identity check and an optional product-model override.
async fn connect_write_identity(
    product_model: Option<&str>,
) -> (AuthenticatedSession, SimWatchHandle) {
    let mut config = SimConfig::for_scenario(Scenario::Default).with_intent(Intent::UploadMusic);
    if let Some(model) = product_model {
        config = config.with_product_model(model);
    }
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let store = store_with_verified();
    let session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::UploadMusic).with_identity_check(true),
    )
    .await
    .expect("reconnect succeeds");
    (session, watch)
}

/// A real Fit 4 simulator reports its own identity, so the verified write tier survives.
#[tokio::test]
async fn the_fit4_sim_confirms_the_verified_write_identity() {
    let (mut session, watch) = connect_write_identity(None).await;
    assert_eq!(
        session.reported_product_model(),
        Some(huabridge_sim::SimModel::WatchFit4.product_model())
    );
    assert!(
        watch.served_commands().contains(&(0x01, 0x07)),
        "the write session reads the product model"
    );
    let identity = huabridge_devices::registry::write_identity(
        session.profile(),
        session.reported_product_model(),
    );
    assert_eq!(identity.support, Support::Verified);
    assert!(identity.reason.is_none());
    assert!(watch.violations().is_empty());
    session.close().await;
}

/// The same Fit 4 name with a different reported model is the spoofing case: no verified writes.
#[tokio::test]
async fn a_fit4_name_with_another_reported_model_never_gets_verified_writes() {
    let other = huabridge_sim::SimModel::MagicWatch2.product_model();
    let (mut session, watch) = connect_write_identity(Some(other)).await;
    assert_eq!(session.reported_product_model(), Some(other));
    let identity = huabridge_devices::registry::write_identity(
        session.profile(),
        session.reported_product_model(),
    );
    assert_eq!(
        identity.support,
        Support::Unverified,
        "a Fit 4 Bluetooth name cannot grant writes for a MagicWatch 2 identity"
    );
    assert!(identity.reason.is_some());
    assert!(watch.violations().is_empty());
    session.close().await;
}
