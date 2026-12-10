use super::*;
use crate::dto::{AreaProgress, DeviceSupport, SyncTrigger};
use huabridge_sim::SimModel;

fn run(ok: bool, states: &[AreaState]) -> SyncRun {
    SyncRun {
        id: "sync-test".to_owned(),
        started_at: "2026-11-23T09:58:00+01:00".to_owned(),
        finished_at: "2026-11-23T10:00:00+01:00".to_owned(),
        ok,
        trigger: SyncTrigger::Manual,
        device_name: "Watch Fit 4".to_owned(),
        areas: states
            .iter()
            .enumerate()
            .map(|(index, state)| AreaProgress {
                area: format!("area-{index}"),
                label: format!("Area {index}"),
                state: *state,
                records: None,
                message: None,
            })
            .collect(),
        records: 0,
        duration_ms: 120_000,
        note: None,
        unreachable: false,
    }
}

fn snapshot(phase: ConnectionPhase, since: &str) -> ConnectionSnapshot {
    ConnectionSnapshot {
        phase,
        device_id: Some(huabridge_sim::transport::SIM_ADDRESS.to_owned()),
        device_name: demo_device_name(SimModel::WatchFit4).to_owned(),
        since: since.to_owned(),
        detail: "test".to_owned(),
        battery_percent: None,
        charging: false,
        pairing: PairingStatus::Unpaired,
        last_sync: None,
        model: None,
    }
}

#[test]
fn only_the_exact_value_one_starts_demo_mode() {
    // The app is live by default: an unset variable and every other spelling mean the watch.
    assert!(!demo_from_env(None));
    assert!(!demo_from_env(Some("0")));
    assert!(!demo_from_env(Some("true")));
    assert!(!demo_from_env(Some("")));
    assert!(!demo_from_env(Some("yes")));
    assert!(!demo_from_env(Some(" 1")));

    assert!(demo_from_env(Some("1")));
}

#[test]
fn a_pending_token_is_not_a_verified_pairing() {
    assert_eq!(pairing_from_slots(&[]), PairingStatus::Unpaired);
    assert_eq!(
        pairing_from_slots(&["client-identity".to_owned()]),
        PairingStatus::Unpaired
    );
    assert_eq!(
        pairing_from_slots(&["pending-auth-credential".to_owned()]),
        PairingStatus::Pending
    );
    assert_eq!(
        pairing_from_slots(&[
            "pending-auth-credential".to_owned(),
            "persistent-auth-credential".to_owned(),
        ]),
        PairingStatus::Paired
    );
}

#[test]
fn the_last_sync_keeps_its_own_finish_time_and_outcome() {
    let ok = last_sync_status(&run(true, &[AreaState::Done]));
    assert_eq!(ok.finished_at, "2026-11-23T10:00:00+01:00");
    assert_eq!(ok.outcome, LastSyncOutcome::Ok);
    assert_eq!(ok.failed_areas, 0);

    let partial = last_sync_status(&run(
        false,
        &[AreaState::Done, AreaState::Failed, AreaState::Skipped],
    ));
    assert_eq!(partial.outcome, LastSyncOutcome::Partial);
    assert_eq!(partial.failed_areas, 1);
    assert_eq!(partial.read_areas, 1);
    assert_eq!(partial.total_areas, 3);

    let failed = last_sync_status(&run(false, &[AreaState::Failed, AreaState::Failed]));
    assert_eq!(failed.outcome, LastSyncOutcome::Failed);
    assert_eq!(failed.failed_areas, 2);

    // The 10:03/10:05 shape: one area failed on a dead link, the rest were never started.
    let mut unreachable = run(
        false,
        &[
            AreaState::Failed,
            AreaState::Skipped,
            AreaState::Skipped,
            AreaState::Skipped,
        ],
    );
    unreachable.unreachable = true;
    let unreachable = last_sync_status(&unreachable);
    assert_eq!(unreachable.outcome, LastSyncOutcome::Failed);
    assert_eq!(unreachable.read_areas, 0);
    assert_eq!(unreachable.total_areas, 4);
    assert!(unreachable.unreachable);

    let mut cancelled = run(false, &[AreaState::Done, AreaState::Failed]);
    cancelled.note = Some(CANCELLED_SYNC_NOTE.to_owned());
    let cancelled = last_sync_status(&cancelled);
    assert_eq!(cancelled.outcome, LastSyncOutcome::Cancelled);

    let mut store_failed = run(false, &[AreaState::Done, AreaState::Done]);
    store_failed.note = Some("The store rejected the read: disk full".to_owned());
    let store_failed = last_sync_status(&store_failed);
    assert_eq!(store_failed.outcome, LastSyncOutcome::StoreFailed);
    assert_eq!(store_failed.failed_areas, 0);
}

