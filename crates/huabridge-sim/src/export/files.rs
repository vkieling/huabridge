//! The files area: complete `2C` and legacy `0A` transfers, one case per request.

use serde_json::Value;

use huabridge_proto::message::Message;
use huabridge_proto::tlv::{Tlv, TlvField};

use crate::areas::{be_int, files::PUSH_HEADER_LEN};
use crate::dataset::{SimDataset, WorkoutTruth};
use crate::engine::SimWatch;
use crate::generate::files as generate;

use super::ExportError;
use super::client::{ExportClient, request_case};
use super::requests::activity_window;

/// One file the suite transfers over the new (`0x2C`) sync path.
struct FileSpec {
    /// Case-name prefix, for example `file` or `gps-8`.
    label: String,
    /// Name the watch sees in `2C/01` and `0A/03`.
    name: String,
    /// File type byte.
    type_code: u8,
    /// Dictionary id only `sequence_data` carries.
    dict_id: Option<u32>,
    since: u32,
    until: u32,
}

impl FileSpec {
    fn new(label: impl Into<String>, name: impl Into<String>, type_code: u8) -> Self {
        Self {
            label: label.into(),
            name: name.into(),
            type_code,
            dict_id: None,
            since: 0,
            until: 0,
        }
    }

    fn window(mut self, since: u32, until: u32) -> Self {
        self.since = since;
        self.until = until;
        self
    }

    fn dict_id(mut self, dict_id: u32) -> Self {
        self.dict_id = Some(dict_id);
        self
    }
}

/// Every exported file transfer, with all blocks.
///
/// `HuaweiFileDownloader.download` asks for `min(remaining, maxBlockSize)` bytes per `2C/04`,
/// where the block size comes from the `2C/03` reply (1022 on the Fit 4). The export follows that
/// loop and records one case per block, so a reader can reassemble and hash the whole file.
pub(super) fn files_cases(
    watch: &mut SimWatch,
    client: &mut ExportClient,
    dataset: &SimDataset,
) -> Result<Vec<Value>, ExportError> {
    let mut cases = Vec::new();

    let sequence = generate::sequence_data(dataset);
    cases.extend(new_sync_file(
        watch,
        client,
        FileSpec::new("file", "sequence_data", 0x16)
            .dict_id(dataset.tru_sleep.dict_id)
            .window(
                dataset
                    .tru_sleep
                    .records
                    .first()
                    .map_or(0, |record| record.start),
                dataset
                    .tru_sleep
                    .records
                    .last()
                    .map_or(0, |record| record.end),
            ),
        &sequence,
    )?);

    let stress = generate::stress(dataset);
    let (activity_since, activity_until) = activity_window(dataset);
    cases.extend(new_sync_file(
        watch,
        client,
        FileSpec::new("stress", "rrisqi_data.bin", 0x10).window(activity_since, activity_until),
        &stress,
    )?);

    for workout in tracked_workouts(dataset) {
        let gps = generate::gps(workout);
        cases.extend(new_sync_file(
            watch,
            client,
            FileSpec::new(
                format!("gps-{}", workout.number),
                format!("{}_gps.bin", workout.number),
                0x11,
            )
            .window(workout.start, workout.end),
            &gps,
        )?);
        if workout.pdr_file_missing || workout.pdr_track.is_empty() {
            continue;
        }
        let pdr = generate::pdr(workout);
        cases.extend(new_sync_file(
            watch,
            client,
            FileSpec::new(
                format!("pdr-{}", workout.number),
                format!("{}_pdr.bin", workout.number),
                0x12,
            )
            .window(workout.start, workout.end),
            &pdr,
        )?);
    }

    let sleep_state = generate::sleep_state(dataset);
    let sleep_data = generate::sleep_data(dataset);
    cases.extend(legacy_cases(
        watch,
        client,
        dataset
            .tru_sleep
            .records
            .first()
            .map_or(0, |record| record.start),
        dataset
            .tru_sleep
            .records
            .last()
            .map_or(0, |record| record.end),
        &[
            ("sleep-state", "sleep_state.bin", sleep_state.as_slice()),
            ("sleep-data", "sleep_data.bin", sleep_data.as_slice()),
        ],
    )?);

    Ok(cases)
}

