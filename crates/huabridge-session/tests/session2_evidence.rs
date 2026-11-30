#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end evidence run against the virtual Watch Fit 4.
//!
//! One already-bound simulator connection, narrowed to `Intent::Fetch(Area::Files)`, must produce
//! the three pieces of evidence the live run is for: the stress file's version 3584 shape, a
//! TruSleep dictionary whose records are all outside the recent window, and the `1a/05` reply's
//! tags and lengths. No policy violation may be recorded.

use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{DateTime, Utc};

use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::{Area, Intent};
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::{ConnectOptions, SessionIntent, connect_with};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::evidence::{self, FileShape};
use huabridge_session::fetch::FetchWindow;
use huabridge_sim::areas::other::AccountReplyModel;
use huabridge_sim::dataset::TRU_SLEEP_RECORD_COUNT;
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport};

const ACCOUNT: &str = "12345678901234567890";
const NOW: i64 = 1_700_000_000;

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
        Ok(self.0.lock().expect("store").get(&key).cloned())
    }

    fn write(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
        value: &[u8],
    ) -> Result<(), CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        self.0.lock().expect("store").insert(key, value.to_vec());
        Ok(())
    }

    fn delete(
        &self,
        slot: CredentialSlot,
        device_address: Option<&str>,
    ) -> Result<(), CredentialError> {
        let key = (slot.as_str().to_owned(), device_address.map(str::to_owned));
        self.0.lock().expect("store").remove(&key);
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

struct FixedClock(DateTime<Utc>);

impl Clock for FixedClock {
    fn now(&self) -> DateTime<Utc> {
        self.0
    }
}

#[tokio::test]
async fn one_files_connection_collects_stress_sleep_and_account_evidence() {
    let store = store_with_verified();
    let account = Account::new(ACCOUNT).expect("account");
    let config = SimConfig::default()
        .with_intent(Intent::Fetch(Area::Files))
        .with_account_reply(AccountReplyModel::Synthetic);
    let (transport, watch) = SimTransport::start(config).expect("simulator");
    let clock = FixedClock(DateTime::from_timestamp(NOW, 0).expect("clock"));
    let options = ConnectOptions::new(SessionIntent::Fetch(Area::Files), &clock)
        .with_device_address(SIM_ADDRESS);
    let mut session = connect_with(
        transport,
        &huabridge_devices::DeviceProfile::watch_fit_4(),
        &store,
        &account,
        options,
    )
    .await
    .expect("connect");

    let until = DateTime::from_timestamp(NOW, 0).expect("until");
    let since = until - chrono::Duration::days(7);
    let window = FetchWindow::new(since, until, 100).expect("window");
    let bundle = evidence::collect(&mut session, &window).await;
    session.close().await;

    assert!(watch.violations().is_empty(), "{:?}", watch.violations());

    let report = &bundle.report;
    // (a) The stress file is version 3584 and has structure hints.
    let stress = report.files.stress.as_ref().expect("stress read");
    let stress_file = &stress.files[0];
    let Some(FileShape::Stress(shape)) = &stress_file.shape else {
        panic!("stress file has no shape: {stress_file:?}");
    };
    assert_eq!(shape.version, 3584);
    assert!(shape.body_length > 0);
    assert!(!shape.dividing_strides.is_empty());

    // (b) The dictionary holds records, none inside the recent window.
    let sleep = &report.files.sleep;
    assert_eq!(sleep.dictionary_records, Some(TRU_SLEEP_RECORD_COUNT));
    assert_eq!(sleep.dictionary_records_in_window, Some(0));

    // (c) The synthetic account reply is described by tags and lengths only.
    let reply = report.account.reply.as_ref().expect("reply shape");
    let tags: Vec<(u8, usize)> = reply
        .tlv
        .as_ref()
        .expect("TLV reply")
        .entries
        .iter()
        .map(|entry| (entry.tag, entry.length))
        .collect();
    assert_eq!(tags, vec![(0x01, 0), (0x02, 4), (0x7f, 4)]);
    assert_eq!(reply.status_code, None, "7f OK is not a failure code");

    // Raw bytes travel separately and never inside the report.
    assert!(
        bundle
            .raw_files
            .iter()
            .any(|file| file.name == "rrisqi_data.bin")
    );
    let json = serde_json::to_string(report).expect("serialise");
    assert!(!json.contains(ACCOUNT));
    assert!(!json.contains(SIM_ADDRESS));
}
