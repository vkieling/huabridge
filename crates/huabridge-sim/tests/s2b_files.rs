//! The file-transfer responder against `fixtures/data/file-transfer.json` and the
//! dataset.
//!
//! The fixture cases are replayed through the test-only port of `HuaweiFileDownloader.download`
//! in `s2b_common`; only once that client driver reproduces the Swift expectations is it used to
//! drive the simulator. The remaining tests cover the documented Fit 4 quirks (dictionary id on
//! every block request, the missing PDR file id, the legacy packet numbering) and the negotiated
//! block sizes.

#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

#[path = "s2b_common/mod.rs"]
mod common;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};
use huabridge_sim::areas::RESULT_NO_DATA;
use huabridge_sim::areas::files::{
    DEFAULT_SLICE_SIZE, FILE_TIMEOUT_SECONDS, FilesResponder, LEGACY_BLOCK_SIZE, LEGACY_BURST_SIZE,
    PUSH_HEADER_LEN,
};
use huabridge_sim::dataset::{TRU_SLEEP_DICT_ID, TRU_SLEEP_FILE_TYPE};
use huabridge_sim::generate::files;

use common::{
    Peer, ResponderPeer, check, dataset, download_new_sync, download_old_sync, fields, int,
    json_bool, json_path, json_text, json_u64, request, text, tlv,
};

/// Canned watch the file-transfer fixture was generated from (`DownloadScript` in
/// `macos/Tests/HuaweiFitCLITests/FixtureExport/DataFixtures.swift`).
struct DownloadScript {
    init: Vec<u8>,
    info: Vec<u8>,
    file_id: u8,
    pushes: usize,
    block_index: usize,
    block_requests: Vec<Vec<(u8, Vec<u8>)>>,
    completion: bool,
}

impl DownloadScript {
    fn new(init: Vec<u8>, info: Vec<u8>, file_id: u8, pushes: usize) -> Self {
        Self {
            init,
            info,
            file_id,
            pushes,
            block_index: 0,
            block_requests: Vec::new(),
            completion: false,
        }
    }
}