#[test]
fn the_idle_sentence_matches_the_pairing_evidence() {
    assert!(idle_detail(PairingStatus::Paired).contains("saved pairing stays available"));
    assert!(idle_detail(PairingStatus::Pending).contains("incomplete"));
    assert!(idle_detail(PairingStatus::Attention).contains("needs attention"));
    assert!(idle_detail(PairingStatus::Unpaired).contains("no saved pairing"));
    assert!(
        !idle_detail(PairingStatus::Unpaired).contains("stays available"),
        "an unpaired watch must not claim a saved pairing"
    );
}

#[test]
fn the_device_list_does_not_call_a_rejected_pairing_paired() {
    let state = AppState::demo().expect("demo state");
    state.set_pairing(PairingStatus::Attention);

    assert_eq!(
        state.pairing_for_listing(huabridge_sim::transport::SIM_ADDRESS),
        PairingStatus::Attention
    );
    assert_ne!(
        state.pairing_for_listing(huabridge_sim::transport::SIM_ADDRESS),
        PairingStatus::Paired,
        "the list's boolean must stay conservative for an explicit rejection"
    );
    assert_eq!(
        state.pairing_for_listing("FF:FF:FF:00:00:01"),
        PairingStatus::Paired,
        "another demo watch is unaffected"
    );
}

/// Writes a verified credential for `address`, as a completed pair would.
fn pair_in_file(directory: &std::path::Path, address: &str) {
    FileCredentialStore::new(directory.join("credentials.json"))
        .write(
            CredentialSlot::PersistentAuthCredential,
            Some(address),
            b"verified",
        )
        .expect("verified credential");
}

/// Writes a real version-1 record for one account fingerprint.
fn pair_in_file_for_account(directory: &std::path::Path, address: &str, account_id: &str) {
    let record = AuthCredentialRecord {
        version: 1,
        account_fingerprint: account_fingerprint(account_id),
        credential: vec![0x5a; 32],
        authentication_mode: None,
    };
    FileCredentialStore::new(directory.join("credentials.json"))
        .write(
            CredentialSlot::PersistentAuthCredential,
            Some(address),
            &record.encode().expect("encode credential"),
        )
        .expect("verified credential");
}

#[test]
fn saved_pairings_for_another_account_are_counted_once_per_watch() {
    let directory = tempfile::tempdir().expect("temp dir");
    let address = "AA:BB:CC:DD:EE:FF";
    pair_in_file_for_account(directory.path(), address, "1111111111111");
    let store = FileCredentialStore::new(directory.path().join("credentials.json"));

    assert_eq!(
        mismatched_addresses(&store, &account_fingerprint("1111111111111"))
            .expect("matching fingerprint")
            .len(),
        0
    );
    let affected = mismatched_addresses(&store, &account_fingerprint("2222222222222"))
        .expect("other fingerprint");
    assert_eq!(affected.len(), 1);
    assert!(affected.contains(address));

    let state = AppState::for_test(directory.path());
    assert_eq!(
        state
            .pairings_affected_by("2222222222222")
            .expect("pairings affected"),
        1
    );
    assert_eq!(
        state
            .pairings_affected_by("1111111111111")
            .expect("pairings affected"),
        0
    );
}

#[test]
fn the_account_change_is_refused_while_an_operation_owns_the_watch() {
    let directory = tempfile::tempdir().expect("temp dir");
    let state = Arc::new(AppState::for_test(directory.path()));
    state.ensure_watch_idle().expect("idle");
    let _receiver = state.begin_sync().expect("sync claim");
    assert!(matches!(
        state.ensure_watch_idle(),
        Err(CommandError::SyncAlreadyRunning)
    ));
    state.finish_sync();
    state.ensure_watch_idle().expect("idle again");
}

