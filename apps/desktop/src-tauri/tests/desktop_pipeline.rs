#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! End-to-end command tests: the simulator, a throwaway store and the view-model queries.
//!
//! No Bluetooth and no real store: `AppState::demo()` creates a temporary database and credential
//! file, and every session is a `SimTransport`. The one-command-per-area rule against the sim and
//! a temp store is covered by `seed_demo` (all areas) plus the individual query calls.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use huabridge_devices::DeviceProfile;
use huabridge_lib::cache::AreaCache;
use huabridge_lib::demo::DemoWorkspace;
use huabridge_lib::dto::{ConnectionPhase, PairStage, SyncRequest, SyncTrigger, TraceDirection};
use huabridge_lib::opener::{SessionSetup, WatchOpener};
use huabridge_lib::pair::{PairObserver, pair};
use huabridge_lib::persist::persist_report;
use huabridge_lib::queries;
use huabridge_lib::state::AppState;
use huabridge_lib::sync::{SyncObserver, seed_demo, start_sync};
use huabridge_proto::auth::path::{AuthPath, AuthenticationMode};
use huabridge_proto::crypto::primitives::AuthToken;
use huabridge_proto::policy::{Area, Intent};
use huabridge_session::account::Account;
use huabridge_session::clock::SystemClock;
use huabridge_session::connect::{
    AuthenticatedSession, ConnectError, ConnectOptions, SessionIntent, connect_with,
};
use huabridge_session::credentials::{CredentialLifecycle, PromotionEvidence};
use huabridge_session::fetch::{
    AreaOutcome, FetchOptions, FetchReport, FetchStop, FetchWindow, NullFetchProgress,
    SessionOpener, UNREACHABLE_AREA_SKIP, fetch_areas,
};
use huabridge_session::music_manage::{DeleteMusicRequest, delete_music};
use huabridge_sim::Scenario;
use huabridge_sim::areas::other::{MusicLibraryModel, MusicPlaylistModel, MusicTrackModel};
use huabridge_sim::engine::SimConfig;
use huabridge_sim::transport::{SIM_ADDRESS, SimTransport};
use huabridge_store::credential_file::FileCredentialStore;
use huabridge_store::schema::Database;

struct Quiet;

impl SyncObserver for Quiet {
    fn sync_progress(&self, _progress: &huabridge_lib::dto::SyncProgress) {}
    fn connection(&self, _snapshot: &huabridge_lib::dto::ConnectionSnapshot) {}
    fn trace(&self, _event: &huabridge_lib::dto::TraceEvent) {}
}

impl PairObserver for Quiet {
    fn pair_progress(&self, _progress: &huabridge_lib::dto::PairProgress) {}
    fn trace(&self, _event: &huabridge_lib::dto::TraceEvent) {}
}

