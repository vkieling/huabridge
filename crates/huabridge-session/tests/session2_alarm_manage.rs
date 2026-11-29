#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end event-alarm updates against the virtual Watch Fit 4.
//!
//! The virtual watch keeps every `08/01` item field exactly as received. These tests prove the
//! host reads fresh state first, refuses a stale edit without sending, sends exactly one full-list
//! write, preserves every sibling item (including an unknown tag), and reports an unconfirmed
//! change for a timeout or a readback that disagrees. Nothing retries.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::codec::alarms::repeat_day_numbers;
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::Intent;
use huabridge_session::account::Account;
use huabridge_session::areas::alarms::{
    AlarmState, AlarmUpdateError, AlarmUpdateRequest, update_event_alarm,
    update_event_alarm_with_timeout,
};
use huabridge_session::clock::Clock;
use huabridge_session::connect::connect_with;
use huabridge_session::connect::{ConnectOptions, SessionIntent};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_sim::areas::RESULT_OK;
use huabridge_sim::areas::other::{AlarmWriteModel, EventAlarmModel};
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};

const ACCOUNT: &str = "12345678901234567890";

fn fit4_mode() -> AuthenticationMode {
    AuthenticationMode {
        path: AuthPath::HiChain,
        support_type: 4,
        authentication_mode: 4,
    }
}

type RecordKey = (String, Option<String>);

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

fn store_with_verified() -> MemoryStore {
    let store = MemoryStore::default();
    let lifecycle = CredentialLifecycle::new(&store);
    lifecycle
        .begin_registration(
            &AuthToken::new(huabridge_sim::engine::DEFAULT_STORED_TOKEN.to_vec()),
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

/// Two alarms: the target and a sibling with an unknown tag the client must carry through.
fn alarms() -> Vec<EventAlarmModel> {
    vec![
        EventAlarmModel::new(0, true, 6, 45, 0x1f, "Weekdays")
            .with_extra(0x09, b"target-block".to_vec()),
        EventAlarmModel::new(1, false, 8, 10, 0, "Weekend")
            .with_extra(0x09, b"vendor-block".to_vec()),
    ]
}

fn config() -> SimConfig {
    SimConfig::default()
        .with_intent(Intent::AlarmManage)
        .with_event_alarms(alarms())
}

async fn open_with(
    config: SimConfig,
) -> (
    huabridge_session::connect::AuthenticatedSession,
    SimWatchHandle,
) {
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::AlarmManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");
    (session, watch)
}

fn request() -> AlarmUpdateRequest {
    AlarmUpdateRequest {
        index: 0,
        expected: AlarmState {
            enabled: true,
            hour: 6,
            minute: 45,
            repeat: 0x1f,
        },
        expected_name: Some("Weekdays".to_owned()),
        update: AlarmState {
            enabled: true,
            hour: 7,
            minute: 30,
            repeat: 0x1f,
        },
    }
}

fn command_count(watch: &SimWatchHandle, command: u8) -> usize {
    watch
        .served_commands()
        .into_iter()
        .filter(|served| *served == (0x08, command))
        .count()
}

#[tokio::test]
async fn update_changes_one_alarm_and_preserves_the_sibling_and_unknown_fields() {
    let (mut session, watch) = open_with(config()).await;
    let outcome = update_event_alarm(&mut session, &request())
        .await
        .expect("confirmed alarm change");
    session.close().await;

    assert_eq!(outcome.result_code, Some(RESULT_OK));
    assert_eq!(outcome.alarm.hour, Some(7));
    assert_eq!(outcome.alarm.minute, Some(30));
    assert_eq!(outcome.alarm.enabled, Some(true));
    assert_eq!(outcome.alarm.repeat, Some(0x1f));
    assert_eq!(repeat_day_numbers(0x1f), vec![1, 2, 3, 4, 5]);
    assert_eq!(outcome.alarms.len(), 2);

    let after = watch.event_alarms();
    assert_eq!(after.len(), 2);
    assert_eq!(
        after[1],
        alarms()[1],
        "the sibling item must be byte-for-byte unchanged"
    );
    assert!(
        after[0]
            .fields
            .iter()
            .any(|field| field.tag == 0x09 && field.value == b"target-block"),
        "the changed item's unknown field must be preserved"
    );
    assert_eq!(
        command_count(&watch, 0x03),
        2,
        "read before and after the write"
    );
    assert_eq!(command_count(&watch, 0x01), 1, "exactly one 08/01");
    assert!(watch.violations().is_empty(), "nothing outside the intent");
}

#[tokio::test]
async fn stale_expected_state_sends_nothing() {
    let (mut session, watch) = open_with(config()).await;
    let mut stale = request();
    stale.expected.hour = 7;
    let error = update_event_alarm(&mut session, &stale)
        .await
        .expect_err("stale edit must be refused");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Stale(_)));
    assert!(error.to_string().contains("Nothing was sent"));
    assert_eq!(command_count(&watch, 0x01), 0, "no 08/01 on stale state");
    assert_eq!(watch.event_alarms(), alarms());
}

