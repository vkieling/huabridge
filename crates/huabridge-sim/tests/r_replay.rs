#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "test code asserts with unwrap/expect/panic"
)]

//! Replay of one local `fetch` run's raw files.
//!
//! Every run directory here is synthetic and lives under the system temporary directory: the real
//! `samples/` directory is never read (and does not exist in a clean checkout). The files are the
//! generated ones with one byte flipped, so a responder that regenerated instead of reading could
//! not pass the byte comparisons.

#[path = "s3_client.rs"]
mod client;
#[path = "s2b_common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_sim::Scenario;
use huabridge_sim::areas::files::{DEFAULT_SLICE_SIZE, FilesResponder};
use huabridge_sim::dataset::{SimDataset, TRU_SLEEP_DICT_ID};
use huabridge_sim::engine::SimConfig;
use huabridge_sim::generate::files as generate;
use huabridge_sim::replay::{PRIVACY_NOTICE, ReplayError, ReplayStore};
use huabridge_sim::transport::SimTransport;
use serde_json::json;

use client::Client;
use common::{Peer, ResponderPeer, download_new_sync, request};

/// Seed every synthetic run in this suite uses.
const SEED: u64 = 0x5eed_0011;
/// Window every synthetic run reports: one day ending at [`common::NOW_EPOCH`].
const SINCE_EPOCH: i64 = common::NOW_EPOCH - 86_400;
/// End of the window; equal to the dataset clock `common::dataset` uses.
const UNTIL_EPOCH: i64 = common::NOW_EPOCH;

/// One synthetic run on disk plus the bytes it should serve.
struct TestRun {
    directory: PathBuf,
    files: BTreeMap<String, Vec<u8>>,
}

impl TestRun {
    fn since(&self) -> u32 {
        u32::try_from(SINCE_EPOCH).expect("fits u32")
    }

    fn until(&self) -> u32 {
        u32::try_from(UNTIL_EPOCH).expect("fits u32")
    }

    fn bytes(&self, name: &str) -> &[u8] {
        self.files
            .get(name)
            .unwrap_or_else(|| panic!("{name} not in synthetic run"))
    }
}

fn temp_directory(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "huabridge-sim-replay-{}-{name}",
        std::process::id()
    ))
}

/// Every documented raw file, from the generated dataset.
fn generated_files(dataset: &SimDataset) -> BTreeMap<String, Vec<u8>> {
    let mut files = BTreeMap::new();
    files.insert(
        "sequence_data.bin".to_owned(),
        generate::sequence_data(dataset),
    );
    files.insert("rrisqi_data.bin".to_owned(), generate::stress(dataset));
    files.insert("sleep_state.bin".to_owned(), generate::sleep_state(dataset));
    files.insert("sleep_data.bin".to_owned(), generate::sleep_data(dataset));
    files.insert("ecg_analysis_data.bin".to_owned(), generate::ecg(dataset));
    let gps = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| !workout.gps_track.is_empty())
        .expect("the dataset has a GPS track");
    files.insert(format!("{}_gps.bin", gps.number), generate::gps(gps));
    let pdr = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| !workout.pdr_track.is_empty())
        .expect("the dataset has a PDR track");
    files.insert(format!("{}_pdr.bin", pdr.number), generate::pdr(pdr));
    files
}

/// Name of the GPS file in [`generated_files`].
fn gps_name(dataset: &SimDataset) -> String {
    let workout = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| !workout.gps_track.is_empty())
        .expect("the dataset has a GPS track");
    format!("{}_gps.bin", workout.number)
}

/// Writes `files` under `<temp>/<name>/{meta.json,raw/}` and flips the first byte of every file.
fn write_run(name: &str, files: BTreeMap<String, Vec<u8>>) -> TestRun {
    write_run_with_meta(name, files, run_meta(SINCE_EPOCH, UNTIL_EPOCH, false))
}

fn write_run_with_meta(
    name: &str,
    mut files: BTreeMap<String, Vec<u8>>,
    meta: serde_json::Value,
) -> TestRun {
    let directory = temp_directory(name);
    let _ = std::fs::remove_dir_all(&directory);
    let raw = directory.join("raw");
    std::fs::create_dir_all(&raw).expect("create raw directory");
    for (file_name, bytes) in files.iter_mut() {
        // A byte the generator never produces proves the responder read the file.
        if let Some(first) = bytes.first_mut() {
            *first ^= 0xff;
        }
        std::fs::write(raw.join(file_name), &bytes).expect("write raw file");
    }
    std::fs::write(
        directory.join("meta.json"),
        serde_json::to_vec_pretty(&meta).expect("meta JSON"),
    )
    .expect("write meta.json");
    TestRun { directory, files }
}

