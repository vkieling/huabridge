use super::support::*;
use crate::queries::watchfaces;
use crate::queries::*;

use std::time::{Duration, SystemTime};

use huabridge_store::records::SyncOutcome;
use serde_json::json;

#[test]
fn a_successful_area_run_is_reported_per_area() {
    let (_directory, database) = database_with_daytime_states();
    let run = database
        .start_sync(DEVICE, Area::Files, 1_700_000_000)
        .expect("start");
    database
        .finish_sync(run, SyncOutcome::Ok, Some(3), None, 1_700_000_100)
        .expect("finish");

    let status = area_sync_status(&database, DEVICE).expect("status");
    let files = status
        .iter()
        .find(|row| row.area == "files")
        .expect("files row");
    assert_eq!(files.outcome.as_deref(), Some("ok"));
    assert_eq!(files.records, Some(3));
    assert!(!files.not_read);
    assert_eq!(
        files.last_ok_at, files.finished_at,
        "a successful run is the last read too"
    );
    let workouts = status
        .iter()
        .find(|row| row.area == "workouts")
        .expect("workouts row");
    assert_eq!(workouts.outcome, None, "the area never finished a run");
    assert_eq!(workouts.last_ok_at, None);
}

#[test]
fn source_status_rows_are_three_and_a_missing_row_is_not_synced() {
    let (_directory, database) = database_with_daytime_states();
    let rows = source_statuses(&database, DEVICE).expect("statuses");
    assert_eq!(
        rows.iter()
            .map(|row| row.source.as_str())
            .collect::<Vec<_>>(),
        vec!["sleep-basic", "files-sleep", "stress"]
    );
    assert!(rows.iter().all(|row| row.state == SourceState::NotSynced
        && row.attempted_at.is_none()
        && row.last_success_at.is_none()));

    database
        .record_source_status(
            DEVICE,
            SOURCE_FILES_SLEEP,
            &huabridge_store::records::SourceStatusUpdate {
                state: StoreSourceState::Unrecognized,
                detail: Some("only version 3 is parsed".to_owned()),
                origin: None,
                window_since: Some(1_700_000_000),
                window_until: Some(1_700_100_000),
                attempted_at: 1_700_200_000,
            },
        )
        .expect("status");
    let rows = source_statuses(&database, DEVICE).expect("statuses");
    let sleep = rows
        .iter()
        .find(|row| row.source == "files-sleep")
        .expect("sleep row");
    assert_eq!(sleep.state, SourceState::Unrecognized);
    assert_eq!(sleep.detail.as_deref(), Some("only version 3 is parsed"));
    assert!(sleep.attempted_at.is_some());
    assert!(sleep.last_success_at.is_none());
    assert_eq!(
        rows.iter()
            .find(|row| row.source == "stress")
            .map(|row| row.state),
        Some(SourceState::NotSynced)
    );

    database
        .record_source_status(
            DEVICE,
            SOURCE_FILES_SLEEP,
            &huabridge_store::records::SourceStatusUpdate {
                state: StoreSourceState::Stale,
                detail: Some("only older records".to_owned()),
                origin: Some("TruSleep dictionary".to_owned()),
                window_since: Some(1_700_000_000),
                window_until: Some(1_700_100_000),
                attempted_at: 1_700_200_100,
            },
        )
        .expect("stale status");
    let rows = source_statuses(&database, DEVICE).expect("statuses");
    assert_eq!(
        rows.iter()
            .find(|row| row.source == "files-sleep")
            .map(|row| row.state),
        Some(SourceState::Stale)
    );
}

#[test]
fn a_later_failed_run_keeps_the_last_successful_read_of_an_area() {
    let (_directory, database) = database_with_daytime_states();
    let ok = database
        .start_sync(DEVICE, Area::Files, 1_700_000_000)
        .expect("start");
    database
        .finish_sync(ok, SyncOutcome::Ok, Some(3), None, 1_700_000_100)
        .expect("finish ok");
    let failed = database
        .start_sync(DEVICE, Area::Files, 1_700_001_000)
        .expect("start again");
    database
        .finish_sync(
            failed,
            SyncOutcome::Error,
            Some(0),
            Some("transport timed out"),
            1_700_001_100,
        )
        .expect("finish error");

    let status = area_sync_status(&database, DEVICE).expect("status");
    let files = status
        .iter()
        .find(|row| row.area == "files")
        .expect("files row");
    // The newest attempt is the failure, and the earlier read is still on record.
    assert_eq!(files.outcome.as_deref(), Some("error"));
    assert_eq!(files.message.as_deref(), Some("transport timed out"));
    assert_eq!(
        files.last_ok_at.as_deref(),
        Some(time::local_iso(1_700_000_100).as_str()),
        "the earlier successful read is not hidden by the failed run"
    );

    // A stopped run records the area as skipped without attempting it, which is not the
    // capability gate: `not_read` lets the screens say "not read" instead of "unsupported".
    let stopped = database
        .start_sync(DEVICE, Area::Files, 1_700_002_000)
        .expect("start stopped");
    database
        .finish_sync(
            stopped,
            SyncOutcome::Skipped,
            Some(0),
            Some(huabridge_session::fetch::UNREACHABLE_AREA_SKIP),
            1_700_002_100,
        )
        .expect("finish skipped");
    let status = area_sync_status(&database, DEVICE).expect("status");
    let files = status
        .iter()
        .find(|row| row.area == "files")
        .expect("files row");
    assert_eq!(files.outcome.as_deref(), Some("skipped"));
    assert!(files.not_read);
    assert_eq!(
        files.message.as_deref(),
        Some(huabridge_session::fetch::UNREACHABLE_AREA_SKIP)
    );
}