/// The workouts the suite transfers GPS and PDR for: the longest track plus the first, so one
/// file spans many blocks and every block is exercised for at least two workouts.
fn tracked_workouts(dataset: &SimDataset) -> Vec<&WorkoutTruth> {
    let mut selected: Vec<&WorkoutTruth> = Vec::new();
    if let Some(longest) = dataset
        .workouts
        .workouts
        .iter()
        .filter(|workout| !workout.gps_track.is_empty())
        .max_by_key(|workout| workout.gps_track.len())
    {
        selected.push(longest);
    }
    if let Some(first) = dataset
        .workouts
        .workouts
        .iter()
        .find(|workout| !workout.gps_track.is_empty())
        && !selected
            .iter()
            .any(|workout| workout.number == first.number)
    {
        selected.push(first);
    }
    selected
}

/// Drives one complete `2C` transfer and records init, info, every block and complete.
fn new_sync_file(
    watch: &mut SimWatch,
    client: &mut ExportClient,
    spec: FileSpec,
    data: &[u8],
) -> Result<Vec<Value>, ExportError> {
    let mut cases = Vec::new();
    let mut init_fields = vec![
        TlvField::new(0x01, spec.name.as_bytes().to_vec()),
        TlvField::new(0x02, vec![spec.type_code]),
        TlvField::new(0x05, spec.since.to_be_bytes()),
        TlvField::new(0x06, spec.until.to_be_bytes()),
    ];
    if let Some(dict_id) = spec.dict_id {
        init_fields.push(TlvField::new(0x0c, dict_id.to_be_bytes()));
    }
    let (case, replies) = exchange_case(
        watch,
        client,
        &format!("{}-init", spec.label),
        0x2c,
        0x01,
        Tlv::encode(&init_fields),
    )?;
    cases.push(case);
    let init = first_tlv(&replies);
    let file_id = init
        .as_ref()
        .and_then(|tlv| tlv.first(0x03))
        .and_then(be_int)
        .unwrap_or(1);
    let size = init
        .as_ref()
        .and_then(|tlv| tlv.first(0x04))
        .and_then(be_int)
        .unwrap_or(0);
    if usize::try_from(size).ok() != Some(data.len()) {
        return Err(ExportError::Closed(format!(
            "{} init reported {size} bytes, generated {}",
            spec.name,
            data.len()
        )));
    }

    let (case, replies) = exchange_case(
        watch,
        client,
        &format!("{}-info", spec.label),
        0x2c,
        0x03,
        Tlv::encode(&[
            TlvField::new(0x01, vec![u8::try_from(file_id).unwrap_or(1)]),
            TlvField::new(0x02, Vec::new()),
            TlvField::new(0x03, Vec::new()),
            TlvField::new(0x04, Vec::new()),
            TlvField::new(0x05, Vec::new()),
        ]),
    )?;
    cases.push(case);
    let info = first_tlv(&replies);
    let block_size = info
        .as_ref()
        .and_then(|tlv| tlv.first(0x04))
        .and_then(be_int)
        .filter(|size| *size > 0)
        .unwrap_or_else(|| u32::from(watch.slice_size()));

    let mut offset = 0_usize;
    let mut index = 0_usize;
    while offset < data.len() {
        let want = usize::try_from(block_size)
            .unwrap_or(usize::MAX)
            .min(data.len() - offset);
        let mut fields = vec![
            TlvField::new(0x01, vec![u8::try_from(file_id).unwrap_or(1)]),
            TlvField::new(
                0x02,
                be32(u32::try_from(offset).unwrap_or(u32::MAX)).to_vec(),
            ),
            TlvField::new(0x03, be32(u32::try_from(want).unwrap_or(u32::MAX)).to_vec()),
        ];
        if let Some(dict_id) = spec.dict_id {
            fields.push(TlvField::new(0x04, dict_id.to_be_bytes()));
        }
        let (case, replies) = exchange_case(
            watch,
            client,
            &format!("{}-block-{index:03}", spec.label),
            0x2c,
            0x04,
            Tlv::encode(&fields),
        )?;
        cases.push(case);
        let chunk = push_bytes(&replies, 0x2c, PUSH_HEADER_LEN);
        if chunk != data[offset..offset + want] {
            return Err(ExportError::Closed(format!(
                "{} block {index} did not reassemble",
                spec.name
            )));
        }
        offset += want;
        index += 1;
    }

    let (case, _) = exchange_case(
        watch,
        client,
        &format!("{}-complete", spec.label),
        0x2c,
        0x06,
        Tlv::encode(&[
            TlvField::new(0x01, vec![u8::try_from(file_id).unwrap_or(1)]),
            TlvField::new(0x02, vec![0x01]),
        ]),
    )?;
    cases.push(case);
    Ok(cases)
}

