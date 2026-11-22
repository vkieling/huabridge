#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! End-to-end music upload against the virtual Watch Fit 4.
//!
//! The virtual watch plays the watch side of the `28`/`25/09` handshake independently of the
//! client codec, stores the bytes it receives and the metadata it asked for. The test proves the
//! uploaded file is byte-identical and that no command left the upload's policy.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huawei_devices::DeviceProfile;
use huawei_proto::auth::path::{AuthPath, AuthenticationMode};
use huawei_proto::crypto::primitives::AuthToken;
use huawei_proto::policy::Intent;
use huawei_session::account::Account;
use huawei_session::clock::Clock;
use huawei_session::connect::{ConnectOptions, SessionIntent, connect_with};
use huawei_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huawei_session::music_upload::{
    MAX_SKIPPED_PUSHES, MusicUploadError, MusicUploadMetadata, MusicUploadOutcome, UploadProgress,
    UploadStage, UploadStep, upload_music,
};
use huawei_sim::engine::{SimConfig, UploadPushPoint};
use huawei_sim::transport::{SIM_ADDRESS, SimTransport, SimWatchHandle};
use huawei_transport::{Transport, TransportError};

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
            &AuthToken::new(huawei_sim::engine::DEFAULT_STORED_TOKEN.to_vec()),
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