#[test]
fn a_rejected_pairing_survives_a_relaunch_and_a_pair_clears_it() {
    let directory = tempfile::tempdir().expect("temp dir");
    let address = "AA:BB:CC:DD:EE:FF";
    pair_in_file(directory.path(), address);

    {
        let state = AppState::for_test(directory.path());
        assert_eq!(state.pairing_for(address), PairingStatus::Paired);
        assert_eq!(
            state.mark_credential_rejected(address),
            PairingStatus::Attention
        );
        assert_eq!(
            state.pairing_for_listing(address),
            PairingStatus::Attention,
            "the device list reports the rejection"
        );

        state.select_device(address, "Watch Fit 4");
        assert_eq!(
            state.connection().pairing,
            PairingStatus::Attention,
            "selecting the watch loads the persisted rejection"
        );
    }

    let reopened = AppState::for_test(directory.path());
    assert_eq!(
        reopened.pairing_for(address),
        PairingStatus::Attention,
        "a fresh app state still knows the watch rejected the credential"
    );

    reopened.mark_paired_idle(address, "Watch Fit 4");
    assert_eq!(reopened.pairing_for(address), PairingStatus::Paired);

    let after_pair = AppState::for_test(directory.path());
    assert_eq!(
        after_pair.pairing_for(address),
        PairingStatus::Paired,
        "a successful pair removes the marker for good"
    );
}

#[test]
fn a_successful_read_clears_only_its_own_rejection() {
    let directory = tempfile::tempdir().expect("temp dir");
    let rejected = "AA:BB:CC:DD:EE:FF";
    let other = "11:22:33:44:55:66";
    pair_in_file(directory.path(), rejected);
    pair_in_file(directory.path(), other);

    let state = AppState::for_test(directory.path());
    state.mark_credential_rejected(rejected);

    assert_eq!(
        state.pairing_for(other),
        PairingStatus::Paired,
        "another watch keeps its own saved pairing"
    );
    assert_eq!(
        state.pairing_for_listing(other),
        PairingStatus::Paired,
        "rejections are per address, not per app"
    );

    assert_eq!(
        state.mark_credential_accepted(rejected),
        PairingStatus::Paired
    );
    assert_eq!(
        AppState::for_test(directory.path()).pairing_for(rejected),
        PairingStatus::Paired,
        "a successful read clears the marker for a relaunch too"
    );
}

#[test]
fn a_new_phase_does_not_erase_the_pairing_or_the_last_sync() {
    let state = AppState::demo().expect("demo state");
    state.set_pairing(PairingStatus::Attention);
    state.set_last_sync_from_run(&run(true, &[AreaState::Done]));

    state.set_connection(snapshot(
        ConnectionPhase::Connecting,
        "2026-11-23T10:05:00+01:00",
    ));

    let connection = state.connection();
    assert_eq!(connection.pairing, PairingStatus::Attention);
    assert_eq!(
        connection
            .last_sync
            .as_ref()
            .map(|last| last.finished_at.as_str()),
        Some("2026-11-23T10:00:00+01:00")
    );
}

#[test]
fn a_new_watch_resets_the_link_and_its_previous_sync_evidence() {
    let state = AppState::demo().expect("demo state");
    state.set_last_sync_from_run(&run(true, &[AreaState::Done]));
    state.set_battery(Some(88), false);
    state.set_connection(snapshot(
        ConnectionPhase::Connected,
        "2026-11-23T10:02:00+01:00",
    ));
    assert_eq!(state.connection().phase, ConnectionPhase::Connected);

    state.select_device("FF:FF:FF:00:00:01", "Another watch");

    let connection = state.connection();
    assert_eq!(connection.phase, ConnectionPhase::Disconnected);
    assert_eq!(
        connection.device_id.as_deref(),
        Some("FF:FF:FF:00:00:01"),
        "the snapshot follows the new watch"
    );
    assert_eq!(connection.device_name, "Another watch");
    assert_eq!(
        connection.last_sync, None,
        "another watch's history is not borrowed"
    );
    assert_eq!(connection.battery_percent, None);
    assert_eq!(connection.pairing, PairingStatus::Paired, "demo pairing");
}

#[test]
fn selecting_a_watch_loads_the_last_sync_from_its_own_log() {
    let state = AppState::demo().expect("demo state");
    let history = run(true, &[AreaState::Done]);
    state
        .cache("FF:FF:FF:00:00:01")
        .expect("cache")
        .append_sync_run(&history)
        .expect("sync log");

    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

    let last = state.connection().last_sync.expect("the stored run");
    assert_eq!(last.finished_at, history.finished_at);
    assert_eq!(last.outcome, LastSyncOutcome::Ok);
}