#[tokio::test]
async fn a_different_name_at_the_target_is_stale() {
    let (mut session, watch) = open_with(config()).await;
    let mut stale = request();
    stale.expected_name = Some("A different alarm".to_owned());
    let error = update_event_alarm(&mut session, &stale)
        .await
        .expect_err("a replaced slot with another name must be stale");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Stale(_)));
    assert!(error.to_string().contains("name differs"));
    assert_eq!(command_count(&watch, 0x01), 0);
    assert_eq!(watch.event_alarms(), alarms());
}

#[tokio::test]
async fn a_duplicate_sibling_index_is_refused_before_the_write() {
    let duplicated = vec![
        alarms()[0].clone(),
        alarms()[1].clone(),
        alarms()[1].clone(),
    ];
    let (mut session, watch) = open_with(config().with_event_alarms(duplicated)).await;
    let error = update_event_alarm(&mut session, &request())
        .await
        .expect_err("a duplicate sibling index is unsafe");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::DuplicateIndex(1)));
    assert_eq!(command_count(&watch, 0x01), 0);
    assert_eq!(command_count(&watch, 0x03), 1);
}

#[tokio::test]
async fn a_watch_refusal_reports_the_code_and_does_not_retry() {
    let (mut session, watch) = open_with(config().with_alarm_write(AlarmWriteModel::Refused)).await;
    let error = update_event_alarm(&mut session, &request())
        .await
        .expect_err("the virtual watch refused");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Refused { .. }));
    assert_eq!(command_count(&watch, 0x01), 1, "one attempt, no retry");
    assert_eq!(
        command_count(&watch, 0x03),
        1,
        "a refusal stops before the readback"
    );
    assert_eq!(watch.event_alarms(), alarms());
}

#[tokio::test]
async fn a_timeout_after_the_write_is_unconfirmed_and_not_retried() {
    let (mut session, watch) =
        open_with(config().with_alarm_write(AlarmWriteModel::TimeoutApplied)).await;
    let error =
        update_event_alarm_with_timeout(&mut session, &request(), Duration::from_millis(50))
            .await
            .expect_err("the virtual watch did not answer");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Unconfirmed { .. }));
    let message = error.to_string();
    assert!(message.contains("could not be confirmed"));
    assert!(message.contains("No automatic retry"));
    assert_eq!(command_count(&watch, 0x01), 1, "one attempt, no retry");
    assert_eq!(
        command_count(&watch, 0x03),
        1,
        "no readback after the timeout"
    );
    // The virtual watch applied it, which is exactly why success must not be claimed.
    assert_eq!(watch.event_alarms()[0].fields[2].value, vec![7, 30]);
}