/// `meta.json` in the shape `SampleStore.write` produces.
fn run_meta(since: i64, until: i64, epoch_numbers: bool) -> serde_json::Value {
    let iso = |seconds: i64| {
        DateTime::<Utc>::from_timestamp(seconds, 0)
            .expect("valid window")
            .format("%Y-%m-%dT%H:%M:%SZ")
            .to_string()
    };
    let since = if epoch_numbers {
        json!(since)
    } else {
        json!(iso(since))
    };
    let until = if epoch_numbers {
        json!(until)
    } else {
        json!(iso(until))
    };
    json!({
        "device": "SIM Replay Device",
        "intent": "reconnect",
        "since": since,
        "until": until,
        "sampleDirectory": "/nonexistent/sim-replay",
        "connectionsPerArea": true,
    })
}

fn load(run: &TestRun) -> ReplayStore {
    ReplayStore::load(&run.directory).expect("load synthetic run")
}

#[test]
fn load_reads_the_window_and_every_known_file_without_printing_them() {
    let dataset = common::dataset(SEED);
    let run = write_run("load", generated_files(&dataset));
    let store = load(&run);

    assert_eq!(store.file_count(), run.files.len());
    assert_eq!(
        store.total_bytes(),
        run.files.values().map(Vec::len).sum::<usize>()
    );
    assert_eq!(store.since().timestamp(), SINCE_EPOCH);
    assert_eq!(store.until().timestamp(), UNTIL_EPOCH);
    for (name, bytes) in &run.files {
        assert_eq!(store.file(name), Some(bytes.as_slice()), "{name}");
    }
    // `2C/01` asks for the dictionary file without its suffix.
    assert_eq!(
        store.file("sequence_data"),
        Some(run.bytes("sequence_data.bin"))
    );

    let debug = format!("{store:?}");
    assert!(debug.contains(&format!("files: {}", run.files.len())));
    assert!(!debug.contains("SIM Replay Device"));
    assert!(!debug.contains("sim-replay"));
    assert!(!debug.contains("sequence_data"));
    std::fs::remove_dir_all(&run.directory).expect("clean up run");
}

#[test]
fn load_accepts_the_raw_child_and_epoch_timestamps() {
    let dataset = common::dataset(SEED);
    let files = generated_files(&dataset);
    let run = write_run_with_meta("raw-child", files, run_meta(SINCE_EPOCH, UNTIL_EPOCH, true));
    let store = ReplayStore::load(run.directory.join("raw")).expect("load the raw child");

    assert_eq!(store.since().timestamp(), SINCE_EPOCH);
    assert_eq!(store.until().timestamp(), UNTIL_EPOCH);
    assert_eq!(
        store.file("sleep_state.bin"),
        Some(run.bytes("sleep_state.bin"))
    );
    std::fs::remove_dir_all(&run.directory).expect("clean up run");
}

#[test]
fn load_refuses_a_directory_under_fixtures() {
    let directory = temp_directory("fixtures");
    let _ = std::fs::remove_dir_all(&directory);
    let fixtures = directory.join("fixtures");
    let run = fixtures.join("replay-run");
    std::fs::create_dir_all(run.join("raw")).expect("create fixtures run");
    std::fs::write(run.join("meta.json"), "{}").expect("write meta");
    std::fs::write(run.join("raw").join("sleep_data.bin"), [1_u8, 2, 3]).expect("write raw file");

    match ReplayStore::load_with_root(&run, &directory) {
        Err(ReplayError::Fixtures { path }) => {
            assert_eq!(path, std::fs::canonicalize(&run).unwrap())
        }
        other => panic!("expected a fixtures refusal, got {other:?}"),
    }
    std::fs::remove_dir_all(&directory).expect("clean up fixtures tree");
}

