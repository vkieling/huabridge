#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end music upload against the virtual Watch Fit 4, one and several connections.
//!
//! The virtual watch plays the watch side of the `28`/`25/09` handshake independently of the
//! client codec, stores the bytes it receives and the metadata it asked for. These tests prove the
//! uploaded file is byte-identical, that no command left the upload's policy, and that the
//! reconnects the live Fit 4 forces (it ends an upload connection after about 26 s) resume at the
//! offset the watch reports.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::Intent;
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::connect_with;
use huabridge_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, SessionIntent,
};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::music_upload::{
    CutoffCode, MAX_SKIPPED_PUSHES, MAX_UPLOAD_CONNECTIONS, MusicUploadError, MusicUploadMetadata,
    MusicUploadOutcome, UploadOptions, UploadProgress, UploadSessions, UploadStage, UploadStep,
    upload_music,
};
use huabridge_sim::engine::{
    MusicMetadataTiming, MusicStoredName, SimConfig, UploadCarry, UploadCutoff, UploadPushPoint,
    UploadResume, UploadResumeMode, UploadRound,
};
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};
use huabridge_transport::{Transport, TransportError};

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

/// A deterministic fake track large enough for several chunk requests.
fn track() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(20_000);
    bytes.extend_from_slice(b"ID3\x04\x00\x00\x00\x00\x00\x00");
    for index in 0..20_000_u32 {
        bytes.push((index % 251) as u8);
    }
    bytes
}

fn metadata() -> MusicUploadMetadata {
    MusicUploadMetadata {
        file_name: "glass_harbour.mp3".to_owned(),
        title: "Glass Harbour".to_owned(),
        artist: "Neon Ferry".to_owned(),
    }
}

/// The same verified watch with the strict metadata name rule.
fn strict_metadata_profile() -> DeviceProfile {
    let mut profile = DeviceProfile::watch_fit_4();
    profile.quirks.music_metadata_name_can_differ = false;
    profile
}

/// One virtual watch per connection, all playing the same scenario.
///
/// The upload's reconnect goes through this, so every connection is a real handshake on a fresh
/// `SimTransport`, exactly like the CLI's `Backend::open_upload` or the desktop's `WatchOpener`.
struct SimSessions {
    config: SimConfig,
    profile: DeviceProfile,
    store: MemoryStore,
    account: Account,
    watches: Vec<SimWatchHandle>,
    session: Option<AuthenticatedSession>,
    /// When set, the next watch connection is wrapped so its reads stop after a chunk batch.
    stall_after_a_chunk: bool,
    /// The per-connection account submission (`1a/05`); on unless a test turns it off.
    submit_account: bool,
    /// Ends a virtual watch connection after this many served commands unless `1a/05` arrived.
    session_limit: Option<u32>,
}

impl SimSessions {
    fn new(config: SimConfig) -> Self {
        Self {
            config,
            profile: DeviceProfile::watch_fit_4(),
            store: store_with_verified(),
            account: account(),
            watches: Vec::new(),
            session: None,
            stall_after_a_chunk: false,
            submit_account: true,
            session_limit: None,
        }
    }

    /// Uses another model profile, e.g. one with the metadata-name quirk cleared.
    fn with_profile(mut self, profile: DeviceProfile) -> Self {
        self.profile = profile;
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

    fn stalling(config: SimConfig) -> Self {
        Self {
            stall_after_a_chunk: true,
            ..Self::new(config)
        }
    }

    fn last_watch(&self) -> &SimWatchHandle {
        self.watches.last().expect("at least one connection")
    }
}

impl UploadSessions for SimSessions {
    fn session(&mut self) -> &mut AuthenticatedSession {
        self.session.as_mut().expect("an open upload session")
    }

    async fn connect(&mut self) -> Result<(), ConnectError> {
        let mut config = self.config.clone();
        if let Some(limit) = self.session_limit {
            config = config.with_session_limit(limit);
        }
        let (transport, watch) = SimTransport::start(config).map_err(ConnectError::Transport)?;
        let session = if self.stall_after_a_chunk {
            connect_with(
                StallAfterFirstChunk::new(transport),
                &self.profile,
                &self.store,
                &self.account,
                upload_connect_options().with_submit_account(self.submit_account),
            )
            .await?
        } else {
            connect_with(
                transport,
                &self.profile,
                &self.store,
                &self.account,
                upload_connect_options().with_submit_account(self.submit_account),
            )
            .await?
        };
        self.watches.push(watch);
        self.session = Some(session);
        Ok(())
    }
}

fn upload_connect_options() -> ConnectOptions<'static> {
    ConnectOptions::new(SessionIntent::UploadMusic, clock()).with_device_address(SIM_ADDRESS)
}

