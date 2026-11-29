#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end watchface activation and deletion against the virtual Watch Fit 4.
//!
//! The virtual watch plays the watch side of `27/03` independently of the client codec: it keeps
//! the installed list, moves the current bit on activate, refuses a factory delete and refuses an
//! unknown file name. These tests prove the host rules run before anything is sent, that exactly
//! one operation is sent, and that the list is read again afterwards.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::codec::watchface::WatchfaceOperation;
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::Intent;
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::connect_with;
use huabridge_session::connect::{AuthenticatedSession, ConnectOptions, SessionIntent};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::watchface_manage::{WatchfaceManageError, WatchfaceManageRequest, manage};
use huabridge_sim::areas::other::{Watchface, WatchfaceOperationModel, watchfaces};
use huabridge_sim::areas::{RESULT_NO_DATA, RESULT_OK};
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

/// The synthetic list with three distinct cases: current+factory, factory, and a user face.
fn faces() -> Vec<Watchface> {
    let mut faces = watchfaces();
    // The first face is current + factory by default (`0x2B`).
    faces[1].type_flags = 0x02; // factory, not current
    faces[2].type_flags = 0x08; // user-installed, editable, not current
    faces
}

fn user_face_file() -> String {
    faces()[2].file_name.clone()
}

fn factory_face_file() -> String {
    faces()[1].file_name.clone()
}

fn current_face_file() -> String {
    faces()[0].file_name.clone()
}

fn config() -> SimConfig {
    SimConfig::default()
        .with_intent(Intent::WatchfaceManage)
        .with_watchfaces(faces())
}

async fn open() -> (AuthenticatedSession, SimWatchHandle) {
    open_with(config()).await
}

async fn open_with(config: SimConfig) -> (AuthenticatedSession, SimWatchHandle) {
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::WatchfaceManage, clock())
            .with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");
    (session, watch)
}

fn operation_count(watch: &SimWatchHandle, command: u8) -> usize {
    watch
        .served_commands()
        .into_iter()
        .filter(|served| *served == (0x27, command))
        .count()
}

#[tokio::test]
async fn activate_switches_the_active_face_and_rereads_the_list() {
    let (mut session, watch) = open().await;
    let target = faces()[2].display_name.clone();
    let file_name = user_face_file();
    let outcome = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target,
        },
    )
    .await
    .expect("activate a user face");
    session.close().await;

    assert_eq!(outcome.operation, WatchfaceOperation::Activate);
    assert_eq!(outcome.file_name, file_name);
    assert!(outcome.acknowledged);
    assert_eq!(outcome.result_code, Some(RESULT_OK));
    assert_eq!(outcome.active_after.as_deref(), Some(file_name.as_str()));
    assert!(
        outcome
            .faces
            .iter()
            .any(|face| face.file_name.as_deref() == Some(file_name.as_str())
                && face.r#type.unwrap_or(0) & 0x01 != 0)
    );
    assert!(outcome.names.contains_key(&file_name));
    assert_eq!(operation_count(&watch, 0x03), 1, "exactly one 27/03");
    assert_eq!(operation_count(&watch, 0x02), 2, "read before and after");
    assert_eq!(operation_count(&watch, 0x06), 2, "names before and after");
    assert!(watch.violations().is_empty(), "nothing outside the intent");
    assert_eq!(
        watch
            .watchfaces()
            .iter()
            .find(|face| face.file_name == file_name)
            .map(|face| face.type_flags & 0x01),
        Some(0x01)
    );
}

#[tokio::test]
async fn delete_removes_a_user_face_and_rereads_the_list() {
    let (mut session, watch) = open().await;
    let file_name = user_face_file();
    let outcome = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Delete,
            target: file_name.clone(),
        },
    )
    .await
    .expect("delete a user face");
    session.close().await;

    assert_eq!(outcome.operation, WatchfaceOperation::Delete);
    assert_eq!(outcome.file_name, file_name);
    assert!(outcome.acknowledged);
    assert_eq!(outcome.result_code, Some(RESULT_OK));
    assert_eq!(outcome.faces.len(), faces().len() - 1);
    assert!(
        outcome
            .faces
            .iter()
            .all(|face| face.file_name.as_deref() != Some(file_name.as_str()))
    );
    assert_eq!(
        outcome.active_after.as_deref(),
        Some(current_face_file().as_str())
    );
    assert_eq!(operation_count(&watch, 0x03), 1);
    assert_eq!(operation_count(&watch, 0x02), 2);
    assert!(watch.violations().is_empty());
    assert!(
        watch
            .watchfaces()
            .iter()
            .all(|face| face.file_name != file_name)
    );
}

#[tokio::test]
async fn a_factory_delete_is_refused_at_the_host_before_any_operation() {
    let (mut session, watch) = open().await;
    let error = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Delete,
            target: factory_face_file(),
        },
    )
    .await
    .expect_err("a factory face is protected");
    session.close().await;
    assert!(matches!(error, WatchfaceManageError::FactoryProtected));
    assert_eq!(operation_count(&watch, 0x03), 0, "nothing was sent");
    assert_eq!(watch.watchfaces().len(), faces().len());
}

#[tokio::test]
async fn the_current_face_cannot_be_deleted() {
    let (mut session, watch) = open().await;
    let error = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Delete,
            target: current_face_file(),
        },
    )
    .await
    .expect_err("the active face is protected");
    session.close().await;
    assert!(matches!(error, WatchfaceManageError::CurrentFaceProtected));
    assert_eq!(operation_count(&watch, 0x03), 0, "nothing was sent");
}

