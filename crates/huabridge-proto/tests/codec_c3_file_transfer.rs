//! `2C`/`0A` file-transfer codecs and reassembly.
//!
//! The `data.file-transfer` fixture cases come from the frozen Swift exporter; the `0A` cases
//! are built from the tables in `docs/data/files.md` because no old-sync fixture exists.

use huabridge_test_fixtures::Case;
use serde_json::Value;

use huabridge_proto::codec::file_transfer::{
    DataBlock, FileTransferError, FileType, LegacyFileKind, LegacyParams, LegacyReassembly,
    Reassembly, ReassemblyProgress, SEQUENCE_DATA_DICTIONARY_ID, block_request, complete_request,
    info_request, init_request, legacy_block_request, legacy_complete_request, legacy_info_request,
    legacy_init_request, legacy_params_request, parse_data_block, parse_info_response,
    parse_init_response, parse_legacy_info_response, parse_legacy_init_response,
    parse_legacy_params_response,
};
use huabridge_proto::tlv::{Tlv, TlvField};

#[test]
fn loads_every_file_transfer_fixture_case() {
    let suite = huabridge_test_fixtures::load("data", "file-transfer");
    suite.assert_all(|case| match case.name.as_str() {
        "new-sync-download-two-pushes" => two_pushes(case),
        "new-sync-rejects-empty-file" => empty_file(case),
        "new-sync-rejects-wrong-file-id" => wrong_file_id(case),
        "new-sync-rejects-incomplete-transfer" => incomplete_transfer(case),
        other => Err(format!("unhandled fixture case {other}")),
    });
}

fn two_pushes(case: &Case) -> Result<(), String> {
    let init = parse_init_response(&case.hex_in("initPayloadHex")).map_err(debug)?;
    let info = parse_info_response(&case.hex_in("infoPayloadHex")).map_err(debug)?;
    assert_eq!(init.file_id, 0x10);
    assert_eq!(init.file_type, Some(FileType::Rri));
    assert_eq!(init.size, 6);
    assert_eq!(info.max_block_size, 6);
    assert_eq!(info.timeout_seconds, 3);
    assert_eq!(info.burst_size, 4);
    assert!(info.no_encrypt);

    let mut reassembly = Reassembly::new(init.file_id, init.size).map_err(debug)?;
    let chunks = [vec![0xaa, 0xbb, 0xcc], vec![0xdd, 0xee, 0xff]];
    let mut requests: Vec<Vec<TlvField>> = Vec::new();
    let mut completed: Option<Vec<u8>> = None;
    let block_limit = case.u64_in("blocks");
    let mut pushes = 0_u64;

    while !reassembly.is_complete() && pushes < block_limit {
        let offset = u32::try_from(reassembly.received()).map_err(debug)?;
        let size = u32::try_from(reassembly.remaining().min(info.max_block_size as usize))
            .map_err(debug)?;
        let request = block_request(
            init.file_id,
            init.file_type.ok_or("init file type must be known")?,
            offset,
            size,
            0,
        );
        requests.push(request.tlv().map_err(debug)?.fields().to_vec());
        let body = push_body(init.file_id, offset, &chunks[pushes as usize]);
        match reassembly.push(&body).map_err(debug)? {
            ReassemblyProgress::Complete(bytes) => completed = Some(bytes),
            ReassemblyProgress::Progress => {}
        }
        pushes += 1;
    }

    let expected_data = case.hex_out("dataHex");
    let bytes = completed.ok_or("fixture declares a complete transfer")?;
    assert_eq!(bytes, expected_data);
    assert_eq!(
        reassembly.finish().map_err(debug)?,
        expected_data.as_slice()
    );
    assert!(case.bool_out("completed"));

    let expected_requests = case
        .json_out("blockRequests")
        .as_array()
        .ok_or("blockRequests must be an array")?;
    assert_eq!(requests.len(), expected_requests.len());
    for (actual, expected) in requests.iter().zip(expected_requests) {
        assert_eq!(actual, &fields_from_json(expected));
    }

    let complete = complete_request(init.file_id);
    assert_eq!(complete.service, 0x2c);
    assert_eq!(complete.command, 0x06);
    let complete_tlv = complete.tlv().map_err(debug)?;
    assert_eq!(complete_tlv.first(0x01), Some([init.file_id].as_slice()));
    assert_eq!(complete_tlv.first(0x02), Some([0x01].as_slice()));
    Ok(())
}

