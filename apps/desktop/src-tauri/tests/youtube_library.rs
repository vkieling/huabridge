#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! The YouTube library and the upload command's body against the simulator (lane **Y2**).
//!
//! This is the desktop pipeline the command runs: a synthetic track is installed with the library
//! API, the cached music capabilities allow it, the one watch-operation lease is taken, the file is
//! uploaded through the same session code `perform_music_upload` uses, the watch file name is
//! recorded in the manifest, and a simulated music read then makes the row list as on-watch.
//!
//! No Bluetooth, no network and no real library: `AppState::demo()` owns a throwaway workspace and
//! every session is a `SimTransport`.

use std::path::Path;
use std::sync::Arc;

use huabridge_desktop_lib::demo::DEMO_ACCOUNT;
use huabridge_desktop_lib::dto::{MusicLibrary, MusicUploadResult, SyncRequest, SyncTrigger};
use huabridge_desktop_lib::opener::{OpenerUpload, WatchOpener};
use huabridge_desktop_lib::persist::persist_report;
use huabridge_desktop_lib::providers::store::ProviderStore;
use huabridge_desktop_lib::providers::youtube::library::{LibraryPaths, manifest, upload};
use huabridge_desktop_lib::providers::youtube::{LibraryTrack, Youtube, YoutubeSourceKind};
use huabridge_desktop_lib::queries;
use huabridge_desktop_lib::state::AppState;
use huabridge_desktop_lib::sync::{SyncObserver, start_sync};
use huabridge_devices::DeviceProfile;
use huabridge_proto::policy::{Area, Intent};
use huabridge_session::account::Account;
use huabridge_session::clock::SystemClock;
use huabridge_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, SessionIntent, connect_with,
};
use huabridge_session::fetch::{
    FetchOptions, FetchWindow, NullFetchProgress, SessionOpener, fetch_areas,
};
use huabridge_session::music_upload::{
    MusicUploadMetadata, UploadOptions, UploadSessions as _, upload_music,
};
use huabridge_sim::Scenario;
use huabridge_sim::areas::other::{MusicLibraryModel, MusicPlaylistModel, MusicTrackModel};
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport};
use huabridge_store::credential_file::FileCredentialStore;

const TRACK_ID: &str = "synthetic01";

struct Quiet;

impl SyncObserver for Quiet {
    fn sync_progress(&self, _progress: &huabridge_desktop_lib::dto::SyncProgress) {}
    fn connection(&self, _snapshot: &huabridge_desktop_lib::dto::ConnectionSnapshot) {}
    fn trace(&self, _event: &huabridge_desktop_lib::dto::TraceEvent) {}
}

/// The service the command builds from the demo workspace's data directory.
fn demo_youtube(directory: &Path) -> Youtube {
    Youtube::new(
        directory.join("music-library"),
        directory.join("youtube-cache"),
        ProviderStore::new(directory.join("providers").join("youtube.json")),
        true,
    )
}

fn synthetic_track() -> LibraryTrack {
    LibraryTrack {
        id: TRACK_ID.to_owned(),
        title: "Glass Harbour".to_owned(),
        artist: "Neon Ferry".to_owned(),
        duration_seconds: Some(3),
        size_bytes: 0,
        format: "mp3".to_owned(),
        source: YoutubeSourceKind::Youtube,
        playlist_title: Some("Example Playlist".to_owned()),
        downloaded_at: "2026-11-23T09:00:00+01:00".to_owned(),
        on_watch: false,
        watch_file: None,
    }
}

/// A tiny, well-formed-looking MP3 fragment. The watch and the simulator store bytes; neither
/// decodes them, and the upload path never inspects the audio format beyond the extension.
fn tiny_mp3() -> Vec<u8> {
    let mut bytes = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 0];
    bytes.extend_from_slice(&[0xff, 0xfb, 0x90, 0x64]);
    bytes.extend(std::iter::repeat_n(0_u8, 412));
    bytes
}