impl Peer for DownloadScript {
    fn answer(&mut self, request: &Message) -> Vec<Message> {
        if request.service != 0x2c {
            return Vec::new();
        }
        match request.command {
            0x01 => vec![Message::new(0x2c, 0x01, self.init.clone())],
            0x03 => vec![Message::new(0x2c, 0x03, self.info.clone())],
            0x04 => {
                self.block_requests.push(fields(&request.payload));
                if self.block_index >= self.pushes {
                    return Vec::new();
                }
                let chunk: [u8; 3] = if self.block_index == 0 {
                    [0xaa, 0xbb, 0xcc]
                } else {
                    [0xdd, 0xee, 0xff]
                };
                let offset = u32::try_from(self.block_index * 3).expect("small offset");
                let mut body = vec![self.file_id];
                body.extend_from_slice(&offset.to_be_bytes());
                body.push(0);
                body.extend_from_slice(&chunk);
                self.block_index += 1;
                vec![Message::new(0x2c, 0x05, body)]
            }
            0x06 => {
                self.completion = true;
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

/// Reads the `test` fixture input pairs that both download cases share.
fn fixture_script(case: &huabridge_test_fixtures::Case, pushes: usize) -> DownloadScript {
    let file_id = 0x10;
    DownloadScript::new(
        case.hex_in("initPayloadHex"),
        case.hex_in("infoPayloadHex"),
        file_id,
        pushes,
    )
}

/// Compares `block_requests` with the fixture's `{tag, valueHex}` arrays.
fn compare_block_requests(
    expected: &serde_json::Value,
    actual: &[Vec<(u8, Vec<u8>)>],
) -> Result<(), String> {
    let expected = expected.as_array().ok_or("blockRequests is not an array")?;
    check(
        actual.len() == expected.len(),
        &format!(
            "{} block requests, expected {}",
            actual.len(),
            expected.len()
        ),
    )?;
    for (request, expected) in actual.iter().zip(expected) {
        let expected = expected
            .as_array()
            .ok_or("a block request is not an array")?;
        check(request.len() == expected.len(), "block request field count")?;
        for ((tag, value), expected) in request.iter().zip(expected) {
            check(
                u64::from(*tag) == json_u64(expected, &["tag"]),
                "block request tag",
            )?;
            check(
                hex::encode(value) == json_text(expected, &["valueHex"]),
                "block request value",
            )?;
        }
    }
    Ok(())
}

#[test]
fn file_transfer_fixture_cases_replay() {
    let suite = huabridge_test_fixtures::load("data", "file-transfer");
    suite.assert_all(|case| match case.name.as_str() {
        "new-sync-download-two-pushes" => {
            let mut script = fixture_script(case, 2);
            let download = download_new_sync(
                &mut script,
                "rrisqi_data.bin",
                0x10,
                u32::try_from(case.u64_in("since")).expect("since"),
                u32::try_from(case.u64_in("until")).expect("until"),
                None,
            )?;
            check(
                hex::encode(&download.data) == json_text(&case.expected, &["dataHex"]),
                "collected bytes",
            )?;
            compare_block_requests(
                json_path(&case.expected, &["blockRequests"]),
                &script.block_requests,
            )?;
            check(
                download.completed == json_bool(&case.expected, &["completed"]),
                "completion request",
            )?;
            check(script.completion, "the script saw the file complete")
        }
        "new-sync-rejects-empty-file" => {
            let mut script = fixture_script(case, 2);
            let error = download_new_sync(&mut script, "rrisqi_data.bin", 0x10, 0, 0, None)
                .err()
                .ok_or("expected the empty-file guard")?;
            check(
                error == json_text(json_path(case.json_out("error"), &["description"]), &[]),
                "empty-file message",
            )
        }
        "new-sync-rejects-wrong-file-id" => {
            let pushes = 2;
            let mut script = DownloadScript::new(
                case.hex_in("initPayloadHex"),
                case.hex_in("infoPayloadHex"),
                u8::try_from(case.u64_in("pushFileId")).expect("file id"),
                pushes,
            );
            let error = download_new_sync(&mut script, "rrisqi_data.bin", 0x10, 0, 0, None)
                .err()
                .ok_or("expected the file-id guard")?;
            check(
                error == json_text(json_path(case.json_out("error"), &["description"]), &[]),
                "file-id message",
            )
        }
        "new-sync-rejects-incomplete-transfer" => {
            let pushes = usize::try_from(case.u64_in("pushes")).expect("pushes");
            let mut script = fixture_script(case, pushes);
            let error = download_new_sync(&mut script, "rrisqi_data.bin", 0x10, 0, 0, None)
                .err()
                .ok_or("expected the completeness guard")?;
            check(
                error == json_text(json_path(case.json_out("error"), &["description"]), &[]),
                "incomplete message",
            )
        }
        other => Err(format!("unhandled fixture case {other}")),
    });
}

/// Builds a `2C/01` request body.
fn init_request(name: &str, file_type: u16, dict_id: Option<u32>) -> Vec<u8> {
    let mut request = vec![
        TlvField::new(0x01, name.as_bytes().to_vec()),
        TlvField::new(0x02, vec![u8::try_from(file_type).expect("one-byte type")]),
        TlvField::new(0x05, 1_700_000_000_u32.to_be_bytes()),
        TlvField::new(0x06, 1_700_003_600_u32.to_be_bytes()),
    ];
    if let Some(dict_id) = dict_id {
        request.push(TlvField::new(0x0c, dict_id.to_be_bytes()));
    }
    Tlv::encode(&request)
}

/// Sends `2C/01` and returns `(file_id, size)`.
fn init_file(peer: &mut dyn Peer, name: &str, file_type: u16, dict_id: Option<u32>) -> (u8, u32) {
    let reply = peer
        .answer(&request(0x2c, 0x01, init_request(name, file_type, dict_id)))
        .into_iter()
        .next()
        .expect("2C/01 has a reply");
    let tlv = tlv(&reply.payload);
    let file_id = tlv
        .first(0x03)
        .map(int)
        .and_then(|value| u8::try_from(value).ok())
        .expect("2C/01 has a file id");
    let size = tlv.first(0x04).map(int).expect("2C/01 has a size");
    (file_id, size)
}

#[test]
fn new_sync_serves_sequence_data_only_with_the_dictionary_id() {
    let dataset = dataset(41);
    let expected = files::sequence_data(&dataset);
    let mut responder = FilesResponder::new(dataset.clone(), DEFAULT_SLICE_SIZE);

    let (file_id, size) = {
        let mut peer = ResponderPeer::new(&mut responder, false);
        init_file(
            &mut peer,
            "sequence_data",
            TRU_SLEEP_FILE_TYPE,
            Some(TRU_SLEEP_DICT_ID),
        )
    };
    assert_eq!(size as usize, expected.len());

    let mut peer = ResponderPeer::new(&mut responder, false);
    let info = peer
        .answer(&request(
            0x2c,
            0x03,
            Tlv::encode(&[
                TlvField::new(0x01, vec![file_id]),
                TlvField::new(0x02, Vec::new()),
                TlvField::new(0x03, Vec::new()),
                TlvField::new(0x04, Vec::new()),
                TlvField::new(0x05, Vec::new()),
            ]),
        ))
        .into_iter()
        .next()
        .expect("2C/03 has a reply");
    let info_tlv = tlv(&info.payload);
    assert_eq!(info_tlv.first(0x01).map(int), Some(u32::from(file_id)));
    assert_eq!(
        info_tlv.first(0x02).map(int),
        Some(u32::from(FILE_TIMEOUT_SECONDS))
    );
    assert_eq!(info_tlv.first(0x03).map(int), Some(1016));
    assert_eq!(info_tlv.first(0x04).map(int), Some(1022));

    // Without the dictionary id the watch sends nothing (Fit 4 quirk 2).
    let pushes = peer.answer(&request(
        0x2c,
        0x04,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x02, 0_u32.to_be_bytes()),
            TlvField::new(0x03, 64_u32.to_be_bytes()),
        ]),
    ));
    assert!(pushes.is_empty(), "no data without tag 04 = 700013");

    // With the dictionary id the first request returns the first slice.
    let pushes = peer.answer(&request(
        0x2c,
        0x04,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x02, 0_u32.to_be_bytes()),
            TlvField::new(0x03, 64_u32.to_be_bytes()),
            TlvField::new(0x04, TRU_SLEEP_DICT_ID.to_be_bytes()),
        ]),
    ));
    assert_eq!(pushes.len(), 1);
    assert_eq!(pushes[0].service, 0x2c);
    assert_eq!(pushes[0].command, 0x05);
    assert_eq!(pushes[0].payload[0], file_id);
    assert_eq!(&pushes[0].payload[PUSH_HEADER_LEN..], &expected[..64]);
    std::mem::drop(peer);

    // A full transfer with the dictionary id delivers the whole file.
    let mut responder = FilesResponder::new(dataset, DEFAULT_SLICE_SIZE);
    let mut peer = ResponderPeer::new(&mut responder, false);
    let download = download_new_sync(
        &mut peer,
        "sequence_data",
        u8::try_from(TRU_SLEEP_FILE_TYPE).expect("file type"),
        1_700_000_000,
        1_700_003_600,
        Some(TRU_SLEEP_DICT_ID),
    )
    .expect("the dictionary transfer succeeds");
    assert_eq!(download.data, expected);
    assert!(download.block_requests.iter().all(|block| {
        block
            .iter()
            .any(|(tag, value)| *tag == 0x04 && int(value) == TRU_SLEEP_DICT_ID)
    }));
}

