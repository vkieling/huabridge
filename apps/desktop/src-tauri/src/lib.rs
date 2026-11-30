//! Tauri commands, events and the application builder.
//!
//! The backend is deliberately thin: `huabridge-session` opens and reads, `huabridge-store` persists
//! and queries, and this crate only maps those results onto the DTOs in [`dto`] and emits the
//! events the screens listen to. No command writes a health value to the trace, the log or an
//! error string.
//!
//! Command and event names are the contract with `apps/desktop/ui/src/data/tauri.ts`; the
//! TypeScript bindings are regenerated from `collect_commands!`/`collect_events!` by a debug
//! build.

#![forbid(unsafe_code)]

mod commands;

pub mod cache;
pub mod demo;
pub mod dto;
pub mod error;
pub mod links;
pub mod opener;
pub mod pair;
pub mod persist;
pub mod providers;
pub mod queries;
pub mod startup;
pub mod state;
pub mod sync;
pub mod time;

use commands::*;

/// Forwards sync progress, link changes and trace lines to the webview.
struct AppObserver {
    app: AppHandle,
}

impl SyncObserver for AppObserver {
    fn sync_progress(&self, progress: &SyncProgress) {
        let _ = progress.emit(&self.app);
    }

    fn connection(&self, snapshot: &ConnectionSnapshot) {
        let _ = snapshot.emit(&self.app);
    }

    fn trace(&self, event: &TraceEvent) {
        let _ = event.emit(&self.app);
    }
}

/// Forwards pairing progress and trace lines to the webview.
struct PairEvents {
    app: AppHandle,
}

impl PairObserver for PairEvents {
    fn pair_progress(&self, progress: &PairProgress) {
        let _ = progress.emit(&self.app);
    }

    fn trace(&self, event: &TraceEvent) {
        let _ = event.emit(&self.app);
    }
}

/// The command and event registry, shared by `run` and the binding exporter.
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        // One shape per type: the screens only need the serialized direction.
        .disable_serde_phases()
        .commands(tauri_specta::collect_commands![
            ping,
            about,
            third_party_notices,
            open_external_url,
            list_devices,
            connection,
            startup_status,
            startup_check,
            set_startup_check,
            demo_status,
            account_status,
            set_account_id,
            clear_account_id,
            set_demo_mode,
            start_sync,
            cancel_sync,
            sync_log,
            sync_status,
            source_status,
            day_summary,
            day_detail,
            daily_metrics,
            sleep_nights,
            sleep_night,
            workouts,
            workout,
            export_workout,
            export_daily_metrics,
            reveal_exports,
            device_info,
            capabilities,
            music,
            upload_music,
            delete_music,
            manage_watchface,
            update_alarm,
            provider_status,
            provider_accept_notice,
            pocketcasts_sign_in,
            provider_sign_out,
            provider_subscriptions,
            provider_podcast_episodes,
            provider_new_releases,
            provider_up_next,
            provider_playlists,
            provider_playlist_episodes,
            provider_archive_episodes,
            upload_provider_episode,
            youtube_tool_status,
            youtube_accept_notice,
            youtube_resolve_playlist,
            youtube_download,
            youtube_cancel_download,
            library_tracks,
            library_delete,
            upload_library_track,
            spotify_tool_status,
            spotify_accept_notice,
            spotify_resolve,
            spotify_cancel_resolve,
            spotify_download,
            apple_music_tool_status,
            apple_music_accept_notice,
            apple_music_resolve,
            apple_music_download,
            trace_events,
            pair,
        ])
        .events(tauri_specta::collect_events![
            ConnectionSnapshot,
            SyncProgress,
            TraceEvent,
            PairProgress,
            MusicUploadProgress,
            ProviderDownloadProgress,
            YoutubeDownloadProgress,
            SpotifyResolveProgress,
            AppleMusicResolveProgress,
        ])
}

/// Writes the TypeScript bindings next to the UI sources.
///
/// Used by the `export-bindings` example instead of launching the app, so a binding refresh never
/// opens a window on the developer's machine.
///
/// # Errors
///
/// The export error when the file cannot be written.
pub fn write_bindings() -> Result<(), Box<dyn std::error::Error>> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/src/bindings.ts");
    specta_builder().export(specta_typescript::Typescript::default(), path)?;
    trim_trailing_whitespace(path)?;
    Ok(())
}