#[tokio::test]
async fn a_readback_mismatch_is_unconfirmed() {
    let (mut session, watch) =
        open_with(config().with_alarm_write(AlarmWriteModel::SuccessNotApplied)).await;
    let error = update_event_alarm(&mut session, &request())
        .await
        .expect_err("the readback disagrees");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Unconfirmed { .. }));
    assert!(error.to_string().contains("readback"));
    assert_eq!(command_count(&watch, 0x01), 1, "one attempt, no retry");
    assert_eq!(command_count(&watch, 0x03), 2, "the readback ran");
    assert_eq!(watch.event_alarms(), alarms());
}

#[tokio::test]
async fn a_readback_that_removes_a_sibling_is_unconfirmed() {
    let (mut session, watch) =
        open_with(config().with_alarm_write(AlarmWriteModel::SuccessSiblingRemoved)).await;
    let error = update_event_alarm(&mut session, &request())
        .await
        .expect_err("the target matches but a sibling disappeared");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Unconfirmed { .. }));
    assert!(error.to_string().contains("missing from the readback"));
    assert_eq!(command_count(&watch, 0x01), 1);
    assert_eq!(command_count(&watch, 0x03), 2);
    assert_eq!(watch.event_alarms().len(), 1);
}

#[tokio::test]
async fn a_readback_that_changes_a_sibling_is_unconfirmed() {
    let (mut session, watch) =
        open_with(config().with_alarm_write(AlarmWriteModel::SuccessSiblingChanged)).await;
    let error = update_event_alarm(&mut session, &request())
        .await
        .expect_err("the target matches but a sibling changed");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Unconfirmed { .. }));
    assert!(
        error
            .to_string()
            .contains("alarm 1's preserved fields changed")
    );
    assert_eq!(command_count(&watch, 0x01), 1);
    assert_eq!(command_count(&watch, 0x03), 2);
}

#[tokio::test]
async fn readback_order_is_normalized_by_index() {
    let (mut session, watch) =
        open_with(config().with_alarm_write(AlarmWriteModel::SuccessReordered)).await;
    let outcome = update_event_alarm(&mut session, &request())
        .await
        .expect("the same items in another order are still the same alarms");
    session.close().await;

    assert_eq!(outcome.alarm.index, Some(0));
    assert_eq!(outcome.alarms.len(), 2);
    let after = watch.event_alarms();
    assert_eq!(after.len(), 2);
    assert_eq!(after[0].index(), Some(1), "the simulator reversed the list");
    assert_eq!(after[1].index(), Some(0));
    assert_eq!(command_count(&watch, 0x01), 1);
    assert_eq!(command_count(&watch, 0x03), 2);
}

#[tokio::test]
async fn an_unadvertised_event_alarm_write_is_refused_before_anything_is_sent() {
    let (mut session, watch) = open_with(config().with_alarm_write_advertised(false)).await;
    let error = update_event_alarm(&mut session, &request())
        .await
        .expect_err("08/01 is not advertised");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::Unsupported(_)));
    assert!(error.to_string().contains("08/01"));
    assert_eq!(command_count(&watch, 0x01), 0);
    assert_eq!(command_count(&watch, 0x03), 0);
    assert_eq!(watch.event_alarms(), alarms());
}

#[tokio::test]
async fn only_the_verified_fit_4_profile_may_write_alarms() {
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(
        SimConfig::default()
            .with_model(huabridge_sim::SimModel::WatchFit3)
            .with_intent(Intent::AlarmManage)
            .with_event_alarms(alarms()),
    )
    .expect("start simulator");
    let profile = huabridge_devices::Registry::global()
        .lookup(huabridge_sim::SimModel::WatchFit3.device_name())
        .expect("experimental registry row")
        .clone();
    let mut session = connect_with(
        transport,
        &profile,
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::AlarmManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");
    let error = update_event_alarm(&mut session, &request())
        .await
        .expect_err("only the verified Fit 4 writes");
    session.close().await;

    assert!(matches!(error, AlarmUpdateError::ModelNotSupported(_)));
    assert_eq!(command_count(&watch, 0x01), 0);
    assert_eq!(command_count(&watch, 0x03), 0);
    assert!(watch.violations().is_empty());
}