#[test]
fn a_sync_and_an_upload_exclude_each_other() {
    let state = Arc::new(AppState::demo().expect("demo state"));

    let _sync = state.begin_sync().expect("a sync claims the slot");
    assert!(matches!(
        state.begin_upload(),
        Err(CommandError::SyncAlreadyRunning)
    ));
    assert!(matches!(
        state.begin_sync(),
        Err(CommandError::SyncAlreadyRunning)
    ));
    state.finish_sync();

    let upload = state
        .begin_upload()
        .expect("an upload claims the free slot");
    assert!(matches!(
        state.begin_sync(),
        Err(CommandError::UploadAlreadyRunning)
    ));
    assert!(matches!(
        state.begin_upload(),
        Err(CommandError::UploadAlreadyRunning)
    ));
    drop(upload);

    let _sync = state
        .begin_sync()
        .expect("the finished upload released the slot");
    state.finish_sync();

    let manage = state.begin_manage().expect("a delete claims the free slot");
    assert!(matches!(
        state.begin_sync(),
        Err(CommandError::MusicDeleteAlreadyRunning)
    ));
    assert!(matches!(
        state.begin_upload(),
        Err(CommandError::MusicDeleteAlreadyRunning)
    ));
    assert!(matches!(
        state.begin_manage(),
        Err(CommandError::MusicDeleteAlreadyRunning)
    ));
    drop(manage);

    let upload = state
        .begin_upload()
        .expect("the delete lease released the slot");
    assert!(matches!(
        state.begin_manage(),
        Err(CommandError::UploadAlreadyRunning)
    ));
    drop(upload);
    let _manage = state.begin_manage().expect("an upload released the slot");
}

#[test]
fn a_cancelled_sync_keeps_ownership_until_it_finishes() {
    let state = AppState::demo().expect("demo state");
    let mut cancel = state.begin_sync().expect("first claim");

    state.cancel_sync().expect("cancel the running sync");

    assert!(cancel.try_recv().is_ok(), "the cancel signal was sent");
    assert!(
        matches!(state.begin_sync(), Err(CommandError::SyncAlreadyRunning)),
        "a replacement run cannot start during teardown"
    );
    state.finish_sync();
    let _next = state
        .begin_sync()
        .expect("the finished run releases the slot");
    state.finish_sync();
}

#[test]
fn file_backed_verified_evidence_uses_the_persistent_slot_key() {
    let directory = tempfile::tempdir().expect("temp dir");
    let address = "AA:BB:CC:DD:EE:FF";
    let store = FileCredentialStore::new(directory.path().join("credentials.json"));

    let slots = |store: &FileCredentialStore| {
        store
            .present_slots(Some(address))
            .expect("credential slots")
    };

    assert_eq!(pairing_from_slots(&slots(&store)), PairingStatus::Unpaired);
    store
        .write(
            CredentialSlot::PendingAuthCredential,
            Some(address),
            b"pending",
        )
        .expect("pending record");
    assert_eq!(pairing_from_slots(&slots(&store)), PairingStatus::Pending);
    store
        .write(
            CredentialSlot::PersistentAuthCredential,
            Some(address),
            b"verified",
        )
        .expect("verified record");
    assert_eq!(pairing_from_slots(&slots(&store)), PairingStatus::Paired);

    let key = huabridge_store::credential_file::entry_key(
        CredentialSlot::PersistentAuthCredential,
        Some(address),
    );
    assert_eq!(key, format!("persistent-auth-credential:{address}"));
    assert!(
        store.load_entries().expect("entries").contains_key(&key),
        "the file store writes the address-scoped persistent slot"
    );
}

#[test]
fn a_successful_pair_ends_idle_with_the_link_closed() {
    let state = AppState::demo().expect("demo state");
    state.set_pairing(PairingStatus::Attention);
    state.set_last_sync_from_run(&run(true, &[AreaState::Done]));

    state.mark_paired_idle(huabridge_sim::transport::SIM_ADDRESS, "Watch Fit 4");

    let connection = state.connection();
    assert_eq!(connection.phase, ConnectionPhase::Disconnected);
    assert_eq!(connection.pairing, PairingStatus::Paired);
    assert_eq!(
        connection.detail,
        "Paired; the credential is stored and the link is closed"
    );
    assert!(
        connection.last_sync.is_some(),
        "pairing does not erase the last sync"
    );
}

#[test]
fn a_placeholder_cannot_replace_a_known_name_for_the_same_watch() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

    state.select_device("FF:FF:FF:00:00:01", "AA:BB:CC:xx:xx:xx");
    assert_eq!(
        state.current_device().1,
        "HUAWEI WATCH FIT 4-EXAMPLE",
        "a legacy masked address never replaces a known name"
    );

    state.select_device("FF:FF:FF:00:00:01", "Huawei watch");
    assert_eq!(state.current_device().1, "HUAWEI WATCH FIT 4-EXAMPLE");

    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4");
    assert_eq!(
        state.current_device().1,
        "HUAWEI WATCH FIT 4-EXAMPLE",
        "a registry label is a cosmetic fallback, not a fresh name"
    );

    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-RENAMED");
    assert_eq!(state.current_device().1, "HUAWEI WATCH FIT 4-RENAMED");
}