/// Opens the first connection, uploads `file`, and returns everything a test inspects.
async fn upload_with(
    mut sessions: SimSessions,
    options: &UploadOptions,
    file: &[u8],
    metadata: &MusicUploadMetadata,
) -> (
    Result<MusicUploadOutcome, MusicUploadError>,
    Vec<UploadProgress>,
    usize,
    Option<huabridge_sim::areas::other::UploadedMusic>,
) {
    sessions.connect().await.expect("first connection");
    let mut events: Vec<UploadProgress> = Vec::new();
    let outcome = upload_music(&mut sessions, options, file, metadata, &mut |progress| {
        events.push(progress);
    })
    .await;
    let upload = if outcome.is_ok() {
        stored_music(sessions.last_watch()).await
    } else {
        sessions.last_watch().uploaded_music()
    };
    (outcome, events, sessions.watches.len(), upload)
}

/// Waits until the virtual watch has recorded the finished upload.
///
/// The metadata answer and the `28/07` acknowledgement are written without a reply, so the watch's
/// engine task may not have served them when `upload_music` returns; the recording is the last
/// thing the watch does, so a short bounded wait keeps the assertion about what it stored.
async fn stored_music(
    watch: &SimWatchHandle,
) -> Option<huabridge_sim::areas::other::UploadedMusic> {
    for _ in 0..100 {
        if let Some(upload) = watch.uploaded_music() {
            return Some(upload);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    watch.uploaded_music()
}

/// The options an upload that deliberately reconnects uses.
///
/// Live front ends no longer reconnect (`UploadOptions::new` is one connection, no budget), but
/// the resume machinery stays tested: the simulator can model a watch that keeps partial uploads.
fn resume_options() -> UploadOptions {
    UploadOptions::new()
        .with_session_budget(Some(Duration::from_secs(22)))
        .with_max_connections(MAX_UPLOAD_CONNECTIONS)
        .with_pause(Duration::ZERO)
}

#[tokio::test]
async fn a_music_file_round_trips_through_the_virtual_watch() {
    let file = track();
    let metadata = metadata();
    let sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    );
    let (outcome, events, connections, uploaded) =
        upload_with(sessions, &UploadOptions::new(), &file, &metadata).await;
    let outcome = outcome.expect("upload finishes");

    assert_eq!(outcome.file_name, metadata.file_name);
    assert_eq!(outcome.title, metadata.title);
    assert_eq!(outcome.artist, metadata.artist);
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(outcome.connections, 1);
    assert!(!outcome.restarted);
    assert_eq!(connections, 1);
    assert!(
        events
            .iter()
            .any(|event| event.stage == UploadStage::Transferring)
    );
    assert_eq!(
        events.last().map(|event| event.stage),
        Some(UploadStage::Complete)
    );

    let uploaded = uploaded.expect("the watch stored the track");
    assert_eq!(uploaded.file_name, metadata.file_name);
    assert_eq!(uploaded.title, metadata.title);
    assert_eq!(uploaded.artist, metadata.artist);
    assert_eq!(uploaded.declared_size, file.len() as u32);
    assert_eq!(uploaded.bytes, file);
}

/// Batching changes only how the `28/06` frames of one round are written, never the bytes.
///
/// The slow link chunks every write; the upload must still store the exact file.
#[tokio::test]
async fn an_upload_over_the_slow_link_keeps_every_byte() {
    let file = track();
    let metadata = metadata();
    let config =
        SimConfig::for_scenario(huabridge_sim::Scenario::SlowLink).with_intent(Intent::UploadMusic);
    let (outcome, _, _, uploaded) = upload_with(
        SimSessions::new(config),
        &UploadOptions::new(),
        &file,
        &metadata,
    )
    .await;
    let outcome = outcome.expect("the upload finishes over a throttled link");
    assert!(outcome.metadata_sent);
    let uploaded = uploaded.expect("the watch stored the track");
    assert_eq!(uploaded.bytes, file);
    assert_eq!(uploaded.declared_size, file.len() as u32);
}

/// A push that precedes or follows the reply never becomes the upload reply.
#[tokio::test]
async fn an_upload_skips_pushes_ahead_of_or_behind_every_reply() {
    let file = track();
    let metadata = metadata();
    for scenario in [
        huabridge_sim::Scenario::PushesBeforeReply,
        huabridge_sim::Scenario::PushesNextBatch,
    ] {
        let config = SimConfig::for_scenario(scenario).with_intent(Intent::UploadMusic);
        let (outcome, _, _, uploaded) = upload_with(
            SimSessions::new(config),
            &UploadOptions::new(),
            &file,
            &metadata,
        )
        .await;
        let outcome = outcome.expect("the upload finishes with pushes interleaved");
        assert!(
            outcome.metadata_sent,
            "{scenario:?} lost the metadata answer"
        );
        let uploaded = uploaded.expect("the watch stored the track");
        assert_eq!(uploaded.bytes, file, "{scenario:?} stored different bytes");
    }
}

/// Both arms use the live Fit 4's round shape (935-byte sub-packets, eight per `28/05`), so a
/// single concatenated transport write carries exactly the frames the sequential path sent one at
/// a time. The watch must store the same file and the same SHA-256 either way.
#[tokio::test]
async fn batched_and_sequential_rounds_store_the_same_file_on_fit4_rounds() {
    let mut file = track();
    file.extend((0..30_000_u32).map(|index| (index % 241) as u8));
    let metadata = metadata();
    assert!(
        file.len() > 8 * 935,
        "the file needs several Fit 4 rounds: {} bytes",
        file.len()
    );

    let mut hashes = Vec::new();
    for batched in [false, true] {
        let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
            .with_intent(Intent::UploadMusic)
            .with_upload_round(UploadRound::FIT_4);
        let options = UploadOptions::new().with_batched_chunks(Some(batched));
        let (outcome, _, connections, uploaded) =
            upload_with(SimSessions::new(config), &options, &file, &metadata).await;
        let outcome = outcome.expect("upload finishes");
        assert_eq!(
            outcome.bytes_sent,
            u64::try_from(file.len()).expect("size"),
            "batched={batched}"
        );
        assert_eq!(outcome.connections, 1, "batched={batched}");
        assert_eq!(connections, 1, "batched={batched}");
        let uploaded = uploaded.expect("the watch stored the track");
        assert_eq!(
            uploaded.bytes, file,
            "batched={batched} stored bytes differ"
        );
        assert_eq!(
            uploaded.expected_hash,
            huabridge_proto::crypto::primitives::sha256(&file),
            "batched={batched} hash differs"
        );
        hashes.push(uploaded.expected_hash);
    }
    assert_eq!(hashes[0], hashes[1], "both arms stored the same file");
}

/// A `25/09` that arrives after the `28/07` ack is answered, and the watch stores what it got.
///
/// This is the 2026-11-23 live order: the watch asks for the title and artist only once the
/// transfer is complete, and it reports the UUID name it stored the file under rather than the name
/// the host announced (`docs/data/music-upload.md`, "Track metadata").
#[tokio::test]
async fn the_metadata_request_after_completion_is_answered_for_the_watchs_own_name() {
    let file = track();
    let metadata = metadata();
    let sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    );
    let (outcome, events, _, uploaded) =
        upload_with(sessions, &UploadOptions::new(), &file, &metadata).await;
    let outcome = outcome.expect("upload finishes");

    assert!(
        outcome.metadata_sent,
        "the late metadata request was answered"
    );
    assert_eq!(
        outcome.song_index,
        Some(huabridge_sim::areas::other::UPLOAD_SONG_INDEX)
    );
    assert_eq!(
        outcome.watch_file_name.as_deref(),
        Some(huabridge_sim::areas::other::UPLOAD_STORED_NAME),
        "the watch reported its own name, not the announced one"
    );
    let stages: Vec<UploadStage> = events.iter().map(|event| event.stage).collect();
    let metadata_at = stages
        .iter()
        .position(|stage| *stage == UploadStage::Metadata)
        .expect("the metadata event was emitted");
    assert!(
        stages[..metadata_at]
            .iter()
            .all(|stage| !matches!(stage, UploadStage::Complete)),
        "the metadata exchange happens after the transfer: {stages:?}"
    );
    assert_eq!(
        stages.last(),
        Some(&UploadStage::Complete),
        "the complete event stays last: {stages:?}"
    );

    let uploaded = uploaded.expect("the watch stored the track");
    assert_eq!(uploaded.file_name, metadata.file_name);
    assert_eq!(
        uploaded.stored_name,
        huabridge_sim::areas::other::UPLOAD_STORED_NAME
    );
    assert_eq!(uploaded.title, metadata.title);
    assert_eq!(uploaded.artist, metadata.artist);
    assert_eq!(uploaded.bytes, file);
}