#[test]
fn new_sync_without_the_dictionary_id_delivers_no_data() {
    let dataset = dataset(41);
    let mut responder = FilesResponder::new(dataset, DEFAULT_SLICE_SIZE);
    let mut peer = ResponderPeer::new(&mut responder, false);
    let error = download_new_sync(
        &mut peer,
        "sequence_data",
        u8::try_from(TRU_SLEEP_FILE_TYPE).expect("file type"),
        1_700_000_000,
        1_700_003_600,
        None,
    )
    .expect_err("the client times out without the dictionary id");
    assert!(error.contains("stopped early"), "{error}");
}

#[test]
fn new_sync_chunks_at_the_negotiated_slice_size() {
    let dataset = dataset(41);
    let expected = files::stress(&dataset);
    for slice in [DEFAULT_SLICE_SIZE, 256_u16] {
        let burst = usize::from(slice) - PUSH_HEADER_LEN;
        let mut responder = FilesResponder::new(dataset.clone(), slice);
        let mut peer = ResponderPeer::new(&mut responder, false);
        let download = download_new_sync(
            &mut peer,
            "rrisqi_data.bin",
            0x10,
            1_700_000_000,
            1_700_003_600,
            None,
        )
        .expect("the stress file transfers");
        assert_eq!(download.data, expected, "slice {slice}");
        assert!(download.pushes >= 2, "slice {slice} needs several pushes");
        assert!(
            download.push_sizes.iter().all(|&size| size <= burst),
            "every push fits the burst size {burst}"
        );
        for block in &download.block_requests {
            let size = block
                .iter()
                .find(|(tag, _)| *tag == 0x03)
                .map(|(_, value)| int(value))
                .expect("block request size");
            assert!(size <= u32::from(slice), "slice {slice} block size");
        }
        assert!(download.completed);
    }
}

