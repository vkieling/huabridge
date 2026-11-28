#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! End-to-end `fetch` tests against the virtual Watch Fit 4.
//!
//! The opener below implements [`SessionOpener`] over [`SimTransport`], one fresh, already-bound
//! virtual watch per area, exactly as the CLI opens one authenticated connection per area. Every
//! run narrows the simulator policy to `Intent::Fetch(area)` and checks `violations()` stays empty,
//! so a reader that sends a command its area may not send fails the test.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde_json::Value;

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::codec::encoding::WatchError;
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::policy::{Area, DataSyncReply, Intent};
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_session::account::Account;
use huabridge_session::areas::{AreaError, music};
use huabridge_session::channel::ChannelError;
use huabridge_session::clock::Clock;
use huabridge_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, SessionIntent, connect_with,
};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::fetch::{
    AreaOutcome, AreaStatus, FETCH_ORDER, FetchEvent, FetchOptions, FetchReport, FetchStop,
    FetchWindow, SessionOpener, SyncTiming, TimingOutcome, UNREACHABLE_AREA_SKIP, fetch_all,
    fetch_areas, fetch_areas_with_timing,
};
use huabridge_session::music_upload::{read_upload_capabilities, upload_problem};
use huabridge_sim::areas::RESULT_NO_DATA;
use huabridge_sim::areas::SESSION_COMMAND_LIMIT;
use huabridge_sim::areas::other::{
    MusicLibraryModel, MusicPageFault, MusicPlaylistModel, MusicTrackModel, WATCHFACE_COUNT,
};
use huabridge_sim::dataset::{
    LONG_RUN_MAX_MET, SIM_BATTERY_PERCENT, SIM_PRODUCT_MODEL, SimDataset, TRU_SLEEP_DICT_ID,
    TRU_SLEEP_RECORD_COUNT,
};
use huabridge_sim::engine::{DataSyncConfigModel, MainDeviceModel, SimConfig};
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};
use huabridge_sim::{Scenario, SimDataset as ReexportedDataset};
use huabridge_transport::{Transport, TransportError};

const ACCOUNT: &str = "12345678901234567890";

/// The Fit 4's negotiated authentication mode (`supportType` 4, auth mode 4).
fn fit4_mode() -> AuthenticationMode {
    AuthenticationMode {
        path: AuthPath::HiChain,
        support_type: 4,
        authentication_mode: 4,
    }
}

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

/// A store with the bound Fit 4's verified credential.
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

/// A scripted reply used instead of forwarding one request.
///
/// The request never reaches the virtual watch, so the watch's state and counters stay untouched.
/// The reply is plaintext, which `HuaweiDataChannel` accepts; the script is one-shot.
#[derive(Debug, Clone, Copy)]
enum Poison {
    /// Answer the first `07/03` with `0x000186A4` (session too long).
    ActivityTotals,
    /// Answer the `n`-th (1-based) `2C/01` init on the connection with a `0x7F` rejection.
    ///
    /// The request payload is sealed with the session key, so the test cannot read the file name
    /// off the wire; on the default dataset the files area initialises `sequence_data` first and
    /// `rrisqi_data.bin` second (ECG is gated off).
    NthFileInit(usize),
    /// Answer the first `2C/01` init on the connection with the given `7f` code.
    FirstFileInitCode(u32),
    /// Reject the first `17/0A` sample page with a non-resumable watch error.
    WorkoutSamplePage,
}

impl Poison {
    /// Encodes the reply at the Fit 4's slice size.
    fn frames(self) -> Vec<u8> {
        let message = match self {
            Self::ActivityTotals => Message::new(
                0x07,
                0x03,
                Tlv::encode(&[TlvField::new(0x7f, 0x0001_86A4_u32.to_be_bytes())]),
            ),
            Self::NthFileInit(_) => Message::new(
                0x2c,
                0x01,
                Tlv::encode(&[TlvField::new(0x7f, 0x0001_E079_u32.to_be_bytes())]),
            ),
            Self::FirstFileInitCode(code) => Message::new(
                0x2c,
                0x01,
                Tlv::encode(&[TlvField::new(0x7f, code.to_be_bytes())]),
            ),
            Self::WorkoutSamplePage => Message::new(
                0x17,
                0x0a,
                Tlv::encode(&[TlvField::new(0x7f, 0x0001_E079_u32.to_be_bytes())]),
            ),
        };
        encode_frames(&message, 1022)
            .expect("valid frames")
            .concat()
    }
}

/// Frames in one written chunk, or `None` when the chunk is not a frame batch.
fn messages_of(bytes: &[u8]) -> Option<Vec<Message>> {
    FrameDecoder::new().push(bytes).ok()
}

/// True when the write chunk carries a `07/03` request (its payload may be sealed).
fn is_activity_totals_request(bytes: &[u8]) -> bool {
    messages_of(bytes).is_some_and(|messages| {
        messages
            .iter()
            .any(|message| (message.service, message.command) == (0x07, 0x03))
    })
}

/// True when the write chunk carries a `17/0A` sample-page request (payload may be sealed).
fn is_workout_sample_request(bytes: &[u8]) -> bool {
    messages_of(bytes).is_some_and(|messages| {
        messages
            .iter()
            .any(|message| (message.service, message.command) == (0x17, 0x0a))
    })
}

/// True when the write chunk carries a `2C/01` file init (its payload may be sealed).
fn is_file_init_request(bytes: &[u8]) -> bool {
    messages_of(bytes).is_some_and(|messages| {
        messages
            .iter()
            .any(|message| (message.service, message.command) == (0x2c, 0x01))
    })
}

/// A transport with an optional one-shot scripted reply.
struct PoisonTransport {
    inner: SimTransport,
    poison: Option<Poison>,
    file_inits: usize,
    pending: Option<Vec<u8>>,
}

impl PoisonTransport {
    fn new(inner: SimTransport, poison: Option<Poison>) -> Self {
        Self {
            inner,
            poison,
            file_inits: 0,
            pending: None,
        }
    }
}

impl Transport for PoisonTransport {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        let hit = match self.poison {
            Some(Poison::ActivityTotals) => is_activity_totals_request(bytes),
            Some(Poison::NthFileInit(ordinal)) => {
                let is_init = is_file_init_request(bytes);
                if is_init {
                    self.file_inits += 1;
                }
                is_init && self.file_inits == ordinal
            }
            Some(Poison::FirstFileInitCode(_)) => is_file_init_request(bytes),
            Some(Poison::WorkoutSamplePage) => is_workout_sample_request(bytes),
            None => false,
        };
        if hit && let Some(poison) = self.poison.take() {
            self.pending = Some(poison.frames());
            return Ok(());
        }
        self.inner.write(bytes).await
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if let Some(pending) = self.pending.take() {
            return Some(pending);
        }
        self.inner.read().await
    }

    async fn close(&mut self) {
        self.inner.close().await;
    }
}

/// How a [`LimitTransport`] behaves once a connection has used its data requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LimitMode {
    /// Answer later data requests with `7f = 0x000186A4` (the watch's session-too-long code).
    Refuse,
    /// Swallow later writes and send no reply, so the request times out.
    Silent,
}

/// A transport that models the Fit 4 ending a connection after a number of data requests.
///
/// The counter is per instance, and [`SimOpener`] makes a fresh instance for every `open()`, so the
/// limit applies per connection exactly like the watch's wall-clock limit.
struct LimitTransport {
    inner: PoisonTransport,
    limit: usize,
    mode: LimitMode,
    data_requests: usize,
    silent: bool,
    pending: Option<Vec<u8>>,
}

impl LimitTransport {
    fn new(inner: PoisonTransport, limit: usize, mode: LimitMode) -> Self {
        Self {
            inner,
            limit,
            mode,
            data_requests: 0,
            silent: false,
            pending: None,
        }
    }