#[test]
fn a_placeholder_snapshot_cannot_replace_a_known_name_for_the_same_watch() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

    let mut next = snapshot(ConnectionPhase::Connecting, "2026-11-23T10:05:00+01:00");
    next.device_id = Some("FF:FF:FF:00:00:01".to_owned());
    next.device_name = "FF:FF:FF:xx:xx:xx".to_owned();
    state.set_connection(next);

    let connection = state.connection();
    assert_eq!(connection.device_name, "HUAWEI WATCH FIT 4-EXAMPLE");
    assert_eq!(connection.device_id.as_deref(), Some("FF:FF:FF:00:00:01"));
}

#[test]
fn one_watch_name_does_not_cross_to_another_address() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

    assert_eq!(
        state.display_name_for("FF:FF:FF:00:00:02"),
        "Huawei watch",
        "a different address borrows neither the selected name nor an address"
    );

    state.select_device("FF:FF:FF:00:00:02", "AA:BB:CC:xx:xx:xx");
    assert_eq!(state.current_device().1, "Huawei watch");
    assert_ne!(state.current_device().1, "HUAWEI WATCH FIT 4-EXAMPLE");
}

#[test]
fn the_stored_name_of_the_same_address_is_the_last_known_name() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");
    let mut record = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:02");
    record.name = Some("Saved Fit 4".to_owned());
    state
        .with_database(|database| Ok(database.upsert_device(&record)?))
        .expect("device record");

    assert_eq!(state.display_name_for("FF:FF:FF:00:00:02"), "Saved Fit 4");
    state.select_device("FF:FF:FF:00:00:02", "AA:BB:CC:xx:xx:xx");
    assert_eq!(state.current_device().1, "Saved Fit 4");
}

#[test]
fn a_stored_last_known_name_upgrades_a_registry_label() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4");
    assert_eq!(state.current_device().1, "HUAWEI WATCH FIT 4");

    let mut record = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:01");
    record.name = Some("Saved Fit 4".to_owned());
    state
        .with_database(|database| Ok(database.upsert_device(&record)?))
        .expect("device record");

    // The next run resolves the masked legacy value and the stored name; the real name wins
    // over the cosmetic registry label already on screen.
    state.select_device("FF:FF:FF:00:00:01", "AA:BB:CC:xx:xx:xx");
    assert_eq!(state.current_device().1, "Saved Fit 4");
}

#[test]
fn a_listed_name_resolves_the_first_pair_for_that_exact_address() {
    let state = AppState::demo().expect("demo state");
    state.remember_discovered_name("ff:ff:ff:00:00:01", "HUAWEI WATCH FIT 3-EXAMPLE");

    // The demo watch stays selected; the listed watch has no store record and no selection.
    assert_eq!(
        state.display_name_for("FF:FF:FF:00:00:01"),
        "HUAWEI WATCH FIT 3-EXAMPLE"
    );
    assert_eq!(
        state.profile_name_for("FF:FF:FF:00:00:01"),
        "HUAWEI WATCH FIT 3-EXAMPLE"
    );
    let profile = state.profile_for(
        "FF:FF:FF:00:00:01",
        &state.profile_name_for("FF:FF:FF:00:00:01"),
    );
    assert_eq!(
        profile.id, "huawei-watch-fit-3",
        "the advertised model keeps its own registry profile instead of the Fit 4 default"
    );

    // An address is never remembered as a discovered name.
    state.remember_discovered_name("FF:FF:FF:00:00:02", "AA:BB:CC:xx:xx:xx");
    assert_eq!(state.display_name_for("FF:FF:FF:00:00:02"), "Huawei watch");
    assert_eq!(state.profile_name_for("FF:FF:FF:00:00:02"), "");
}