fn empty_file(case: &Case) -> Result<(), String> {
    let init = parse_init_response(&case.hex_in("initPayloadHex")).map_err(debug)?;
    assert_eq!(init.size, 0);
    let error = Reassembly::new(init.file_id, init.size)
        .err()
        .ok_or("empty file must fail")?;
    assert_fixture_error(case, &error);
    Ok(())
}

fn wrong_file_id(case: &Case) -> Result<(), String> {
    let init = parse_init_response(&case.hex_in("initPayloadHex")).map_err(debug)?;
    let mut reassembly = Reassembly::new(init.file_id, init.size).map_err(debug)?;
    let pushed_file_id = u8::try_from(case.u64_in("pushFileId")).map_err(debug)?;
    let body = push_body(pushed_file_id, 0, &[0xaa, 0xbb, 0xcc]);
    let error = reassembly
        .push(&body)
        .err()
        .ok_or("wrong file id must fail")?;
    assert_fixture_error(case, &error);
    Ok(())
}

fn incomplete_transfer(case: &Case) -> Result<(), String> {
    let init = parse_init_response(&case.hex_in("initPayloadHex")).map_err(debug)?;
    let mut reassembly = Reassembly::new(init.file_id, init.size).map_err(debug)?;
    let pushes = case.u64_in("pushes");
    for index in 0..pushes {
        let offset = u32::try_from(reassembly.received()).map_err(debug)?;
        let body = push_body(init.file_id, offset, &[0xaa + index as u8; 3]);
        assert_eq!(
            reassembly.push(&body).map_err(debug)?,
            ReassemblyProgress::Progress
        );
    }
    let error = reassembly
        .finish()
        .err()
        .ok_or("short transfer must fail")?;
    assert_fixture_error(case, &error);
    Ok(())
}

#[test]
fn new_sync_messages_use_the_documented_layout() {
    let request = init_request(
        "sequence_data",
        FileType::SequenceData,
        1_700_000_000,
        1_700_003_600,
        SEQUENCE_DATA_DICTIONARY_ID,
    );
    assert_eq!(request.service, 0x2c);
    assert_eq!(request.command, 0x01);
    let tlv = request.tlv().must("valid request TLV");
    assert_eq!(tlv.first(0x01), Some(b"sequence_data".as_slice()));
    assert_eq!(tlv.first(0x02), Some([0x16].as_slice()));
    assert_eq!(tlv.first(0x05), Some(be(1_700_000_000).as_slice()));
    assert_eq!(tlv.first(0x06), Some(be(1_700_003_600).as_slice()));
    assert_eq!(
        tlv.first(0x0c),
        Some(be(SEQUENCE_DATA_DICTIONARY_ID).as_slice())
    );

    let plain = init_request(
        "rrisqi_data.bin",
        FileType::Rri,
        1_700_000_000,
        1_700_003_600,
        SEQUENCE_DATA_DICTIONARY_ID,
    );
    assert!(plain.tlv().must("valid TLV").first(0x0c).is_none());

    let info = info_request(0x10);
    assert_eq!(info.service, 0x2c);
    assert_eq!(info.command, 0x03);
    let info_tlv = Tlv::parse(&info.payload).must("valid TLV");
    assert_eq!(
        info_tlv.fields(),
        &[
            TlvField::new(0x01, vec![0x10]),
            TlvField::new(0x02, Vec::new()),
            TlvField::new(0x03, Vec::new()),
            TlvField::new(0x04, Vec::new()),
            TlvField::new(0x05, Vec::new()),
        ]
    );
}