/// Opens one authenticated, fetch-only session over a virtual watch with a chosen music library.
struct MusicReadOpener {
    store: FileCredentialStore,
    account: Account,
    library: MusicLibraryModel,
    scenario: Scenario,
}

impl SessionOpener for MusicReadOpener {
    async fn open(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        let config = SimConfig::for_scenario(self.scenario)
            .with_intent(Intent::Fetch(area))
            .with_music_library(self.library.clone());
        let (transport, _watch) = SimTransport::start(config).expect("start the virtual watch");
        connect_with(
            transport,
            &DeviceProfile::watch_fit_4(),
            &self.store,
            &self.account,
            ConnectOptions::new(SessionIntent::Fetch(area), &SystemClock)
                .with_device_address(SIM_ADDRESS),
        )
        .await
    }
}

fn capabilities(library: &MusicLibrary) -> huabridge_session::music_upload::UploadCapabilities {
    huabridge_session::music_upload::UploadCapabilities {
        synced: library.synced,
        formats: library.formats.clone(),
        available_space_mb: library
            .available_space_mb
            .and_then(|value| u64::try_from(value).ok()),
        max_tracks: library
            .max_tracks
            .and_then(|value| u64::try_from(value).ok()),
        track_count: u64::try_from(library.tracks.len()).unwrap_or(u64::MAX),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_library_track_uploads_to_the_simulator_and_lists_on_watch() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let directory = state
        .with_database(|database| Ok(database.data_dir().to_path_buf()))
        .expect("demo data directory");
    let (address, name) = state.current_device();

    // The local upload check needs a music read, exactly like the Files upload.
    let run = start_sync(
        Arc::clone(&state),
        Arc::new(Quiet),
        SyncRequest {
            device_id: address.clone(),
            areas: vec![Area::Music.name().to_owned()],
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("music sync");
    assert!(run.ok, "the music read must succeed: {run:?}");

    // A finished track, installed the way the download runner will hand one over.
    let youtube = demo_youtube(&directory);
    let paths = LibraryPaths::new(directory.join("music-library"));
    let finished = directory.join("youtube-cache").join("fixture.mp3");
    std::fs::create_dir_all(finished.parent().expect("cache parent")).expect("cache directory");
    std::fs::write(&finished, tiny_mp3()).expect("synthetic mp3");
    manifest::add_track(&paths, &finished, synthetic_track()).expect("add the synthetic track");
    assert!(
        !finished.exists(),
        "the finished file moved into the library"
    );

    // The command body: prepare, cached-watch check, lease, upload, record.
    let prepared = youtube
        .prepare_upload(TRACK_ID)
        .expect("prepare the upload");
    assert_eq!(prepared.size_bytes, tiny_mp3().len() as u64);
    assert_eq!(prepared.file_name, "Neon Ferry - Glass Harbour.mp3");

    let cache = state.cache(&address).expect("cache");
    let before = queries::music_library(&cache).expect("music snapshot");
    assert!(
        huabridge_session::music_upload::upload_problem(
            &prepared.file_name,
            prepared.size_bytes,
            &capabilities(&before),
        )
        .is_none(),
        "the cached watch accepts this track"
    );
    let checked = upload::prepare_for_watch(&paths, TRACK_ID, &before).expect("fits the watch");
    assert_eq!(checked.file_name, prepared.file_name);

    let lease = state.begin_upload().expect("the watch-operation lease");
    let setup = state
        .session_setup(&address, &name)
        .expect("demo session setup");
    let mut opener = WatchOpener::new(setup);
    let session = opener.open_upload().await.expect("upload session");
    let mut sessions = OpenerUpload::new(&mut opener, session);
    let data = std::fs::read(&checked.path).expect("read the library file");
    let metadata = MusicUploadMetadata {
        file_name: checked.file_name.clone(),
        title: checked.track.title.clone(),
        artist: checked.track.artist.clone(),
    };
    let mut on_upload = |_event: huabridge_session::music_upload::UploadProgress| {};
    let outcome = upload_music(
        &mut sessions,
        &UploadOptions::new(),
        &data,
        &metadata,
        &mut on_upload,
    )
    .await
    .expect("the simulator accepts the upload");
    sessions.session().close().await;
    drop(sessions);
    drop(lease);

    let result = MusicUploadResult {
        file_name: outcome.file_name.clone(),
        title: outcome.title.clone(),
        artist: outcome.artist.clone(),
        file_id: u32::from(outcome.file_id),
        song_index: outcome.song_index.map(u32::from),
        metadata_sent: outcome.metadata_sent,
        watch_file_name: outcome.watch_file_name.clone(),
        bytes_sent: u32::try_from(outcome.bytes_sent).unwrap_or(u32::MAX),
    };
    let stored_name = result
        .watch_file_name
        .clone()
        .expect("the simulator names the stored file");
    assert_ne!(
        stored_name, result.file_name,
        "the Fit 4 stores its own UUID name, not the announced one"
    );
    assert_eq!(outcome.bytes_sent, tiny_mp3().len() as u64);

    let recorded = youtube
        .mark_uploaded(TRACK_ID, &result)
        .expect("record the upload");
    let row = recorded
        .tracks
        .iter()
        .find(|track| track.id == TRACK_ID)
        .expect("the uploaded row");
    assert!(row.on_watch);
    assert_eq!(row.watch_file.as_deref(), Some(stored_name.as_str()));

    // The next simulated music read reports the track under its stored name.
    let library_model = MusicLibraryModel {
        frame_count: 1,
        current_music_count: 1,
        tracks: vec![MusicTrackModel {
            index: 1,
            title: "Glass Harbour".to_owned(),
            artist: "Neon Ferry".to_owned(),
            file: stored_name.clone(),
        }],
        playlists: vec![MusicPlaylistModel {
            id: 1,
            name: "Favourites".to_owned(),
            frame_count: 1,
        }],
    };
    let mut reader = MusicReadOpener {
        store: FileCredentialStore::new(directory.join("credentials.json")),
        account: Account::new(DEMO_ACCOUNT).expect("the demo account id"),
        library: library_model,
        scenario: Scenario::Default,
    };
    let now = state.demo_now().expect("the demo clock");
    let window = FetchWindow::new(now - chrono::Duration::days(7), now, 2_000).expect("window");
    let options = FetchOptions::new(window).with_pause(std::time::Duration::ZERO);
    let mut progress = NullFetchProgress;
    let report = fetch_areas(&mut reader, &[Area::Music], &options, &mut progress).await;
    state
        .with_database(|database| {
            persist_report(database, &cache, &address, now.timestamp(), &report).map(|_| ())
        })
        .expect("persist the simulated music read");

    let music = queries::music_library(&cache).expect("the simulated music read");
    assert!(
        music
            .tracks
            .iter()
            .any(|track| track.file == stored_name && track.title == "Glass Harbour"),
        "the simulated read lists the uploaded file"
    );
    let listed = youtube.library(Some(&music)).expect("library with onWatch");
    let row = listed
        .tracks
        .iter()
        .find(|track| track.id == TRACK_ID)
        .expect("the library row");
    assert!(row.on_watch, "the recorded watch file matches the read");
    assert_eq!(row.watch_file.as_deref(), Some(stored_name.as_str()));

    // A second read without the track flips the row off-watch: it was deleted on the watch.
    let empty = MusicLibrary {
        tracks: Vec::new(),
        ..music
    };
    let listed = youtube
        .library(Some(&empty))
        .expect("library after a delete");
    assert!(
        !listed
            .tracks
            .iter()
            .find(|track| track.id == TRACK_ID)
            .expect("the library row")
            .on_watch,
        "a track no longer on the watch is off-watch"
    );
}