/// A strict profile skips a late request under another name and does not lend that name to the
/// uploaded library row.
#[tokio::test]
async fn a_strict_profile_skips_a_late_random_name_and_keeps_the_library_row_unassociated() {
    let file = track();
    let metadata = metadata();
    let config =
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic);
    let sessions = SimSessions::new(config).with_profile(strict_metadata_profile());
    let options = UploadOptions::new().with_metadata_wait(Some(Duration::from_secs(2)));
    let (outcome, events, _, _) = upload_with(sessions, &options, &file, &metadata).await;
    let outcome = outcome.expect("upload finishes without answering the request");

    assert!(!outcome.metadata_sent);
    assert_eq!(outcome.song_index, None);
    assert_eq!(
        outcome.watch_file_name, None,
        "the rejected name must not be attached to the uploaded row"
    );
    assert!(
        !events
            .iter()
            .any(|event| event.stage == UploadStage::Metadata),
        "the strict path emits no metadata stage: {events:?}"
    );
}

/// The same strict rule also covers a request that arrives before the completion.
#[tokio::test]
async fn a_strict_profile_skips_a_random_name_sent_before_completion() {
    let file = track();
    let metadata = metadata();
    let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_intent(Intent::UploadMusic)
        .with_music_metadata_timing(MusicMetadataTiming::BeforeCompletion);
    let sessions = SimSessions::new(config).with_profile(strict_metadata_profile());
    let options = UploadOptions::new().with_metadata_wait(Some(Duration::from_millis(300)));
    let (outcome, events, _, uploaded) = upload_with(sessions, &options, &file, &metadata).await;
    let outcome = outcome.expect("upload finishes without answering the request");

    assert!(!outcome.metadata_sent);
    assert_eq!(outcome.song_index, None);
    assert_eq!(outcome.watch_file_name, None);
    assert!(
        !events
            .iter()
            .any(|event| event.stage == UploadStage::Metadata)
    );
    let uploaded = uploaded.expect("the watch stored the track");
    assert_ne!(uploaded.title, metadata.title);
}

