#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end music deletion against the virtual Watch Fit 4.
//!
//! The virtual watch plays the watch side of `25/08` independently of the client codec: it
//! understands `MusicControl.MusicOperation`, removes the playlist or the songs and echoes the
//! documented success code. These tests prove the batch is one operation `4` plus one operation
//! `1` per playlist, that the virtual library really changed, that the policy intent is the only
//! one that can send the command, and that a refusal stops the run without a retry.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use chrono::{DateTime, Utc};

use huabridge_devices::DeviceProfile;
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::Area;
use huabridge_session::account::Account;
use huabridge_session::clock::Clock;
use huabridge_session::connect::connect_with;
use huabridge_session::connect::{ConnectOptions, SessionIntent};
use huabridge_session::credentials::{
    CredentialError, CredentialLifecycle, CredentialSlot, CredentialStore, PromotionEvidence,
};
use huabridge_session::music_manage::{DeleteMusicRequest, MusicManageError, delete_music};
use huabridge_sim::Scenario;
use huabridge_sim::areas::other::{
    MusicLibraryModel, MusicOperationEcho, MusicPlaylistModel, MusicTrackModel,
};
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport};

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

/// Opens one authenticated `delete-music` session on a fresh virtual watch.
fn library() -> MusicLibraryModel {
    MusicLibraryModel {
        frame_count: 1,
        current_music_count: 2,
        tracks: vec![
            MusicTrackModel {
                index: 1,
                title: "Glass Harbour".to_owned(),
                artist: "Neon Ferry".to_owned(),
                file: "glass_harbour.mp3".to_owned(),
            },
            MusicTrackModel {
                index: 7,
                title: "Low Tide".to_owned(),
                artist: "Neon Ferry".to_owned(),
                file: "low_tide.mp3".to_owned(),
            },
        ],
        playlists: vec![
            MusicPlaylistModel {
                id: 2,
                name: "Morning".to_owned(),
                frame_count: 2,
            },
            MusicPlaylistModel {
                id: 3,
                name: "Long run".to_owned(),
                frame_count: 1,
            },
        ],
    }
}

/// Reads the virtual watch's music through the ordinary read path, on a second connection.
fn library_after(watch: &huabridge_sim::transport::SimWatchHandle) -> MusicLibraryModel {
    watch.music_library()
}

#[tokio::test]
async fn one_request_deletes_every_song_and_one_request_deletes_each_playlist() {
    let config = SimConfig::default().with_music_library(library());
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config.clone()).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");

    let request = DeleteMusicRequest {
        track_ids: vec![1, 7, 1],
        playlist_ids: vec![2, 3],
    };
    let outcome = delete_music(&mut session, &request)
        .await
        .expect("delete everything");
    session.close().await;

    assert_eq!(
        outcome.deleted_track_ids,
        vec![1, 7],
        "duplicates are sent once"
    );
    assert_eq!(outcome.deleted_playlist_ids, vec![2, 3]);
    // One operation 4 and two operation 1 requests, all on the single session.
    assert_eq!(
        watch
            .served_commands()
            .into_iter()
            .filter(|command| *command == (0x25, 0x08))
            .count(),
        3,
        "one song request and one request per playlist: {:?}",
        watch.served_commands()
    );
    assert!(watch.violations().is_empty(), "nothing outside the intent");

    // The virtual library is empty on the connection that served the deletes.
    let library = library_after(&watch);
    assert!(library.tracks.is_empty());
    assert!(library.playlists.is_empty());
}

#[tokio::test]
async fn deleting_a_playlist_leaves_its_songs_on_the_watch() {
    let config = SimConfig::default().with_music_library(library());
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config.clone()).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");

    let request = DeleteMusicRequest {
        track_ids: Vec::new(),
        playlist_ids: vec![2],
    };
    let outcome = delete_music(&mut session, &request)
        .await
        .expect("delete playlist");
    session.close().await;
    assert!(outcome.deleted_track_ids.is_empty());
    assert_eq!(
        watch
            .served_commands()
            .into_iter()
            .filter(|command| *command == (0x25, 0x08))
            .count(),
        1
    );

    let library = library_after(&watch);
    assert_eq!(library.tracks.len(), 2, "the songs stay on the watch");
    assert_eq!(library.playlists.len(), 1);
    assert_eq!(library.playlists[0].id, 3);
}

#[tokio::test]
async fn an_unknown_id_is_refused_and_the_run_stops() {
    let config = SimConfig::default().with_music_library(library());
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config.clone()).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");

    // The first playlist is deleted; the second id does not exist, so the run stops there.
    let error = delete_music(
        &mut session,
        &DeleteMusicRequest {
            track_ids: Vec::new(),
            playlist_ids: vec![2, 99],
        },
    )
    .await
    .expect_err("the unknown playlist is refused");
    session.close().await;
    match error {
        MusicManageError::Rejected {
            code,
            playlist_id,
            after,
            ..
        } => {
            assert_eq!(code, 0x0001_e079, "the simulator's documented no-data code");
            assert_eq!(playlist_id, 99);
            assert!(
                after.contains("1 playlist"),
                "the refusal names what already changed: {after}"
            );
        }
        other => panic!("unexpected error: {other}"),
    }
    assert_eq!(
        watch
            .served_commands()
            .into_iter()
            .filter(|command| *command == (0x25, 0x08))
            .count(),
        2,
        "no retry after the refusal"
    );

    let library = library_after(&watch);
    assert_eq!(
        library.playlists.len(),
        1,
        "only the first playlist was deleted"
    );
    assert_eq!(library.playlists[0].id, 3);
}

