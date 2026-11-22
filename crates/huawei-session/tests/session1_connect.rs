#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! End-to-end session tests against the virtual Watch Fit 4.
//!
//! Every scenario runs `huawei_session::connect` over `huawei_sim::SimTransport`, so the whole
//! sequence from `docs/fit4-connection-flow.md` is exercised offline: link parameters, device
//! status, negotiation, HiChain classic authentication, encrypted capability discovery and the
//! account command. The simulator's policy is narrowed to the intent under test, and
//! `violations()` must stay empty.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huawei_devices::DeviceProfile;
use huawei_proto::auth::path::{AuthPath, AuthenticationMode};
use huawei_proto::codec::capabilities::ExpandedCapability;
use huawei_proto::crypto::primitives::AuthToken;
use huawei_proto::frame::{FrameDecoder, encode as encode_frames};
use huawei_proto::message::Message;
use huawei_proto::policy::{Area, Intent};
use huawei_proto::tlv::{Tlv, TlvField};
use huawei_session::account::Account;
use huawei_session::clock::Clock;
use huawei_session::connect::{
    AccountResponse, BindConsent, ConnectError, ConnectOptions, ConnectStage, ProgressEvent,
    SessionIntent,
};
use huawei_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huawei_sim::engine::{DEFAULT_STORED_TOKEN, SimConfig};
use huawei_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};
use huawei_sim::{PeerState, Scenario};
use huawei_transport::{Transport, TransportError};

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
/// on `huawei-store`).
#[derive(Default)]
struct MemoryStore(Mutex<HashMap<RecordKey, Vec<u8>>>);

impl MemoryStore {
    fn new() -> Self {
        Self::default()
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

fn simulator(scenario: Scenario, intent: Intent) -> (Fit4Negotiation, SimWatchHandle) {
    let (transport, watch) =
        SimTransport::start(SimConfig::for_scenario(scenario).with_intent(intent))
            .expect("start simulator");
    (Fit4Negotiation(transport), watch)
}

/// Adds the `01/33` echo the real Fit 4 sends.
///
/// `docs/fit4-connection-flow.md` step 3 records that the reply selects classic HiChain through
/// Gadgetbridge's XOR rule; that needs tag `01` = `04` (the requested auth mode) in the reply,
/// which the simulator omits today. While the simulator is unfixed (see the lane report's
/// contract request), this wrapper adds the missing echo only for an unpatched `01/33` reply, so
/// it becomes a no-op once `huawei-sim` sends it.
struct Fit4Negotiation(SimTransport);

impl Transport for Fit4Negotiation {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        self.0.write(bytes).await
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        let chunk = self.0.read().await?;
        Some(patch_negotiation_reply(&chunk).unwrap_or(chunk))
    }

    async fn close(&mut self) {
        self.0.close().await;
    }
}

fn patch_negotiation_reply(chunk: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = FrameDecoder::new();
    let messages = decoder.push(chunk).ok()?;
    let [message] = messages.as_slice() else {
        return None;
    };
    if (message.service, message.command) != (0x01, 0x33) {
        return None;
    }
    let tlv = Tlv::parse(&message.payload).ok()?;
    if tlv.first(0x01).is_some() {
        return None;
    }
    let mut fields: Vec<TlvField> = tlv
        .fields()
        .iter()
        .map(|field| TlvField::new(field.tag, field.value.clone()))
        .collect();
    fields.insert(0, TlvField::new(0x01, vec![0x04]));
    let patched = Message::new(0x01, 0x33, Tlv::encode(&fields));
    encode_frames(&patched, 244)
        .ok()
        .map(|frames| frames.concat())
}

fn options(intent: SessionIntent) -> ConnectOptions<'static> {
    ConnectOptions::new(intent, clock())
        .with_device_address(SIM_ADDRESS)
        .with_timeout(Duration::from_secs(5))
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
    let mut session = huawei_session::connect::connect_with(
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
        huawei_devices::quirks::Quirks::WATCH_FIT_4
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
        huawei_session::capabilities::discover_for_pairing(session.channel_mut(), &profile)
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
async fn first_bind_with_confirmation_uses_the_pin_and_promotes() {
    let (transport, watch) = simulator(Scenario::FirstBind, Intent::Pair);
    let store = MemoryStore::new();
    let mut session = huawei_session::connect::connect_with(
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
    let mut session = huawei_session::connect::connect_with(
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
    let error = huawei_session::connect::connect_with(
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
        ConnectError::Authentication(huawei_session::connect::AuthError::Classic(
            huawei_proto::auth::hichain_classic::ClassicError::PeerProofRejected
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
    let result = huawei_session::connect::connect_with(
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
    let error = huawei_session::connect::connect_with(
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
    let mut session = huawei_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Capabilities)),
    )
    .await
    .expect("reconnect over a chunked link");
    assert_eq!(session.pairing_intent_name(), "reconnect");
    assert_eq!(session.account_report(), None);
    assert!(watch.violations().is_empty());
    session.close().await;
}

#[tokio::test]
async fn fetch_without_a_verified_credential_fails_before_authentication() {
    let (transport, watch) = simulator(Scenario::Default, Intent::Fetch(Area::Capabilities));
    let store = MemoryStore::new();
    let error = huawei_session::connect::connect_with(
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
    let error = huawei_session::connect::connect_with(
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
    let error = huawei_session::connect::connect_with(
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
    let error = huawei_session::connect::connect_with(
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
            huawei_session::credentials::CredentialLifecycleError::AccountMismatch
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
    let error = huawei_session::connect::connect_with(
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
            huawei_session::credentials::CredentialLifecycleError::CredentialModeMismatch
        )
    );
    assert!(watch.violations().is_empty());
    assert_eq!(watch.commands_served(), 0);
}

#[tokio::test]
async fn an_unknown_model_reports_fewer_capabilities() {
    let (transport, watch) = simulator(Scenario::UnknownModel, Intent::Fetch(Area::Capabilities));
    let store = store_with_verified();
    let mut session = huawei_session::connect::connect_with(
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

#[tokio::test]
async fn a_data_request_goes_through_the_encrypted_channel() {
    // The product-information read is one of the checks the Fit 4 only answers inside the
    // envelope (`docs/data/fit4-observed.md`).
    let (transport, watch) = simulator(Scenario::Default, Intent::Fetch(Area::Device));
    let store = store_with_verified();
    let mut session = huawei_session::connect::connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        options(SessionIntent::Fetch(Area::Device)),
    )
    .await
    .expect("reconnect");
    let payload = huawei_proto::codec::device::product_information_request_payload();
    let reply = session
        .request(huawei_session::channel::EncryptedRequest::new(
            huawei_proto::codec::device::SERVICE,
            huawei_proto::codec::device::PRODUCT_INFORMATION_COMMAND,
            &payload,
        ))
        .await
        .expect("product information reply");
    let information =
        huawei_proto::codec::device::parse_product_information(&reply.payload).expect("parse");
    assert!(information.product_model.is_some());
    assert!(watch.violations().is_empty());
    session.close().await;
}