/// A watch that asks before the transfer still gets its metadata, and the upload does not idle.
#[tokio::test]
async fn the_metadata_request_before_completion_is_answered_and_skips_the_wait() {
    let file = track();
    let metadata = metadata();
    let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_intent(Intent::UploadMusic)
        .with_music_metadata_timing(MusicMetadataTiming::BeforeCompletion)
        .with_music_stored_name(MusicStoredName::Announced);
    // A bound long enough that waiting for it would fail the test's deadline, not the upload.
    let options = UploadOptions::new().with_metadata_wait(Some(Duration::from_secs(25)));
    let started = std::time::Instant::now();
    let (outcome, _, _, uploaded) =
        upload_with(SimSessions::new(config), &options, &file, &metadata).await;
    let elapsed = started.elapsed();

    let outcome = outcome.expect("upload finishes");
    assert!(outcome.metadata_sent);
    assert_eq!(
        outcome.watch_file_name.as_deref(),
        Some(metadata.file_name.as_str())
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "an answered request must not wait for the bound: {elapsed:?}"
    );
    let uploaded = uploaded.expect("the watch stored the track");
    assert_eq!(uploaded.title, metadata.title);
    assert_eq!(uploaded.artist, metadata.artist);
}

/// A watch that never asks for metadata finishes successfully and says so, within the bound.
#[tokio::test]
async fn without_a_metadata_request_the_upload_succeeds_inside_the_bound() {
    let file = track();
    let metadata = metadata();
    let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_intent(Intent::UploadMusic)
        .with_music_metadata_timing(MusicMetadataTiming::Never);
    let bound = Duration::from_millis(300);
    let options = UploadOptions::new().with_metadata_wait(Some(bound));
    let started = std::time::Instant::now();
    let (outcome, events, connections, uploaded) =
        upload_with(SimSessions::new(config), &options, &file, &metadata).await;
    let elapsed = started.elapsed();

    let outcome = outcome.expect("a watch that never asks still finishes the upload");
    assert!(!outcome.metadata_sent);
    assert_eq!(outcome.song_index, None);
    assert_eq!(outcome.watch_file_name, None);
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(connections, 1);
    assert!(
        elapsed < Duration::from_secs(5),
        "the wait must be bounded by the option: {elapsed:?}"
    );
    assert!(
        elapsed >= bound,
        "the host waits for the bound before it gives up: {elapsed:?}"
    );
    assert_eq!(
        events.last().map(|event| event.stage),
        Some(UploadStage::Complete),
        "the complete event stays last when no metadata arrived"
    );
    assert!(
        !events
            .iter()
            .any(|event| event.stage == UploadStage::Metadata),
        "no metadata request means no metadata event"
    );

    // The watch keeps its own defaults, exactly what the live read showed: the stored name as the
    // title and an unknown artist.
    let uploaded = uploaded.expect("the watch stored the track");
    assert_eq!(
        uploaded.stored_name,
        huabridge_sim::areas::other::UPLOAD_STORED_NAME
    );
    assert_eq!(
        uploaded.title, "3f6c1f9e-0000-4000-8000-000000000001",
        "the watch defaults the title to its stored name without the extension"
    );
    assert_eq!(
        uploaded.artist,
        huabridge_sim::areas::other::UPLOAD_UNKNOWN_ARTIST
    );
    assert_eq!(uploaded.song_index, None);
    assert_eq!(uploaded.bytes, file);
}

#[tokio::test]
async fn a_diagnostic_stall_idles_before_the_first_chunk_and_still_uploads() {
    let file = track();
    let metadata = metadata();
    let sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    );
    // A short idle: long enough to be visible, short enough for the offline gate.
    let stall = Duration::from_millis(150);
    let options = UploadOptions::new().with_stall(Some(stall));
    let started = std::time::Instant::now();
    let (outcome, events, connections, uploaded) =
        upload_with(sessions, &options, &file, &metadata).await;
    let elapsed = started.elapsed();

    let outcome = outcome.expect("the upload still finishes with a diagnostic stall");
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(connections, 1);
    assert_eq!(uploaded.expect("stored track").bytes, file);
    assert_eq!(
        events.last().map(|event| event.stage),
        Some(UploadStage::Complete)
    );
    assert!(
        elapsed >= stall,
        "the idle must happen before the first chunk: {elapsed:?}"
    );
}