#[test]
fn sequence_data_block_request_repeats_the_dictionary_id() {
    // The watch allocates the per-transfer file id (1, 2, …) in `2C/01`; the dictionary id is
    // decided by the *requested* file type, like `HuaweiFileDownloader.download`, so tag `04`
    // must be present even though the file id is not `0x16`.
    let request = block_request(
        1,
        FileType::SequenceData,
        0,
        0x1c,
        SEQUENCE_DATA_DICTIONARY_ID,
    );
    assert_eq!(request.service, 0x2c);
    assert_eq!(request.command, 0x04);
    let tlv = request.tlv().must("valid TLV");
    assert_eq!(tlv.first(0x01), Some([0x01].as_slice()));
    assert_eq!(tlv.first(0x02), Some(be(0).as_slice()));
    assert_eq!(tlv.first(0x03), Some(be(0x1c).as_slice()));
    assert_eq!(
        tlv.first(0x04),
        Some(be(SEQUENCE_DATA_DICTIONARY_ID).as_slice())
    );

    // A plain file never carries the tag, even if the caller has a dictionary id at hand.
    let plain = block_request(1, FileType::Rri, 0, 6, SEQUENCE_DATA_DICTIONARY_ID);
    assert!(plain.tlv().must("valid TLV").first(0x04).is_none());

    // Without a dictionary id the tag is omitted even for the sequence file.
    let no_dictionary = block_request(1, FileType::SequenceData, 0, 6, 0);
    assert!(no_dictionary.tlv().must("valid TLV").first(0x04).is_none());
}

#[test]
fn init_response_without_file_id_or_size_is_a_typed_error() {
    let without_id = Tlv::encode(&[TlvField::new(0x02, vec![0x10]), TlvField::new(0x04, be(6))]);
    assert_eq!(
        parse_init_response(&without_id),
        Err(FileTransferError::MissingFileId)
    );

    let without_size = Tlv::encode(&[
        TlvField::new(0x02, vec![0x10]),
        TlvField::new(0x03, vec![0x10]),
    ]);
    assert_eq!(
        parse_init_response(&without_size),
        Err(FileTransferError::MissingFileSize)
    );
}

#[test]
fn data_block_parses_the_documented_layout() {
    let body = push_body(0x10, 0x0102_0304, &[0xaa, 0xbb]);
    let block = parse_data_block(&body).must("valid block");
    assert_eq!(
        block,
        DataBlock {
            file_id: 0x10,
            offset: 0x0102_0304,
            unknown: 0,
            data: vec![0xaa, 0xbb],
        }
    );
    assert_eq!(
        parse_data_block(&[0x10, 0, 0, 0, 0]),
        Err(FileTransferError::BlockTooShort)
    );
}