#[test]
fn load_reports_missing_meta_missing_raw_and_an_empty_run() {
    let directory = temp_directory("invalid");
    let _ = std::fs::remove_dir_all(&directory);

    let no_raw = directory.join("no-raw");
    std::fs::create_dir_all(&no_raw).expect("create no-raw");
    std::fs::write(no_raw.join("meta.json"), "{}").expect("write meta");
    assert!(matches!(
        ReplayStore::load(&no_raw),
        Err(ReplayError::MissingRaw { .. })
    ));

    let no_meta = directory.join("no-meta").join("raw");
    std::fs::create_dir_all(&no_meta).expect("create no-meta raw");
    std::fs::write(no_meta.join("sleep_data.bin"), [1_u8]).expect("write raw file");
    assert!(matches!(
        ReplayStore::load(&no_meta),
        Err(ReplayError::MissingMeta { .. })
    ));

    let empty = directory.join("empty");
    std::fs::create_dir_all(empty.join("raw")).expect("create empty raw");
    std::fs::write(
        empty.join("meta.json"),
        serde_json::to_vec(&run_meta(SINCE_EPOCH, UNTIL_EPOCH, false)).expect("meta JSON"),
    )
    .expect("write meta");
    std::fs::write(empty.join("raw").join("report.txt"), "ignored").expect("write ignored file");
    assert!(matches!(
        ReplayStore::load(&empty),
        Err(ReplayError::Empty { .. })
    ));

    let backwards = directory.join("backwards");
    std::fs::create_dir_all(backwards.join("raw")).expect("create backwards raw");
    std::fs::write(
        backwards.join("meta.json"),
        serde_json::to_vec(&run_meta(UNTIL_EPOCH, SINCE_EPOCH, false)).expect("meta JSON"),
    )
    .expect("write meta");
    std::fs::write(backwards.join("raw").join("sleep_data.bin"), [1_u8]).expect("write raw file");
    assert!(matches!(
        ReplayStore::load(&backwards),
        Err(ReplayError::WindowOrder)
    ));

    std::fs::remove_dir_all(&directory).expect("clean up invalid runs");
}

#[test]
fn new_sync_serves_every_replayed_file_byte_for_byte() {
    let dataset = common::dataset(SEED);
    let run = write_run("new-sync", generated_files(&dataset));
    let store = Arc::new(load(&run));
    let mut responder =
        FilesResponder::new(Arc::clone(&dataset), DEFAULT_SLICE_SIZE).with_replay(store);

    let mut cases: Vec<(String, u8, Option<u32>)> = vec![
        ("sequence_data".to_owned(), 0x16, Some(TRU_SLEEP_DICT_ID)),
        ("rrisqi_data.bin".to_owned(), 0x10, None),
        ("sleep_state.bin".to_owned(), 0x0e, None),
        ("sleep_data.bin".to_owned(), 0x0f, None),
        ("ecg_analysis_data.bin".to_owned(), 0x18, None),
        (gps_name(&dataset), 0x11, None),
    ];
    let pdr_name = run
        .files
        .keys()
        .find(|name| name.ends_with("_pdr.bin"))
        .expect("a PDR file")
        .clone();
    cases.push((pdr_name, 0x12, None));

    let mut peer = ResponderPeer::new(&mut responder, false);
    for (request_name, file_type, dict_id) in cases {
        let file_name = if request_name.ends_with(".bin") {
            request_name.clone()
        } else {
            format!("{request_name}.bin")
        };
        let download = download_new_sync(
            &mut peer,
            &request_name,
            file_type,
            run.since(),
            run.until(),
            dict_id,
        )
        .unwrap_or_else(|error| panic!("{request_name}: {error}"));
        assert_eq!(
            download.data,
            run.bytes(&file_name),
            "{request_name} must be the run's bytes"
        );
    }
    std::fs::remove_dir_all(&run.directory).expect("clean up run");
}

#[test]
fn ecg_capture_is_served_even_though_the_observed_watch_advertises_no_ecg() {
    let dataset = common::dataset(SEED);
    let files = BTreeMap::from([("ecg_analysis_data.bin".to_owned(), generate::ecg(&dataset))]);
    let run = write_run("ecg", files);
    let store = Arc::new(load(&run));
    // No `with_ecg(true)`: the replayed run proves the file exists.
    let mut responder =
        FilesResponder::new(Arc::clone(&dataset), DEFAULT_SLICE_SIZE).with_replay(store);
    let mut peer = ResponderPeer::new(&mut responder, false);
    let download = download_new_sync(
        &mut peer,
        "ecg_analysis_data.bin",
        0x18,
        run.since(),
        run.until(),
        None,
    )
    .expect("replay serves the captured ECG file");
    assert_eq!(download.data, run.bytes("ecg_analysis_data.bin"));
    std::fs::remove_dir_all(&run.directory).expect("clean up run");
}