#[tokio::test]
async fn a_single_connection_cut_names_the_measured_rate_and_the_size_that_would_fit() {
    let file = track();
    let config = cut_config(UploadResumeMode::Continue, UploadCutoff::AfterBytes(16_384));
    // The live default: one connection and no host-imposed budget.
    let options = UploadOptions::new();
    assert_eq!(options.max_connections, 1);
    assert_eq!(options.session_budget, None);
    let (outcome, _, connections, uploaded) =
        upload_with(SimSessions::new(config), &options, &file, &metadata()).await;

    assert_eq!(connections, 1, "the default must not reconnect");
    assert!(uploaded.is_none(), "a cut upload stores no finished file");
    let error = outcome.expect_err("a cut single connection fails");
    let MusicUploadError::Cut(status) = &error else {
        panic!("expected the honest cut error, got {error:?}");
    };
    assert_eq!(status.total, file.len() as u64);
    assert_eq!(status.sent, 16_384);
    assert_eq!(
        status.code,
        CutoffCode(Some(huabridge_sim::areas::other::UPLOAD_CUTOFF_CODE))
    );
    // The rate comes from the measurement, not from a constant.
    assert!(status.kibibytes_per_second() > 0.0);

    let text = error.to_string();
    assert!(
        text.starts_with("The watch ended the connection "),
        "{text}"
    );
    assert!(
        text.contains(" after 16,384 of 20,010 bytes (about "),
        "{text}"
    );
    assert!(text.contains(" KB/s, 28/06 error 0x000186a4)"), "{text}");
    assert!(
        !text.contains("at this speed about"),
        "the cut text no longer claims a one-connection size limit: {text}"
    );
    assert!(
        text.ends_with("If it keeps happening, check the link and the watch's free space."),
        "{text}"
    );
}

#[tokio::test]
async fn a_successful_single_connection_upload_uses_the_live_default() {
    let file = track();
    let metadata = metadata();
    let sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    );
    let (outcome, events, connections, uploaded) =
        upload_with(sessions, &UploadOptions::new(), &file, &metadata).await;
    let outcome = outcome.expect("the file fits in one connection");

    assert_eq!(connections, 1);
    assert_eq!(outcome.connections, 1);
    assert!(!outcome.restarted);
    assert_eq!(events.last().map(|event| event.connection), Some(1));
    assert_eq!(uploaded.expect("stored track").bytes, file);
}

#[tokio::test]
async fn progress_bytes_only_grow_and_end_at_the_file_size() {
    let file = track();
    let sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    );
    let (outcome, events, _, _) =
        upload_with(sessions, &UploadOptions::new(), &file, &metadata()).await;
    outcome.expect("upload finishes");

    assert!(events.len() > 2, "expected several progress events");
    for pair in events.windows(2) {
        assert!(
            pair[1].sent >= pair[0].sent,
            "progress went backwards: {:?} then {:?}",
            pair[0],
            pair[1]
        );
        assert!(
            pair[1].elapsed >= pair[0].elapsed,
            "the elapsed time went backwards: {:?} then {:?}",
            pair[0],
            pair[1]
        );
        assert_eq!(pair[1].connection, 1);
        assert!(!pair[1].restarted);
    }
    let last = events.last().expect("progress events");
    assert_eq!(last.sent, file.len() as u64);
    assert_eq!(last.total, file.len() as u64);
    assert_eq!(last.stage, UploadStage::Complete);
    assert!(
        last.elapsed > Duration::ZERO,
        "the progress event carries the elapsed time"
    );
}

#[tokio::test]
async fn unsolicited_pushes_at_every_upload_point_are_skipped_and_the_upload_completes() {
    let file = track();
    let metadata = metadata();
    for point in [
        // The Fit 4 pushes while the host waits for the `28/02` reply.
        UploadPushPoint::BeforeFileInfoAck,
        UploadPushPoint::AfterFileInfo,
        UploadPushPoint::BetweenChunks,
        UploadPushPoint::BeforeMetadata,
    ] {
        let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
            .with_intent(Intent::UploadMusic)
            .with_upload_pushes(point);
        let (outcome, _, _, uploaded) = upload_with(
            SimSessions::new(config),
            &UploadOptions::new(),
            &file,
            &metadata,
        )
        .await;
        let outcome =
            outcome.unwrap_or_else(|error| panic!("a push at {point:?} broke the upload: {error}"));

        assert_eq!(outcome.bytes_sent, file.len() as u64);
        let uploaded = uploaded.unwrap_or_else(|| panic!("{point:?}: the watch stored no track"));
        assert_eq!(
            uploaded.bytes, file,
            "{point:?}: the stored bytes differ from the file"
        );
        assert_eq!(uploaded.title, metadata.title, "{point:?}");
    }
}

#[tokio::test]
async fn a_push_flood_over_the_skip_limit_fails_the_upload_without_hanging() {
    let file = track();
    // 40 pushes per chunk: two chunk replies already exceed the 64-message skip limit, while each
    // read batch stays under the channel's per-read message cap so this exercises the upload's own
    // limit rather than the framing one.
    let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_intent(Intent::UploadMusic)
        .with_upload_push_flood(UploadPushPoint::BetweenChunks, 40);
    let (outcome, _, _, uploaded) = tokio::time::timeout(
        Duration::from_secs(30),
        upload_with(
            SimSessions::new(config),
            &UploadOptions::new(),
            &file,
            &metadata(),
        ),
    )
    .await
    .expect("a push flood must not hang the upload");

    match outcome {
        Err(MusicUploadError::TooManySkippedPushes { limit }) => {
            assert_eq!(limit, MAX_SKIPPED_PUSHES);
        }
        other => panic!("expected the skip limit to stop the upload, got {other:?}"),
    }
    assert!(
        uploaded.is_none(),
        "a stopped upload must not look complete"
    );
}