#[test]
fn old_workout_pdr_reply_has_no_file_id() {
    let dataset = dataset(41);
    let workout = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| workout.pdr_file_missing)
        .expect("the dataset keeps one PDR file missing");
    let pdr_name = format!("{}_pdr.bin", workout.number);
    let gps_name = format!("{}_gps.bin", workout.number);

    let mut responder = FilesResponder::new(dataset.clone(), DEFAULT_SLICE_SIZE);
    let mut peer = ResponderPeer::new(&mut responder, false);
    let reply = peer
        .answer(&request(0x2c, 0x01, init_request(&pdr_name, 0x12, None)))
        .into_iter()
        .next()
        .expect("2C/01 has a reply");
    let parsed = tlv(&reply.payload);
    assert_eq!(parsed.first(0x01).map(text), Some(pdr_name.clone()));
    assert!(
        parsed.first(0x03).is_none(),
        "the reply stops before the file id"
    );
    assert!(parsed.first(0x04).is_none());

    // The same workout's GPS file still downloads.
    let download = download_new_sync(
        &mut peer,
        &gps_name,
        0x11,
        1_700_000_000,
        1_700_003_600,
        None,
    )
    .expect("GPS still transfers");
    assert_eq!(download.data, files::gps(workout));
}

#[test]
fn old_sync_sleep_state_reports_a_packet_number_mismatch() {
    let dataset = dataset(41);
    let mut responder = FilesResponder::new(dataset.clone(), DEFAULT_SLICE_SIZE);

    let names = {
        let mut peer = ResponderPeer::new(&mut responder, false);
        let reply = peer
            .answer(&request(
                0x0a,
                0x01,
                Tlv::encode(&[
                    TlvField::new(0x02, vec![0x01]),
                    TlvField::new(
                        0x83,
                        Tlv::encode(&[
                            TlvField::new(0x04, 1_700_000_000_u32.to_be_bytes()),
                            TlvField::new(0x05, 1_700_003_600_u32.to_be_bytes()),
                        ]),
                    ),
                ]),
            ))
            .into_iter()
            .next()
            .expect("0A/01 has a reply");
        text(tlv(&reply.payload).first(0x01).expect("name list"))
    };
    assert_eq!(names, "sleep_state.bin;sleep_data.bin");

    let mut peer = ResponderPeer::new(&mut responder, false);
    let error = download_old_sync(&mut peer, 0x01, 1_700_000_000, 1_700_003_600)
        .expect_err("the legacy fallback fails");
    // Per-block numbering (`files.md`) restarts at zero, while the Swift client expects it to
    // continue, so the second block's first packet is rejected.
    assert!(error.contains("packet 0"), "{error}");
    assert!(error.contains("expected 2"), "{error}");
}