#[tokio::test]
async fn a_watch_without_music_storage_is_unsupported_before_anything_is_sent() {
    // The unknown-model scenario drops service 0x25 entirely, so it cannot advertise 25/04 either.
    let mut config = SimConfig::for_scenario(Scenario::UnknownModel).with_music_library(library());
    config.intent = Some(huabridge_proto::policy::Intent::MusicManage);
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");
    assert!(
        !session
            .capabilities()
            .capabilities
            .supports_command(0x25, 0x04),
        "the gate is the missing 25/04 music capability"
    );

    let error = delete_music(
        &mut session,
        &DeleteMusicRequest {
            track_ids: vec![1],
            playlist_ids: Vec::new(),
        },
    )
    .await
    .expect_err("no 25/04");
    session.close().await;
    assert!(matches!(error, MusicManageError::Unsupported));
    assert!(
        !watch.served_commands().contains(&(0x25, 0x08)),
        "nothing was sent"
    );
}

#[tokio::test]
async fn an_empty_selection_and_all_songs_as_a_playlist_are_refused() {
    let config = SimConfig::default().with_music_library(library());
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");

    assert!(matches!(
        delete_music(&mut session, &DeleteMusicRequest::default())
            .await
            .expect_err("nothing selected"),
        MusicManageError::NothingSelected
    ));
    assert!(matches!(
        delete_music(
            &mut session,
            &DeleteMusicRequest {
                track_ids: Vec::new(),
                playlist_ids: vec![0],
            },
        )
        .await
        .expect_err("all songs is not a playlist"),
        MusicManageError::InvalidSelection(_)
    ));
    session.close().await;
    assert!(
        !watch.served_commands().contains(&(0x25, 0x08)),
        "nothing was sent"
    );
}

#[tokio::test]
async fn a_read_only_intent_cannot_send_the_operation() {
    let config = SimConfig::default().with_music_library(library());
    let store = store_with_verified();
    let (transport, _watch) = SimTransport::start(config).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::Fetch(Area::Music), clock())
            .with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated read session");

    // The capability map still advertises 25/04, so the refusal comes from the policy channel.
    let error = delete_music(
        &mut session,
        &DeleteMusicRequest {
            track_ids: vec![1],
            playlist_ids: Vec::new(),
        },
    )
    .await
    .expect_err("fetch must not write");
    session.close().await;
    assert!(
        matches!(error, MusicManageError::Channel(_)),
        "the fetch intent's channel refuses 25/08: {error}"
    );
}

#[tokio::test]
async fn a_result_code_only_echo_is_accepted_on_the_code() {
    let config = SimConfig::default()
        .with_music_library(library())
        .with_music_operation_echo(MusicOperationEcho::ResultCodeOnly);
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");

    let outcome = delete_music(
        &mut session,
        &DeleteMusicRequest {
            track_ids: vec![1],
            playlist_ids: vec![2],
        },
    )
    .await
    .expect("the result code is enough when 02/04 are absent");
    session.close().await;

    // Without an echo the requested ids stand.
    assert_eq!(outcome.deleted_track_ids, vec![1]);
    assert_eq!(outcome.deleted_playlist_ids, vec![2]);
    assert!(
        watch
            .music_library()
            .tracks
            .iter()
            .all(|track| track.index != 1)
    );
}

#[tokio::test]
async fn a_different_song_echo_is_a_typed_failure_and_is_not_reported() {
    let config = SimConfig::default()
        .with_music_library(library())
        .with_music_operation_echo(MusicOperationEcho::Different);
    let store = store_with_verified();
    let (transport, watch) = SimTransport::start(config).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");

    let error = delete_music(
        &mut session,
        &DeleteMusicRequest {
            track_ids: vec![1],
            playlist_ids: Vec::new(),
        },
    )
    .await
    .expect_err("the echoed music id is not the requested one");
    session.close().await;

    match error {
        MusicManageError::EchoMismatch { operation, detail } => {
            assert_eq!(operation, "delete songs");
            assert!(detail.contains("music id"), "{detail}");
        }
        other => panic!("unexpected error: {other}"),
    }
    assert_eq!(
        watch
            .served_commands()
            .into_iter()
            .filter(|command| *command == (0x25, 0x08))
            .count(),
        1,
        "no retry after an echo mismatch"
    );
}

#[tokio::test]
async fn a_different_playlist_echo_is_a_typed_failure() {
    let config = SimConfig::default()
        .with_music_library(library())
        .with_music_operation_echo(MusicOperationEcho::Different);
    let store = store_with_verified();
    let (transport, _watch) = SimTransport::start(config).expect("start simulator");
    let mut session = connect_with(
        transport,
        &DeviceProfile::watch_fit_4(),
        &store,
        &account(),
        ConnectOptions::new(SessionIntent::MusicManage, clock()).with_device_address(SIM_ADDRESS),
    )
    .await
    .expect("authenticated session");

    let error = delete_music(
        &mut session,
        &DeleteMusicRequest {
            track_ids: Vec::new(),
            playlist_ids: vec![2],
        },
    )
    .await
    .expect_err("the echoed playlist id is not the requested one");
    session.close().await;
    assert!(matches!(error, MusicManageError::EchoMismatch { .. }));
}

/// Keep the timeout helper meaningful: it is the bound the session passes to the channel.
#[test]
fn the_operation_timeout_is_bounded() {
    assert_eq!(
        huabridge_session::music_manage::OPERATION_TIMEOUT,
        Duration::from_secs(10)
    );
}