#[test]
fn old_sync_serves_the_sleep_files_from_the_run() {
    let dataset = common::dataset(SEED);
    let all = generated_files(&dataset);
    let files = BTreeMap::from([
        ("sleep_state.bin".to_owned(), all["sleep_state.bin"].clone()),
        ("sleep_data.bin".to_owned(), all["sleep_data.bin"].clone()),
    ]);
    let run = write_run("old-sync", files);
    let store = Arc::new(load(&run));
    let mut responder =
        FilesResponder::new(Arc::clone(&dataset), DEFAULT_SLICE_SIZE).with_replay(store);
    let mut peer = ResponderPeer::new(&mut responder, false);

    let init = peer
        .answer(&request(
            0x0a,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x02, vec![0x01]),
                TlvField::new(
                    0x83,
                    Tlv::encode(&[
                        TlvField::new(0x04, run.since().to_be_bytes()),
                        TlvField::new(0x05, run.until().to_be_bytes()),
                    ]),
                ),
            ]),
        ))
        .into_iter()
        .next()
        .expect("0A/01 reply");
    let names = common::tlv(&init.payload);
    let offered = common::text(names.first(0x01).expect("name list"));
    assert_eq!(offered, "sleep_state.bin;sleep_data.bin");

    let params = peer
        .answer(&request(
            0x0a,
            0x02,
            Tlv::encode(&[TlvField::new(0x06, vec![0x01])]),
        ))
        .into_iter()
        .next()
        .expect("0A/02 reply");
    let block = common::int(
        common::tlv(&params.payload)
            .first(0x04)
            .expect("block size"),
    );

    for name in ["sleep_state.bin", "sleep_data.bin"] {
        let info = peer
            .answer(&request(
                0x0a,
                0x03,
                Tlv::encode(&[TlvField::new(0x01, name.as_bytes().to_vec())]),
            ))
            .into_iter()
            .next()
            .expect("0A/03 reply");
        let size = common::int(common::tlv(&info.payload).first(0x02).expect("file size"));
        assert_eq!(size as usize, run.bytes(name).len(), "{name} size");

        let mut data = Vec::new();
        while (data.len() as u32) < size {
            let want = block.min(size - data.len() as u32);
            let replies = peer.answer(&request(
                0x0a,
                0x04,
                Tlv::encode(&[
                    TlvField::new(0x01, name.as_bytes().to_vec()),
                    TlvField::new(0x02, (data.len() as u32).to_be_bytes()),
                    TlvField::new(0x03, want.to_be_bytes()),
                ]),
            ));
            for message in replies {
                if message.service == 0x0a && message.command == 0x05 {
                    data.extend_from_slice(&message.payload[1..]);
                }
            }
        }
        assert_eq!(data, run.bytes(name), "{name} must be the run's bytes");
    }
    std::fs::remove_dir_all(&run.directory).expect("clean up run");
}

#[test]
fn names_the_run_did_not_capture_keep_the_generated_dataset() {
    let dataset = common::dataset(SEED);
    let all = generated_files(&dataset);
    let files = BTreeMap::from([(
        "sequence_data.bin".to_owned(),
        all["sequence_data.bin"].clone(),
    )]);
    let run = write_run("fallback", files);
    let store = Arc::new(load(&run));
    let mut responder =
        FilesResponder::new(Arc::clone(&dataset), DEFAULT_SLICE_SIZE).with_replay(store);
    let mut peer = ResponderPeer::new(&mut responder, false);

    let download = download_new_sync(
        &mut peer,
        "rrisqi_data.bin",
        0x10,
        run.since(),
        run.until(),
        None,
    )
    .expect("the generated stress file still transfers");
    // An un-replayed file is the generator's exact output, untouched by the run's byte flip.
    assert_eq!(download.data, generate::stress(&dataset));
    std::fs::remove_dir_all(&run.directory).expect("clean up run");
}