#[tokio::test]
async fn a_music_file_round_trips_through_the_virtual_watch() {
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(
        SimConfig::for_scenario(huawei_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    )
    .expect("start the virtual watch");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::UploadMusic, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated upload session");

    let file = track();
    let metadata = MusicUploadMetadata {
        file_name: "glass_harbour.mp3".to_owned(),
        title: "Glass Harbour".to_owned(),
        artist: "Neon Ferry".to_owned(),
    };
    let mut events: Vec<UploadProgress> = Vec::new();
    let outcome = upload_music(&mut session, &file, &metadata, &mut |progress| {
        events.push(progress);
    })
    .await
    .expect("upload finishes");

    assert_eq!(outcome.file_name, metadata.file_name);
    assert_eq!(outcome.title, metadata.title);
    assert_eq!(outcome.artist, metadata.artist);
    assert_eq!(outcome.bytes_sent, file.len() as u64);
    assert!(
        events
            .iter()
            .any(|event| event.stage == UploadStage::Transferring)
    );
    assert_eq!(
        events.last().map(|event| event.stage),
        Some(UploadStage::Complete)
    );

    let uploaded = watch.uploaded_music().expect("the watch stored the track");
    assert_eq!(uploaded.file_name, metadata.file_name);
    assert_eq!(uploaded.title, metadata.title);
    assert_eq!(uploaded.artist, metadata.artist);
    assert_eq!(uploaded.declared_size, file.len() as u32);
    assert_eq!(uploaded.bytes, file);
    assert!(
        watch.violations().is_empty(),
        "no command left the upload intent"
    );
}

#[tokio::test]
async fn progress_bytes_only_grow_and_end_at_the_file_size() {
    let file = track();
    let metadata = metadata();
    let store = store_with_verified();
    let (transport, _watch) = SimTransport::start(
        SimConfig::for_scenario(huawei_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    )
    .expect("start the virtual watch");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::UploadMusic, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated upload session");

    let mut events: Vec<UploadProgress> = Vec::new();
    upload_music(&mut session, &file, &metadata, &mut |progress| {
        events.push(progress);
    })
    .await
    .expect("upload finishes");
    session.close().await;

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

fn metadata() -> MusicUploadMetadata {
    MusicUploadMetadata {
        file_name: "glass_harbour.mp3".to_owned(),
        title: "Glass Harbour".to_owned(),
        artist: "Neon Ferry".to_owned(),
    }
}

/// Connects to one virtual watch, uploads `file` and returns the upload result, the watch's
/// post-mortem state and the pushes the session skipped.
async fn upload_against(
    config: SimConfig,
    file: &[u8],
    metadata: &MusicUploadMetadata,
) -> (
    Result<MusicUploadOutcome, MusicUploadError>,
    SimWatchHandle,
    Vec<(u8, u8)>,
) {
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config).expect("start the virtual watch");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::UploadMusic, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated upload session");
    let outcome = upload_music(&mut session, file, metadata, &mut |_: UploadProgress| {}).await;
    let ignored = session.channel().ignored_pushes().to_vec();
    session.close().await;
    (outcome, watch, ignored)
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
        let config = SimConfig::for_scenario(huawei_sim::Scenario::Default)
            .with_intent(Intent::UploadMusic)
            .with_upload_pushes(point);
        let (outcome, watch, ignored) = upload_against(config, &file, &metadata).await;
        let outcome =
            outcome.unwrap_or_else(|error| panic!("a push at {point:?} broke the upload: {error}"));

        assert_eq!(outcome.bytes_sent, file.len() as u64);
        let uploaded = watch
            .uploaded_music()
            .unwrap_or_else(|| panic!("{point:?}: the watch stored no track"));
        assert_eq!(
            uploaded.bytes, file,
            "{point:?}: the stored bytes differ from the file"
        );
        assert_eq!(uploaded.title, metadata.title, "{point:?}");
        // The push is recorded once per injection and never answered.
        assert!(
            !ignored.is_empty(),
            "{point:?}: the skipped push was not recorded"
        );
        assert!(
            ignored.iter().all(|&push| push == (0x37, 0x01)),
            "{point:?}: unexpected skipped messages {ignored:?}"
        );
        assert!(
            watch.violations().is_empty(),
            "{point:?}: skipping a push must not send anything"
        );
    }
}

#[tokio::test]
async fn a_push_flood_over_the_skip_limit_fails_the_upload_without_hanging() {
    let file = track();
    // 40 pushes per chunk: two chunk replies already exceed the 64-message skip limit, while each
    // read batch stays under the channel's per-read message cap so this exercises the upload's own
    // limit rather than the framing one.
    let config = SimConfig::for_scenario(huawei_sim::Scenario::Default)
        .with_intent(Intent::UploadMusic)
        .with_upload_push_flood(UploadPushPoint::BetweenChunks, 40);
    let (outcome, watch, ignored) = tokio::time::timeout(
        Duration::from_secs(30),
        upload_against(config, &file, &metadata()),
    )
    .await
    .expect("a push flood must not hang the upload");

    assert_eq!(
        ignored.len(),
        MAX_SKIPPED_PUSHES,
        "exactly the skipped pushes are recorded"
    );
    match outcome {
        Err(MusicUploadError::TooManySkippedPushes { limit }) => {
            assert_eq!(limit, MAX_SKIPPED_PUSHES);
        }
        other => panic!("expected the skip limit to stop the upload, got {other:?}"),
    }
    assert!(
        watch.uploaded_music().is_none(),
        "a stopped upload must not look complete"
    );
    assert!(watch.violations().is_empty());
}

/// A `28/06` chunk batch is several 1 KiB frames; no handshake write comes close to this.
const CHUNK_BATCH_BYTES: usize = 2_048;

/// Drops the link once the host has written a whole chunk, so the next watch step times out.
///
/// The wrapper stands in for the Fit 4 ending the connection mid-transfer (`fit4-observed.md`
/// quirk 8): the upload has already sent at least one chunk when the reads stop.
struct StallAfterFirstChunk {
    inner: SimTransport,
    written_since_read: usize,
    stalled: bool,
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
    let store = store_with_verified();
    let (transport, _watch) = SimTransport::start(
        SimConfig::for_scenario(huawei_sim::Scenario::Default).with_intent(Intent::UploadMusic),
    )
    .expect("start the virtual watch");
    let transport = StallAfterFirstChunk {
        inner: transport,
        written_since_read: 0,
        stalled: false,
    };
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::UploadMusic, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated upload session");

    let error = upload_music(&mut session, &file, &metadata(), &mut |_| {})
        .await
        .expect_err("a dropped link must fail the upload");

    let MusicUploadError::Timeout { step, progress } = &error else {
        panic!("expected a step timeout, got {error:?}");
    };
    assert_eq!(*step, UploadStep::Chunk);
    assert_eq!(progress.total, file.len() as u64);
    assert!(
        progress.sent > 0 && progress.sent < progress.total,
        "the transfer had started but not finished: {progress:?}"
    );

    let text = error.to_string();
    assert!(
        text.starts_with("Timed out waiting for the watch's chunk request (28/05) after "),
        "{text}"
    );
    assert_eq!(file.len(), 20_010, "the fixture size is fixed");
    assert!(text.contains(" of 20,010 bytes, "), "{text}");
    assert!(text.ends_with("into the connection."), "{text}");
}