#[test]
fn a_display_exact_name_resolves_its_own_registry_row() {
    let state = AppState::demo().expect("demo state");

    // A genuine Bluetooth name may be textually identical to a registry label. It stays in the
    // display/identity, and the shared model table now maps it to that row instead of letting
    // the old blanket Fit 4 fallback claim it.
    state.remember_discovered_name("FF:FF:FF:00:00:03", "Huawei Watch Fit 3");
    assert_eq!(
        state.display_name_for("FF:FF:FF:00:00:03"),
        "Huawei Watch Fit 3"
    );
    let exact_name = state.profile_name_for("FF:FF:FF:00:00:03");
    assert_eq!(exact_name, "Huawei Watch Fit 3");
    assert_eq!(
        state.profile_for("FF:FF:FF:00:00:03", &exact_name).id,
        "huawei-watch-fit-3",
        "an exact display label resolves through the same table as the model label"
    );

    // A real advertised name with the registry's own suffix is still interpreted by that lookup.
    state.remember_discovered_name("FF:FF:FF:00:00:04", "HUAWEI WATCH FIT 3-EXAMPLE");
    assert_eq!(
        state.display_name_for("FF:FF:FF:00:00:04"),
        "HUAWEI WATCH FIT 3-EXAMPLE"
    );
    assert_eq!(
        state
            .profile_for(
                "FF:FF:FF:00:00:04",
                &state.profile_name_for("FF:FF:FF:00:00:04"),
            )
            .id,
        "huawei-watch-fit-3"
    );
}

#[test]
fn a_stored_model_resolves_through_the_display_label_table() {
    let state = AppState::demo().expect("demo state");
    let mut record = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:01");
    record.model = Some("Huawei Watch Fit 3".to_owned());
    state
        .with_database(|database| Ok(database.upsert_device(&record)?))
        .expect("device record");

    assert_eq!(
        state.profile_for("FF:FF:FF:00:00:01", "").id,
        "huawei-watch-fit-3",
        "a stored display label resolves to its own row, not the Fit 4"
    );

    // A stored genuine advertised name is still read with the original registry rules.
    let mut named = huabridge_store::records::DeviceRecord::new("FF:FF:FF:00:00:02");
    named.name = Some("HUAWEI WATCH FIT 3-EXAMPLE".to_owned());
    state
        .with_database(|database| Ok(database.upsert_device(&named)?))
        .expect("named record");
    let profile_name = state.profile_name_for("FF:FF:FF:00:00:02");
    assert_eq!(profile_name, "HUAWEI WATCH FIT 3-EXAMPLE");
    assert_eq!(
        state.profile_for("FF:FF:FF:00:00:02", &profile_name).id,
        "huawei-watch-fit-3"
    );
}

/// Stores one model string for a fake address.
fn store_model(state: &AppState, address: &str, model: &str) {
    let mut record = huabridge_store::records::DeviceRecord::new(address);
    record.model = Some(model.to_owned());
    state
        .with_database(|database| Ok(database.upsert_device(&record)?))
        .expect("device record");
}

#[test]
fn every_positive_fit4_identity_resolves_the_verified_profile() {
    let state = AppState::demo().expect("demo state");
    // The stored hardware product model (device document tag `0a`).
    store_model(&state, "FF:FF:FF:00:00:10", "SYA-B19");
    // The profile's display name (what a pair records).
    store_model(&state, "FF:FF:FF:00:00:11", "HUAWEI WATCH FIT 4");
    // The registry id itself.
    store_model(&state, "FF:FF:FF:00:00:12", "watch-fit-4");
    // A real advertised name with a serial suffix.
    state.remember_discovered_name("FF:FF:FF:00:00:13", "HUAWEI WATCH FIT 4-A1B2");

    for address in [
        "FF:FF:FF:00:00:10",
        "FF:FF:FF:00:00:11",
        "FF:FF:FF:00:00:12",
    ] {
        let profile = state.profile_for(address, "");
        assert_eq!(profile.id, "watch-fit-4", "{address}");
        assert!(profile.verified(), "{address}");
    }
    let advertised = state.profile_name_for("FF:FF:FF:00:00:13");
    let profile = state.profile_for("FF:FF:FF:00:00:13", &advertised);
    assert_eq!(profile.id, "watch-fit-4");
    assert!(profile.verified());
}

#[test]
fn a_known_non_fit4_model_keeps_its_own_verified_row() {
    let state = AppState::demo().expect("demo state");
    store_model(&state, "FF:FF:FF:00:00:20", "Honor MagicWatch 2");

    let profile = state.profile_for("FF:FF:FF:00:00:20", "");
    assert_eq!(profile.id, "honor-magic-watch-2");
    assert_eq!(profile.display_name, "Honor MagicWatch 2");
    assert!(profile.verified());
    assert_eq!(
        profile.quirks,
        huabridge_devices::Quirks::HONOR_MAGICWATCH_2
    );

    // The advertised name still wins over a stale stored label.
    state.remember_discovered_name("FF:FF:FF:00:00:20", "HONOR MagicWatch 2-C0FF");
    let advertised = state.profile_name_for("FF:FF:FF:00:00:20");
    assert_eq!(
        state.profile_for("FF:FF:FF:00:00:20", &advertised).id,
        "honor-magic-watch-2"
    );
}