#[tokio::test(flavor = "multi_thread")]
async fn demo_seed_fills_every_screen_from_the_simulator() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let run = seed_demo(Arc::clone(&state), Arc::new(Quiet))
        .await
        .expect("demo seed");

    assert!(run.ok, "the sim run must succeed: {run:?}");
    assert_eq!(run.trigger, SyncTrigger::Connect);
    assert_eq!(run.areas.len(), 12, "every area is seeded");
    assert!(
        run.areas
            .iter()
            .all(|area| area.state != huabridge_lib::dto::AreaState::Failed),
        "{:?}",
        run.areas
    );

    let (address, name) = state.current_device();
    let cache = state.cache(&address).expect("cache");

    // Device and capabilities come from the raw area documents.
    let device = state
        .with_database(|database| queries::device_info(database, &cache, &address, &name))
        .expect("device info");
    assert_eq!(device.product_model, "Watch Fit 4 SIM");
    assert_eq!(device.battery_percent, Some(76));
    assert!(device.service_count > 20, "{}", device.service_count);
    assert!(
        device.watchfaces.len() > 10,
        "{} faces",
        device.watchfaces.len()
    );
    assert!(!device.apps.is_empty());
    assert!(
        device.alarms.is_empty(),
        "the observed Fit 4 has no event alarms"
    );
    assert!(!device.settings.is_empty());
    assert!(device.serial_masked.starts_with("****"));

    let capabilities = queries::capability_report(&cache).expect("capabilities");
    assert!(!capabilities.rows.is_empty());
    assert!(!capabilities.services.is_empty());
    assert!(capabilities.expanded_bits.iter().any(|bit| bit.set));

    // Activity and sleep are typed rows, aggregated by the day query.
    let today = huabridge_lib::time::local_date(chrono::Utc::now().timestamp());
    let day = state
        .with_database(|database| queries::day_summary(database, &cache, &address, &today))
        .expect("day summary");
    assert_eq!(day.date, today);
    assert!(day.steps > 0, "steps: {}", day.steps);
    assert!(day.hourly.len() == 24);
    // The synthetic day starts with night samples; the first walking samples appear at about
    // 07:00 local, so a run in the small hours has a positive total but no hourly steps yet.
    let local_hour: u32 = chrono::Local::now()
        .format("%H")
        .to_string()
        .parse()
        .unwrap_or(0);
    if local_hour >= 8 {
        assert!(day.hourly.iter().filter_map(|hour| hour.steps).sum::<i64>() > 0);
    }
    assert!(day.heart_rate.max.is_some_and(|value| value > 0));
    assert!(
        day.stress.is_none(),
        "the Fit 4 stress file is version 3584 and must not become a fake zero"
    );

    let nights = state
        .with_database(|database| queries::sleep_nights(database, &cache, &address, 30))
        .expect("sleep nights");
    assert!(!nights.is_empty(), "the sim stores basic sleep records");
    assert!(nights[0].stages.len() > 1);
    // The simulator's daytime codes 1/2/3 are not sleep and must not reach a night.
    assert!(
        nights
            .iter()
            .filter(|night| night.source == "basic")
            .flat_map(|night| night.stages.iter())
            .all(|stage| stage.code == 6 || stage.code == 7),
        "only light and deep periods form a basic night"
    );
    assert!(
        nights
            .iter()
            .filter(|night| night.source == "basic")
            .all(|night| !night.stages.is_empty()),
        "every basic night has at least one stage"
    );

    let metrics = state
        .with_database(|database| {
            queries::daily_metrics(
                database,
                &cache,
                &address,
                &huabridge_lib::time::shift_day(&today, -6).expect("date"),
                &today,
            )
        })
        .expect("metrics");
    assert_eq!(metrics.len(), 7);
    assert!(metrics.iter().any(|metric| metric.steps > 0));
    assert!(
        metrics.iter().all(|metric| metric.stress_avg.is_none()),
        "unparsed stress stays null in the trends rows"
    );

    // The workouts command reads the typed store, the same path the UI command uses.
    let workouts = state
        .with_database(|database| queries::workouts_durable(database, &cache, &address))
        .expect("workouts");
    assert!(!workouts.is_empty());
    let first = &workouts[0];
    let detail = state
        .with_database(|database| queries::workout_detail(database, &cache, &address, &first.id))
        .expect("workout detail");
    assert_eq!(detail.summary.number, first.number);
    assert!(!detail.samples.is_empty());
    assert!(detail.hr_max_baseline.is_some());

    // The files area persisted the trajectories the workouts list announced.
    let routed = workouts
        .iter()
        .find(|workout| workout.has_route)
        .expect("a routed workout");
    let routed_detail = state
        .with_database(|database| queries::workout_detail(database, &cache, &address, &routed.id))
        .expect("routed workout detail");
    assert!(
        !routed_detail.route.is_empty(),
        "workout {} announced a route but stored no points",
        routed.number
    );

    // The sleep and stress sources carry their own durable status. The simulator's dictionary is
    // stale and its stress file is version 3584, so neither is a successful read of this window.
    let sources = state
        .with_database(|database| queries::source_statuses(database, &address))
        .expect("source statuses");
    assert_eq!(sources.len(), 3);
    assert_eq!(sources[0].source, "sleep-basic");
    assert_eq!(sources[0].state, huabridge_lib::dto::SourceState::Ok);
    assert_eq!(sources[0].origin.as_deref(), Some("07/0D"));
    assert_eq!(sources[1].source, "files-sleep");
    assert_eq!(sources[1].state, huabridge_lib::dto::SourceState::Stale);
    assert_eq!(sources[1].origin.as_deref(), Some("TruSleep dictionary"));
    assert!(
        sources[1].last_success_at.is_none(),
        "the simulator dictionary holds only older nights"
    );
    assert_eq!(sources[2].source, "stress");
    assert_eq!(
        sources[2].state,
        huabridge_lib::dto::SourceState::Unrecognized
    );
    assert!(
        sources[2].last_success_at.is_none(),
        "an unrecognized file is not a successful stress read"
    );
    assert!(sources[0].last_success_at.is_some());

    // The run is in the log and the link is the demo one.
    let log = state.sync_log(&address, 5).expect("sync log");
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].id, run.id);
    let connection = state.connection();
    assert_eq!(connection.phase, ConnectionPhase::Connected);
    let last_sync = connection.last_sync.expect("the seed run is the last sync");
    assert_eq!(last_sync.finished_at, run.finished_at);
    assert!(state.demo_status().enabled);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_workouts_list_survives_losing_its_cache_document() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let _ = seed_demo(Arc::clone(&state), Arc::new(Quiet))
        .await
        .expect("seed");
    let (address, _) = state.current_device();
    let cache = state.cache(&address).expect("cache");
    let before = state
        .with_database(|database| queries::workouts_durable(database, &cache, &address))
        .expect("workouts before");
    assert!(!before.is_empty());

    // Delete the raw snapshot: the command path must still list the typed rows.
    let directory = state.demo_status().directory;
    let document = std::path::Path::new(&directory)
        .join("desktop-cache")
        .join(address.replace(':', "-"))
        .join("workouts.json");
    std::fs::remove_file(document).expect("remove workouts cache");

    let after = state
        .with_database(|database| queries::workouts_durable(database, &cache, &address))
        .expect("workouts after");
    assert_eq!(
        after
            .iter()
            .map(|workout| workout.number)
            .collect::<Vec<_>>(),
        before
            .iter()
            .map(|workout| workout.number)
            .collect::<Vec<_>>()
    );
    assert!(after.iter().any(|workout| workout.has_route));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_partial_sync_reads_only_the_requested_areas() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let run = start_sync(
        Arc::clone(&state),
        Arc::new(Quiet),
        SyncRequest {
            device_id: huabridge_sim::transport::SIM_ADDRESS.to_owned(),
            areas: vec!["device".to_owned(), "activity".to_owned()],
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("partial sync");
    assert!(run.ok);
    assert_eq!(run.areas.len(), 2);
    assert_eq!(run.trigger, SyncTrigger::Manual);

    let (address, _) = state.current_device();
    let cache = state.cache(&address).expect("cache");
    assert!(cache.read("activity").expect("activity cache").is_some());
    assert!(cache.read("sleep").expect("sleep cache").is_none());
    assert!(
        state
            .with_database(|database| queries::workouts_durable(database, &cache, &address))
            .expect("workouts")
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_trace_is_redacted_and_the_pair_refuses_in_demo() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let _ = seed_demo(Arc::clone(&state), Arc::new(Quiet))
        .await
        .expect("seed");

    let trace = state.trace_since(0);
    assert!(!trace.is_empty());
    assert!(trace.iter().all(|event| event.tags.is_empty()));
    assert!(trace.iter().all(|event| event.keys.is_empty()));
    assert!(
        trace
            .iter()
            .all(|event| event.direction == TraceDirection::Event),
        "the desktop trace only carries local stage events today"
    );

    let outcome = pair(
        Arc::clone(&state),
        Arc::new(Quiet),
        huabridge_sim::transport::SIM_ADDRESS.to_owned(),
        true,
    )
    .await
    .expect("paired call");
    assert!(!outcome.ok);
    let message = outcome.message.unwrap_or_default();
    assert!(message.contains("disabled in demo mode"), "{message}");
    assert_eq!(state.connection().phase, ConnectionPhase::Connected);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_night_is_a_typed_error() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let _ = seed_demo(Arc::clone(&state), Arc::new(Quiet))
        .await
        .expect("seed");
    let (address, _) = state.current_device();
    let cache = state.cache(&address).expect("cache");
    let error = state
        .with_database(|database| queries::sleep_night(database, &cache, &address, "1999-01-01"))
        .expect_err("no night in 1999");
    assert!(error.to_string().contains("1999-01-01"));
}

#[test]
fn the_pair_stage_names_match_the_connect_screen() {
    // The Connect screen's step list is keyed by these camelCase names.
    assert_eq!(
        serde_json::to_string(&PairStage::Authenticating).unwrap(),
        "\"authenticating\""
    );
    assert_eq!(serde_json::to_string(&PairStage::Done).unwrap(), "\"done\"");
}

const TEST_ACCOUNT: &str = "12345678901234567890";

/// A file store holding the synthetic credential the default simulator expects.
fn verified_music_store(directory: &std::path::Path) -> FileCredentialStore {
    let store = FileCredentialStore::new(directory.join("credentials.json"));
    let lifecycle = CredentialLifecycle::new(&store);
    let mode = AuthenticationMode {
        path: AuthPath::HiChain,
        support_type: 4,
        authentication_mode: 4,
    };
    lifecycle
        .begin_registration(
            &AuthToken::new(huabridge_sim::engine::DEFAULT_STORED_TOKEN.to_vec()),
            TEST_ACCOUNT,
            Some(SIM_ADDRESS),
            Some(&mode),
        )
        .expect("pending credential");
    lifecycle
        .promote_pending(
            TEST_ACCOUNT,
            Some(SIM_ADDRESS),
            PromotionEvidence::ClassicHiChainBindProofsVerified,
        )
        .expect("verified credential");
    store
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

/// The reported symptom end to end: tracks from the simulated `25/05` page reach the DTO through
/// the real session reader and `persist_report`, not through a hand-written cache document.
#[tokio::test(flavor = "multi_thread")]
async fn a_simulated_music_read_persists_and_reaches_the_view_model() {
    let directory = tempfile::tempdir().expect("temp dir");
    let store = verified_music_store(directory.path());

    let library_model = MusicLibraryModel {
        frame_count: 1,
        current_music_count: 2,
        tracks: vec![
            MusicTrackModel {
                index: 0,
                title: "Glass Harbour".to_owned(),
                artist: "Neon Ferry".to_owned(),
                file: "glass_harbour.mp3".to_owned(),
            },
            MusicTrackModel {
                index: 1,
                title: "Low Tide".to_owned(),
                artist: "Neon Ferry".to_owned(),
                file: "low_tide.mp3".to_owned(),
            },
        ],
        playlists: vec![MusicPlaylistModel {
            id: 1,
            name: "Morning".to_owned(),
            frame_count: 2,
        }],
    };
    let mut opener = MusicReadOpener {
        store,
        account: Account::new(TEST_ACCOUNT).expect("valid account id"),
        library: library_model,
        scenario: Scenario::Default,
    };

    let now = SimConfig::default().now;
    let window = FetchWindow::new(now - chrono::Duration::days(7), now, 2_000).expect("window");
    let options = FetchOptions::new(window).with_pause(Duration::ZERO);
    let mut progress = NullFetchProgress;
    let report = fetch_areas(&mut opener, &[Area::Music], &options, &mut progress).await;

    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), SIM_ADDRESS);
    persist_report(&database, &cache, SIM_ADDRESS, now.timestamp(), &report).expect("persist");

    // A fixed snapshot time makes the DTO assertion about the cache document, not about "now".
    let snapshot_millis: i64 = 1_700_000_123_456;
    let document = directory
        .path()
        .join("desktop-cache")
        .join("AA-BB-CC-DD-EE-FF")
        .join("music.json");
    std::fs::OpenOptions::new()
        .write(true)
        .open(&document)
        .expect("open music cache")
        .set_modified(
            SystemTime::UNIX_EPOCH
                + Duration::from_millis(u64::try_from(snapshot_millis).expect("positive millis")),
        )
        .expect("set snapshot time");

    let library = queries::music_library(&cache).expect("music view model");
    assert!(library.synced);
    assert_eq!(library.tracks.len(), 2);
    assert_eq!(library.tracks[0].title, "Glass Harbour");
    assert_eq!(library.tracks[0].file, "glass_harbour.mp3");
    assert_eq!(library.tracks[1].title, "Low Tide");
    assert_eq!(library.playlists.len(), 1);
    assert_eq!(library.playlists[0].name, "Morning");
    assert_eq!(library.playlists[0].tracks, 2);
    assert_eq!(library.frame_count, 1);
    assert!(!library.incomplete);
    assert_eq!(
        library.read_at,
        huabridge_lib::time::local_iso_millis(snapshot_millis)
    );
}

/// A watch without service `0x25` must skip music, not fail the area or the run.
#[tokio::test(flavor = "multi_thread")]
async fn an_unsupported_music_area_is_skipped_not_failed() {
    let directory = tempfile::tempdir().expect("temp dir");
    let store = verified_music_store(directory.path());
    let mut opener = MusicReadOpener {
        store,
        account: Account::new(TEST_ACCOUNT).expect("valid account id"),
        library: MusicLibraryModel::default(),
        scenario: Scenario::UnknownModel,
    };

    let now = SimConfig::default().now;
    let window = FetchWindow::new(now - chrono::Duration::days(7), now, 2_000).expect("window");
    let options = FetchOptions::new(window).with_pause(Duration::ZERO);
    let mut progress = NullFetchProgress;
    let report = fetch_areas(&mut opener, &[Area::Music], &options, &mut progress).await;

    match report.results.get(Area::Music.name()) {
        Some(AreaOutcome::Skipped(reason)) => {
            assert!(
                reason.contains("0x25"),
                "the skip names the missing music service: {reason}"
            )
        }
        other => panic!("unsupported music must be skipped, got {other:?}"),
    }
}

/// The UI's standard sync now includes music. This runs that area list through the real command,
/// the simulator and the temp store, then reads the same view model the Music screen uses.
#[tokio::test(flavor = "multi_thread")]
async fn the_standard_sync_reads_music_into_the_view_model() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let areas = ["device", "activity", "sleep", "workouts", "music", "files"]
        .iter()
        .map(|area| (*area).to_owned())
        .collect::<Vec<_>>();

    let run = start_sync(
        Arc::clone(&state),
        Arc::new(Quiet),
        SyncRequest {
            device_id: SIM_ADDRESS.to_owned(),
            areas,
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("standard sync");

    let music = run
        .areas
        .iter()
        .find(|area| area.area == Area::Music.name())
        .expect("the standard sync requests music");
    assert_eq!(music.state, huabridge_lib::dto::AreaState::Done);

    let (address, _) = state.current_device();
    let cache = state.cache(&address).expect("cache");
    let library = queries::music_library(&cache).expect("music view model");
    assert!(library.synced, "the sync stored a music snapshot");
    assert!(!library.read_at.is_empty());
    assert!(
        library.tracks.is_empty(),
        "the default simulator reports no stored tracks"
    );
}

/// The Device screen's capability panel after the standard sync.
///
/// `DEFAULT_SYNC_AREAS` in the UI lists `device` but not `capabilities`, which used to leave
/// `capability_report` at `NotRead` forever. The sync now captures the map from the device
/// session's own handshake, so the panel fills without a second connection, and the run's area
/// list stays exactly the requested areas.
#[tokio::test(flavor = "multi_thread")]
async fn the_standard_sync_captures_the_capability_map() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let areas = ["device", "activity", "sleep", "workouts", "music", "files"]
        .iter()
        .map(|area| (*area).to_owned())
        .collect::<Vec<_>>();

    let run = start_sync(
        Arc::clone(&state),
        Arc::new(Quiet),
        SyncRequest {
            device_id: SIM_ADDRESS.to_owned(),
            areas,
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("standard sync");

    assert!(run.ok, "the standard sync must succeed: {run:?}");
    assert_eq!(run.areas.len(), 6, "the requested areas only");
    assert!(
        run.areas
            .iter()
            .all(|area| area.area != Area::Capabilities.name()),
        "the captured map must not become a dialog row: {:?}",
        run.areas
    );

    let (address, _) = state.current_device();
    let cache = state.cache(&address).expect("cache");
    let capabilities = queries::capability_report(&cache).expect("the capability map was captured");
    assert!(
        capabilities.services.len() > 20,
        "{} services",
        capabilities.services.len()
    );
    assert!(!capabilities.rows.is_empty());
    for id in ["expanded-dictSleepSync", "expanded-bedTime"] {
        assert!(
            capabilities.rows.iter().any(|row| row.id == id),
            "the capability rows include {id}"
        );
    }

    // The device document and the header's service count come from the same cache entry.
    let name = state.current_device().1;
    let device = state
        .with_database(|database| queries::device_info(database, &cache, &address, &name))
        .expect("device info");
    assert_eq!(
        usize::try_from(device.service_count).expect("a service count"),
        capabilities.services.len(),
        "the header count matches the panel"
    );

    // No `sync_runs` row for an area the run did not request.
    let status = state
        .with_database(|database| queries::area_sync_status(database, &address))
        .expect("area status");
    assert!(
        status
            .iter()
            .all(|row| row.area != Area::Capabilities.name() || row.outcome.is_none()),
        "the capture must not write a capabilities sync row"
    );
}

/// Without a `device` area the sync has nothing to capture from, so the panel stays not-read.
#[tokio::test(flavor = "multi_thread")]
async fn a_sync_without_the_device_area_leaves_capabilities_not_read() {
    let state = Arc::new(AppState::demo().expect("demo state"));
    let run = start_sync(
        Arc::clone(&state),
        Arc::new(Quiet),
        SyncRequest {
            device_id: SIM_ADDRESS.to_owned(),
            areas: vec!["activity".to_owned()],
            since_days: 7,
            full_resync: false,
        },
        SyncTrigger::Manual,
    )
    .await
    .expect("partial sync");

    assert!(run.ok);
    let (address, _) = state.current_device();
    let cache = state.cache(&address).expect("cache");
    let error = queries::capability_report(&cache).expect_err("nothing was captured");
    assert!(
        error.to_string().contains("has not been made"),
        "the panel sees NotRead: {error}"
    );
}

/// Opens one fresh virtual watch per area, with `dead` never accepting the link.
struct StopOpener {
    store: FileCredentialStore,
    account: Account,
    dead: Vec<Area>,
    opened: Vec<Area>,
}

impl SessionOpener for StopOpener {
    async fn open(&mut self, area: Area) -> Result<AuthenticatedSession, ConnectError> {
        self.opened.push(area);
        let scenario = if self.dead.contains(&area) {
            Scenario::PhoneBusy
        } else {
            Scenario::Default
        };
        let config = SimConfig::for_scenario(scenario).with_intent(Intent::Fetch(area));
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

/// The 10:00 live shape: the device read, then the watch stopped accepting the link.
///
/// The desktop's opt-in stop means the run does not open the remaining areas, and the database
/// keeps what the device area already produced. The report says which area was dead and why the
/// others are unread, which is what the dialog and the sync log render.
#[tokio::test(flavor = "multi_thread")]
async fn a_dead_link_stops_the_desktop_fetch_and_keeps_the_read_areas() {
    let directory = tempfile::tempdir().expect("temp dir");
    let store = verified_music_store(directory.path());
    let mut opener = StopOpener {
        store,
        account: Account::new(TEST_ACCOUNT).expect("valid account id"),
        dead: vec![Area::Activity, Area::Sleep],
        opened: Vec::new(),
    };

    let now = SimConfig::default().now;
    let window = FetchWindow::new(now - chrono::Duration::days(7), now, 2_000).expect("window");
    let options = FetchOptions::new(window)
        .with_pause(Duration::ZERO)
        .with_stop_when_unreachable(true);
    let mut progress = NullFetchProgress;
    let requested = [Area::Device, Area::Activity, Area::Sleep, Area::Files];
    let report: FetchReport = fetch_areas(&mut opener, &requested, &options, &mut progress).await;

    assert!(report.area(Area::Device).is_some_and(AreaOutcome::is_ok));
    for area in [Area::Activity, Area::Sleep] {
        assert!(
            matches!(report.area(area), Some(AreaOutcome::Error(_))),
            "{area:?} failed on its own attempt"
        );
    }
    {
        let area = Area::Files;
        assert_eq!(
            report.area(area),
            Some(&AreaOutcome::Skipped(UNREACHABLE_AREA_SKIP.to_owned())),
            "{area:?}"
        );
    }
    assert_eq!(
        report.stopped,
        Some(FetchStop::Unreachable {
            area: Area::Sleep.name().to_owned()
        })
    );
    assert_eq!(
        report.unreachable_areas,
        vec![
            Area::Activity.name().to_owned(),
            Area::Sleep.name().to_owned()
        ]
    );
    // No open after the second dead area: the run is bounded to the two attempts that failed.
    assert_eq!(
        opener.opened,
        vec![Area::Device, Area::Activity, Area::Sleep],
        "the run must not try the remaining areas"
    );

    let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
    let cache = AreaCache::new(directory.path(), SIM_ADDRESS);
    let persisted =
        persist_report(&database, &cache, SIM_ADDRESS, now.timestamp(), &report).expect("persist");
    assert!(persisted.areas >= 1);
    // The device document is stored; the areas that were never read keep no cache entry.
    assert!(cache.read("device").expect("device cache").is_some());
    assert!(cache.read("activity").expect("activity cache").is_none());
    assert!(cache.read("sleep").expect("sleep cache").is_none());
    let device =
        queries::device_info(&database, &cache, SIM_ADDRESS, "Watch Fit 4").expect("device info");
    assert!(!device.product_model.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_magicwatch2_demo_reads_plaintext_with_its_own_service_map() {
    let workspace = DemoWorkspace::open(huabridge_sim::SimModel::MagicWatch2)
        .expect("MagicWatch 2 demo workspace");
    assert_eq!(workspace.model(), huabridge_sim::SimModel::MagicWatch2);
    let setup = SessionSetup::demo(&workspace).expect("demo setup");
    assert_eq!(setup.profile.id, "honor-magic-watch-2");
    assert!(setup.profile.verified());
    assert_eq!(
        setup.profile.quirks,
        huabridge_devices::Quirks::HONOR_MAGICWATCH_2
    );
    assert!(!setup.profile.transactions_encrypted);

    let mut opener = WatchOpener::new(setup);
    let mut session = opener.open(Area::Device).await.expect("device session");
    assert!(!session.channel().transactions_encrypted());
    assert_eq!(
        session.authentication_path(),
        huabridge_proto::auth::path::AuthPath::Legacy
    );
    assert_eq!(session.support_type(), 0);
    session.close().await;

    let report = fetch_areas(
        &mut opener,
        &[Area::Activity, Area::Music],
        &FetchOptions::new(
            FetchWindow::new(
                chrono::DateTime::from_timestamp(1_699_000_000, 0).expect("window"),
                chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("window"),
                2_000,
            )
            .expect("window"),
        )
        .with_pause(Duration::ZERO),
        &mut NullFetchProgress,
    )
    .await;
    assert!(matches!(
        report.area(Area::Activity),
        Some(AreaOutcome::Ok(_))
    ));
    // The live service map advertises music (`0x25/02`,`04`), so the area reads its empty library
    // instead of being gated off like the Fit-4-only file services.
    match report.area(Area::Music) {
        Some(AreaOutcome::Ok(music)) => assert_eq!(
            music["tracks"].as_array().map(Vec::len),
            Some(0),
            "the simulator's MagicWatch 2 library starts empty: {music}"
        ),
        other => panic!("the MagicWatch 2 advertises music; got {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_verified_fit_family_demo_uses_its_registry_row_and_the_fit4_session() {
    for (model, id) in [
        (huabridge_sim::SimModel::WatchFit3, "huawei-watch-fit-3"),
        (
            huabridge_sim::SimModel::WatchFit4Pro,
            "huawei-watch-fit-4-pro",
        ),
        (huabridge_sim::SimModel::WatchFit5, "huawei-watch-fit-5"),
        (
            huabridge_sim::SimModel::WatchFit5Pro,
            "huawei-watch-fit-5-pro",
        ),
    ] {
        let workspace = DemoWorkspace::open(model).expect("Fit family demo workspace");
        assert_eq!(workspace.model(), model);
        let setup = SessionSetup::demo(&workspace).expect("demo setup");
        assert_eq!(setup.profile.id, id, "{model:?}");
        // Verified by the owner's decision, with the Fit 4's quirks still marked as inherited.
        assert!(setup.profile.verified(), "{model:?}");
        assert_eq!(
            setup.profile.support,
            huabridge_devices::Support::Verified,
            "{model:?}"
        );
        assert_eq!(
            setup.profile.family,
            huabridge_devices::ModelFamily::HarmonyFit,
            "{model:?}"
        );
        assert_eq!(
            setup.profile.quirks_source,
            huabridge_devices::QuirksSource::InheritedFrom("watch-fit-4".to_owned()),
            "{model:?}"
        );
        assert_eq!(
            setup.profile.quirks,
            huabridge_devices::Quirks::WATCH_FIT_4,
            "{model:?}"
        );
        assert!(setup.profile.transactions_encrypted, "{model:?}");

        let mut opener = WatchOpener::new(setup);
        let mut session = opener.open(Area::Device).await.expect("device session");
        assert!(session.channel().transactions_encrypted(), "{model:?}");
        assert_eq!(session.support_type(), 4, "{model:?}");
        assert_eq!(session.authentication_mode(), 4, "{model:?}");
        session.close().await;

        // `transactions_encrypted` is what makes 01/07 and 01/08 answer: the simulator refuses
        // plaintext device reads exactly like the real Fit 4, and an encrypted profile seals them.
        let report = fetch_areas(
            &mut opener,
            &[Area::Device],
            &FetchOptions::new(
                FetchWindow::new(
                    chrono::DateTime::from_timestamp(1_699_000_000, 0).expect("window"),
                    chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("window"),
                    2_000,
                )
                .expect("window"),
            )
            .with_pause(Duration::ZERO),
            &mut NullFetchProgress,
        )
        .await;
        match report.area(Area::Device) {
            Some(AreaOutcome::Ok(device)) => assert_eq!(
                device["productInformation"]["productModel"],
                model.product_model(),
                "{model:?}"
            ),
            other => panic!("{model:?} must read device information, got {other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_desktop_manage_session_deletes_a_playlist_from_the_simulator() {
    // The desktop's `delete_music` opens one session through `WatchOpener::open_manage`; this walks
    // the same opener in demo mode and proves the `Intent::MusicManage` session reaches the watch.
    let workspace =
        DemoWorkspace::open(huabridge_sim::SimModel::WatchFit4).expect("demo workspace");
    let setup = SessionSetup::demo(&workspace).expect("demo setup");
    let mut opener = WatchOpener::new(setup);
    let mut session = opener.open_manage().await.expect("manage session");

    // The default virtual Fit 4 stores one empty playlist with id 1.
    let outcome = delete_music(
        &mut session,
        &DeleteMusicRequest {
            track_ids: Vec::new(),
            playlist_ids: vec![1],
        },
    )
    .await
    .expect("delete the playlist");
    session.close().await;

    assert!(outcome.deleted_track_ids.is_empty());
    assert_eq!(outcome.deleted_playlist_ids, vec![1]);
    assert!(
        !opener.take_credential_rejected(),
        "the simulator keeps the stored credential"
    );
}