#[test]
fn old_sync_block_sizes_and_a_single_block_file() {
    let dataset = dataset(41);
    let mut responder = FilesResponder::new(dataset.clone(), DEFAULT_SLICE_SIZE);
    let mut peer = ResponderPeer::new(&mut responder, false);

    // The legacy session must be initialised before its files can be queried.
    let init = peer
        .answer(&request(
            0x0a,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x02, vec![0x01]),
                TlvField::new(
                    0x83,
                    Tlv::encode(&[
                        TlvField::new(0x04, 1_700_000_000_u32.to_be_bytes()),
                        TlvField::new(0x05, 1_700_003_600_u32.to_be_bytes()),
                    ]),
                ),
            ]),
        ))
        .into_iter()
        .next()
        .expect("0A/01 has a reply");
    assert_eq!(
        text(tlv(&init.payload).first(0x01).expect("name list")),
        "sleep_state.bin;sleep_data.bin"
    );

    let params = peer
        .answer(&request(
            0x0a,
            0x02,
            Tlv::encode(&[TlvField::new(0x06, vec![0x01])]),
        ))
        .into_iter()
        .next()
        .expect("0A/02 has a reply");
    let params = tlv(&params.payload);
    assert_eq!(
        params.first(0x03).map(int),
        Some(u32::from(LEGACY_BURST_SIZE))
    );
    assert_eq!(
        params.first(0x04).map(int),
        Some(u32::from(LEGACY_BLOCK_SIZE))
    );
    assert_eq!(
        params.first(0x05).map(int),
        Some(u32::from(FILE_TIMEOUT_SECONDS))
    );

    let raw = files::sleep_data(&dataset);
    assert!(
        raw.len() < usize::from(LEGACY_BLOCK_SIZE),
        "sleep_data fits one legacy block"
    );
    let info = peer
        .answer(&request(
            0x0a,
            0x03,
            Tlv::encode(&[TlvField::new(0x01, b"sleep_data.bin".to_vec())]),
        ))
        .into_iter()
        .next()
        .expect("0A/03 has a reply");
    assert_eq!(
        tlv(&info.payload).first(0x02).map(int),
        Some(raw.len() as u32)
    );

    let replies = peer.answer(&request(
        0x0a,
        0x04,
        Tlv::encode(&[
            TlvField::new(0x01, b"sleep_data.bin".to_vec()),
            TlvField::new(0x02, 0_u32.to_be_bytes()),
            TlvField::new(0x03, (raw.len() as u32).to_be_bytes()),
        ]),
    ));
    // `0A/04` replies `7F` OK and then pushes; only the pushes carry data.
    assert_eq!(replies[0].service, 0x0a);
    assert_eq!(replies[0].command, 0x04);
    assert_eq!(tlv(&replies[0].payload).first(0x7f).map(int), Some(100_000));
    let data: Vec<u8> = replies[1..]
        .iter()
        .filter(|message| message.command == 0x05)
        .flat_map(|message| message.payload[1..].to_vec())
        .collect();
    assert_eq!(data, raw);
    let numbers: Vec<u8> = replies[1..]
        .iter()
        .filter(|message| message.command == 0x05)
        .map(|message| message.payload[0])
        .collect();
    assert_eq!(numbers, vec![0, 1], "packets count from zero per block");
}