#[test]
fn a_music_snapshot_keeps_its_playlist_tracks_and_real_read_time() {
    let directory = tempfile::tempdir().expect("temp dir");
    let cache = AreaCache::new(directory.path(), DEVICE);
    let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    write_music_snapshot(&cache, &music_snapshot(), modified);

    let library = music_library(&cache).expect("library");
    assert!(library.synced);
    assert_eq!(library.tracks.len(), 1);
    assert_eq!(library.tracks[0].title, "Glass Harbour");
    assert_eq!(library.tracks[0].file, "glass_harbour.mp3");
    assert_eq!(library.playlists.len(), 1);
    assert_eq!(library.playlists[0].id, Some(1));
    assert_eq!(library.playlists[0].name, "Morning");
    assert_eq!(library.playlists[0].tracks, 2);
    assert_eq!(library.formats, vec!["mp3", "wav"]);
    assert_eq!(library.max_tracks, Some(100));
    assert_eq!(library.available_space_mb, Some(4_198));
    assert_eq!(library.frame_count, 1);
    assert!(!library.incomplete);
    // The snapshot's own write time, not the time this query ran.
    assert_eq!(library.read_at, time::local_iso_millis(1_700_000_000_000));
    assert!(library.read_at.contains(".000"), "{}", library.read_at);
    assert_ne!(library.read_at, time::now_iso());
}

#[test]
fn a_missing_music_document_is_not_an_empty_watch() {
    let directory = tempfile::tempdir().expect("temp dir");
    let cache = AreaCache::new(directory.path(), DEVICE);
    let library = music_library(&cache).expect("library");
    assert!(!library.synced);
    assert!(library.tracks.is_empty());
    assert!(library.playlists.is_empty());
    assert_eq!(library.read_at, "", "no snapshot, no read time");
    assert!(!library.incomplete);
}

#[test]
fn a_capped_music_read_is_reported_as_incomplete() {
    let directory = tempfile::tempdir().expect("temp dir");
    let cache = AreaCache::new(directory.path(), DEVICE);
    let mut read = music_snapshot();
    read.pages_truncated = true;
    write_music_snapshot(&cache, &read, SystemTime::UNIX_EPOCH);

    let library = music_library(&cache).expect("library");
    assert!(library.synced);
    assert!(library.incomplete, "a prefix must not look authoritative");
}

#[test]
fn watchface_flags_come_from_tag_05_not_expanded_type() {
    let directory = tempfile::tempdir().expect("temp dir");
    let cache = AreaCache::new(directory.path(), DEVICE);
    let document = json!({
        "faces": [
            {
                "fileName": "face_a",
                "version": "2.4.11",
                "type": 1u64 | 2 | 8 | 32,
                "expandedType": 0u64
            },
            {
                "fileName": "face_b",
                "version": "2.3.6",
                "type": 2u64,
                "expandedType": 5u64
            },
            {
                "fileName": "face_c",
                "version": "2.3.7",
                "type": 4u64,
                "expandedType": 0u64
            }
        ],
        "names": {
            "face_a": "Active face",
            "face_b": "Factory face",
            "face_c": "Other face"
        }
    });
    cache.write("watchfaces", &document).expect("watchfaces");

    let faces = watchfaces(&cache).expect("mapped faces");
    assert_eq!(faces.len(), 3);

    let active = &faces[0];
    assert_eq!(active.name, "Active face");
    assert_eq!(active.version, "2.4.11");
    assert!(active.active && active.current);
    assert!(active.factory && active.editable && active.photo);
    assert!(!active.video && !active.trial && !active.kaleidoscope);
    assert_eq!(active.kind, WatchfaceKind::Photo);

    let factory = &faces[1];
    assert_eq!(factory.file_name, "face_b");
    assert!(factory.factory);
    assert!(!factory.active && !factory.editable && !factory.photo);
    assert_eq!(factory.kind, WatchfaceKind::Factory);
    assert_eq!(
        factory.version, "2.3.6",
        "tag 07 = 5 is expandedType, not the trial family bit"
    );

    let other = &faces[2];
    assert_eq!(other.kind, WatchfaceKind::Other);
    assert!(!other.factory && !other.editable && !other.photo);
}