/// Downloads one new-sync file through the encrypted test client.
async fn client_download(
    client: &mut Client<SimTransport>,
    name: &str,
    file_type: u8,
    dict_id: Option<u32>,
    since: u32,
    until: u32,
) -> Vec<u8> {
    let mut init = vec![
        TlvField::new(0x01, name.as_bytes().to_vec()),
        TlvField::new(0x02, vec![file_type]),
        TlvField::new(0x05, since.to_be_bytes().to_vec()),
        TlvField::new(0x06, until.to_be_bytes().to_vec()),
    ];
    if let Some(dict_id) = dict_id {
        init.push(TlvField::new(0x0c, dict_id.to_be_bytes().to_vec()));
    }
    let replies = client
        .encrypted(0x2c, 0x01, Tlv::encode(&init))
        .await
        .expect("2C/01 reply");
    let init_tlv = Tlv::parse(&replies[0].payload).expect("init TLV");
    let file_id = u8::try_from(client::int(init_tlv.first(0x03).expect("file id")))
        .expect("one-byte file id");
    let size = usize::try_from(client::int(init_tlv.first(0x04).expect("file size")))
        .expect("file size fits usize");

    let info = client
        .encrypted(
            0x2c,
            0x03,
            Tlv::encode(&[TlvField::new(0x01, vec![file_id])]),
        )
        .await
        .expect("2C/03 reply");
    let block = usize::try_from(client::int(
        Tlv::parse(&info[0].payload)
            .expect("info TLV")
            .first(0x04)
            .expect("max block"),
    ))
    .expect("block size fits usize")
    .max(1);

    let mut data = Vec::with_capacity(size);
    while data.len() < size {
        let want = u32::try_from(block.min(size - data.len())).expect("block fits u32");
        let mut fields = vec![
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(
                0x02,
                u32::try_from(data.len())
                    .expect("offset fits u32")
                    .to_be_bytes()
                    .to_vec(),
            ),
            TlvField::new(0x03, want.to_be_bytes().to_vec()),
        ];
        if let Some(dict_id) = dict_id {
            fields.push(TlvField::new(0x04, dict_id.to_be_bytes().to_vec()));
        }
        let pushes = client
            .encrypted(0x2c, 0x04, Tlv::encode(&fields))
            .await
            .expect("2C/04 pushes");
        let before = data.len();
        for message in pushes {
            if message.service == 0x2c && message.command == 0x05 && message.payload.len() >= 6 {
                let chunk = &message.payload[6..];
                let allowed = chunk.len().min(size - data.len());
                data.extend_from_slice(&chunk[..allowed]);
            }
        }
        assert!(data.len() > before, "{name}: the watch stopped sending");
    }
    // `2C/06` has no reply on the wire, so the test does not wait for one.
    data
}

#[tokio::test]
async fn engine_serves_the_run_and_dates_the_generated_areas_with_its_window() {
    let dataset = common::dataset(SEED);
    let all = generated_files(&dataset);
    let run = write_run(
        "engine",
        BTreeMap::from([(
            "sequence_data.bin".to_owned(),
            all["sequence_data.bin"].clone(),
        )]),
    );
    let store = ReplayStore::load(&run.directory).expect("load replay");
    let other_clock = DateTime::<Utc>::from_timestamp(1_600_000_000, 0).expect("clock");
    let config = SimConfig::for_scenario(Scenario::Default)
        .with_seed(SEED)
        .with_now(other_clock)
        .with_replay(Arc::new(store));
    let token = config.stored_token;
    let (transport, handle) = SimTransport::start(config).expect("start simulator");
    let mut client = Client::new(transport);
    client.reconnect(&token).await.expect("reconnect handshake");

    let replayed = client_download(
        &mut client,
        "sequence_data",
        0x16,
        Some(TRU_SLEEP_DICT_ID),
        run.since(),
        run.until(),
    )
    .await;
    assert_eq!(replayed, run.bytes("sequence_data.bin"));

    // The run did not capture the stress file: the generated dataset serves it, dated against the
    // replay window rather than the `--now` value the caller passed.
    let generated = generate::stress(&SimDataset::generate(
        SEED,
        DateTime::<Utc>::from_timestamp(UNTIL_EPOCH, 0).expect("window"),
    ));
    let fallback = client_download(
        &mut client,
        "rrisqi_data.bin",
        0x10,
        None,
        run.since(),
        run.until(),
    )
    .await;
    assert_eq!(fallback, generated);

    assert!(handle.violations().is_empty());
    assert!(!handle.is_closed());
    std::fs::remove_dir_all(&run.directory).expect("clean up run");
}

#[test]
fn privacy_notice_is_one_line_and_names_no_data() {
    assert!(!PRIVACY_NOTICE.contains('\n'));
    assert!(PRIVACY_NOTICE.contains("private"));
    assert!(!PRIVACY_NOTICE.contains("SIM Replay Device"));
}