    /// Data requests in a written chunk (the payload is sealed, but the header is not).
    ///
    /// The account submission (`1a/05`) is session set-up, not an area read, so it does not count
    /// against the limit.
    fn data_messages(bytes: &[u8]) -> Vec<Message> {
        messages_of(bytes)
            .map(|messages| {
                messages
                    .into_iter()
                    .filter(|message| message.service != 0x01 && message.service != 0x1a)
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl Transport for LimitTransport {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if self.silent {
            return Ok(());
        }
        let data = Self::data_messages(bytes);
        if !data.is_empty() {
            self.data_requests += 1;
            if self.data_requests > self.limit {
                match self.mode {
                    LimitMode::Silent => {
                        self.silent = true;
                        return Ok(());
                    }
                    LimitMode::Refuse => {
                        let mut frames = Vec::new();
                        for message in data {
                            let reply = Message::new(
                                message.service,
                                message.command,
                                Tlv::encode(&[TlvField::new(0x7f, 0x0001_86A4_u32.to_be_bytes())]),
                            );
                            frames.extend(
                                encode_frames(&reply, 1022).expect("valid frames").concat(),
                            );
                        }
                        self.pending = Some(frames);
                        return Ok(());
                    }
                }
            }
        }
        self.inner.write(bytes).await
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if let Some(pending) = self.pending.take() {
            return Some(pending);
        }
        self.inner.read().await
    }

    async fn close(&mut self) {
        self.inner.close().await;
    }
}

/// Opens one fresh virtual Fit 4 per area, scoped to that area's read-only intent.
struct SimOpener {
    scenario: Scenario,
    store: MemoryStore,
    account: Account,
    handles: Vec<SimWatchHandle>,
    opened: Vec<Area>,
    poison: Option<(Area, Poison)>,
    limit: Option<(usize, LimitMode)>,
    timeout: Duration,
    drop_first_files_link: bool,
    experiment_configure: bool,
    experiment_main_device: bool,
    main_device: Option<MainDeviceModel>,
    experiment_datasync_reply: DataSyncReply,
    datasync_config: Option<DataSyncConfigModel>,
    experiment_gb_init: bool,
    /// The per-connection account submission (`1a/05`); on unless a test turns it off.
    submit_account: bool,
    /// Ends a virtual watch connection after this many served commands unless `1a/05` arrived.
    session_limit: Option<u32>,
    /// Opens these areas' links as the phone-busy watch (no answer, link dropped); other areas
    /// use the normal scenario.
    unreachable: Vec<Area>,
}

impl SimOpener {
    fn new(scenario: Scenario) -> Self {
        Self {
            scenario,
            store: store_with_verified(),
            account: account(),
            handles: Vec::new(),
            opened: Vec::new(),
            poison: None,
            limit: None,
            timeout: Duration::from_secs(5),
            drop_first_files_link: false,
            experiment_configure: false,
            experiment_main_device: false,
            main_device: None,
            experiment_datasync_reply: DataSyncReply::Off,
            datasync_config: None,
            experiment_gb_init: false,
            submit_account: true,
            session_limit: None,
            unreachable: Vec::new(),
        }
    }

    /// Runs the approved post-auth configure experiment on every connection.
    fn with_experiment_configure(mut self, configure: bool) -> Self {
        self.experiment_configure = configure;
        self
    }

    /// Runs the approved main-device declaration experiment on every connection.
    fn with_experiment_main_device(mut self, main_device: bool) -> Self {
        self.experiment_main_device = main_device;
        self
    }

    /// Arms the simulator's main-device model: bits 109/182 and the `01/3f`/`01/3e` policy rows.
    fn with_main_device(mut self, model: MainDeviceModel) -> Self {
        self.main_device = Some(model);
        self
    }

    /// Runs the approved DataSync config reply on every connection.
    fn with_experiment_datasync_reply(mut self, reply: DataSyncReply) -> Self {
        self.experiment_datasync_reply = reply;
        self
    }

    /// Arms the simulator's repeated `37/01` config request on every connection.
    fn with_datasync_config(mut self, model: DataSyncConfigModel) -> Self {
        self.datasync_config = Some(model);
        self
    }

    /// Runs the approved Gadgetbridge init queue on every connection.
    fn with_experiment_gb_init(mut self, gb_init: bool) -> Self {
        self.experiment_gb_init = gb_init;
        self
    }

    /// Turns the per-connection account submission on or off.
    fn with_submit_account(mut self, submit_account: bool) -> Self {
        self.submit_account = submit_account;
        self
    }

    /// Arms the simulator's account-judgment session window on every virtual watch.
    fn with_session_limit(mut self, commands: u32) -> Self {
        self.session_limit = Some(commands);
        self
    }

    /// Answers one request on `area`'s connection with a scripted reply instead of forwarding it.
    fn poisoning(mut self, area: Area, poison: Poison) -> Self {
        self.poison = Some((area, poison));
        self
    }

    /// Ends every connection after `limit` data requests, in `mode`.
    fn limiting(mut self, limit: usize, mode: LimitMode) -> Self {
        self.limit = Some((limit, mode));
        self
    }

    /// Plays `DropMidFile` for the first files connection only, then `Default`.
    ///
    /// The simulator's drop fault is per engine and every `open()` starts a fresh one, so a plain
    /// `Scenario::DropMidFile` run loses the first file on every connection and could never
    /// finish. A one-shot drop models the live link that vanishes once and lets the retry prove
    /// that the resumed run keeps the files it already has.
    fn dropping_the_first_files_link(mut self) -> Self {
        self.drop_first_files_link = true;
        self
    }

    /// Overrides the per-request timeout (the silent mode needs a short one).
    fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Opens `area`'s link as the phone-busy watch: no reply, link dropped (a pre-session
    /// timeout). Call it once per dead area to model an intermittent link.
    fn unreachable_on(mut self, area: Area) -> Self {
        self.unreachable.push(area);
        self
    }
}

impl SessionOpener for SimOpener {
    async fn open(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        let first_open = !self.opened.contains(&area);
        let scenario = if self.unreachable.contains(&area) {
            Scenario::PhoneBusy
        } else if self.drop_first_files_link {
            if area == Area::Files && first_open {
                Scenario::DropMidFile
            } else {
                Scenario::Default
            }
        } else {
            self.scenario
        };
        let mut config = SimConfig::for_scenario(scenario)
            .with_intent(Intent::Fetch(area))
            .with_experiment_configure(self.experiment_configure);
        if let Some(model) = self.main_device {
            config = config.with_main_device(model);
        }
        if let Some(model) = self.datasync_config {
            config = config.with_datasync_config(model);
        }
        if self.experiment_gb_init {
            config = config.with_experiment_gb_init(true);
        }
        if let Some(limit) = self.session_limit {
            config = config.with_session_limit(limit);
        }
        let (transport, watch) = SimTransport::start(config).expect("start the virtual watch");
        self.handles.push(watch);
        self.opened.push(area);
        let poison = if self.poison.is_some_and(|(target, _)| target == area) {
            self.poison.take().map(|(_, poison)| poison)
        } else {
            None
        };
        let (limit, mode) = self.limit.unwrap_or((usize::MAX, LimitMode::Refuse));
        let transport = LimitTransport::new(PoisonTransport::new(transport, poison), limit, mode);
        connect_with(
            transport,
            &DeviceProfile::watch_fit_4(),
            &self.store,
            &self.account,
            ConnectOptions::new(SessionIntent::Fetch(area), clock())
                .with_device_address(SIM_ADDRESS)
                .with_timeout(self.timeout)
                .with_experiment_configure(self.experiment_configure)
                .with_experiment_main_device(self.experiment_main_device)
                .with_experiment_datasync_reply(self.experiment_datasync_reply)
                .with_experiment_gb_init(self.experiment_gb_init)
                .with_submit_account(self.submit_account),
        )
        .await
    }
}

fn now() -> DateTime<Utc> {
    SimConfig::default().now
}

fn window(days: i64, max_records: usize) -> FetchWindow {
    FetchWindow::new(now() - chrono::Duration::days(days), now(), max_records)
        .expect("valid window")
}

fn options(window: FetchWindow) -> FetchOptions {
    FetchOptions::new(window).with_pause(Duration::ZERO)
}

fn options_with_budget(window: FetchWindow, budget: Duration) -> FetchOptions {
    options(window).with_session_budget(Some(budget))
}

/// Connections the opener made for one area.
fn opened_for(opener: &SimOpener, area: Area) -> usize {
    opener
        .opened
        .iter()
        .filter(|opened| **opened == area)
        .count()
}

/// The typed result of one area, panicking with the outcome on a non-success.
fn area_json(report: &FetchReport, area: Area) -> Value {
    match report.area(area) {
        Some(AreaOutcome::Ok(value)) => value.clone(),
        other => panic!("expected {area:?} to be read, got {other:?}"),
    }
}

fn area_error(report: &FetchReport, area: Area) -> String {
    match report.area(area) {
        Some(AreaOutcome::Error(message)) => message.clone(),
        other => panic!("expected {area:?} to fail, got {other:?}"),
    }
}

fn assert_no_violations(opener: &SimOpener) {
    for handle in &opener.handles {
        assert!(
            handle.violations().is_empty(),
            "{:?} violations: {:?}",
            handle.scenario(),
            handle.violations()
        );
    }
}

/// The raw files of a report as sorted `(name, bytes)` pairs.
///
/// A file that was stored twice appears twice, so comparing the vectors also proves that a resumed
/// run did not duplicate a completed transfer.
fn raw_files(report: &FetchReport) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<(String, Vec<u8>)> = report
        .raw_files
        .iter()
        .map(|file| (file.name.clone(), file.data.clone()))
        .collect();
    files.sort_by(|left, right| left.0.cmp(&right.0));
    files
}

fn dataset() -> SimDataset {
    ReexportedDataset::generate(SimConfig::default().seed, now())
}

#[tokio::test]
async fn fetch_all_returns_every_area_from_the_dataset() {
    let truth = dataset();
    let mut opener = SimOpener::new(Scenario::Default);
    let mut progress = Vec::new();
    let report = fetch_all(&mut opener, &options(window(30, 2_000)), &mut progress).await;

    // Every area was requested and reported.
    let names: Vec<&str> = report.results.keys().map(String::as_str).collect();
    assert_eq!(names.len(), Area::ALL.len());
    for area in Area::ALL {
        assert!(report.area(area).is_some(), "missing {area:?}");
    }

    // capabilities: the observed Fit 4 map.
    let capabilities = area_json(&report, Area::Capabilities);
    assert_eq!(capabilities["services"].as_array().map(Vec::len), Some(27));
    assert_eq!(capabilities["expandedCapabilityCount"], 8);
    assert_eq!(capabilities["expandedCapabilities"]["ecg"], false);
    assert_eq!(capabilities["expandedCapabilities"]["dictSleepSync"], true);
    assert_eq!(capabilities["areas"]["contacts"]["supported"], false);
    assert_eq!(
        capabilities["areas"]["files"]["reason"],
        "0x2C is probed; settings decide old/new sync"
    );

    // device: product information and battery, both only answered inside the envelope.
    let device = area_json(&report, Area::Device);
    assert_eq!(
        device["productInformation"]["productModel"],
        SIM_PRODUCT_MODEL
    );
    assert_eq!(device["battery"]["level"], SIM_BATTERY_PERCENT);
    assert_eq!(device["settingRelated"]["truSleepNewSync"], true);
    assert_eq!(device["settingRelated"]["gpsNewSync"], true);

    // activity: the dataset's totals and every per-minute record.
    let activity = area_json(&report, Area::Activity);
    assert_eq!(
        activity["recordCount"].as_u64().map(|value| value as usize),
        Some(truth.activity.records.len())
    );
    assert_eq!(activity["recordsTruncated"], false);
    assert_eq!(
        activity["records"].as_array().map(Vec::len),
        Some(truth.activity.records.len())
    );
    assert_eq!(activity["totals"]["steps"], truth.activity.totals.steps);
    assert_eq!(
        activity["totals"]["calories"],
        truth.activity.totals.calories
    );
    assert_eq!(
        activity["totals"]["distanceMeters"],
        truth.activity.totals.distance_meters
    );
    let first_record = &truth.activity.records[0];
    let first_json = &activity["records"][0];
    assert_eq!(first_json["baseTimestamp"], first_record.base_timestamp);
    assert_eq!(first_json["index"], first_record.index);
    let first_sample = &first_record.samples[0];
    assert_eq!(first_json["samples"][0]["t"], first_sample.timestamp);
    assert_eq!(first_json["samples"][0]["steps"], first_sample.steps);
    assert_eq!(
        first_json["samples"][0]["kcalRaw"],
        first_sample.calories_millicalories
    );
    assert_eq!(first_json["samples"][0]["m"], first_sample.distance_meters);
    assert_eq!(first_json["samples"][0]["hr"], first_sample.heart_rate);
    assert_eq!(first_json["samples"][0]["spo2"], first_sample.spo2);
    assert_eq!(
        first_json["samples"][0]["rhr"],
        first_sample.resting_heart_rate
    );

    // sleep: basic records and flattened periods.
    let sleep = area_json(&report, Area::Sleep);
    let sleep_window = window(30, 2_000);
    let since_epoch = u32::try_from(sleep_window.since.timestamp()).expect("window start");
    let until_epoch = u32::try_from(sleep_window.until.timestamp()).expect("window end");
    let expected_sleep: Vec<_> = truth
        .sleep
        .records
        .iter()
        .filter(|record| record.start() < until_epoch && record.end() > since_epoch)
        .collect();
    assert_eq!(
        sleep["recordCount"].as_u64().map(|value| value as usize),
        Some(expected_sleep.len())
    );
    let period_total: usize = expected_sleep
        .iter()
        .map(|record| record.periods.len())
        .sum();
    assert_eq!(
        sleep["periods"].as_array().map(Vec::len),
        Some(period_total)
    );
    assert_eq!(
        sleep["periods"][0]["start"],
        expected_sleep[0].periods[0].start
    );

    // workouts: the observed long run's VO2max and every workout.
    let workouts = area_json(&report, Area::Workouts);
    let expected_workouts: Vec<_> = truth
        .workouts
        .workouts
        .iter()
        .filter(|workout| workout.start < until_epoch && workout.end > since_epoch)
        .collect();
    assert_eq!(
        workouts["count"].as_u64().map(|value| value as usize),
        Some(expected_workouts.len())
    );
    assert_eq!(workouts["supportsNewStep"], true);
    assert_eq!(
        workouts["workouts"].as_array().map(Vec::len),
        Some(expected_workouts.len())
    );
    let long_run = expected_workouts
        .iter()
        .copied()
        .find(|workout| workout.max_met == LONG_RUN_MAX_MET)
        .expect("the long run is in the dataset");
    let long_json = workouts["workouts"]
        .as_array()
        .expect("workouts array")
        .iter()
        .find(|workout| workout["number"] == long_run.number)
        .expect("long run in the result");
    assert_eq!(long_json["summary"]["maxMET"], LONG_RUN_MAX_MET);
    let vo2 = long_json["summary"]["vo2MaxMlKgMin"]
        .as_f64()
        .expect("VO2max number");
    assert!(
        (vo2 - 51.76).abs() < 0.01,
        "VO2max should be 51.76, got {vo2}"
    );
    assert_eq!(
        long_json["data"].as_array().map(Vec::len),
        Some(long_run.data_pages.len())
    );
    assert_eq!(long_json["summary"]["steps"], long_run.steps);

    // alarms: the Fit 4 has no event alarms and does not advertise the smart alarm.
    let alarms = area_json(&report, Area::Alarms);
    assert_eq!(alarms["eventAlarms"].as_array().map(Vec::len), Some(0));
    assert!(alarms.get("smartAlarm").is_none());

    // watchfaces, apps, music and contacts.
    let watchfaces = area_json(&report, Area::Watchfaces);
    assert_eq!(
        watchfaces["faces"].as_array().map(Vec::len),
        Some(WATCHFACE_COUNT)
    );
    assert_eq!(
        watchfaces["names"].as_object().map(serde_json::Map::len),
        Some(WATCHFACE_COUNT)
    );
    let apps = area_json(&report, Area::Apps);
    assert_eq!(apps["apps"].as_array().map(Vec::len), Some(2));
    assert_eq!(apps["parameters"]["osVersion"], "5.1");
    let music = area_json(&report, Area::Music);
    assert_eq!(music["frameCount"], 0);
    assert_eq!(music["tracks"].as_array().map(Vec::len), Some(0));
    assert_eq!(music["playlists"][0]["name"], "Favourites");
    assert!(matches!(
        report.area(Area::Contacts),
        Some(AreaOutcome::Skipped(_))
    ));

    // p2p: ping answers, the gated classes are empty and skin temperature is skipped.
    let p2p = area_json(&report, Area::P2p);
    assert_eq!(p2p["available"], true);
    assert_eq!(p2p["pingCode"], "0xca");
    assert_eq!(
        p2p["classes"]["skinTemperature"]["skipped"],
        "expanded capability 29 is not set"
    );
    assert_eq!(p2p["classes"]["hrv"]["empty"], true);
    assert_eq!(p2p["classes"]["emotion"]["empty"], true);
    assert_eq!(p2p["classes"]["sleepApnea"]["empty"], true);

    // files: stale dictionary sleep, unparsed stress, ECG skipped, GPS/PDR per workout.
    let files = area_json(&report, Area::Files);
    assert_eq!(files["syncSettings"]["rriNewSync"], true);
    assert_eq!(files["sleep"]["header"]["dictID"], TRU_SLEEP_DICT_ID);
    assert_eq!(
        files["sleep"]["sleeps"].as_array().map(Vec::len),
        Some(TRU_SLEEP_RECORD_COUNT)
    );
    assert_eq!(
        files["stress"]["note"],
        "only version 3 is parsed by Gadgetbridge"
    );
    assert_eq!(
        files["ecg"]["skipped"],
        "expanded capability 106 (ECG) is not set"
    );
    let workout_files = files["workoutFiles"].as_array().expect("workout files");
    let with_tracks: Vec<_> = truth
        .workouts
        .workouts
        .iter()
        .filter(|workout| {
            workout.start < until_epoch && workout.end > since_epoch && workout.has_trajectory()
        })
        .collect();
    assert_eq!(workout_files.len(), with_tracks.len());
    // Fit 4 quirk 7: exactly one old workout lost its PDR file while its GPS still downloaded.
    let missing_pdr: Vec<&Value> = workout_files
        .iter()
        .filter(|entry| entry.get("pdrError").is_some())
        .collect();
    assert_eq!(missing_pdr.len(), 1, "{missing_pdr:?}");
    assert_eq!(missing_pdr[0]["pdrError"], "2C/01 response has no file id");
    assert!(missing_pdr[0].get("gps").is_some());
    let long_files = workout_files
        .iter()
        .find(|entry| entry["workoutNumber"] == long_run.number)
        .expect("the long run's tracks");
    // The generator writes the first point into the file header, so the file carries one delta
    // record per following point and the parser reports `len - 1` points.
    assert_eq!(
        long_files["gps"]["points"].as_array().map(Vec::len),
        Some(long_run.gps_track.len() - 1)
    );
    assert_eq!(
        long_files["pdr"]["points"].as_array().map(Vec::len),
        Some(long_run.pdr_track.len() - 1)
    );

    // Raw bytes travel outside the JSON so the CLI can store them.
    let raw_names: Vec<&str> = report
        .raw_files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert!(raw_names.contains(&"sequence_data.bin"));
    assert!(raw_names.contains(&"rrisqi_data.bin"));
    assert!(!raw_names.contains(&"ecg_analysis_data.bin"));
    assert!(raw_names.contains(&format!("{}_gps.bin", long_run.number).as_str()));
    assert!(raw_names.contains(&format!("{}_pdr.bin", long_run.number).as_str()));
    assert_eq!(
        report
            .raw_files
            .iter()
            .find(|file| file.name == "sequence_data.bin")
            .map(|file| file.data.len()),
        files["sleep"]["header"]["dataSize"]
            .as_u64()
            .map(|size| size as usize)
    );
    let json = serde_json::to_value(&report).expect("the report serializes");
    assert!(json.get("rawFiles").is_none());

    // One connection per area, each below the watch's per-session command limit.
    assert_eq!(opener.handles.len(), Area::ALL.len());
    for handle in &opener.handles {
        assert!(
            handle.commands_served() < SESSION_COMMAND_LIMIT,
            "{} commands on one connection",
            handle.commands_served()
        );
    }
    assert_no_violations(&opener);

    // Progress covers every area, in FETCH_ORDER, with files last.
    let started: Vec<Area> = progress
        .iter()
        .filter_map(|event| match event {
            FetchEvent::AreaStarted(area) => Some(*area),
            _ => None,
        })
        .collect();
    assert_eq!(started, FETCH_ORDER.to_vec());
    assert_eq!(
        progress.last(),
        Some(&FetchEvent::AreaFinished {
            area: Area::Files,
            status: AreaStatus::Ok,
        })
    );
    assert!(progress.iter().any(|event| matches!(
        event,
        FetchEvent::Message(message) if message.starts_with("step record 1/")
    )));
}

/// A link that drops once mid-file no longer fails the area.
///
/// The Swift/RR behaviour lost the whole files area when the link vanished inside a transfer. With
/// the resume state the retry downloads the interrupted file again from the start and the files
/// completed before the drop are neither lost nor duplicated.
#[tokio::test]
async fn a_dropped_link_resumes_the_files_area_without_duplicates() {
    let fetch_window = window(7, 2_000);
    let opts = options(fetch_window);

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &[Area::Files],
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    // `DropMidFile` drops half of the first file on every connection, so the opener plays it once.
    let mut opener = SimOpener::new(Scenario::Default).dropping_the_first_files_link();
    let report = fetch_areas(
        &mut opener,
        &[Area::Files],
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_json(&report, Area::Files),
        area_json(&baseline, Area::Files)
    );
    assert_eq!(raw_files(&report), raw_files(&baseline));
    assert!(
        opened_for(&opener, Area::Files) > 1,
        "the dropped link must be retried on a fresh connection"
    );
    assert_no_violations(&opener);
}

#[tokio::test]
async fn workouts_split_a_window_the_watch_refuses() {
    // 200 days is above the simulator's 45-day `17/07` limit, so the reader must split it.
    let truth = dataset();
    let mut opener = SimOpener::new(Scenario::Default);
    let report = fetch_areas(
        &mut opener,
        &[Area::Workouts],
        &options(window(200, 2_000)).with_workout_samples(false),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let workouts = area_json(&report, Area::Workouts);
    assert_eq!(
        workouts["count"].as_u64().map(|value| value as usize),
        Some(truth.workouts.workouts.len())
    );
    assert_eq!(
        workouts["workouts"].as_array().map(Vec::len),
        Some(truth.workouts.workouts.len())
    );
    // `--no-workout-samples` keeps the pages out.
    assert!(workouts["workouts"][0].get("data").is_none());
    assert_no_violations(&opener);
    assert_eq!(opener.handles.len(), 1);
}

#[tokio::test]
async fn the_activity_limit_truncates_records_but_keeps_the_count() {
    let truth = dataset();
    let mut opener = SimOpener::new(Scenario::Default);
    let report = fetch_areas(
        &mut opener,
        &[Area::Activity],
        &options(window(30, 10)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    let activity = area_json(&report, Area::Activity);
    assert_eq!(
        activity["recordCount"].as_u64().map(|value| value as usize),
        Some(truth.activity.records.len())
    );
    assert_eq!(activity["recordsTruncated"], true);
    assert_eq!(activity["records"].as_array().map(Vec::len), Some(10));
    assert_no_violations(&opener);
}

#[tokio::test]
async fn a_session_too_long_reply_reconnects_the_area_once() {
    let mut opener =
        SimOpener::new(Scenario::Default).poisoning(Area::Activity, Poison::ActivityTotals);
    let report = fetch_areas(
        &mut opener,
        &[Area::Activity],
        &options(window(30, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let activity = area_json(&report, Area::Activity);
    assert_eq!(
        activity["recordCount"].as_u64().map(|value| value as usize),
        Some(dataset().activity.records.len())
    );
    assert_eq!(
        opener
            .opened
            .iter()
            .filter(|area| **area == Area::Activity)
            .count(),
        2,
        "the fetcher must reconnect once after 0x000186A4"
    );
    assert_no_violations(&opener);
}

#[tokio::test]
async fn a_files_only_run_lists_the_workouts_on_the_files_connection() {
    let mut opener = SimOpener::new(Scenario::Default);
    let report = fetch_areas(
        &mut opener,
        &[Area::Files],
        &options(window(30, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let files = area_json(&report, Area::Files);
    assert!(
        !files["workoutFiles"]
            .as_array()
            .expect("workout files")
            .is_empty()
    );
    // The files intent may send `17/07` (the Swift reader lists workouts there), so the list is
    // read on the files connection itself: no extra session.
    assert_eq!(opener.opened, vec![Area::Files]);
    assert_no_violations(&opener);
}

#[tokio::test]
async fn a_failed_stress_transfer_is_nested_and_keeps_the_completed_files() {
    // A rejected `2C/01` for the stress file is a codec failure, not a link failure: Swift keeps
    // going and reports it under `stress`, so the dictionary sleep, the GPS/PDR tracks and their
    // raw bytes must all survive.
    let mut opener =
        SimOpener::new(Scenario::Default).poisoning(Area::Files, Poison::NthFileInit(2));
    let report = fetch_areas(
        &mut opener,
        &[Area::Files],
        &options(window(30, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let files = area_json(&report, Area::Files);
    assert_eq!(
        files["sleep"]["sleeps"].as_array().map(Vec::len),
        Some(TRU_SLEEP_RECORD_COUNT)
    );
    assert_eq!(
        files["stress"]["error"],
        "The watch rejected 2C/01 (0x0001e079)."
    );
    assert!(files["stress"].get("entries").is_none());
    assert!(
        !files["workoutFiles"]
            .as_array()
            .expect("workout files")
            .is_empty()
    );

    let raw: Vec<&str> = report
        .raw_files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert!(raw.contains(&"sequence_data.bin"));
    assert!(!raw.contains(&"rrisqi_data.bin"));
    assert!(raw.iter().any(|name| name.ends_with("_gps.bin")));
    assert_no_violations(&opener);
    assert_eq!(opener.opened, vec![Area::Files]);
}

#[tokio::test]
async fn stale_dictionary_sleep_is_kept_next_to_the_basic_records() {
    let truth = dataset();
    let mut opener = SimOpener::new(Scenario::Default);
    let report = fetch_areas(
        &mut opener,
        &[Area::Sleep, Area::Files],
        &options(window(30, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let sleep = area_json(&report, Area::Sleep);
    let sleep_window = window(30, 2_000);
    let since_epoch = u32::try_from(sleep_window.since.timestamp()).expect("window start");
    let until_epoch = u32::try_from(sleep_window.until.timestamp()).expect("window end");
    let expected_sleep = truth
        .sleep
        .records
        .iter()
        .filter(|record| record.start() < until_epoch && record.end() > since_epoch)
        .count();
    assert_eq!(
        sleep["recordCount"].as_u64().map(|value| value as usize),
        Some(expected_sleep)
    );
    let files = area_json(&report, Area::Files);
    let sleeps = files["sleep"]["sleeps"]
        .as_array()
        .expect("dictionary sleeps");
    assert_eq!(sleeps.len(), TRU_SLEEP_RECORD_COUNT);
    let since = window(30, 2_000).since.timestamp();
    for night in sleeps {
        let start = night["start"].as_i64().expect("dictionary start");
        assert!(
            start < since,
            "the dictionary is stale: {start} should be before {since}"
        );
    }
    // Both sources are present, which is the documented quirk.
    assert!(
        !sleep["periods"]
            .as_array()
            .expect("basic periods")
            .is_empty()
    );
    assert_no_violations(&opener);
}

/// Test 1: refusing data requests after a per-connection limit must not change the result.
#[tokio::test]
async fn refused_requests_resume_activity_sleep_and_workouts() {
    let fetch_window = window(14, 2_000);
    let opts = options(fetch_window.clone());
    let requested = [Area::Activity, Area::Sleep, Area::Workouts];

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut limited = SimOpener::new(Scenario::Default).limiting(25, LimitMode::Refuse);
    let resumed = fetch_areas(
        &mut limited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    for area in requested {
        assert!(
            area_json(&resumed, area) == area_json(&baseline, area),
            "{area:?} differs after resuming"
        );
    }
    assert!(
        opened_for(&limited, Area::Activity) > 2,
        "activity needs several connections"
    );
    assert!(
        opened_for(&limited, Area::Workouts) > 2,
        "workouts need several connections"
    );
    assert_no_violations(&limited);
}

/// Test 2: a connection that goes silent must time out and resume, not drop items.
#[tokio::test]
async fn silent_connections_resume_without_losing_workouts() {
    let fetch_window = window(7, 2_000);
    let opts = options(fetch_window);
    let requested = [Area::Activity, Area::Workouts];

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut limited = SimOpener::new(Scenario::Default)
        .limiting(25, LimitMode::Silent)
        .with_timeout(Duration::from_millis(300));
    let resumed = fetch_areas(
        &mut limited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    for area in requested {
        assert!(
            area_json(&resumed, area) == area_json(&baseline, area),
            "{area:?} differs after resuming"
        );
    }
    let workouts = area_json(&resumed, Area::Workouts);
    for workout in workouts["workouts"].as_array().expect("workouts") {
        assert!(
            workout.get("summaryError").is_none(),
            "a workout summary failed on the dead channel"
        );
    }
    assert_no_violations(&limited);
}

/// Test 3: a connection refused from its first data request fails after exactly one retry.
#[tokio::test]
async fn a_first_request_refusal_fails_after_one_retry() {
    let mut opener = SimOpener::new(Scenario::Default).limiting(0, LimitMode::Refuse);
    let report = fetch_areas(
        &mut opener,
        &[Area::Activity],
        &options(window(30, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_error(&report, Area::Activity),
        "the watch refused further commands on a fresh session"
    );
    assert_eq!(opened_for(&opener, Area::Activity), 2);
    assert_no_violations(&opener);
}

/// Test 4: a zero budget finishes one indexed item per connection and still matches a full run.
#[tokio::test]
async fn a_zero_budget_reads_one_indexed_item_per_connection() {
    let fetch_window = window(30, 5);
    let requested = [Area::Activity, Area::Sleep];

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &requested,
        &options(fetch_window.clone()),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut budgeted = SimOpener::new(Scenario::Default);
    let resumed = fetch_areas(
        &mut budgeted,
        &requested,
        &options_with_budget(fetch_window, Duration::ZERO),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    for area in requested {
        assert!(
            area_json(&resumed, area) == area_json(&baseline, area),
            "{area:?} differs under a zero budget"
        );
    }
    // A bound, not an exact count: every connection does at least one item and the first one also
    // reads the count.
    let activity_records = area_json(&resumed, Area::Activity)["records"]
        .as_array()
        .map(Vec::len)
        .unwrap_or(0);
    assert!(activity_records > 1);
    assert!(opened_for(&budgeted, Area::Activity) <= activity_records + 1);
    let sleep_records = area_json(&resumed, Area::Sleep)["records"]
        .as_array()
        .map(Vec::len)
        .unwrap_or(0);
    assert!(sleep_records > 1);
    assert!(opened_for(&budgeted, Area::Sleep) <= sleep_records + 1);
    assert_no_violations(&budgeted);
}

/// Test 5: one workout's sample pages may span connections and still match the full run.
#[tokio::test]
async fn a_workout_whose_pages_exceed_the_limit_still_completes() {
    let truth = dataset();
    let long_run = truth
        .workouts
        .workouts
        .iter()
        .find(|workout| workout.max_met == LONG_RUN_MAX_MET)
        .expect("the long run is in the dataset");
    assert!(
        long_run.data_pages.len() > 2,
        "the limit must be smaller than one workout's page count"
    );
    let since = DateTime::from_timestamp(i64::from(long_run.start) - 1, 0).expect("since");
    let until = DateTime::from_timestamp(i64::from(long_run.end) + 1, 0).expect("until");
    let fetch_window = FetchWindow::new(since, until, 2_000).expect("valid window");
    let opts = options(fetch_window);

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &[Area::Workouts],
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut limited = SimOpener::new(Scenario::Default).limiting(2, LimitMode::Refuse);
    let resumed = fetch_areas(
        &mut limited,
        &[Area::Workouts],
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let find_data = |json: &Value| {
        json["workouts"]
            .as_array()
            .expect("workouts")
            .iter()
            .find(|workout| workout["number"].as_i64() == Some(i64::from(long_run.number)))
            .and_then(|workout| workout.get("data").cloned())
            .expect("the long run's sample pages")
    };
    let resumed_data = find_data(&area_json(&resumed, Area::Workouts));
    let baseline_data = find_data(&area_json(&baseline, Area::Workouts));
    assert!(
        resumed_data == baseline_data,
        "the resumed workout's sample pages differ"
    );
    assert!(
        opened_for(&limited, Area::Workouts) > 2,
        "the workout must span several connections"
    );
    assert_no_violations(&limited);
}

/// Test 7: a connection that refuses after two data requests reaches the hard connection cap.
#[tokio::test]
async fn an_area_that_never_finishes_reports_the_connection_cap() {
    let mut opener = SimOpener::new(Scenario::Default).limiting(2, LimitMode::Refuse);
    let report = fetch_areas(
        &mut opener,
        &[Area::Activity],
        &options(window(30, 45)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_error(&report, Area::Activity),
        "the area needed more than 40 connections"
    );
    assert_eq!(opened_for(&opener, Area::Activity), 40);
    assert_no_violations(&opener);
}

/// Test 1: refusing later data requests must not change the files result or the raw bytes.
#[tokio::test]
async fn refused_data_requests_resume_the_files_area() {
    let fetch_window = window(7, 2_000);
    let opts = options(fetch_window);
    let requested = [Area::Files];

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut limited = SimOpener::new(Scenario::Default).limiting(25, LimitMode::Refuse);
    let resumed = fetch_areas(
        &mut limited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_json(&resumed, Area::Files),
        area_json(&baseline, Area::Files),
        "the resumed files JSON differs"
    );
    assert_eq!(
        raw_files(&resumed),
        raw_files(&baseline),
        "the resumed raw files differ or repeat"
    );
    assert!(
        opened_for(&limited, Area::Files) > 1,
        "the files area must span several connections"
    );
    assert_no_violations(&limited);
}

/// Phase 2: PDR off keeps the GPS state machine and skips only the second transfer.
#[tokio::test]
async fn the_files_area_resumes_with_pdr_off() {
    let opts = options(window(7, 2_000))
        .with_ecg_file(false)
        .with_pdr_files(false);
    let requested = [Area::Files];

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    let baseline_files = area_json(&baseline, Area::Files);
    assert!(
        baseline_files["workoutFiles"]
            .as_array()
            .is_some_and(|entries| entries.iter().all(|entry| entry.get("pdr").is_none())),
        "PDR off must not fetch a PDR file: {baseline_files}"
    );

    // 15 requests land in the middle of the trajectory loop with PDR off.
    let mut limited = SimOpener::new(Scenario::Default).limiting(25, LimitMode::Refuse);
    let resumed = fetch_areas(
        &mut limited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_json(&resumed, Area::Files),
        baseline_files,
        "the resumed files JSON differs with PDR off"
    );
    assert_eq!(
        raw_files(&resumed),
        raw_files(&baseline),
        "the resumed raw files differ or repeat with PDR off"
    );
    assert!(
        opened_for(&limited, Area::Files) > 1,
        "the files area must span several connections with PDR off"
    );
    assert_no_violations(&limited);
}

/// Phase 2: both payload flags off remove the ECG and PDR transfers and their raw files.
#[tokio::test]
async fn the_phase_two_flags_off_skip_the_ecg_and_pdr_transfers() {
    let opts = options(window(30, 2_000));
    let flags_off = opts.clone().with_ecg_file(false).with_pdr_files(false);
    let requested = [Area::Files];

    let mut defaults = SimOpener::new(Scenario::Default);
    let default_report = fetch_areas(
        &mut defaults,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    let mut off = SimOpener::new(Scenario::Default);
    let off_report = fetch_areas(
        &mut off,
        &requested,
        &flags_off,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    assert_no_violations(&defaults);
    assert_no_violations(&off);

    let default_files = area_json(&default_report, Area::Files);
    let off_files = area_json(&off_report, Area::Files);
    let trajectories = off_files["workoutFiles"]
        .as_array()
        .expect("workout files")
        .len();
    assert!(trajectories > 0, "the dataset must have trajectories");

    // No PDR entry, no PDR error, no PDR raw file with the flag off.
    assert!(
        off_files["workoutFiles"]
            .as_array()
            .expect("workout files")
            .iter()
            .all(|entry| entry.get("pdr").is_none() && entry.get("pdrError").is_none()),
        "{off_files}"
    );
    let off_names: Vec<&str> = off_report
        .raw_files
        .iter()
        .map(|file| file.name.as_str())
        .collect();
    assert!(
        off_names.iter().all(|name| !name.ends_with("_pdr.bin")),
        "{off_names:?}"
    );
    // The observed Fit 4 has bit 106 clear, so ECG is a capability skip in both runs; the flag-off
    // path adds no ECG transfer either, and the raw list proves it.
    assert!(
        off_names
            .iter()
            .all(|name| *name != "ecg_analysis_data.bin")
    );
    assert_eq!(
        off_files["ecg"]["skipped"],
        "expanded capability 106 (ECG) is not set"
    );
    // The default path keeps PDR and the Fit 4 quirk-7 error, so the CLI shape is unchanged.
    let default_entries = default_files["workoutFiles"]
        .as_array()
        .expect("workout files");
    assert!(
        default_entries
            .iter()
            .any(|entry| entry.get("pdr").is_some()),
        "the default must still fetch PDR"
    );
    assert_eq!(
        default_entries
            .iter()
            .filter(|entry| entry.get("pdrError").is_some())
            .count(),
        1,
        "quirk 7 still reports the missing PDR file id"
    );

    // One `2C/01` per file: the flag-off run saves exactly one init per trajectory.
    let file_inits = |opener: &SimOpener| {
        opener
            .handles
            .iter()
            .map(|handle| {
                handle
                    .served_commands()
                    .iter()
                    .filter(|(service, command)| (*service, *command) == (0x2c, 0x01))
                    .count()
            })
            .sum::<usize>()
    };
    assert_eq!(
        file_inits(&defaults),
        file_inits(&off) + trajectories,
        "PDR off must skip one file init per trajectory"
    );
}

/// Phase 3: workout detail completeness is a desktop-only proof and a dropped page keeps it false.
#[tokio::test]
async fn workout_detail_completeness_is_reported_only_when_asked() {
    let requested = [Area::Workouts];
    let fetch_window = window(30, 2_000);

    // The CLI shape has no field at all.
    let mut plain = SimOpener::new(Scenario::Default);
    let report = fetch_areas(
        &mut plain,
        &requested,
        &options(fetch_window.clone()),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    let cli = area_json(&report, Area::Workouts);
    let cli_entries = cli["workouts"].as_array().expect("workouts");
    assert!(
        cli_entries
            .iter()
            .all(|entry| entry.get("detailComplete").is_none()),
        "the CLI JSON must not grow a completeness field"
    );

    // With the desktop option every parsed page reports true.
    let desktop = options(fetch_window.clone()).with_workout_completeness(true);
    let mut clean = SimOpener::new(Scenario::Default);
    let report = fetch_areas(
        &mut clean,
        &requested,
        &desktop,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    let entries = area_json(&report, Area::Workouts)["workouts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(!entries.is_empty());
    assert!(
        entries.iter().all(|entry| entry["detailComplete"] == true),
        "a clean read must prove every detail"
    );

    // One non-resumable sample page is dropped: the area still succeeds, but that workout is not
    // complete. The store must not mark it and the next sync retries it.
    let mut dropped =
        SimOpener::new(Scenario::Default).poisoning(Area::Workouts, Poison::WorkoutSamplePage);
    let report = fetch_areas(
        &mut dropped,
        &requested,
        &desktop,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    let entries = area_json(&report, Area::Workouts)["workouts"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        entries.iter().any(|entry| entry["detailComplete"] == false),
        "a dropped sample page must leave its workout unproven"
    );
    assert_no_violations(&dropped);
}

/// Phase 2: the CLI's default reader options keep both payloads on.
#[test]
fn the_cli_reader_defaults_keep_the_ecg_and_pdr_files_on() {
    let defaults = huabridge_session::areas::ReaderOptions::default();
    assert!(defaults.include_ecg_file);
    assert!(defaults.include_pdr_files);
    assert!(
        !defaults.include_workout_completeness,
        "the CLI JSON must not grow the desktop-only detailComplete field"
    );
    // The builders are opt-in, so the default `FetchOptions` matches the CLI exactly.
    let window = FetchWindow::new(
        DateTime::from_timestamp(1_700_000_000, 0).expect("timestamp"),
        DateTime::from_timestamp(1_700_100_000, 0).expect("timestamp"),
        2_000,
    )
    .expect("window");
    let options = FetchOptions::new(window);
    assert!(options.reader.include_ecg_file);
    assert!(options.reader.include_pdr_files);
    let flags_off = options.with_ecg_file(false).with_pdr_files(false);
    assert!(!flags_off.reader.include_ecg_file);
    assert!(!flags_off.reader.include_pdr_files);
}

/// Test 2: a connection that stops answering inside a download must resume, not lose files.
#[tokio::test]
async fn a_silent_connection_resumes_the_files_area() {
    // Three days keeps the scenario small: the dictionary and the two most recent workouts still
    // span several `2C/04` blocks, so the silence lands inside a multi-block file.
    let fetch_window = window(3, 2_000);
    let opts = options(fetch_window);
    let requested = [Area::Files];

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    // The limit falls inside a multi-block GPS file, so the block loop sees the silence.
    let mut limited = SimOpener::new(Scenario::Default)
        .limiting(30, LimitMode::Silent)
        .with_timeout(Duration::from_millis(300));
    let resumed = fetch_areas(
        &mut limited,
        &requested,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_json(&resumed, Area::Files),
        area_json(&baseline, Area::Files),
        "the resumed files JSON differs"
    );
    assert_eq!(
        raw_files(&resumed),
        raw_files(&baseline),
        "the resumed raw files differ or repeat"
    );
    let workout_files = area_json(&resumed, Area::Files)["workoutFiles"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert!(
        workout_files
            .iter()
            .all(|entry| entry.get("gpsError").is_none() && entry.get("pdrError").is_none()),
        "a silent connection must not turn a download into a per-workout error"
    );
    assert!(
        opened_for(&limited, Area::Files) > 1,
        "the silent connection must be resumed"
    );
    assert_no_violations(&limited);
}

/// Test 3: `fetch all` under a per-connection limit matches an unlimited `fetch all`.
#[tokio::test]
async fn fetch_all_resumes_every_area_under_a_limit() {
    let fetch_window = window(7, 2_000);
    let opts = options(fetch_window);

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_all(
        &mut unlimited,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut limited = SimOpener::new(Scenario::Default).limiting(25, LimitMode::Refuse);
    let resumed = fetch_all(
        &mut limited,
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    for area in Area::ALL {
        assert_eq!(
            resumed.area(area),
            baseline.area(area),
            "{area:?} differs after resuming"
        );
    }
    assert_eq!(raw_files(&resumed), raw_files(&baseline));
    assert_no_violations(&limited);
}

/// Test 4: a zero budget downloads one file per connection and still matches a full run.
#[tokio::test]
async fn a_zero_budget_downloads_one_file_per_connection() {
    let fetch_window = window(7, 2_000);

    let mut unlimited = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut unlimited,
        &[Area::Files],
        &options(fetch_window.clone()),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut budgeted = SimOpener::new(Scenario::Default);
    let resumed = fetch_areas(
        &mut budgeted,
        &[Area::Files],
        &options_with_budget(fetch_window, Duration::ZERO),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_json(&resumed, Area::Files),
        area_json(&baseline, Area::Files),
        "the zero-budget files JSON differs"
    );
    assert_eq!(raw_files(&resumed), raw_files(&baseline));

    // Each connection completes at most one file, so the count cannot be below the file count;
    // the settings and workout-number preambles add at most a couple of connections.
    let files = baseline.raw_files.len();
    assert!(files > 1, "the scenario must download several files");
    let opened = opened_for(&budgeted, Area::Files);
    assert!(
        opened >= files,
        "{opened} connections for {files} files: a connection completed more than one file"
    );
    assert!(
        opened <= files + 3,
        "{opened} connections for {files} files: the preamble cost too many connections"
    );
    assert_no_violations(&budgeted);
}

/// The Fit 4's "nothing for this window" rejection of `sequence_data` is not a link failure.
///
/// Live on 2026-11-22 the `2C/01` init for the sleep dictionary answered `7f = 0x00023281`. The
/// rejection text stays in `sleep`, and the legacy `sleep_state.bin` fallback runs exactly as it
/// did for `FileTransferError::NoData` before the `7f` check existed.
#[tokio::test]
async fn a_rejected_dictionary_init_keeps_the_legacy_sleep_fallback() {
    let mut opener = SimOpener::new(Scenario::Default).poisoning(
        Area::Files,
        Poison::FirstFileInitCode(WatchError::NO_DATA.code()),
    );
    let report = fetch_areas(
        &mut opener,
        &[Area::Files],
        &options(window(30, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let files = area_json(&report, Area::Files);
    assert_eq!(
        files["sleep"]["error"],
        "The watch rejected 2C/01 (0x00023281)."
    );
    assert!(
        files.get("sleepLegacy").is_some(),
        "the rejected dictionary must fall back to sleep_state.bin"
    );
    assert_eq!(
        opened_for(&opener, Area::Files),
        1,
        "a no-data rejection is not a session limit"
    );
    assert_no_violations(&opener);
}

/// A `0x000186A4` refusal of the same init is a session limit, so the area reconnects.
#[tokio::test]
async fn a_session_refusal_on_the_dictionary_init_stays_resumable() {
    let mut opener = SimOpener::new(Scenario::Default).poisoning(
        Area::Files,
        Poison::FirstFileInitCode(WatchError::SESSION_TOO_LONG.code()),
    );
    let report = fetch_areas(
        &mut opener,
        &[Area::Files],
        &options(window(30, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let files = area_json(&report, Area::Files);
    assert_eq!(files["sleep"]["header"]["dictID"], TRU_SLEEP_DICT_ID);
    assert!(
        files.get("sleepLegacy").is_none(),
        "a session refusal must be retried, not turned into the legacy fallback"
    );
    assert!(
        opened_for(&opener, Area::Files) > 1,
        "the refusal must be retried on a fresh connection"
    );
    assert_no_violations(&opener);
}

/// The approved main-device experiment on `fetch`: the two declarations follow capability
/// discovery, precede the area's first command, and the area is still read.
#[tokio::test]
async fn the_main_device_declaration_runs_before_the_area_commands() {
    let mut opener = SimOpener::new(Scenario::Default)
        .with_main_device(MainDeviceModel::FIT4)
        .with_experiment_main_device(true);
    let report = fetch_areas(
        &mut opener,
        &[Area::Activity],
        &options(window(30, 200)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert!(
        report.area(Area::Activity).is_some_and(AreaOutcome::is_ok),
        "the area must still be read with the experiment on"
    );
    assert_no_violations(&opener);
    for handle in &opener.handles {
        let served = handle.served_commands();
        let declaration = handle
            .main_device_declaration()
            .expect("the declaration reached the watch");
        assert_eq!(declaration.relationship, 1);
        let reverse = served
            .iter()
            .position(|command| *command == (0x01, 0x3f))
            .unwrap_or_else(|| panic!("01/3f missing: {served:?}"));
        let declare = served
            .iter()
            .position(|command| *command == (0x01, 0x3e))
            .unwrap_or_else(|| panic!("01/3e missing: {served:?}"));
        let area = served
            .iter()
            .position(|command| *command == (0x07, 0x03))
            .expect("the activity read starts with 07/03");
        assert!(
            served[..reverse].contains(&(0x01, 0x37)),
            "discovery first: {served:?}"
        );
        assert!(reverse < declare, "reverse capabilities come first");
        assert!(declare < area, "the declaration precedes the area read");
        // The watch asks for phone information right after the declaration; the host answers
        // Gadgetbridge's forced values while the area request is outstanding.
        let answer = handle
            .phone_info_answer()
            .expect("the phone-info request was answered");
        assert_eq!(
            answer.payload,
            [
                0x02, 0x00, 0x04, 0x00, 0x08, 0x02, 0x31, 0x34, 0x11, 0x04, 0x5f, 0x5f, 0xa3, 0x98,
                0x15, 0x00, 0x16, 0x01, 0x00,
            ]
        );
        assert!(served.contains(&(0x01, 0x10)));
    }

    // Switch off: the same watch receives neither declaration.
    let mut plain = SimOpener::new(Scenario::Default).with_main_device(MainDeviceModel::FIT4);
    let baseline = fetch_areas(
        &mut plain,
        &[Area::Activity],
        &options(window(30, 200)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    assert!(
        baseline
            .area(Area::Activity)
            .is_some_and(AreaOutcome::is_ok)
    );
    assert_no_violations(&plain);
    for handle in &plain.handles {
        let served = handle.served_commands();
        for step in [(0x01, 0x3f), (0x01, 0x3e)] {
            assert!(
                !served.contains(&step),
                "switch off sent {step:?}: {served:?}"
            );
        }
    }
}

/// The approved post-auth configure experiment, from `docs/fit4-connection-flow.md`.
///
/// Gadgetbridge queues `01/07`, `01/05` and `01/08` right after authentication
/// (`HuaweiSupportProvider.initializeDeviceConfigure`) and this host normally sends none of them.
/// With the switch on they must arrive first, in that order, before capability discovery, and the
/// area must still be read.
#[tokio::test]
async fn the_configure_experiment_sends_three_commands_before_capability_discovery() {
    let experiment = SimOpener::new(Scenario::Default).with_experiment_configure(true);
    let mut experiment = experiment;
    let report = fetch_areas(
        &mut experiment,
        &[Area::Activity],
        &options(window(30, 200)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert!(
        report.area(Area::Activity).is_some_and(AreaOutcome::is_ok),
        "the area must still be read with the experiment on"
    );
    assert_no_violations(&experiment);

    for handle in &experiment.handles {
        let served = handle.served_commands();
        assert_eq!(
            served.get(..3),
            Some(&[(0x01, 0x07), (0x01, 0x05), (0x01, 0x08)][..]),
            "the configure step must come first, in Gadgetbridge's order: {served:?}"
        );
        assert_eq!(
            served.get(3).copied(),
            Some((0x01, 0x02)),
            "capability discovery follows the configure step: {served:?}"
        );
        assert!(
            !served.contains(&(0x01, 0x05))
                || served.iter().filter(|c| **c == (0x01, 0x05)).count() == 1,
            "set-time is sent once per connection: {served:?}"
        );
    }

    // The same area with the switch off sends none of the three.
    let mut plain = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut plain,
        &[Area::Activity],
        &options(window(30, 200)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    assert!(
        baseline
            .area(Area::Activity)
            .is_some_and(AreaOutcome::is_ok)
    );
    assert_no_violations(&plain);
    for handle in &plain.handles {
        let served = handle.served_commands();
        assert_eq!(served.first().copied(), Some((0x01, 0x02)), "{served:?}");
        for step in [(0x01, 0x05), (0x01, 0x07), (0x01, 0x08)] {
            assert!(
                !served.contains(&step),
                "switch off sent {step:?}: {served:?}"
            );
        }
    }
}

/// The watch's repeated `37/01` config request, answered, keeps a long read on one connection.
///
/// The virtual watch sends three copies at served-command 3, 4 and 5 and closes the connection
/// one command after the third when none was answered (`docs/data/fit4-observed.md` quirk 13). The
/// workouts area needs more commands than that, so with the reply experiment off the read fails and
/// with it on the same read finishes on the first connection.
#[tokio::test]
async fn the_datasync_reply_keeps_a_long_fetch_on_one_connection() {
    let opts = options(window(7, 2_000));

    let mut plain = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut plain,
        &[Area::Workouts],
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    assert!(
        baseline
            .area(Area::Workouts)
            .is_some_and(AreaOutcome::is_ok),
        "the baseline read must finish"
    );

    let mut answered = SimOpener::new(Scenario::Default)
        .with_datasync_config(DataSyncConfigModel::at([3, 4, 5], 1))
        .with_experiment_datasync_reply(DataSyncReply::Ack);
    let report = fetch_areas(
        &mut answered,
        &[Area::Workouts],
        &opts,
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    assert_eq!(
        area_json(&report, Area::Workouts),
        area_json(&baseline, Area::Workouts),
        "the answered read must return the same data"
    );
    assert_eq!(
        opened_for(&answered, Area::Workouts),
        1,
        "one connection must be enough"
    );
    let watch = answered.handles.first().expect("one watch");
    assert!(
        !watch.datasync_answers().is_empty(),
        "the host answered the config request"
    );
    assert_no_violations(&answered);
}

/// The same watch without the experiment keeps cutting the read, which then needs many
/// connections (fetch resumes at the next item; an upload cannot).
#[tokio::test]
async fn without_the_datasync_reply_a_long_fetch_needs_many_connections() {
    let mut opener = SimOpener::new(Scenario::Default)
        .with_datasync_config(DataSyncConfigModel::at([3, 4, 5], 1));
    let report = fetch_areas(
        &mut opener,
        &[Area::Workouts],
        &options(window(7, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    // The data still arrives, but only because every cut is resumed on a fresh connection.
    let opened = opened_for(&opener, Area::Workouts);
    assert!(
        report.area(Area::Workouts).is_some_and(AreaOutcome::is_ok),
        "the resumed read must still finish, got {:?}",
        report.area(Area::Workouts)
    );
    assert!(
        opened > 1,
        "the unanswered copies must cut at least one connection, opened={opened}"
    );
    for handle in &opener.handles {
        assert!(
            handle.datasync_answers().is_empty(),
            "the switch is off, so the host never answers"
        );
    }
    assert!(
        opener
            .handles
            .iter()
            .any(huabridge_sim::transport::SimWatchHandle::is_closed),
        "at least one connection was cut by the watch"
    );
}

/// A fetch with both new switches on reads exactly the same data and completes.
#[tokio::test]
async fn a_fetch_with_the_gadgetbridge_init_experiment_still_completes() {
    let areas = [Area::Device, Area::Activity];
    let mut plain = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut plain,
        &areas,
        &options(window(7, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut opener = SimOpener::new(Scenario::Default).with_experiment_gb_init(true);
    let report = fetch_areas(
        &mut opener,
        &areas,
        &options(window(7, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    for area in areas {
        assert_eq!(
            area_json(&report, area),
            area_json(&baseline, area),
            "the {area:?} read is unchanged by the init queue"
        );
    }
    assert_no_violations(&plain);
    assert_no_violations(&opener);
}

/// Every fetch connection submits the account once, after capability discovery and before the
/// area's first command.
#[tokio::test]
async fn a_fetch_connection_submits_the_account_once_after_discovery() {
    let mut opener = SimOpener::new(Scenario::Default);
    let report = fetch_areas(
        &mut opener,
        &[Area::Device],
        &options(window(7, 2_000)),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    assert!(report.area(Area::Device).is_some_and(AreaOutcome::is_ok));

    let watch = opener.handles.last().expect("one connection");
    let served = watch.served_commands();
    assert_eq!(
        served
            .iter()
            .filter(|command| **command == (0x1a, 0x05))
            .count(),
        1,
        "one account submission per connection"
    );
    assert!(watch.account_submitted());
    assert_eq!(
        served.first(),
        Some(&(0x01, 0x02)),
        "capability discovery comes before the account"
    );
    let account = served
        .iter()
        .position(|command| *command == (0x1a, 0x05))
        .expect("the account was sent");
    assert_eq!(
        served.get(account + 1),
        Some(&(0x01, 0x07)),
        "the account precedes the area's first command"
    );
    assert_no_violations(&opener);
}

/// With no budget, a long area read finishes in one connection because every connection submits
/// the account; the same watch cuts it when the submission is off, and the fetcher reconnects and
/// resumes (`docs/data/fit4-observed.md` quirk 8).
#[tokio::test]
async fn the_account_submission_keeps_a_long_fetch_alive() {
    let fetch_window = window(30, 45);

    let mut plain = SimOpener::new(Scenario::Default);
    let baseline = fetch_areas(
        &mut plain,
        &[Area::Activity],
        &options(fetch_window.clone()),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    let mut opener = SimOpener::new(Scenario::Default).with_session_limit(12);
    let report = fetch_areas(
        &mut opener,
        &[Area::Activity],
        &options(fetch_window.clone()),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    assert_eq!(
        opened_for(&opener, Area::Activity),
        1,
        "the account keeps the read in one connection"
    );
    assert_eq!(
        area_json(&report, Area::Activity),
        area_json(&baseline, Area::Activity)
    );
    assert_no_violations(&opener);

    let mut cut = SimOpener::new(Scenario::Default)
        .with_session_limit(12)
        .with_submit_account(false);
    let report = fetch_areas(
        &mut cut,
        &[Area::Activity],
        &options(fetch_window),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;
    assert!(
        opened_for(&cut, Area::Activity) > 1,
        "without the account the watch ends the connection"
    );
    assert_eq!(
        area_json(&report, Area::Activity),
        area_json(&baseline, Area::Activity),
        "the resumed read still returns the same records"
    );
    assert_no_violations(&cut);
}

/// The desktop's standard sync asks for `device` but not `capabilities`. Capturing the map from
/// the device session must add the document without one wire command or one extra connection.
#[tokio::test]
async fn capturing_capabilities_from_the_device_session_sends_nothing_extra() {
    let fetch_window = window(7, 2_000);

    let mut off = SimOpener::new(Scenario::Default);
    let mut off_progress = Vec::new();
    let without = fetch_areas(
        &mut off,
        &[Area::Device],
        &options(fetch_window.clone()),
        &mut off_progress,
    )
    .await;
    assert!(
        without.area(Area::Capabilities).is_none(),
        "the capture is opt-in"
    );

    let mut on = SimOpener::new(Scenario::Default);
    let mut on_progress = Vec::new();
    let report = fetch_areas(
        &mut on,
        &[Area::Device],
        &options(fetch_window.clone()).with_capture_capabilities(true),
        &mut on_progress,
    )
    .await;

    // The device document itself is untouched.
    assert_eq!(
        area_json(&report, Area::Device),
        area_json(&without, Area::Device)
    );
    // The map is the one the handshake already held.
    let capabilities = area_json(&report, Area::Capabilities);
    assert_eq!(capabilities["services"].as_array().map(Vec::len), Some(27));
    assert_eq!(capabilities["expandedCapabilities"]["dictSleepSync"], true);
    assert_eq!(capabilities["expandedCapabilities"]["bedTime"], true);

    // One connection, identical wire traffic: the capture is in-memory only.
    assert_eq!(on.handles.len(), 1, "one device connection");
    assert_eq!(
        on.handles[0].served_commands(),
        off.handles[0].served_commands(),
        "the flag adds no command"
    );
    assert_eq!(opened_for(&on, Area::Device), 1);
    assert_no_violations(&on);

    // No progress event either: the dialog's area list is the requested areas, unchanged.
    assert_eq!(on_progress, off_progress);

    // And the captured document equals a dedicated `fetch capabilities` read.
    let mut dedicated = SimOpener::new(Scenario::Default);
    let mut dedicated_progress = Vec::new();
    let dedicated_report = fetch_areas(
        &mut dedicated,
        &[Area::Capabilities],
        &options(fetch_window),
        &mut dedicated_progress,
    )
    .await;
    assert_eq!(
        capabilities,
        area_json(&dedicated_report, Area::Capabilities)
    );
}

/// Without a `device` area there is no session to capture from, so nothing is recorded.
#[tokio::test]
async fn capturing_capabilities_without_a_device_area_records_nothing() {
    let mut opener = SimOpener::new(Scenario::Default);
    let mut progress = Vec::new();
    let report = fetch_areas(
        &mut opener,
        &[Area::Alarms],
        &options(window(7, 2_000)).with_capture_capabilities(true),
        &mut progress,
    )
    .await;

    assert!(report.area(Area::Alarms).is_some_and(AreaOutcome::is_ok));
    assert!(report.area(Area::Capabilities).is_none());
    assert_eq!(opened_for(&opener, Area::Capabilities), 0);
    assert_no_violations(&opener);
}

/// A run that requests `capabilities` keeps its own connection and does not capture a duplicate.
#[tokio::test]
async fn capturing_capabilities_defers_to_a_requested_capabilities_area() {
    let mut opener = SimOpener::new(Scenario::Default);
    let mut progress = Vec::new();
    let report = fetch_areas(
        &mut opener,
        &[Area::Device, Area::Capabilities],
        &options(window(7, 2_000)).with_capture_capabilities(true),
        &mut progress,
    )
    .await;

    assert!(
        report
            .area(Area::Capabilities)
            .is_some_and(AreaOutcome::is_ok)
    );
    assert_eq!(opened_for(&opener, Area::Capabilities), 1);
    assert_eq!(opened_for(&opener, Area::Device), 1);
    assert_no_violations(&opener);
}

/// The 10:00 live shape: one dead link is ridden out, and the next area's data still arrives.
///
/// sleep failed `transport timed out` and workouts, the next area, answered; that is how the
/// user's workout was stored. music and files then failed back to back, so files is the second
/// consecutive dead open and the run stops there with nothing left to skip.
#[tokio::test]
async fn an_intermittent_dead_link_does_not_stop_the_opt_in_run() {
    let mut opener = SimOpener::new(Scenario::Default)
        .unreachable_on(Area::Sleep)
        .unreachable_on(Area::Music)
        .unreachable_on(Area::Files);
    let mut progress = Vec::new();
    let requested = [
        Area::Device,
        Area::Activity,
        Area::Sleep,
        Area::Workouts,
        Area::Music,
        Area::Files,
    ];
    let report = fetch_areas(
        &mut opener,
        &requested,
        &options(window(7, 2_000)).with_stop_when_unreachable(true),
        &mut progress,
    )
    .await;

    // Everything before sleep was read, and workouts after sleep still arrived.
    for area in [Area::Device, Area::Activity, Area::Workouts] {
        assert!(
            report.area(area).is_some_and(AreaOutcome::is_ok),
            "{area:?}"
        );
    }
    for area in [Area::Sleep, Area::Music, Area::Files] {
        assert!(
            matches!(report.area(area), Some(AreaOutcome::Error(_))),
            "{area:?} failed on its own attempt"
        );
    }
    // music is the first of the two consecutive dead opens, files the second: the stop names the
    // last one, and files was the final area, so nothing is skipped.
    assert_eq!(
        report.unreachable_areas,
        vec![
            Area::Sleep.name().to_owned(),
            Area::Music.name().to_owned(),
            Area::Files.name().to_owned()
        ]
    );
    assert_eq!(
        report.stopped,
        Some(FetchStop::Unreachable {
            area: Area::Files.name().to_owned(),
        })
    );
    assert_eq!(opened_for(&opener, Area::Workouts), 1);
    assert_no_violations(&opener);
}

/// Two consecutive dead opens stop the run; the areas after them are skipped, not failed.
#[tokio::test]
async fn two_consecutive_dead_areas_stop_and_skip_the_rest() {
    let mut opener = SimOpener::new(Scenario::Default)
        .unreachable_on(Area::Activity)
        .unreachable_on(Area::Sleep);
    let mut progress = Vec::new();
    let report = fetch_areas(
        &mut opener,
        &[Area::Device, Area::Activity, Area::Sleep, Area::Workouts],
        &options(window(7, 2_000)).with_stop_when_unreachable(true),
        &mut progress,
    )
    .await;

    // The area before the dead links keeps its data.
    assert!(report.area(Area::Device).is_some_and(AreaOutcome::is_ok));
    // The dead areas are errors, not skips: their links were attempted.
    assert!(!area_error(&report, Area::Activity).is_empty());
    assert!(!area_error(&report, Area::Sleep).is_empty());
    // Workouts was never started: it says so with the one shared message.
    assert_eq!(
        report.area(Area::Workouts),
        Some(&AreaOutcome::Skipped(UNREACHABLE_AREA_SKIP.to_owned()))
    );
    // The run is bounded: no open after the second dead area.
    assert_eq!(opened_for(&opener, Area::Activity), 1);
    assert_eq!(opened_for(&opener, Area::Sleep), 1);
    assert_eq!(opened_for(&opener, Area::Workouts), 0);
    assert_eq!(
        report.stopped,
        Some(FetchStop::Unreachable {
            area: Area::Sleep.name().to_owned(),
        })
    );

    // The progress stream never claims to have started a skipped area.
    let started: Vec<Area> = progress
        .iter()
        .filter_map(|event| match event {
            FetchEvent::AreaStarted(area) => Some(*area),
            _ => None,
        })
        .collect();
    assert_eq!(started, vec![Area::Device, Area::Activity, Area::Sleep]);
    assert_no_violations(&opener);
}

/// The 10:03 live shape: every link is dead, so the run stops after two opens.
#[tokio::test]
async fn an_all_dead_link_stops_after_two_opens() {
    let mut opener = SimOpener::new(Scenario::Default)
        .unreachable_on(Area::Device)
        .unreachable_on(Area::Activity)
        .unreachable_on(Area::Sleep)
        .unreachable_on(Area::Workouts);
    let mut progress = Vec::new();
    let report = fetch_areas(
        &mut opener,
        &[Area::Device, Area::Activity, Area::Sleep, Area::Workouts],
        &options(window(7, 2_000)).with_stop_when_unreachable(true),
        &mut progress,
    )
    .await;

    assert!(matches!(
        report.area(Area::Device),
        Some(AreaOutcome::Error(_))
    ));
    assert!(matches!(
        report.area(Area::Activity),
        Some(AreaOutcome::Error(_))
    ));
    for area in [Area::Sleep, Area::Workouts] {
        assert_eq!(
            report.area(area),
            Some(&AreaOutcome::Skipped(UNREACHABLE_AREA_SKIP.to_owned())),
            "{area:?}"
        );
    }
    assert_eq!(
        report.stopped,
        Some(FetchStop::Unreachable {
            area: Area::Activity.name().to_owned(),
        })
    );
    assert_eq!(
        opener.opened,
        vec![Area::Device, Area::Activity],
        "the all-dead run must stop after two areas, not six"
    );
    assert_no_violations(&opener);
}

/// Without the opt-in flag the run keeps opening every area, exactly as the CLI does today.
#[tokio::test]
async fn the_cli_run_keeps_trying_every_area_after_a_dead_link() {
    let mut opener = SimOpener::new(Scenario::Default).unreachable_on(Area::Activity);
    let mut progress = Vec::new();
    let options = options(window(7, 2_000));
    assert!(
        !options.stop_when_unreachable,
        "the default must stay the CLI's behaviour"
    );
    let report = fetch_areas(
        &mut opener,
        &[Area::Device, Area::Activity, Area::Sleep],
        &options,
        &mut progress,
    )
    .await;

    for area in [Area::Activity, Area::Sleep] {
        assert!(
            report.area(area).is_some(),
            "{area:?} was attempted on its own"
        );
    }
    // Activity's own attempt fails; the run still opens Sleep, which answers normally.
    assert!(matches!(
        report.area(Area::Activity),
        Some(AreaOutcome::Error(_))
    ));
    assert!(report.area(Area::Sleep).is_some_and(AreaOutcome::is_ok));
    assert_eq!(opened_for(&opener, Area::Sleep), 1);
    assert_eq!(report.stopped, None);
    assert!(
        report.unreachable_areas.is_empty(),
        "the CLI collects no list"
    );
    // The serialized report grows no `stopped`/`unreachableAreas` key, so a CLI consumer sees the
    // old shape.
    let json = serde_json::to_value(&report).expect("serializes");
    assert!(json.get("stopped").is_none(), "unexpected stop key: {json}");
    assert!(
        json.get("unreachableAreas").is_none(),
        "unexpected unreachable list: {json}"
    );
}

/// A timeout during an area's own reads is not a dead link: the run continues with the next area.
#[tokio::test]
async fn a_mid_read_timeout_does_not_stop_the_opt_in_run() {
    let mut opener = SimOpener::new(Scenario::Default)
        .limiting(25, LimitMode::Silent)
        .with_timeout(Duration::from_millis(300));
    let report = fetch_areas(
        &mut opener,
        &[Area::Activity, Area::Sleep],
        &options(window(7, 2_000)).with_stop_when_unreachable(true),
        &mut huabridge_session::fetch::NullFetchProgress,
    )
    .await;

    // Both areas were attempted: the watch answered the handshakes, so each area's own read
    // failure (and its resume path) is the right response, not a whole-run stop.
    assert!(opened_for(&opener, Area::Sleep) > 0);
    assert_eq!(report.stopped, None);
}

// ---------------------------------------------------------------------------------------------
// 25/05 page correlation

const PAGED_TRACKS: [(u16, &str, &str, &str); 4] = [
    (1, "One", "Artist", "one.mp3"),
    (2, "Two", "Artist", "two.mp3"),
    (3, "Three", "Artist", "three.mp3"),
    (4, "Four", "Artist", "four.mp3"),
];

fn paged_library() -> MusicLibraryModel {
    MusicLibraryModel {
        frame_count: 2,
        current_music_count: 4,
        tracks: PAGED_TRACKS
            .iter()
            .map(|(index, title, artist, file)| MusicTrackModel {
                index: *index,
                title: (*title).to_owned(),
                artist: (*artist).to_owned(),
                file: (*file).to_owned(),
            })
            .collect(),
        playlists: vec![MusicPlaylistModel {
            id: 1,
            name: "Favourites".to_owned(),
            frame_count: 4,
        }],
    }
}

fn music_config() -> SimConfig {
    SimConfig::default()
        .with_intent(Intent::Fetch(Area::Music))
        .with_music_library(paged_library())
}

async fn connect_music<T: Transport + 'static>(
    transport: T,
) -> Result<AuthenticatedSession, ConnectError> {
    connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store_with_verified(),
        &account(),
        ConnectOptions::new(SessionIntent::Fetch(Area::Music), clock())
            .with_device_address(SIM_ADDRESS)
            .with_timeout(Duration::from_millis(500)),
    )
    .await
}

async fn open_music(config: SimConfig) -> (AuthenticatedSession, SimWatchHandle) {
    let (transport, watch) = SimTransport::start(config).expect("start the virtual watch");
    let session = connect_music(transport).await.expect("authenticate");
    (session, watch)
}

/// A plaintext `25/05` page with an optional top-level `01` echo.
fn page_payload(
    tracks: &[(u16, &str, &str, &str)],
    end_index: u16,
    echo: Option<&[u8]>,
) -> Vec<u8> {
    let items: Vec<TlvField> = tracks
        .iter()
        .map(|(index, title, artist, file)| {
            TlvField::new(
                0x83,
                Tlv::encode(&[
                    TlvField::new(0x04, index.to_be_bytes().to_vec()),
                    TlvField::new(0x05, title.as_bytes().to_vec()),
                    TlvField::new(0x06, artist.as_bytes().to_vec()),
                    TlvField::new(0x07, file.as_bytes().to_vec()),
                ]),
            )
        })
        .collect();
    let mut fields = Vec::new();
    if let Some(echo) = echo {
        fields.push(TlvField::new(0x01, echo.to_vec()));
    }
    fields.push(TlvField::new(0x04, end_index.to_be_bytes().to_vec()));
    fields.push(TlvField::new(0x82, Tlv::encode(&items)));
    Tlv::encode(&fields)
}

/// The plaintext `25/05` page as framed wire bytes.
fn page_frames(tracks: &[(u16, &str, &str, &str)], end_index: u16, echo: Option<&[u8]>) -> Vec<u8> {
    encode_frames(
        &Message::new(0x25, 0x05, page_payload(tracks, end_index, echo)),
        1022,
    )
    .expect("valid frames")
    .concat()
}

/// Re-frame one message exactly as it arrived (its payload stays sealed).
fn frames_of(message: &Message) -> Vec<u8> {
    encode_frames(message, 1022).expect("valid frames").concat()
}

/// What the transport does to the second `25/05` exchange (or the first, for the legacy case).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PageFault {
    /// Return the encrypted page-0 reply before the watch's page-1 reply.
    StaleThenCorrect,
    /// Return the encrypted page-0 reply and never the watch's page-1 reply.
    StaleOnly,
    /// Return the encrypted ordinal-free error that trail page 0 before the watch's page-1 reply.
    StaleErrorThenCorrect,
    /// Return only that encrypted ordinal-free error and never the watch's page-1 reply.
    StaleErrorOnly,
    /// Answer page 1 with a plaintext page that has no ordinal.
    MissingEcho,
    /// Answer page 1 with a plaintext page whose ordinal is not a `u16`.
    MalformedEcho,
    /// Forward page 1 and return the watch's reply twice in one batch.
    DuplicateCorrect,
    /// Answer page 0 with a plaintext page that has no ordinal, then let page 1 through.
    MissingEchoFirstPage,
}

/// A simulator transport that can replay or damage one `25/05` exchange.
struct PageTransport {
    inner: SimTransport,
    fault: PageFault,
    page_requests: usize,
    capture: Option<FrameDecoder>,
    captured: Vec<u8>,
    stale: Option<Vec<u8>>,
    pending: Option<Vec<u8>>,
    override_reply: Option<Vec<u8>>,
    blocked: bool,
    duplicate_next: bool,
}

impl PageTransport {
    fn new(inner: SimTransport, fault: PageFault) -> Self {
        Self {
            inner,
            fault,
            page_requests: 0,
            capture: None,
            captured: Vec::new(),
            stale: None,
            pending: None,
            override_reply: None,
            blocked: false,
            duplicate_next: false,
        }
    }

    fn is_page_request(bytes: &[u8]) -> bool {
        messages_of(bytes).is_some_and(|messages| {
            messages
                .iter()
                .any(|message| (message.service, message.command) == (0x25, 0x05))
        })
    }
}

impl Transport for PageTransport {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if Self::is_page_request(bytes) {
            self.page_requests += 1;
            match (self.fault, self.page_requests) {
                (PageFault::MissingEchoFirstPage, 1) => {
                    self.override_reply = Some(page_frames(&PAGED_TRACKS[..2], 3, None));
                    return Ok(());
                }
                (PageFault::MissingEcho, 2) => {
                    self.override_reply = Some(page_frames(&PAGED_TRACKS[2..], 5, None));
                    self.blocked = true;
                    return Ok(());
                }
                (PageFault::MalformedEcho, 2) => {
                    self.override_reply =
                        Some(page_frames(&PAGED_TRACKS[2..], 5, Some(&[0, 1, 0])));
                    self.blocked = true;
                    return Ok(());
                }
                (
                    PageFault::StaleThenCorrect
                    | PageFault::StaleOnly
                    | PageFault::StaleErrorThenCorrect
                    | PageFault::StaleErrorOnly,
                    2,
                ) => {
                    self.pending = Some(self.stale.take().expect("the first page was captured"));
                    if matches!(self.fault, PageFault::StaleOnly | PageFault::StaleErrorOnly) {
                        self.blocked = true;
                        return Ok(());
                    }
                }
                (PageFault::DuplicateCorrect, 2) => self.duplicate_next = true,
                _ => {}
            }
            if self.page_requests == 1 {
                self.capture = Some(FrameDecoder::new());
                self.captured.clear();
            }
        }
        if self.blocked {
            return Ok(());
        }
        self.inner.write(bytes).await
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if let Some(reply) = self.override_reply.take() {
            return Some(reply);
        }
        if let Some(reply) = self.pending.take() {
            return Some(reply);
        }
        if self.blocked {
            return None;
        }
        let chunk = self.inner.read().await?;
        if let Some(decoder) = self.capture.as_mut() {
            self.captured.extend_from_slice(&chunk);
            if let Ok(messages) = decoder.push(&chunk) {
                let pages: Vec<&Message> = messages
                    .iter()
                    .filter(|message| (message.service, message.command) == (0x25, 0x05))
                    .collect();
                if !pages.is_empty() {
                    self.capture = None;
                    if matches!(
                        self.fault,
                        PageFault::StaleErrorThenCorrect | PageFault::StaleErrorOnly
                    ) && let Some(error) = pages.get(1)
                    {
                        // Keep only page 0's trailing ordinal-free error for the next request,
                        // and let the client see page 0 alone.
                        self.stale = Some(frames_of(error));
                        self.captured.clear();
                        return Some(frames_of(pages[0]));
                    }
                    self.stale = Some(std::mem::take(&mut self.captured));
                }
            }
        }
        if self.duplicate_next {
            self.duplicate_next = false;
            let mut doubled = chunk.clone();
            doubled.extend_from_slice(&chunk);
            return Some(doubled);
        }
        Some(chunk)
    }

    async fn close(&mut self) {
        self.inner.close().await;
    }
}

async fn open_music_with_page_fault(
    config: SimConfig,
    fault: PageFault,
) -> (AuthenticatedSession, SimWatchHandle) {
    let (transport, watch) = SimTransport::start(config).expect("start the virtual watch");
    let session = connect_music(PageTransport::new(transport, fault))
        .await
        .expect("authenticate");
    (session, watch)
}

async fn open_music_with_fault(fault: PageFault) -> (AuthenticatedSession, SimWatchHandle) {
    open_music_with_page_fault(music_config(), fault).await
}

#[tokio::test]
async fn music_pages_are_requested_and_returned_in_order() {
    let (mut session, watch) = open_music(music_config()).await;
    let read = music::read(&mut session).await.expect("music read");

    assert_eq!(read.frame_count, 2);
    let indices: Vec<Option<u64>> = read.tracks.iter().map(|track| track.index).collect();
    assert_eq!(indices, vec![Some(1), Some(2), Some(3), Some(4)]);
    let titles: Vec<&str> = read
        .tracks
        .iter()
        .map(|track| track.title.as_deref().unwrap_or_default())
        .collect();
    assert_eq!(titles, vec!["One", "Two", "Three", "Four"]);
    assert_eq!(read.playlists.len(), 1);
    assert_eq!(read.playlists[0].name.as_deref(), Some("Favourites"));

    let pages = watch
        .served_commands()
        .iter()
        .filter(|(service, command)| (*service, *command) == (0x25, 0x05))
        .count();
    assert_eq!(pages, 2, "both pages were requested over the wire");
    assert!(watch.violations().is_empty());
    session.close().await;
}

#[tokio::test]
async fn the_cli_pre_upload_gate_sees_the_whole_paged_library() {
    let (mut session, _watch) = open_music(music_config()).await;
    let capabilities = read_upload_capabilities(&mut session)
        .await
        .expect("pre-upload capability read");

    assert!(capabilities.synced);
    assert_eq!(capabilities.track_count, 4);
    assert_eq!(capabilities.available_space_mb, Some(4_198));
    assert_eq!(capabilities.max_tracks, Some(100));
    assert_eq!(capabilities.formats, vec!["mp3", "wav", "aac", "sbc"]);
    assert!(upload_problem("song.mp3", 1_000_000, &capabilities).is_none());
    assert!(upload_problem("song.ogg", 1_000, &capabilities).is_some());
    session.close().await;
}

#[tokio::test]
async fn the_first_page_accepts_a_legacy_reply_without_an_ordinal() {
    let (mut session, _watch) = open_music_with_fault(PageFault::MissingEchoFirstPage).await;
    let read = music::read(&mut session)
        .await
        .expect("the first page needs no ordinal");

    let indices: Vec<Option<u64>> = read.tracks.iter().map(|track| track.index).collect();
    assert_eq!(indices, vec![Some(1), Some(2), Some(3), Some(4)]);
    session.close().await;
}

#[tokio::test]
async fn a_stale_encrypted_prior_page_is_ignored_before_the_right_one() {
    let (mut session, watch) = open_music_with_fault(PageFault::StaleThenCorrect).await;
    let read = music::read(&mut session).await.expect("music read");

    let indices: Vec<Option<u64>> = read.tracks.iter().map(|track| track.index).collect();
    assert_eq!(indices, vec![Some(1), Some(2), Some(3), Some(4)]);
    let pages = watch
        .served_commands()
        .iter()
        .filter(|(service, command)| (*service, *command) == (0x25, 0x05))
        .count();
    assert_eq!(pages, 2);
    session.close().await;
}

#[tokio::test]
async fn a_stale_prior_page_alone_fails_closed() {
    let (mut session, _watch) = open_music_with_fault(PageFault::StaleOnly).await;
    let error = music::read(&mut session)
        .await
        .expect_err("no page 1 reply");

    assert!(
        matches!(error, AreaError::Channel(ChannelError::Timeout)),
        "expected a timeout, got {error:?}"
    );
}

#[tokio::test]
async fn sync_timing_records_areas_files_subreads_and_bytes() {
    let mut opener = SimOpener::new(Scenario::Default);
    let mut progress = Vec::new();
    let mut timing = SyncTiming::new(true);
    let report = fetch_areas_with_timing(
        &mut opener,
        &Area::ALL,
        &options(window(30, 2_000)),
        &mut progress,
        &mut timing,
    )
    .await;

    // The report and the wire behaviour are unchanged: only the recorder saw the timings.
    assert_eq!(report.results.len(), Area::ALL.len());
    assert_eq!(timing.areas().len(), Area::ALL.len());
    assert_no_violations(&opener);
    for area in timing.areas() {
        assert!(
            area.connections > 0,
            "{:?} opened no connection: {area:?}",
            area.area
        );
    }

    let files = timing
        .areas()
        .iter()
        .find(|area| area.area == Area::Files)
        .expect("a files timing record");
    assert_eq!(files.outcome, TimingOutcome::Ok);
    let files = files.files.as_ref().expect("files timing detail");
    assert!(files.total_bytes() > 0, "no file bytes were counted");
    assert!(files.total_files() > 0, "no files were counted");
    assert!(
        files
            .subreads
            .iter()
            .any(|entry| entry.subread == "sleep" && entry.bytes > 0),
        "the dictionary sleep transfer is not timed: {files:?}"
    );
    assert!(
        files.subreads.iter().any(|entry| entry.subread == "stress"),
        "the stress sub-read is not timed: {files:?}"
    );
    assert!(
        files
            .subreads
            .iter()
            .any(|entry| entry.subread == "workoutFiles" && entry.bytes > 0),
        "the workout files are not timed: {files:?}"
    );
    assert!(
        files
            .transfers
            .iter()
            .any(|entry| entry.kind == "gps" && entry.bytes > 0),
        "GPS bytes are not split from the workout files total: {files:?}"
    );

    let summary = timing.summary();
    assert!(summary.contains("sync timing run"), "{summary}");
    assert!(summary.contains("files_bytes="), "{summary}");
    // The summary must not carry a file name, workout number, address or health value.
    assert!(!summary.contains(".bin"), "{summary}");
    assert!(!summary.contains("AA:BB"), "{summary}");
    assert!(!summary.contains("workout"), "{summary}");
}

#[tokio::test]
async fn sync_timing_does_not_change_the_read_order_or_the_report() {
    let mut baseline_opener = SimOpener::new(Scenario::Default);
    let mut baseline_progress = Vec::new();
    let baseline = fetch_areas(
        &mut baseline_opener,
        &Area::ALL,
        &options(window(30, 2_000)),
        &mut baseline_progress,
    )
    .await;

    let mut timed_opener = SimOpener::new(Scenario::Default);
    let mut timed_progress = Vec::new();
    let mut timing = SyncTiming::new(true);
    let timed = fetch_areas_with_timing(
        &mut timed_opener,
        &Area::ALL,
        &options(window(30, 2_000)),
        &mut timed_progress,
        &mut timing,
    )
    .await;

    // Instrumentation off versus on: the same documents, raw bytes, progress lines, area order
    // and every command the watch served.
    assert_eq!(baseline.results, timed.results);
    assert_eq!(raw_files(&baseline), raw_files(&timed));
    assert_eq!(baseline_progress, timed_progress);
    assert_eq!(baseline_opener.opened, timed_opener.opened);
    let baseline_commands: Vec<Vec<(u8, u8)>> = baseline_opener
        .handles
        .iter()
        .map(|handle| handle.served_commands())
        .collect();
    let timed_commands: Vec<Vec<(u8, u8)>> = timed_opener
        .handles
        .iter()
        .map(|handle| handle.served_commands())
        .collect();
    assert_eq!(baseline_commands, timed_commands);
    assert_no_violations(&baseline_opener);
    assert_no_violations(&timed_opener);
}

#[tokio::test]
async fn a_disabled_sync_timing_recorder_keeps_no_records() {
    let mut opener = SimOpener::new(Scenario::Default);
    let mut progress = Vec::new();
    let mut timing = SyncTiming::new(false);
    let report = fetch_areas_with_timing(
        &mut opener,
        &Area::ALL,
        &options(window(30, 2_000)),
        &mut progress,
        &mut timing,
    )
    .await;

    assert_eq!(report.results.len(), Area::ALL.len());
    assert!(timing.areas().is_empty());
    assert_no_violations(&opener);
}

/// Sanitized simulator benchmark: prints the area, Files sub-read and run lines.
///
/// Ignored so the normal suite does not print; run with
/// `cargo test -p huabridge-session --test session2_fetch sync_timing_benchmark -- --ignored --nocapture`.
/// The numbers are in-process simulator times, not Bluetooth throughput.
#[tokio::test]
#[ignore = "sanitized benchmark: prints timing lines for the simulator"]
#[allow(clippy::print_stdout)]
async fn sync_timing_benchmark() {
    let mut opener = SimOpener::new(Scenario::Default);
    let mut progress = Vec::new();
    let mut timing = SyncTiming::new(true);
    let _ = fetch_areas_with_timing(
        &mut opener,
        &Area::ALL,
        &options(window(30, 2_000)),
        &mut progress,
        &mut timing,
    )
    .await;

    for area in timing.areas() {
        println!("{}", area.summary());
        if let Some(files) = &area.files {
            for subread in &files.subreads {
                println!(
                    "sync timing file area=files subread={} outcome={} elapsed_ms={:.1} \
                     wait_ms={:.1} files={} bytes={}",
                    subread.subread,
                    subread.outcome,
                    subread.elapsed.as_secs_f64() * 1_000.0,
                    subread.wait.as_secs_f64() * 1_000.0,
                    subread.files,
                    subread.bytes,
                );
            }
            for transfer in &files.transfers {
                println!(
                    "sync timing transfer area=files kind={} outcome={} elapsed_ms={:.1} \
                     wait_ms={:.1} files={} bytes={}",
                    transfer.kind,
                    transfer.outcome,
                    transfer.elapsed.as_secs_f64() * 1_000.0,
                    transfer.wait.as_secs_f64() * 1_000.0,
                    transfer.files,
                    transfer.bytes,
                );
            }
        }
    }
    println!("{}", timing.summary());
}

/// The desktop operating shape: flags off, then one incremental second read.
///
/// Run with `cargo test -p huabridge-session --test session2_fetch sync_timing_desktop_benchmark
/// -- --ignored --nocapture`. It prints the same privacy-safe lines with a `mode=` prefix; the
/// second run's windows and skip sets are the ones `incremental_plan` derives from a populated
/// store. Offline and in-process, like the other benchmark.
#[tokio::test]
#[ignore = "sanitized benchmark: prints the desktop first/second sync timing"]
#[allow(clippy::print_stdout)]
async fn sync_timing_desktop_benchmark() {
    // The desktop's standard selection: device carries the capability map, files runs last.
    let areas = [
        Area::Device,
        Area::Activity,
        Area::Sleep,
        Area::Workouts,
        Area::Music,
        Area::Files,
    ];
    let base = window(30, 2_000);
    let first_options = options(base.clone())
        .with_ecg_file(false)
        .with_pdr_files(false);

    let mut first_opener = SimOpener::new(Scenario::Default);
    let mut first_timing = SyncTiming::new(true);
    let first = fetch_areas_with_timing(
        &mut first_opener,
        &areas,
        &first_options,
        &mut Vec::new(),
        &mut first_timing,
    )
    .await;
    print_desktop_run("desktop-first", &first_timing);

    // Derive the second run's plan from what the first stored: every workout detail and every
    // trajectory is now complete, and the three time-ranged areas only need their overlaps. The
    // desktop records durable coverage for those reads; the session crate has no store, so this
    // benchmark models that covered state explicitly rather than calling `incremental_plan`.
    let workouts = area_json(&first, Area::Workouts);
    let entries = workouts["workouts"].as_array().cloned().unwrap_or_default();
    let detail_numbers: Vec<i64> = entries
        .iter()
        .filter_map(|entry| entry["number"].as_i64())
        .collect();
    let trajectory_numbers: Vec<i64> = entries
        .iter()
        .filter(|entry| entry["hasTrajectoryFile"].as_bool() == Some(true))
        .filter_map(|entry| entry["number"].as_i64())
        .collect();
    let overlap = |hours: i64| {
        FetchWindow::new(
            base.until - chrono::Duration::hours(hours),
            base.until,
            2_000,
        )
        .expect("narrow window")
    };
    let second_options = options(base.clone())
        .with_ecg_file(false)
        .with_pdr_files(false)
        .with_area_window(Area::Activity, overlap(3))
        .with_area_window(Area::Sleep, overlap(36))
        // The simulator's stress file is an unsupported version, which is not coverage, so a real
        // `incremental_plan` keeps the Files window full here. The stored-complete trajectory set
        // still skips every GPS transfer.
        .with_skip_workout_details(detail_numbers)
        .with_skip_workout_trajectories(trajectory_numbers);

    let mut second_opener = SimOpener::new(Scenario::Default);
    let mut second_timing = SyncTiming::new(true);
    let _ = fetch_areas_with_timing(
        &mut second_opener,
        &areas,
        &second_options,
        &mut Vec::new(),
        &mut second_timing,
    )
    .await;
    print_desktop_run("desktop-second", &second_timing);
}

#[allow(clippy::print_stdout)]
fn print_desktop_run(mode: &str, timing: &SyncTiming) {
    for area in timing.areas() {
        println!("sync timing mode={mode} {}", area.summary());
        if let Some(files) = &area.files {
            for subread in &files.subreads {
                println!(
                    "sync timing mode={mode} file area=files subread={} outcome={} \
                     elapsed_ms={:.1} wait_ms={:.1} files={} bytes={}",
                    subread.subread,
                    subread.outcome,
                    subread.elapsed.as_secs_f64() * 1_000.0,
                    subread.wait.as_secs_f64() * 1_000.0,
                    subread.files,
                    subread.bytes,
                );
            }
            for transfer in &files.transfers {
                println!(
                    "sync timing mode={mode} transfer area=files kind={} outcome={} \
                     elapsed_ms={:.1} wait_ms={:.1} files={} bytes={}",
                    transfer.kind,
                    transfer.outcome,
                    transfer.elapsed.as_secs_f64() * 1_000.0,
                    transfer.wait.as_secs_f64() * 1_000.0,
                    transfer.files,
                    transfer.bytes,
                );
            }
        }
    }
    println!("sync timing mode={mode} {}", timing.summary());
}

#[tokio::test]
async fn a_stale_encrypted_unkeyed_error_is_ignored_before_the_right_one() {
    let config = music_config().with_music_page_fault(MusicPageFault::TrailingError);
    let (mut session, watch) =
        open_music_with_page_fault(config, PageFault::StaleErrorThenCorrect).await;
    let read = music::read(&mut session).await.expect("music read");

    let indices: Vec<Option<u64>> = read.tracks.iter().map(|track| track.index).collect();
    assert_eq!(indices, vec![Some(1), Some(2), Some(3), Some(4)]);
    let pages = watch
        .served_commands()
        .iter()
        .filter(|(service, command)| (*service, *command) == (0x25, 0x05))
        .count();
    assert_eq!(pages, 2);
    session.close().await;
}

#[tokio::test]
async fn a_stale_unkeyed_error_alone_fails_closed() {
    let config = music_config().with_music_page_fault(MusicPageFault::TrailingError);
    let (mut session, _watch) = open_music_with_page_fault(config, PageFault::StaleErrorOnly).await;
    let error = music::read(&mut session)
        .await
        .expect_err("the stale error must not be attributed to page 1");

    assert!(
        matches!(error, AreaError::Channel(ChannelError::Timeout)),
        "expected a timeout, got {error:?}"
    );
}

#[tokio::test]
async fn a_matching_ordinal_rejection_reaches_the_watch_error_path() {
    let config = music_config().with_music_page_fault(MusicPageFault::MatchingError);
    let (mut session, _watch) = open_music(config).await;
    let error = music::read(&mut session)
        .await
        .expect_err("page 1 was rejected");

    assert!(
        matches!(
            error,
            AreaError::Watch {
                code,
                ref request,
            } if code == RESULT_NO_DATA && request == "25/05"
        ),
        "expected the watch error, got {error:?}"
    );
}

#[tokio::test]
async fn a_missing_or_malformed_ordinal_after_page_zero_fails_closed() {
    for fault in [PageFault::MissingEcho, PageFault::MalformedEcho] {
        let (mut session, _watch) = open_music_with_fault(fault).await;
        let error = music::read(&mut session)
            .await
            .expect_err("no usable page 1");
        assert!(
            matches!(error, AreaError::Channel(ChannelError::Timeout)),
            "{fault:?}: expected a timeout, got {error:?}"
        );
    }
}

#[tokio::test]
async fn a_duplicate_page_in_one_batch_is_refused() {
    let (mut session, _watch) = open_music_with_fault(PageFault::DuplicateCorrect).await;
    let error = music::read(&mut session).await.expect_err("duplicate page");

    assert!(
        matches!(error, AreaError::Channel(ChannelError::DuplicateResponse)),
        "expected DuplicateResponse, got {error:?}"
    );
}