/// The exporter pads its multi-line unions; a clean diff matters more than its exact spacing.
fn trim_trailing_whitespace(path: &str) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let cleaned: String = text
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(path, format!("{cleaned}\n"))
}

/// Builds and runs the desktop application.
///
/// With `HUABRIDGE_TRACE=1`, writes the same redacted wire trace as the CLI's `init_trace` to
/// stderr: tags, lengths and JSON key names only. With `HUABRIDGE_SYNC_TIMING=1`, installs the
/// dedicated sync timing target without enabling the wire or provider trace; the switches can be
/// combined. The `huabridge_config` directive is always installed, so the one-line notice for a
/// pre-rename environment variable or a first-run data migration reaches stderr.
fn init_trace() {
    let mut directives = vec!["huabridge_config=info".to_owned()];
    if let Some(filter) = trace_filter(huabridge_proto::trace::enabled(), sync_timing_enabled()) {
        directives.push(filter);
    }
    use tracing_subscriber::filter::EnvFilter;
    let filter = EnvFilter::new(directives.join(","));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .with_target(false)
        .try_init();
}

/// The desktop diagnostic filter, or `None` when every switch is off.
///
/// Kept pure for the narrow tests: sync timing alone must not turn on the wire or provider trace,
/// and adding it to the wire trace must keep every existing directive.
fn trace_filter(trace: bool, sync_timing: bool) -> Option<String> {
    if !trace && !sync_timing {
        return None;
    }
    let mut directives = Vec::new();
    if sync_timing {
        directives.push(format!(
            "{}=debug",
            huabridge_session::fetch::SYNC_TIMING_TARGET
        ));
    }
    if trace {
        directives.push(
            "huabridge_proto::trace=debug,huabridge_session::channel=debug,\
             huabridge_session::connect=debug,huabridge_session::music_upload=debug,\
             huabridge_session::music_manage=debug,huabridge_transport::swift_helper=debug,\
             huabridge_desktop_lib::providers=debug"
                .to_owned(),
        );
    }
    Some(directives.join(","))
}

/// Reads `HUABRIDGE_SYNC_TIMING` at the desktop front end, the same rule the session uses.
fn sync_timing_enabled() -> bool {
    huabridge_session::fetch::sync_timing_enabled()
}

pub fn run() {
    init_trace();
    let state = match AppState::new() {
        Ok(state) => Arc::new(state),
        Err(error) => {
            tracing::error!(%error, "the desktop state could not be created");
            return;
        }
    };
    let builder = specta_builder();

    #[cfg(debug_assertions)]
    let builder = export_bindings(builder);

    let invoke_handler = builder.invoke_handler();
    let providers = Arc::new(Providers::live());
    let result = tauri::Builder::default()
        .plugin(links::navigation_guard())
        .manage(state)
        .manage(providers)
        .manage(Arc::new(YoutubeDownloads::new()))
        .manage(Arc::new(SpotifyResolves::new()))
        .invoke_handler(invoke_handler)
        .setup(move |app| {
            builder.mount_events(app);
            let state = Arc::clone(app.state::<Arc<AppState>>().inner());
            if state.is_demo() && demo_store_is_empty(&state) {
                let observer: Arc<dyn SyncObserver> = Arc::new(AppObserver {
                    app: app.handle().clone(),
                });
                match tauri::async_runtime::block_on(seed_demo(Arc::clone(&state), observer)) {
                    Ok(run) => tracing::info!(
                        areas = run.areas.len(),
                        records = run.records,
                        "demo store seeded"
                    ),
                    Err(error) => tracing::warn!(%error, "the demo store could not be seeded"),
                }
            }
            Ok(())
        })
        .run(tauri::generate_context!());

    if let Err(error) = result {
        tracing::error!(%error, "the Tauri application exited with an error");
    }
}