/// Resume configuration shared by the two connections of one test.
fn resume(mode: UploadResumeMode) -> UploadResume {
    UploadResume::new(mode)
}

fn cut_config(mode: UploadResumeMode, cutoff: UploadCutoff) -> SimConfig {
    SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_intent(Intent::UploadMusic)
        .with_upload_cutoff(cutoff)
        .with_upload_resume(resume(mode))
}

#[tokio::test]
async fn a_cut_upload_resumes_at_the_offset_the_watch_reports() {
    let file = track();
    let metadata = metadata();
    // Sixteen of the twenty thousand kilobytes are stored before the watch cuts the connection,
    // so the second one carries the last few kilobytes.
    let config = cut_config(UploadResumeMode::Continue, UploadCutoff::AfterBytes(16_384));
    let (outcome, events, connections, uploaded) = upload_with(
        SimSessions::new(config),
        &resume_options(),
        &file,
        &metadata,
    )
    .await;
    let outcome = outcome.expect("the resumed upload finishes");

    assert_eq!(
        outcome.connections, 2,
        "the live file needs two connections"
    );
    assert!(!outcome.restarted, "the watch kept the bytes it stored");
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(connections, 2);
    assert_eq!(uploaded.expect("stored track").bytes, file);

    // The second connection's progress starts where the watch stopped, not at zero.
    let second: Vec<&UploadProgress> = events
        .iter()
        .filter(|event| event.connection == 2)
        .collect();
    assert!(!second.is_empty(), "{events:?}");
    assert!(
        second[0].sent >= 16_384,
        "connection 2 started at {} bytes",
        second[0].sent
    );
    let last = events.last().expect("progress events");
    assert_eq!(last.sent, file.len() as u64);
    assert_eq!(last.connection, 2);
}

#[tokio::test]
async fn an_eight_hundred_kilobyte_file_finishes_in_two_connections() {
    // The file of the live trace: 880,266 bytes, cut after 471,240 by the same watch.
    let file: Vec<u8> = (0..880_266_u32).map(|index| (index % 251) as u8).collect();
    let metadata = metadata();
    let config = cut_config(
        UploadResumeMode::Continue,
        UploadCutoff::AfterBytes(471_240),
    );
    let options = resume_options().with_max_connections(3);
    let (outcome, _, connections, uploaded) =
        upload_with(SimSessions::new(config), &options, &file, &metadata).await;
    let outcome = outcome.expect("the 880 KB file finishes within three connections");

    assert!(
        (2..=3).contains(&outcome.connections),
        "expected two or three connections, got {}",
        outcome.connections
    );
    assert_eq!(connections, outcome.connections as usize);
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(uploaded.expect("stored track").bytes, file);
}

#[tokio::test]
async fn a_watch_that_restarts_the_upload_is_reported_and_then_stops() {
    let file = track();
    let config = cut_config(UploadResumeMode::Restart, UploadCutoff::AfterBytes(4_096));
    let (outcome, events, _, _) = upload_with(
        SimSessions::new(config),
        &resume_options(),
        &file,
        &metadata(),
    )
    .await;

    assert!(
        events.iter().any(|event| event.restarted),
        "the restart must be reported in the progress: {events:?}"
    );
    let error = outcome.expect_err("a restarting watch cannot finish the upload");
    match &error {
        MusicUploadError::NoProgress { .. } | MusicUploadError::ConnectionLimit { .. } => {}
        other => panic!("expected a no-progress or connection-limit error, got {other:?}"),
    }
    let text = error.to_string();
    assert!(
        text.contains("no bytes were stored") || text.contains("connection limit"),
        "{text}"
    );
}

#[tokio::test]
async fn a_connection_that_stores_nothing_stops_with_no_progress() {
    let file = track();
    let config = cut_config(UploadResumeMode::Continue, UploadCutoff::BeforeFirstChunk);
    let (outcome, _, connections, _) = upload_with(
        SimSessions::new(config),
        &resume_options(),
        &file,
        &metadata(),
    )
    .await;

    // One retry is allowed, as `fetch` allows one; the second empty connection stops the upload.
    assert_eq!(connections, 2);
    let error = outcome.expect_err("a watch that stores nothing cannot finish");
    match &error {
        MusicUploadError::NoProgress {
            connection,
            max,
            progress,
            ..
        } => {
            assert_eq!(*connection, 2);
            assert_eq!(*max, MAX_UPLOAD_CONNECTIONS);
            assert_eq!(progress.sent, 0);
        }
        other => panic!("expected no progress, got {other:?}"),
    }
    let text = error.to_string();
    assert!(
        text.contains("no bytes were stored on that connection"),
        "{text}"
    );
    assert!(text.contains("on connection 2 of 40"), "{text}");
}