#[test]
fn an_unknown_watch_gets_a_truthful_unverified_profile() {
    let state = AppState::demo().expect("demo state");
    store_model(&state, "FF:FF:FF:00:00:30", "SIM-XYZZY-9");

    let profile = state.profile_for("FF:FF:FF:00:00:30", "SIM Mystery Watch-1234");
    assert_eq!(profile.id, "unverified");
    assert_eq!(profile.display_name, "SIM Mystery Watch-1234");
    assert!(!profile.verified());
    assert_eq!(profile.quirks, huabridge_devices::Quirks::NONE);

    // With no advertised name the stored model is the best honest name.
    let stored_only = state.profile_for("FF:FF:FF:00:00:30", "");
    assert_eq!(stored_only.id, "unverified");
    assert_eq!(stored_only.display_name, "SIM-XYZZY-9");

    // No metadata at all stays neutral instead of becoming a Fit 4.
    let bare = state.profile_for("FF:FF:FF:00:00:31", "");
    assert_eq!(bare.id, "unverified");
    assert_eq!(bare.display_name, "Huawei watch");
    assert!(!bare.verified());
}

#[test]
fn an_unverified_model_refuses_watch_writes_even_when_confirmed() {
    // A live state: demo mode is the simulator's verified Fit 4 by construction.
    let directory = tempfile::tempdir().expect("temp dir");
    let state = AppState::for_test(directory.path());
    store_model(&state, "FF:FF:FF:00:00:40", "SIM-XYZZY-9");
    state.select_device("FF:FF:FF:00:00:40", "SIM Mystery Watch-1234");
    for confirmed in [false, true] {
        assert!(matches!(
            state.require_write_support(confirmed),
            Err(CommandError::UnverifiedModel)
        ));
    }

    store_model(&state, "FF:FF:FF:00:00:41", "SYA-B19");
    state.select_device("FF:FF:FF:00:00:41", "HUAWEI WATCH FIT 4-A1B2");
    #[cfg(target_os = "macos")]
    assert!(state.require_write_support(false).is_ok());
    #[cfg(not(target_os = "macos"))]
    assert!(matches!(
        state.require_write_support(false),
        Err(CommandError::WatchWriteUnverified)
    ));
}

#[test]
fn a_live_write_needs_a_verified_platform_and_demo_never_does() {
    let directory = tempfile::tempdir().expect("temp dir");
    let state = AppState::for_test(directory.path());
    state.select_device("FF:FF:FF:00:00:44", "HUAWEI WATCH FIT 4-A1B2");

    // The Fit 4 profile is verified on every host, but only macOS has a verified live write path.
    // On Linux the BlueZ link has never written to a watch, so a verified model is still refused.
    #[cfg(target_os = "macos")]
    assert!(state.require_write_support(false).is_ok());
    #[cfg(not(target_os = "macos"))]
    assert!(matches!(
        state.require_write_support(false),
        Err(CommandError::WatchWriteUnverified)
    ));

    // Demo mode targets the simulator, so its verified model keeps writing on every platform.
    let demo = AppState::demo().expect("demo state");
    assert!(demo.require_write_support(false).is_ok());
}

#[test]
fn an_experimental_model_writes_only_after_the_warning_confirmation() {
    let directory = tempfile::tempdir().expect("temp dir");
    let state = AppState::for_test(directory.path());
    state.select_device("FF:FF:FF:00:00:42", "HUAWEI WATCH FIT 3-EXAMPLE");
    let profile = state.profile_for("FF:FF:FF:00:00:42", "HUAWEI WATCH FIT 3-EXAMPLE");
    assert_eq!(profile.id, "huawei-watch-fit-3");
    assert_eq!(profile.support, Support::Experimental);

    match state.require_write_support(false) {
        Err(CommandError::ExperimentalModelConfirmationRequired(model)) => {
            assert_eq!(model, "Huawei Watch Fit 3");
        }
        other => panic!("expected the experimental confirmation gate, got {other:?}"),
    }
    assert!(state.require_write_support(true).is_ok());
}