#[tokio::test]
async fn the_already_active_face_is_a_refused_no_op() {
    let (mut session, watch) = open().await;
    let error = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target: current_face_file(),
        },
    )
    .await
    .expect_err("activating the current face changes nothing");
    session.close().await;
    assert!(matches!(error, WatchfaceManageError::AlreadyActive));
    assert_eq!(operation_count(&watch, 0x03), 0, "nothing was sent");
}

#[tokio::test]
async fn an_unknown_name_is_refused_before_any_operation() {
    let (mut session, watch) = open().await;
    let error = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target: "no such face".to_owned(),
        },
    )
    .await
    .expect_err("an unknown name cannot be sent");
    session.close().await;
    assert!(matches!(error, WatchfaceManageError::UnknownFace));
    assert_eq!(operation_count(&watch, 0x03), 0, "nothing was sent");
}

#[tokio::test]
async fn code_zero_that_switched_the_face_is_success() {
    let (mut session, watch) =
        open_with(config().with_watchface_operation(WatchfaceOperationModel::CodeZero)).await;
    let file_name = user_face_file();
    let outcome = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target: file_name.clone(),
        },
    )
    .await
    .expect("7f = 0 with the face switched is success");
    session.close().await;

    assert_eq!(outcome.result_code, Some(0));
    assert!(outcome.acknowledged);
    assert_eq!(outcome.active_after.as_deref(), Some(file_name.as_str()));
    assert_eq!(operation_count(&watch, 0x03), 1);
    assert_eq!(operation_count(&watch, 0x02), 2);
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn a_non_success_code_that_switched_the_face_is_still_success() {
    let (mut session, watch) =
        open_with(config().with_watchface_operation(WatchfaceOperationModel::NonSuccessApplied))
            .await;
    let file_name = user_face_file();
    let outcome = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target: file_name.clone(),
        },
    )
    .await
    .expect("the re-read shows the change, so the code does not decide");
    session.close().await;

    assert_eq!(outcome.result_code, Some(RESULT_NO_DATA));
    assert_eq!(outcome.active_after.as_deref(), Some(file_name.as_str()));
    assert_eq!(operation_count(&watch, 0x03), 1);
    assert_eq!(operation_count(&watch, 0x02), 2);
}

#[tokio::test]
async fn a_success_code_without_a_change_is_not_applied() {
    let (mut session, watch) =
        open_with(config().with_watchface_operation(WatchfaceOperationModel::SuccessNotApplied))
            .await;
    let error = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target: user_face_file(),
        },
    )
    .await
    .expect_err("the list still shows the old active face");
    session.close().await;

    match error {
        WatchfaceManageError::NotApplied {
            operation,
            code,
            read,
            ..
        } => {
            assert_eq!(operation, "activate");
            assert_eq!(code, Some(RESULT_OK));
            let active = read
                .faces
                .iter()
                .find(|face| face.r#type.unwrap_or(0) & 0x01 != 0)
                .and_then(|face| face.file_name.clone());
            assert_eq!(active.as_deref(), Some(current_face_file().as_str()));
        }
        other => panic!("unexpected error: {other}"),
    }
    assert_eq!(operation_count(&watch, 0x03), 1, "no retry");
    assert_eq!(
        operation_count(&watch, 0x02),
        2,
        "the not-applied path still re-reads once"
    );
    assert!(watch.violations().is_empty());
}

#[tokio::test]
async fn a_non_success_code_without_a_change_is_not_applied() {
    let (mut session, watch) =
        open_with(config().with_watchface_operation(WatchfaceOperationModel::NonSuccessNotApplied))
            .await;
    let error = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Delete,
            target: user_face_file(),
        },
    )
    .await
    .expect_err("the face is still listed");
    session.close().await;

    match error {
        WatchfaceManageError::NotApplied {
            operation,
            code,
            read,
            ..
        } => {
            assert_eq!(operation, "delete");
            assert_eq!(code, Some(RESULT_NO_DATA));
            assert!(
                read.faces
                    .iter()
                    .any(|face| face.file_name.as_deref() == Some(user_face_file().as_str()))
            );
        }
        other => panic!("unexpected error: {other}"),
    }
    assert_eq!(operation_count(&watch, 0x03), 1, "no retry");
    assert_eq!(operation_count(&watch, 0x02), 2);
}

#[tokio::test]
async fn a_reread_failure_says_the_change_may_have_applied() {
    let (mut session, watch) = open_with(
        config()
            .with_watchface_operation(WatchfaceOperationModel::CodeZero)
            .with_watchface_reread_fault(true),
    )
    .await;
    let error = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target: user_face_file(),
        },
    )
    .await
    .expect_err("the post-operation read broke");
    session.close().await;

    let message = error.to_string();
    assert!(
        message.contains("may have been applied"),
        "the copy must not claim it failed: {message}"
    );
    assert!(message.contains("Read watchfaces"), "{message}");
    assert!(matches!(error, WatchfaceManageError::RereadFailed { .. }));
    assert_eq!(operation_count(&watch, 0x03), 1);
    assert_eq!(
        operation_count(&watch, 0x02),
        2,
        "one read before the operation and one failed read after"
    );
}

#[tokio::test]
async fn a_unique_display_name_activates_the_matching_face() {
    let (mut session, watch) = open().await;
    let target = faces()[2].display_name.clone();
    let outcome = manage(
        &mut session,
        &WatchfaceManageRequest {
            operation: WatchfaceOperation::Activate,
            target,
        },
    )
    .await
    .expect("resolve by display name");
    session.close().await;
    assert_eq!(outcome.file_name, user_face_file());
    assert_eq!(operation_count(&watch, 0x03), 1);
}