#[tokio::test]
async fn the_connection_cap_stops_an_upload_the_watch_keeps_cutting() {
    let file = track();
    let config = cut_config(UploadResumeMode::Continue, UploadCutoff::AfterBytes(4_096));
    let options = resume_options().with_max_connections(2);
    let (outcome, _, connections, _) =
        upload_with(SimSessions::new(config), &options, &file, &metadata()).await;

    assert_eq!(connections, 2);
    let error = outcome.expect_err("two connections are not enough for this file");
    match &error {
        MusicUploadError::ConnectionLimit {
            connection, max, ..
        } => {
            assert_eq!(*connection, 2);
            assert_eq!(*max, 2);
        }
        other => panic!("expected the connection cap, got {other:?}"),
    }
    let text = error.to_string();
    assert!(text.contains("the connection limit was reached"), "{text}");
    assert!(text.contains("28/06 error 0x000186a4"), "{text}");
}

#[tokio::test]
async fn a_refused_second_announcement_names_the_existing_file_code() {
    let file = track();
    let config = cut_config(UploadResumeMode::Refuse, UploadCutoff::AfterBytes(4_096));
    let mut sessions = SimSessions::new(config);
    sessions.connect().await.expect("first connection");
    let error = upload_music(
        &mut sessions,
        &resume_options(),
        &file,
        &metadata(),
        &mut |_| {},
    )
    .await
    .expect_err("the watch refuses the second announcement");

    match &error {
        MusicUploadError::Rejected { code, reason, .. } => {
            assert_eq!(*code, 140_008);
            assert!(reason.contains("already exists"), "{reason}");
        }
        other => panic!("expected a rejection, got {other:?}"),
    }
    let text = error.to_string();
    assert!(text.contains("already exists on the watch"), "{text}");
    assert!(text.contains("140008"), "{text}");
    assert!(text.contains("on connection 2 of 40"), "{text}");
    assert_eq!(sessions.watches.len(), 2);
    assert!(
        sessions.last_watch().uploaded_music().is_none(),
        "a refused upload must not look complete"
    );
}

#[tokio::test]
async fn the_connection_budget_stops_answering_chunks_and_resumes() {
    let file = track();
    let config = cut_config(
        UploadResumeMode::Continue,
        UploadCutoff::AfterBytes(u32::MAX),
    );
    // A zero budget lets the first chunk of each connection through, then stops; the watch keeps
    // what it stored, so five connections finish the 20 KB file one chunk at a time.
    let options = UploadOptions::new()
        .with_session_budget(Some(Duration::ZERO))
        .with_max_connections(6);
    let (outcome, _, connections, uploaded) =
        upload_with(SimSessions::new(config), &options, &file, &metadata()).await;
    let outcome = outcome.expect("a budgeted upload resumes and finishes");

    assert!(connections > 1, "the budget must force a reconnect");
    assert_eq!(connections, outcome.connections as usize);
    assert!(!outcome.restarted);
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(uploaded.expect("stored track").bytes, file);
}

/// A `28/06` chunk batch is several 1 KiB frames; no handshake write comes close to this.
const CHUNK_BATCH_BYTES: usize = 2_048;

/// Drops the link once the host has written a whole chunk, so the next watch step times out.
///
/// The wrapper stands in for a link that dies without the Fit 4's `28/06` cut-off marker: no
/// reconnect can fix that silently, so the upload reports the step timeout.
struct StallAfterFirstChunk {
    inner: SimTransport,
    written_since_read: usize,
    stalled: bool,
}

impl StallAfterFirstChunk {
    fn new(inner: SimTransport) -> Self {
        Self {
            inner,
            written_since_read: 0,
            stalled: false,
        }
    }
}

impl Transport for StallAfterFirstChunk {
    fn write<'a>(
        &'a mut self,
        bytes: &'a [u8],
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'a {
        self.written_since_read += bytes.len();
        self.inner.write(bytes)
    }

    async fn read(&mut self) -> Option<Vec<u8>> {
        if self.stalled || self.written_since_read >= CHUNK_BATCH_BYTES {
            self.stalled = true;
            return None;
        }
        let chunk = self.inner.read().await;
        if chunk.is_some() {
            self.written_since_read = 0;
        }
        chunk
    }

    fn close<'a>(&'a mut self) -> impl Future<Output = ()> + Send + 'a {
        self.inner.close()
    }
}