#[test]
fn the_demo_watch_stays_a_verified_fit4() {
    let state = AppState::demo().expect("demo state");
    assert!(state.require_write_support(false).is_ok());
}

#[test]
fn a_magicwatch2_demo_watch_is_verified_and_writes() {
    let state = AppState::demo().expect("demo state");
    state
        .set_demo(true, SimModel::MagicWatch2)
        .expect("switch demo model");

    assert_eq!(state.demo_status().model, "magicwatch2");
    assert_eq!(state.demo_model(), "MagicWatch 2 SIM");
    let model = state
        .connection()
        .model
        .expect("the connection snapshot names the model");
    assert_eq!(model.id, "honor-magic-watch-2");
    assert!(model.verified);
    assert_eq!(model.support, Some(DeviceSupport::Verified));
    assert!(!model.transactions_encrypted);
    assert!(state.require_write_support(false).is_ok());
}

#[test]
fn a_stale_snapshot_for_another_watch_is_ignored() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");
    state.set_pairing(PairingStatus::Attention);
    state.set_last_sync_from_run(&run(true, &[AreaState::Done]));
    state.set_battery(Some(88), false);

    let mut stale = snapshot(ConnectionPhase::Connected, "2026-11-23T10:05:00+01:00");
    stale.device_id = Some("FF:FF:FF:00:00:02".to_owned());
    stale.device_name = "Another watch".to_owned();
    stale.battery_percent = Some(5);
    stale.pairing = PairingStatus::Unpaired;
    state.set_connection(stale);

    let (address, name) = state.current_device();
    assert_eq!(address, "FF:FF:FF:00:00:01");
    assert_eq!(name, "HUAWEI WATCH FIT 4-EXAMPLE");
    let connection = state.connection();
    assert_eq!(
        connection.device_id.as_deref(),
        Some("FF:FF:FF:00:00:01"),
        "the selected watch does not follow a stale snapshot"
    );
    assert_eq!(connection.device_name, "HUAWEI WATCH FIT 4-EXAMPLE");
    assert_eq!(connection.pairing, PairingStatus::Attention);
    assert_eq!(connection.battery_percent, Some(88));
    assert!(connection.last_sync.is_some());
}

#[test]
fn a_snapshot_without_a_watch_does_not_clear_the_selection() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

    let mut detached = snapshot(ConnectionPhase::Disconnected, "2026-11-23T10:05:00+01:00");
    detached.device_id = None;
    detached.device_name = "No watch".to_owned();
    state.set_connection(detached);

    let (address, name) = state.current_device();
    assert_eq!(address, "FF:FF:FF:00:00:01");
    assert_eq!(name, "HUAWEI WATCH FIT 4-EXAMPLE");
    assert_eq!(state.connection().device_name, "HUAWEI WATCH FIT 4-EXAMPLE");
}

#[test]
fn switching_modes_starts_a_new_selection_not_the_old_name() {
    let state = AppState::demo().expect("demo state");
    state.select_device("FF:FF:FF:00:00:01", "HUAWEI WATCH FIT 4-EXAMPLE");

    state
        .set_demo(true, SimModel::WatchFit4)
        .expect("stay in demo");
    let (address, name) = state.current_device();
    assert_eq!(address, huabridge_sim::transport::SIM_ADDRESS);
    assert_eq!(name, demo_device_name(SimModel::WatchFit4));
    assert_ne!(name, "HUAWEI WATCH FIT 4-EXAMPLE");
}

#[test]
fn only_a_writable_row_without_the_slow_reconnect_gets_the_short_live_area_pause() {
    // The Honor MagicWatch 2 refused every new link 0.5 s after the previous one closed
    // (`docs/devices/honor-magicwatch-2.md`); an unverified row keeps the conservative default
    // because nothing measured its reconnect.
    let registry = huabridge_devices::registry::Registry::global();
    for (name, expected) in [
        ("HUAWEI WATCH FIT 4-XXX", LIVE_AREA_PAUSE),
        ("HUAWEI WATCH FIT 3-XXX", LIVE_AREA_PAUSE),
        (
            "HONOR MagicWatch 2-XXX",
            huabridge_session::fetch::DEFAULT_PAUSE_BETWEEN_AREAS,
        ),
        (
            "HUAWEI WATCH GT 5-XXX",
            huabridge_session::fetch::DEFAULT_PAUSE_BETWEEN_AREAS,
        ),
    ] {
        let profile = registry.lookup(name).expect("registry row");
        assert_eq!(live_area_pause(profile), expected, "{name}");
    }
}