#[test]
fn reassembly_rejects_out_of_order_duplicate_and_short_blocks() {
    let mut reassembly = Reassembly::new(0x10, 9).must("valid size");
    assert_eq!(
        reassembly.push(&push_body(0x10, 3, &[1, 2, 3])),
        Err(FileTransferError::OffsetMismatch {
            expected: 0,
            offset: 3,
        })
    );
    assert_eq!(
        reassembly.push(&[0x10, 0, 0, 0, 0]),
        Err(FileTransferError::BlockTooShort)
    );
    assert_eq!(
        reassembly.push(&push_body(0x11, 0, &[9])),
        Err(FileTransferError::FileMismatch)
    );
    assert_eq!(
        reassembly.push(&push_body(0x10, 0, &[])),
        Ok(ReassemblyProgress::Progress)
    );
    assert_eq!(reassembly.received(), 0);
    assert_eq!(
        reassembly.push(&push_body(0x10, 0, &[1, 2, 3])),
        Ok(ReassemblyProgress::Progress)
    );
    assert_eq!(
        reassembly.push(&push_body(0x10, 0, &[1, 2, 3])),
        Err(FileTransferError::DuplicateBlock {
            offset: 0,
            received: 3,
            expected: 9,
        })
    );
    assert_eq!(
        reassembly.push(&push_body(0x10, 6, &[4, 5, 6])),
        Err(FileTransferError::OffsetMismatch {
            expected: 3,
            offset: 6,
        })
    );
    // A block longer than the request is truncated to the missing bytes.
    assert_eq!(
        reassembly.push(&push_body(0x10, 3, &[4, 5, 6, 7])),
        Ok(ReassemblyProgress::Progress)
    );
    assert_eq!(reassembly.received(), 7);
    assert_eq!(
        reassembly.push(&push_body(0x10, 7, &[8, 9, 10])),
        Ok(ReassemblyProgress::Complete(vec![
            1, 2, 3, 4, 5, 6, 7, 8, 9
        ]))
    );
    assert!(reassembly.is_complete());
    assert_eq!(
        reassembly.push(&push_body(0x10, 9, &[])),
        Err(FileTransferError::AlreadyComplete)
    );
    assert_eq!(
        reassembly.finish().must("complete file"),
        &[1, 2, 3, 4, 5, 6, 7, 8, 9]
    );
}

#[test]
fn reassembly_rejects_zero_and_negative_sizes() {
    assert_eq!(
        Reassembly::new(0x10, 0).err(),
        Some(FileTransferError::NoData)
    );
    assert_eq!(
        Reassembly::new(0x10, 0xffff_ffff).err(),
        Some(FileTransferError::InvalidSize(0xffff_ffff))
    );
    assert_eq!(
        LegacyReassembly::new("sleep_state.bin", 0xffff_ffff).err(),
        Some(FileTransferError::InvalidSize(0xffff_ffff))
    );
}

#[test]
fn legacy_requests_match_the_documented_layout() {
    let sleep =
        legacy_init_request(FileType::SleepState, 1_700_000_000, 1_700_003_600).must("sleep init");
    assert_eq!(sleep.service, 0x0a);
    assert_eq!(sleep.command, 0x01);
    let tlv = sleep.tlv().must("valid TLV");
    assert_eq!(tlv.first(0x02), Some([0x01].as_slice()));
    let window = Tlv::parse(tlv.first(0x83).must("83 window")).must("window TLV");
    assert_eq!(window.first(0x04), Some(be(1_700_000_000).as_slice()));
    assert_eq!(window.first(0x05), Some(be(1_700_003_600).as_slice()));

    let rri = legacy_init_request(FileType::Rri, 1_700_000_000, 1_700_003_600).must("RRI init");
    let tlv = rri.tlv().must("valid TLV");
    assert_eq!(tlv.first(0x02), Some([0x04].as_slice()));
    let window = Tlv::parse(tlv.first(0x8f).must("8f window")).must("window TLV");
    assert_eq!(window.first(0x10), Some(be(1_700_000_000).as_slice()));
    assert_eq!(window.first(0x11), Some(be(1_700_003_600).as_slice()));

    assert_eq!(
        legacy_init_request(FileType::Gps, 0, 1),
        Err(FileTransferError::UnsupportedLegacyFileType(FileType::Gps))
    );

    assert_eq!(
        legacy_params_request(LegacyFileKind::Sleep).payload,
        vec![0x06, 0x01, 0x01]
    );
    assert_eq!(
        legacy_params_request(LegacyFileKind::Rri).payload,
        vec![0x06, 0x01, 0x04]
    );
    assert_eq!(
        legacy_params_request(LegacyFileKind::Gps).payload,
        vec![0x06, 0x01, 0x02, 0x07, 0x01, 0x03]
    );

    let info = legacy_info_request("sleep_state.bin");
    assert_eq!(info.service, 0x0a);
    assert_eq!(info.command, 0x03);
    assert_eq!(
        info.payload,
        Tlv::encode(&[TlvField::new(0x01, b"sleep_state.bin".to_vec())])
    );

    let block = legacy_block_request("sleep_state.bin", 4, 2);
    assert_eq!(block.service, 0x0a);
    assert_eq!(block.command, 0x04);
    assert_eq!(
        block.payload,
        Tlv::encode(&[
            TlvField::new(0x01, b"sleep_state.bin".to_vec()),
            TlvField::new(0x02, be(4)),
            TlvField::new(0x03, be(2)),
        ])
    );

    let complete = legacy_complete_request();
    assert_eq!(complete.service, 0x0a);
    assert_eq!(complete.command, 0x06);
    assert_eq!(complete.payload, vec![0x06, 0x01, 0x01]);
}