#[tokio::test]
async fn a_link_dropped_at_the_chunk_step_names_the_step_and_the_bytes_sent() {
    let file = track();
    let config =
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic);
    let (error, _, connections, _) = upload_with(
        SimSessions::stalling(config),
        &resume_options(),
        &file,
        &metadata(),
    )
    .await;
    let error = error.expect_err("a dropped link must fail the upload");
    assert_eq!(connections, 1, "a dead link is not a resumable cut");

    let MusicUploadError::Timeout {
        step,
        progress,
        connection,
        max,
    } = &error
    else {
        panic!("expected a step timeout, got {error:?}");
    };
    assert_eq!(*step, UploadStep::Chunk);
    assert_eq!(*connection, 1);
    assert_eq!(*max, MAX_UPLOAD_CONNECTIONS);
    assert_eq!(progress.total, file.len() as u64);
    assert!(
        progress.sent > 0 && progress.sent < progress.total,
        "the transfer had started but not finished: {progress:?}"
    );

    let text = error.to_string();
    assert!(
        text.starts_with("Timed out waiting for the watch's chunk request (28/05) on connection 1"),
        "{text}"
    );
    assert_eq!(file.len(), 20_010, "the fixture size is fixed");
    assert!(text.contains(" of 20,010 bytes, "), "{text}");
    assert!(text.ends_with("s into the upload."), "{text}");
}

#[tokio::test]
async fn the_upload_carry_keeps_the_partial_file_across_connections() {
    // The carry is what makes the simulator's two watches behave like one watch that remembers.
    let carry = UploadCarry::new();
    assert_eq!(carry.stored_bytes(), None);
    let resume = UploadResume {
        mode: UploadResumeMode::Continue,
        carry: carry.clone(),
    };
    let file = track();
    let config = SimConfig::for_scenario(huabridge_sim::Scenario::Default)
        .with_intent(Intent::UploadMusic)
        .with_upload_cutoff(UploadCutoff::AfterBytes(4_096))
        .with_upload_resume(resume);
    let (outcome, _, _, _) = upload_with(
        SimSessions::new(config),
        &resume_options(),
        &file,
        &metadata(),
    )
    .await;
    outcome.expect("the resumed upload finishes");
    assert_eq!(
        carry.stored_bytes(),
        None,
        "a finished upload clears the kept bytes"
    );
}

/// A watch that forgot this Mac refuses the first op-2 step: the upload reports the stale
/// pairing, exactly like a read, and stores nothing.
#[tokio::test]
async fn an_upload_to_a_watch_that_forgot_the_pairing_is_a_stored_credential_rejection() {
    let mut sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::ForgottenStep1)
            .with_intent(Intent::UploadMusic),
    );

    let error = sessions
        .connect()
        .await
        .expect_err("the watch refused the first op-2 step");

    assert_eq!(
        error,
        ConnectError::StoredCredentialRejected {
            stage: huabridge_session::connect::ConnectStage::Authenticating
        }
    );
    assert!(sessions.watches.is_empty(), "no session was stored");
    assert!(sessions.session.is_none());
}

/// The upload connection submits the account exactly once, after capability discovery.
#[tokio::test]
async fn an_upload_connection_submits_the_account_once_after_discovery() {
    let file = track();
    let mut sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    );
    sessions.connect().await.expect("first connection");
    let outcome = upload_music(
        &mut sessions,
        &UploadOptions::new(),
        &file,
        &metadata(),
        &mut |_| {},
    )
    .await;
    outcome.expect("the upload finishes");

    let watch = sessions.last_watch();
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
        Some(&(0x28, 0x02)),
        "the account precedes the file announcement"
    );
    assert!(watch.violations().is_empty());
}

/// The diagnostic switch turns the submission off; the upload then sends no account command.
#[tokio::test]
async fn an_upload_without_the_account_submission_sends_no_account_command() {
    let file = track();
    let mut sessions = SimSessions::new(
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    )
    .with_submit_account(false);
    sessions.connect().await.expect("first connection");
    upload_music(
        &mut sessions,
        &UploadOptions::new(),
        &file,
        &metadata(),
        &mut |_| {},
    )
    .await
    .expect("the virtual watch serves the whole file");

    let watch = sessions.last_watch();
    assert!(!watch.account_submitted());
    assert!(
        !watch.served_commands().contains(&(0x1a, 0x05)),
        "--no-submit-account sends nothing"
    );
}

/// A long upload finishes in one connection when the account was submitted; the same watch cuts
/// it when the submission is off (`docs/data/fit4-observed.md` quirk 8).
#[tokio::test]
async fn the_account_submission_keeps_a_long_upload_alive() {
    let file: Vec<u8> = (0..200_000_u32).map(|index| (index % 251) as u8).collect();
    let config =
        SimConfig::for_scenario(huabridge_sim::Scenario::Default).with_intent(Intent::UploadMusic);

    let sessions = SimSessions::new(config.clone()).with_session_limit(12);
    let (outcome, _, connections, uploaded) =
        upload_with(sessions, &UploadOptions::new(), &file, &metadata()).await;
    let outcome = outcome.expect("the account keeps the connection alive");
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert_eq!(connections, 1);
    assert_eq!(uploaded.expect("stored track").bytes.len(), file.len());

    let cut = SimSessions::new(config)
        .with_session_limit(12)
        .with_submit_account(false);
    let (outcome, _, connections, uploaded) =
        upload_with(cut, &UploadOptions::new(), &file, &metadata()).await;
    assert!(
        outcome.is_err(),
        "without the account the watch ends the connection"
    );
    assert_eq!(connections, 1, "the live default never reconnects");
    assert!(uploaded.is_none());
}