#[test]
fn new_sync_waits_for_the_file_complete_acknowledgement() {
    let dataset = dataset(41);
    let workout = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| !workout.gps_track.is_empty())
        .cloned()
        .expect("a workout with a GPS track");
    let name = format!("{}_gps.bin", workout.number);

    let mut responder = FilesResponder::new(dataset.clone(), DEFAULT_SLICE_SIZE);
    assert!(
        responder.completed().is_empty(),
        "a transfer is not complete before 2C/06"
    );

    let mut peer = ResponderPeer::new(&mut responder, false);
    download_new_sync(&mut peer, &name, 0x11, 1_700_000_000, 1_700_003_600, None)
        .expect("the GPS file transfers");
    std::mem::drop(peer);

    let completed = responder.completed();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0].name, name);
    assert!(completed[0].file_id.is_some(), "the file id is recorded");
    assert_eq!(completed[0].status, 1);
}

#[test]
fn ecg_is_served_only_when_enabled() {
    let dataset = dataset(41);
    let mut responder = FilesResponder::new(dataset.clone(), DEFAULT_SLICE_SIZE);
    let reply = {
        let mut peer = ResponderPeer::new(&mut responder, false);
        peer.answer(&request(
            0x2c,
            0x01,
            init_request("ecg_analysis_data.bin", 0x18, None),
        ))
        .into_iter()
        .next()
        .expect("2C/01 has a reply")
    };
    assert_eq!(
        common::result_code(&reply),
        Some(RESULT_NO_DATA),
        "the observed Fit 4 has no ECG"
    );

    let mut responder = responder.with_ecg(true);
    let mut peer = ResponderPeer::new(&mut responder, false);
    let download = download_new_sync(
        &mut peer,
        "ecg_analysis_data.bin",
        0x18,
        1_700_000_000,
        1_700_003_600,
        None,
    )
    .expect("ECG transfers when enabled");
    assert_eq!(download.data, files::ecg(&dataset));
    assert_eq!(&download.data[6..8], &[0x00, 0x00], "ECG version 0");
}

#[test]
fn unknown_files_and_uninitialised_blocks_have_no_data() {
    let dataset = dataset(41);
    let mut responder = FilesResponder::new(dataset, DEFAULT_SLICE_SIZE);
    let mut peer = ResponderPeer::new(&mut responder, false);

    let reply = peer
        .answer(&request(
            0x2c,
            0x01,
            init_request("made-up.bin", 0x10, None),
        ))
        .into_iter()
        .next()
        .expect("2C/01 has a reply");
    assert_eq!(common::result_code(&reply), Some(RESULT_NO_DATA));

    let pushes = peer.answer(&request(
        0x2c,
        0x04,
        Tlv::encode(&[
            TlvField::new(0x01, vec![9]),
            TlvField::new(0x02, 0_u32.to_be_bytes()),
            TlvField::new(0x03, 4_u32.to_be_bytes()),
        ]),
    ));
    assert!(pushes.is_empty(), "no pending file, no data");
    assert!(responder.completed().is_empty(), "nothing was acknowledged");
}

#[test]
fn a_zero_sized_block_request_yields_no_data() {
    let dataset = dataset(41);
    let mut responder = FilesResponder::new(dataset.clone(), DEFAULT_SLICE_SIZE);
    let mut peer = ResponderPeer::new(&mut responder, false);
    let (file_id, _) = init_file(&mut peer, "rrisqi_data.bin", 0x10, None);
    let pushes = peer.answer(&request(
        0x2c,
        0x04,
        Tlv::encode(&[
            TlvField::new(0x01, vec![file_id]),
            TlvField::new(0x02, 0_u32.to_be_bytes()),
            TlvField::new(0x03, 0_u32.to_be_bytes()),
        ]),
    ));
    assert!(pushes.is_empty());
}