#[test]
fn legacy_responses_use_the_swift_defaults() {
    let names = Tlv::encode(&[TlvField::new(
        0x01,
        b"sleep_state.bin;sleep_data.bin".to_vec(),
    )]);
    assert_eq!(
        parse_legacy_init_response(&names).must("names"),
        vec!["sleep_state.bin", "sleep_data.bin"]
    );
    let empty = Tlv::encode(&[TlvField::new(0x01, Vec::new())]);
    assert!(parse_legacy_init_response(&empty).must("empty").is_empty());

    let defaults = Tlv::encode(&[TlvField::new(0x01, vec![0x00])]);
    assert_eq!(
        parse_legacy_params_response(&defaults).must("params"),
        LegacyParams {
            max_block_size: 4096,
            timeout_seconds: 5,
        }
    );
    let announced = Tlv::encode(&[
        TlvField::new(0x04, vec![0x10, 0x00]),
        TlvField::new(0x05, vec![0x01]),
    ]);
    assert_eq!(
        parse_legacy_params_response(&announced).must("params"),
        LegacyParams {
            max_block_size: 4096,
            timeout_seconds: 3,
        }
    );

    let info = Tlv::encode(&[TlvField::new(0x02, be(6))]);
    assert_eq!(parse_legacy_info_response(&info).must("size"), 6);
    assert_eq!(
        parse_legacy_info_response(&Tlv::encode(&[])).must("missing size"),
        0
    );
}

#[test]
fn legacy_sleep_state_transfer_accepts_the_first_packet_number() {
    // Some firmware starts at 1 (Swift comment in HuaweiFileDownloader.downloadLegacy).
    let mut reassembly = LegacyReassembly::new("sleep_state.bin", 6).must("valid");
    assert_eq!(
        reassembly.push(&[0x01, 1, 2, 3]),
        Ok(ReassemblyProgress::Progress)
    );
    assert_eq!(
        reassembly.push(&[0x02, 4, 5, 6]),
        Ok(ReassemblyProgress::Complete(vec![1, 2, 3, 4, 5, 6]))
    );
    assert_eq!(reassembly.name(), "sleep_state.bin");
    assert!(reassembly.is_complete());
}

#[test]
fn legacy_packet_number_mismatch_is_a_typed_error() {
    // The Fit 4 sleep_state.bin failure: the packet number does not follow the previous one.
    let mut reassembly = LegacyReassembly::new("sleep_state.bin", 6).must("valid");
    assert_eq!(
        reassembly.push(&[0x00, 1, 2, 3]),
        Ok(ReassemblyProgress::Progress)
    );
    let error = reassembly
        .push(&[0x00, 4, 5, 6])
        .must_err("packet 0 after 0 must fail");
    assert_eq!(
        error,
        FileTransferError::PacketNumberMismatch {
            expected: 1,
            received: 0,
        }
    );
    assert_eq!(error.to_string(), "The watch sent packet 0, expected 1.");
}