/// Writes `apps/desktop/ui/src/bindings.ts` during development.
///
/// `tauri-specta` regenerates the file whenever a debug build starts, which keeps the frontend
/// types in step with the commands. A failed export is a warning, never a crash.
///
/// The builder is taken by value and handed back because release builds skip this step: `run` can
/// then keep its own `builder` binding immutable in both profiles.
#[cfg(debug_assertions)]
fn export_bindings(builder: Builder<tauri::Wry>) -> Builder<tauri::Wry> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui/src/bindings.ts");
    if let Err(error) = builder.export(specta_typescript::Typescript::default(), path) {
        tracing::warn!(%error, "could not export the TypeScript bindings");
    } else if let Err(error) = trim_trailing_whitespace(path) {
        tracing::warn!(%error, "could not tidy the TypeScript bindings");
    }
    builder
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::{MusicTrackInfo, PlaylistInfo};

    #[test]
    fn notices_prefer_the_bundled_resource() {
        let directory = tempfile::tempdir().expect("create temp dir");
        let bundled = directory.path().join(NOTICES_FILE);
        std::fs::write(&bundled, "# Bundled notices\n").expect("write bundled notices");

        let text = read_notices(Some(&bundled)).expect("read bundled notices");

        assert_eq!(text, "# Bundled notices\n");
    }

    #[test]
    fn notices_fall_back_to_the_checkout_in_development() {
        let missing = std::path::Path::new("/nonexistent/huabridge/THIRD_PARTY_NOTICES.md");

        let text = read_notices(Some(missing)).expect("read checkout notices");

        assert!(text.starts_with("# Third-party notices"));
        assert!(text.contains("AGPL-3.0-or-later"));
    }

    #[test]
    fn export_names_are_built_from_stored_values_and_stay_one_file() {
        let workout = huabridge_proto::codec::workout::WorkoutSummary {
            start: Some(1_763_684_200),
            type_name: Some("../../Running & <Go>".to_owned()),
            ..huabridge_proto::codec::workout::WorkoutSummary::default()
        };
        let gpx = workout_export_name(&workout, 7, ExportFormat::Gpx);
        assert!(gpx.ends_with("-running-go-7.gpx"));
        assert!(!gpx.contains('/'));
        assert_eq!(
            daily_export_name("2025-11-01", "2025-11-30"),
            "huabridge-daily-2025-11-01-to-2025-11-30.csv"
        );
        assert_eq!(export_slug("---"), "");
    }

    #[test]
    fn daily_export_keeps_a_recorded_zero_and_leaves_a_gap_empty() {
        let rows = daily_export_rows(vec![
            DayMetric {
                date: "2025-11-20".to_owned(),
                steps: 0,
                kcal: 0,
                distance_meters: 0,
                steps_recorded: true,
                kcal_recorded: false,
                distance_recorded: false,
                heart_rate_avg: None,
                resting_heart_rate: None,
                stress_avg: None,
                spo2_avg: None,
                sleep_score: None,
            },
            DayMetric {
                date: "2025-11-21".to_owned(),
                steps: 0,
                kcal: 0,
                distance_meters: 0,
                steps_recorded: false,
                kcal_recorded: false,
                distance_recorded: false,
                heart_rate_avg: Some(70.5),
                resting_heart_rate: Some(55.0),
                stress_avg: None,
                spo2_avg: Some(97.0),
                sleep_score: Some(80),
            },
        ]);
        let csv = daily_metric_csv(&rows);
        assert!(csv.contains("2025-11-20,0,,,,,,,\n"));
        assert!(csv.contains("2025-11-21,,,,70.5,55,,97,80\n"));
    }

    #[test]
    fn export_errors_do_not_repeat_coordinates_or_timestamps() {
        let coordinate = export_error(ExportError::InvalidCoordinate(
            "latitude 91.1234567".to_owned(),
        ));
        assert!(!coordinate.to_string().contains("91.1234567"));
        let timestamp = export_error(ExportError::InvalidTimestamp(i64::MAX));
        assert!(!timestamp.to_string().contains("9223372036854775807"));
    }

    #[test]
    fn about_metadata_names_the_license_source_and_no_affiliation() {
        assert_eq!(ABOUT_LICENSE, "AGPL-3.0-or-later");
        assert_eq!(ABOUT_SOURCE_URL, "https://github.com/vkieling/huabridge");
        assert_eq!(ABOUT_NAME, "HuaBridge");
        assert!(ABOUT_TAGLINE.contains("unofficial"));
    }

    fn library() -> MusicLibrary {
        MusicLibrary {
            tracks: Vec::new(),
            playlists: Vec::new(),
            formats: vec!["mp3".to_owned(), "wav".to_owned(), "aac".to_owned()],
            max_tracks: Some(100),
            available_space_mb: Some(4_096),
            frame_count: 0,
            synced: true,
            read_at: "2026-11-22T16:38:00+01:00".to_owned(),
            incomplete: false,
        }
    }

    #[test]
    fn a_live_upload_needs_the_confirmation_dialog() {
        assert!(!watch_write_confirmed(false, false));
        assert!(watch_write_confirmed(false, true));
    }

    #[test]
    fn the_simulator_needs_no_confirmation() {
        assert!(watch_write_confirmed(true, false));
        assert!(watch_write_confirmed(true, true));
    }

    #[test]
    fn pairing_accepts_any_non_empty_device_id() {
        assert_eq!(
            pairing_device_id(" AA:BB:CC:DD:EE:FF ").expect("an address"),
            "AA:BB:CC:DD:EE:FF"
        );
        assert_eq!(
            pairing_device_id("aa:bb:cc:dd:ee:ff").expect("lowercase is kept as sent"),
            "aa:bb:cc:dd:ee:ff"
        );
        assert_eq!(
            pairing_device_id("  hw-watch-1  ").expect("an unusual helper id is accepted"),
            "hw-watch-1"
        );
        for empty in ["", "   ", "\t\n"] {
            assert!(
                matches!(pairing_device_id(empty), Err(CommandError::UnknownDevice)),
                "{empty:?} was accepted"
            );
        }
    }

    fn delete_library() -> MusicLibrary {
        MusicLibrary {
            tracks: vec![
                MusicTrackInfo {
                    index: Some(1),
                    title: "One".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "one.mp3".to_owned(),
                },
                MusicTrackInfo {
                    index: Some(7),
                    title: "Seven".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "seven.mp3".to_owned(),
                },
                MusicTrackInfo {
                    index: None,
                    title: "No id".to_owned(),
                    artist: "Artist".to_owned(),
                    file: "no_id.mp3".to_owned(),
                },
            ],
            playlists: vec![
                PlaylistInfo {
                    id: Some(2),
                    name: "Morning".to_owned(),
                    tracks: 2,
                },
                PlaylistInfo {
                    id: None,
                    name: "No id".to_owned(),
                    tracks: 0,
                },
            ],
            ..library()
        }
    }

    #[test]
    fn a_delete_selection_uses_the_watch_ids_from_the_snapshot() {
        let request =
            music_delete_request(&delete_library(), &[7, 1, 7], &[2]).expect("valid selection");
        assert_eq!(request.track_ids, vec![7, 1]);
        assert_eq!(request.playlist_ids, vec![2]);
        assert_eq!(request.item_count(), 3);
    }

    #[test]
    fn a_delete_selection_must_match_the_saved_snapshot() {
        let error =
            music_delete_request(&delete_library(), &[99], &[]).expect_err("an unknown track");
        assert!(error.to_string().contains("no longer in the saved list"));
        let error =
            music_delete_request(&delete_library(), &[], &[99]).expect_err("an unknown playlist");
        assert!(error.to_string().contains("no longer in the saved list"));
        // The two rows without an id cannot be addressed and are not selectable in the screen.
        assert_eq!(delete_library().tracks[2].index, None);
        assert_eq!(delete_library().playlists[1].id, None);
    }

    #[test]
    fn all_songs_is_not_a_playlist_and_an_empty_selection_is_refused() {
        assert!(
            music_delete_request(&delete_library(), &[], &[0])
                .expect_err("all songs")
                .to_string()
                .contains("not a playlist")
        );
        assert!(
            music_delete_request(&delete_library(), &[], &[])
                .expect_err("empty")
                .to_string()
                .contains("Nothing was selected")
        );
    }

    #[test]
    fn an_unread_or_partial_snapshot_cannot_be_deleted_against() {
        let mut unread = delete_library();
        unread.synced = false;
        assert_eq!(
            music_delete_request(&unread, &[1], &[])
                .expect_err("unread")
                .to_string(),
            format!("The music delete failed: {MUSIC_NOT_READ}")
        );
        let mut partial = delete_library();
        partial.incomplete = true;
        assert!(
            music_delete_request(&partial, &[1], &[])
                .expect_err("partial")
                .to_string()
                .contains("only part of the watch's library")
        );
    }

    #[test]
    fn an_unsupported_extension_is_refused_with_the_supported_list() {
        assert_eq!(
            music_upload_problem("track.ogg", 1_000, &library()).as_deref(),
            Some("This watch does not accept ogg files (supported: mp3, wav, aac)")
        );
        assert_eq!(
            music_upload_problem("track", 1_000, &library()).as_deref(),
            Some(
                "This watch does not accept files without an extension (supported: mp3, wav, aac)"
            )
        );
    }

    #[test]
    fn a_supported_extension_is_case_insensitive() {
        assert_eq!(music_upload_problem("track.MP3", 1_000, &library()), None);
    }

    #[test]
    fn four_digit_megabytes_leave_room_for_a_short_track() {
        // The real watch reports its free space in MB; a 4-digit value is not 4 KB.
        let mut library = library();
        library.available_space_mb = Some(4_198);
        assert_eq!(
            music_upload_problem("track.mp3", 860 * 1024, &library),
            None
        );
        assert_eq!(
            music_upload_problem("track.mp3", 4_198 * 1024 * 1024, &library),
            None
        );
    }

    #[test]
    fn zero_megabytes_refuses_any_file() {
        // A full watch reports 0 MB and no file fits.
        let mut library = library();
        library.available_space_mb = Some(0);
        assert_eq!(
            music_upload_problem("track.mp3", 860 * 1024, &library).as_deref(),
            Some("This file is 860 KB, larger than the watch's 0 MB of free space.")
        );
    }

    #[test]
    fn a_file_larger_than_the_reported_megabytes_is_refused() {
        let mut library = library();
        library.available_space_mb = Some(1);
        assert_eq!(music_upload_problem("track.mp3", 1_025, &library), None);
        assert_eq!(
            music_upload_problem("track.mp3", 1024 * 1024 + 1, &library).as_deref(),
            Some("This file is 1025 KB, larger than the watch's 1 MB of free space.")
        );
    }

    #[test]
    fn a_full_track_list_is_refused() {
        let mut library = library();
        library.max_tracks = Some(1);
        library.tracks.push(crate::dto::MusicTrackInfo {
            index: Some(0),
            title: "Track".to_owned(),
            artist: "Artist".to_owned(),
            file: "track.mp3".to_owned(),
        });
        assert_eq!(
            music_upload_problem("track.mp3", 1_000, &library).as_deref(),
            Some("This watch already stores its maximum of 1 tracks.")
        );
    }

    #[test]
    fn an_unread_music_area_asks_for_a_sync_first() {
        let mut library = library();
        library.synced = false;
        assert_eq!(
            music_upload_problem("track.mp3", 1_000, &library).as_deref(),
            Some(MUSIC_NOT_READ)
        );
    }

    #[test]
    fn an_unreachable_delete_open_names_huawei_health_and_says_nothing_was_deleted() {
        let error = music_delete_open_error(ConnectError::Transport(
            huabridge_transport::TransportError::Timeout,
        ));
        let message = error.to_string();
        assert!(message.starts_with("The music delete failed:"));
        assert!(message.contains("Huawei Health"), "{message}");
        assert!(message.contains("Nothing was deleted"), "{message}");
        assert!(message.contains("no automatic retry"), "{message}");
        assert!(
            !message.contains("transport timed out"),
            "the raw helper timeout is replaced: {message}"
        );
    }

    #[test]
    fn a_rejected_credential_keeps_the_pairing_repair_wording() {
        let error = music_delete_open_error(ConnectError::StoredCredentialRejected {
            stage: huabridge_session::connect::ConnectStage::Authenticating,
        });
        let message = error.to_string();
        assert!(
            message.contains("no longer accepts this computer's stored pairing"),
            "{message}"
        );
        assert!(!message.contains("Nothing was deleted"), "{message}");
    }

    fn seed_pairing(directory: &std::path::Path, account_id: &str) {
        use huabridge_session::credentials::CredentialStore as _;
        use huabridge_store::credential_file::{AuthCredentialRecord, account_fingerprint};
        let record = AuthCredentialRecord {
            version: 1,
            account_fingerprint: account_fingerprint(account_id),
            credential: vec![0x5a; 32],
            authentication_mode: None,
        };
        huabridge_store::credential_file::FileCredentialStore::new(
            directory.join("credentials.json"),
        )
        .write(
            huabridge_session::credentials::CredentialSlot::PersistentAuthCredential,
            Some("AA:BB:CC:DD:EE:FF"),
            &record.encode().expect("encode credential"),
        )
        .expect("write credential");
    }

    #[test]
    fn changing_the_account_needs_confirmation_when_a_saved_pairing_is_affected() {
        let directory = tempfile::tempdir().expect("temp dir");
        seed_pairing(directory.path(), "1111111111111");
        let state = AppState::for_test(directory.path());
        let file = directory.path().join("account.json");
        let account = Account::new("2222222222222").expect("valid id");

        assert!(matches!(
            apply_account_change(&state, &account, &file, false),
            Err(CommandError::AccountConfirmationRequired)
        ));
        assert!(
            huabridge_session::account::read_account_file_at(&file)
                .expect("read")
                .is_none(),
            "a refused change writes nothing"
        );

        let status = apply_account_change(&state, &account, &file, true).expect("confirmed change");
        assert!(status.configured);
        assert_eq!(status.source, "app");
        assert_eq!(status.masked.as_deref(), Some("•••••••••2222"));
        assert_eq!(status.pairings_affected, 1);
        assert_eq!(
            huabridge_session::account::read_account_file_at(&file)
                .expect("read")
                .expect("value")
                .id(),
            "2222222222222"
        );
    }

    #[test]
    fn the_account_sources_map_to_the_ui_names() {
        assert_eq!(desktop_source_label(AccountSourceKind::ConfigFile), "app");
        assert_eq!(
            desktop_source_label(AccountSourceKind::Environment),
            "environment"
        );
        assert_eq!(desktop_source_label(AccountSourceKind::DotEnv), "dotenv");
    }

    #[test]
    fn clearing_the_app_value_falls_back_to_the_environment() {
        let directory = tempfile::tempdir().expect("temp dir");
        let state = AppState::for_test(directory.path());
        let file = directory.path().join("account.json");
        huabridge_session::account::save_account_to(
            &file,
            &Account::new("1111111111111").expect("valid"),
        )
        .expect("save");

        let app = account_status_from(
            &state,
            huabridge_session::account::resolve_desktop_from(&[], directory.path(), Some(&file)),
        )
        .expect("app status");
        assert_eq!(app.source, "app");

        huabridge_session::account::clear_account_file_at(&file).expect("clear");
        let none = account_status_from(
            &state,
            huabridge_session::account::resolve_desktop_from(&[], directory.path(), Some(&file)),
        )
        .expect("none status");
        assert!(!none.configured);
        assert_eq!(none.source, "none");
        assert!(none.masked.is_none());

        let environment = vec![(
            huabridge_session::account::ACCOUNT_ENV.to_owned(),
            "3333333333333".to_owned(),
        )];
        let env = account_status_from(
            &state,
            huabridge_session::account::resolve_desktop_from(
                &environment,
                directory.path(),
                Some(&file),
            ),
        )
        .expect("environment status");
        assert!(env.configured);
        assert_eq!(env.source, "environment");
        assert_eq!(env.masked.as_deref(), Some("•••••••••3333"));
    }

    #[test]
    fn sync_timing_alone_does_not_enable_wire_or_provider_trace() {
        assert_eq!(trace_filter(false, false), None);
        let sync = trace_filter(false, true).expect("sync timing filter");
        assert_eq!(sync, "huabridge_sync_timing=debug");
        assert!(!sync.contains("huabridge_proto::trace"));
        assert!(!sync.contains("huabridge_session::channel"));
        assert!(!sync.contains("huabridge_transport::swift_helper"));
        assert!(!sync.contains("huabridge_desktop_lib::providers"));
    }

    fn watchface_read(active: &str) -> huabridge_proto::codec::watchface::WatchfacesRead {
        use huabridge_proto::codec::watchface::WatchfaceFace;
        let face = |name: &str, kind: u64| WatchfaceFace {
            file_name: Some(name.to_owned()),
            version: Some("1.0".to_owned()),
            r#type: Some(kind),
            ..WatchfaceFace::default()
        };
        huabridge_proto::codec::watchface::WatchfacesRead {
            faces: vec![
                face("face_a", if active == "face_a" { 0x01 } else { 0x00 }),
                face("face_b", if active == "face_b" { 0x01 } else { 0x00 }),
            ],
            names: Some(std::collections::BTreeMap::from([
                ("face_a".to_owned(), "Face A".to_owned()),
                ("face_b".to_owned(), "Face B".to_owned()),
            ])),
            ..huabridge_proto::codec::watchface::WatchfacesRead::default()
        }
    }

    #[test]
    fn a_not_applied_watchface_still_writes_the_reread_list_to_the_cache() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = crate::cache::AreaCache::new(directory.path(), "AA:BB:CC:DD:EE:FF");
        write_watchface_cache(&cache, &watchface_read("face_a")).expect("seed cache");

        let refreshed = watchface_read("face_b");
        let error = finish_watchface_manage(
            &cache,
            Err(
                huabridge_session::watchface_manage::WatchfaceManageError::NotApplied {
                    operation: "activate",
                    code: Some(0),
                    result: "7f = 0x00000000".to_owned(),
                    read: Box::new(refreshed.clone()),
                },
            ),
        )
        .expect_err("a list that did not change is an error");
        assert!(error.to_string().contains("did not apply"), "{error}");

        let cached: huabridge_proto::codec::watchface::WatchfacesRead = serde_json::from_value(
            cache
                .read("watchfaces")
                .expect("cache read")
                .expect("cache document"),
        )
        .expect("watchfaces document");
        let active = cached
            .faces
            .iter()
            .find(|face| face.r#type.unwrap_or(0) & 0x01 != 0)
            .and_then(|face| face.file_name.clone());
        assert_eq!(
            active.as_deref(),
            Some("face_b"),
            "the dialog's error path still caches the watch's real active face"
        );
    }

    #[test]
    fn a_successful_watchface_operation_also_writes_the_cache() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = crate::cache::AreaCache::new(directory.path(), "AA:BB:CC:DD:EE:FF");
        let read = watchface_read("face_b");
        let outcome = huabridge_session::watchface_manage::WatchfaceManageOutcome {
            operation: huabridge_proto::codec::watchface::WatchfaceOperation::Activate,
            file_name: "face_b".to_owned(),
            version: "1.0".to_owned(),
            acknowledged: true,
            result_code: Some(0),
            active_after: Some("face_b".to_owned()),
            faces: read.faces.clone(),
            names: read.names.clone().unwrap_or_default(),
            elapsed: std::time::Duration::ZERO,
        };
        let finished = finish_watchface_manage(&cache, Ok(outcome)).expect("applied");
        assert_eq!(finished.result_code, Some(0));
        assert!(cache.read("watchfaces").expect("cache read").is_some());
    }

    #[test]
    fn live_alarm_editing_stays_disabled_until_the_hardware_verification_flag() {
        assert!(
            !live_alarm_edit_allowed(false),
            "live alarm editing must stay off until the Fit 4 run is complete"
        );
        assert!(
            live_alarm_edit_allowed(true),
            "the simulator stays editable"
        );
        assert!(
            huabridge_session::areas::alarms::LIVE_ALARM_EDIT_PENDING_NOTE
                .contains("verified on real hardware")
        );
    }

    #[test]
    fn the_wire_trace_keeps_every_directive_when_sync_timing_is_added() {
        let trace = trace_filter(true, false).expect("trace filter");
        for directive in [
            "huabridge_proto::trace=debug",
            "huabridge_session::channel=debug",
            "huabridge_session::connect=debug",
            "huabridge_session::music_upload=debug",
            "huabridge_session::music_manage=debug",
            "huabridge_transport::swift_helper=debug",
            "huabridge_desktop_lib::providers=debug",
        ] {
            assert!(trace.contains(directive), "missing {directive}: {trace}");
        }
        assert!(!trace.contains("huabridge_sync_timing"));

        let both = trace_filter(true, true).expect("trace and sync timing");
        assert!(both.starts_with("huabridge_sync_timing=debug,"));
        for directive in [
            "huabridge_proto::trace=debug",
            "huabridge_session::channel=debug",
            "huabridge_session::connect=debug",
            "huabridge_session::music_upload=debug",
            "huabridge_session::music_manage=debug",
            "huabridge_transport::swift_helper=debug",
            "huabridge_desktop_lib::providers=debug",
        ] {
            assert!(both.contains(directive), "missing {directive}: {both}");
        }
    }
}