/// Drives one complete legacy (`0x0A`) transfer for every name the watch offers.
///
/// The responder numbers `0A/05` packets from zero per block (docs/data/files.md), so the exported
/// second block starts at zero again even though the Swift reader expects the number to keep
/// growing. That is the observed Fit 4 failure, not an export shortcut.
fn legacy_cases(
    watch: &mut SimWatch,
    client: &mut ExportClient,
    since: u32,
    until: u32,
    files: &[(&str, &str, &[u8])],
) -> Result<Vec<Value>, ExportError> {
    let mut cases = Vec::new();
    let (case, _) = exchange_case(
        watch,
        client,
        "legacy-init",
        0x0a,
        0x01,
        Tlv::encode(&[
            TlvField::new(0x02, vec![0x01]),
            TlvField::new(
                0x83,
                Tlv::encode(&[
                    TlvField::new(0x04, since.to_be_bytes()),
                    TlvField::new(0x05, until.to_be_bytes()),
                ]),
            ),
        ]),
    )?;
    cases.push(case);

    let (case, replies) = exchange_case(
        watch,
        client,
        "legacy-parameters",
        0x0a,
        0x02,
        Tlv::encode(&[TlvField::new(0x06, vec![0x01])]),
    )?;
    cases.push(case);
    let parameters = first_tlv(&replies);
    let block_size = parameters
        .as_ref()
        .and_then(|tlv| tlv.first(0x04))
        .and_then(be_int)
        .filter(|size| *size > 0)
        .unwrap_or(256);

    for (label, name, data) in files {
        let (case, replies) = exchange_case(
            watch,
            client,
            &format!("legacy-{label}-info"),
            0x0a,
            0x03,
            Tlv::encode(&[TlvField::new(0x01, name.as_bytes().to_vec())]),
        )?;
        cases.push(case);
        let info = first_tlv(&replies);
        let size = info
            .as_ref()
            .and_then(|tlv| tlv.first(0x02))
            .and_then(be_int)
            .unwrap_or(0);
        if usize::try_from(size).ok() != Some(data.len()) {
            return Err(ExportError::Closed(format!(
                "{name} info reported {size} bytes, generated {}",
                data.len()
            )));
        }

        let mut offset = 0_usize;
        let mut index = 0_usize;
        while offset < data.len() {
            let want = usize::try_from(block_size)
                .unwrap_or(usize::MAX)
                .min(data.len() - offset);
            let (case, replies) = exchange_case(
                watch,
                client,
                &format!("legacy-{label}-block-{index:03}"),
                0x0a,
                0x04,
                Tlv::encode(&[
                    TlvField::new(0x01, name.as_bytes().to_vec()),
                    TlvField::new(
                        0x02,
                        be32(u32::try_from(offset).unwrap_or(u32::MAX)).to_vec(),
                    ),
                    TlvField::new(0x03, be32(u32::try_from(want).unwrap_or(u32::MAX)).to_vec()),
                ]),
            )?;
            cases.push(case);
            let chunk = push_bytes(&replies, 0x0a, 1);
            if chunk != data[offset..offset + want] {
                return Err(ExportError::Closed(format!(
                    "{name} block {index} did not reassemble"
                )));
            }
            offset += want;
            index += 1;
        }

        let (case, _) = exchange_case(
            watch,
            client,
            &format!("legacy-{label}-complete"),
            0x0a,
            0x06,
            Tlv::encode(&[TlvField::new(0x06, vec![0x01])]),
        )?;
        cases.push(case);
    }
    Ok(cases)
}

/// Sends one request, records its case and returns the decrypted replies.
fn exchange_case(
    watch: &mut SimWatch,
    client: &mut ExportClient,
    name: &str,
    service: u8,
    command: u8,
    payload: Vec<u8>,
) -> Result<(Value, Vec<Message>), ExportError> {
    let request = Message::new(service, command, payload);
    let replies = client.exchange(watch, &request, name)?;
    Ok((request_case(name, &request, &replies), replies))
}

/// Parses the first reply's payload when it is a TLV body.
fn first_tlv(replies: &[Message]) -> Option<Tlv> {
    replies
        .first()
        .and_then(|reply| Tlv::parse(&reply.payload).ok())
}

/// Concatenates the data pushes of one reply batch, dropping each push's header.
fn push_bytes(replies: &[Message], service: u8, header: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    for reply in replies
        .iter()
        .filter(|reply| reply.service == service && reply.command == 0x05)
    {
        if reply.payload.len() > header {
            bytes.extend_from_slice(&reply.payload[header..]);
        }
    }
    bytes
}

fn be32(value: u32) -> [u8; 4] {
    value.to_be_bytes()
}