#[test]
fn legacy_short_pushes_do_not_discard_collected_bytes() {
    let mut reassembly = LegacyReassembly::new("sleep_state.bin", 4).must("valid");
    assert_eq!(reassembly.push(&[]), Ok(ReassemblyProgress::Progress));
    assert_eq!(reassembly.push(&[0x09]), Ok(ReassemblyProgress::Progress));
    assert_eq!(reassembly.received(), 0);
    assert_eq!(
        reassembly.push(&[0x0a, 0xaa]),
        Ok(ReassemblyProgress::Progress)
    );
    assert_eq!(reassembly.received(), 1);
    // Old sync keeps a short file partial, like the Swift reader.
    assert_eq!(reassembly.bytes(), &[0xaa]);
    assert!(!reassembly.is_complete());
}

fn push_body(file_id: u8, offset: u32, data: &[u8]) -> Vec<u8> {
    let mut body = vec![file_id];
    body.extend_from_slice(&offset.to_be_bytes());
    body.push(0);
    body.extend_from_slice(data);
    body
}

fn be(value: u32) -> Vec<u8> {
    value.to_be_bytes().to_vec()
}

fn fields_from_json(value: &Value) -> Vec<TlvField> {
    value
        .as_array()
        .must("field list")
        .iter()
        .map(|field| {
            let tag = u8::try_from(field["tag"].as_u64().must("tag")).must("one byte");
            let value =
                hex::decode(field["valueHex"].as_str().must("valueHex")).must("valid fixture hex");
            TlvField::new(tag, value)
        })
        .collect()
}

fn assert_fixture_error(case: &Case, error: &FileTransferError) {
    let expected = case.json_out("error");
    let kind = expected["kind"].as_str().must("error kind");
    let description = expected["description"].as_str().must("description");
    assert_eq!(error_kind(error), kind, "error kind mismatch");
    assert_eq!(error.to_string(), description, "error description mismatch");
}

fn error_kind(error: &FileTransferError) -> &'static str {
    match error {
        FileTransferError::MissingFileId => "missingFileId",
        FileTransferError::MissingFileSize => "missingFileSize",
        FileTransferError::Malformed { .. } => "malformed",
        FileTransferError::NoData => "noData",
        FileTransferError::InvalidSize(_) => "invalidSize",
        FileTransferError::Incomplete { .. } => "incomplete",
        FileTransferError::FileMismatch => "fileMismatch",
        FileTransferError::OffsetMismatch { .. } => "offsetMismatch",
        FileTransferError::DuplicateBlock { .. } => "duplicateBlock",
        FileTransferError::BlockTooShort => "blockTooShort",
        FileTransferError::ZeroBlockSize => "zeroBlockSize",
        FileTransferError::PacketNumberMismatch { .. } => "packetNumberMismatch",
        FileTransferError::UnsupportedLegacyFileType(_) => "unsupportedLegacyFileType",
        FileTransferError::AlreadyComplete => "alreadyComplete",
        FileTransferError::WatchError { .. } => "watchError",
    }
}

fn debug(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// Test-only extraction that keeps `unwrap`/`expect` out of the integration-test crate.
trait Must<T> {
    fn must(self, what: &str) -> T;
}

impl<T> Must<T> for Option<T> {
    fn must(self, what: &str) -> T {
        match self {
            Some(value) => value,
            None => fail(what),
        }
    }
}

impl<T, E: std::fmt::Display> Must<T> for Result<T, E> {
    fn must(self, what: &str) -> T {
        match self {
            Ok(value) => value,
            Err(error) => fail(&format!("{what}: {error}")),
        }
    }
}

trait MustErr<E> {
    fn must_err(self, what: &str) -> E;
}

impl<T: std::fmt::Debug, E> MustErr<E> for Result<T, E> {
    fn must_err(self, what: &str) -> E {
        match self {
            Ok(value) => fail(&format!("{what}: unexpected {value:?}")),
            Err(error) => error,
        }
    }
}

/// Fails the test without using the `panic!` macro, which the workspace lints deny outside
/// `#[cfg(test)]` modules.
fn fail(message: &str) -> ! {
    assert!(message.is_empty(), "{message}");
    std::process::abort()
}
