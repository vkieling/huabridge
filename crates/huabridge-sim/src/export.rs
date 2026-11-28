//! Fixture export from the simulator. Lane S3.
//!
//! `huabridge-sim-helper export --out <dir>` writes one Phase 0b-style suite per area
//! (`fixtures/sim/<area>.json`). Each suite carries the dataset ground truth as its first case and
//! then, for every documented request of that area, the **decrypted** request payload and the
//! decrypted response payloads the virtual watch produced.
//!
//! The traffic runs through the same [`SimWatch`] the CLI and the helper use, including the
//! transaction envelope, so lane K can replay a request and compare the plaintext reply against
//! the client parser without a watch. The handshake itself is not exported: the S1 fixtures under
//! `fixtures/auth/` already record it byte for byte.
//!
//! Output is deterministic for a fixed seed and clock: the watch's randomness comes from
//! [`SeededRandom`], the export key is a fixed fake constant and no wall-clock value is read.

use std::path::Path;

use serde_json::{Value, json};
use thiserror::Error;

use huabridge_proto::ProtoError;
use huabridge_proto::crypto::envelope::{EnvelopeCipher, EnvelopeError, is_encrypted_envelope};
use huabridge_proto::crypto::primitives::sha256;
use huabridge_proto::crypto::random::SeededRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::policy::Area;
use huabridge_proto::tlv::{Tlv, TlvField};

use crate::areas::other;
use crate::areas::p2p;
use crate::areas::{be_int, files::PUSH_HEADER_LEN};
use crate::dataset::{KNOWN_SERVICES, SimDataset, TruSleepValue, WorkoutTruth, known_commands};
use crate::engine::{EngineError, SimConfig, SimWatch};
use crate::generate::files as generate;

/// Envelope key the export uses on both ends. Obviously fake.
pub const EXPORT_KEY: [u8; 32] = [0x6b; 32];
/// Fixture schema version, matching `fixtures/README.md` and the loader.
pub const EXPORT_SCHEMA: u32 = 1;
/// File name suffix.
pub const EXPORT_SUFFIX: &str = ".json";
/// Value that identifies the generator in every suite.
pub const GENERATED_BY: &str = "huabridge-sim-helper export";

/// One exported suite file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedFile {
    /// File name inside the output directory, for example `activity.json`.
    pub name: String,
    /// Compact JSON content, newline-terminated.
    pub json: String,
    /// Number of cases in the file, including the dataset case.
    pub cases: usize,
}

/// Result of writing a directory of suites.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportReport {
    /// Files written, in area order.
    pub files: Vec<String>,
    /// Total cases across every file.
    pub cases: usize,
}

/// The export could not be produced.
#[derive(Debug, Error)]
pub enum ExportError {
    /// The output directory or file could not be written.
    #[error("cannot write {path}: {source}")]
    Io {
        /// Path that failed.
        path: String,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A suite could not be serialised.
    #[error("cannot serialise {file}: {source}")]
    Json {
        /// File being serialised.
        file: String,
        /// Underlying serialisation error.
        #[source]
        source: serde_json::Error,
    },
    /// The frame codec rejected a request or reply.
    #[error("frame codec: {0}")]
    Frame(#[from] ProtoError),
    /// The transaction envelope rejected a payload.
    #[error("transaction envelope: {0}")]
    Envelope(#[from] EnvelopeError),
    /// The engine refused a request during the export.
    #[error("engine: {0}")]
    Engine(#[from] EngineError),
    /// The virtual watch closed the link mid-export.
    #[error("the virtual watch closed the link during {0}")]
    Closed(String),
}

/// Builds every suite in memory, in area order.
///
/// # Errors
///
/// As [`write`]: an engine or codec failure while serving one request.
pub fn documents(config: &SimConfig) -> Result<Vec<ExportedFile>, ExportError> {
    Area::ALL
        .into_iter()
        .map(|area| file_for_area(config, area))
        .collect()
}

/// Writes every suite into `directory`, creating it when needed.
///
/// # Errors
///
/// [`ExportError::Io`] when a directory or file cannot be written, plus everything
/// [`documents`] can return.
pub fn write(config: &SimConfig, directory: &Path) -> Result<ExportReport, ExportError> {
    std::fs::create_dir_all(directory).map_err(|source| ExportError::Io {
        path: directory.display().to_string(),
        source,
    })?;
    let files = documents(config)?;
    let mut report = ExportReport {
        files: Vec::with_capacity(files.len()),
        cases: 0,
    };
    for file in &files {
        let path = directory.join(&file.name);
        std::fs::write(&path, file.json.as_bytes()).map_err(|source| ExportError::Io {
            path: path.display().to_string(),
            source,
        })?;
        report.cases += file.cases;
        report.files.push(file.name.clone());
    }
    Ok(report)
}

/// One named request an area suite replays.
struct AreaRequest {
    name: &'static str,
    message: Message,
}

impl AreaRequest {
    fn new(name: &'static str, service: u8, command: u8, payload: impl Into<Vec<u8>>) -> Self {
        Self {
            name,
            message: Message::new(service, command, payload),
        }
    }
}

/// Client side of the export: seals requests exactly as a session would.
struct ExportClient {
    cipher: EnvelopeCipher,
    random: SeededRandom,
    decoder: FrameDecoder,
    slice: u16,
}

impl ExportClient {
    fn new(config: &SimConfig) -> Result<Self, ExportError> {
        Ok(Self {
            cipher: EnvelopeCipher::new(
                EXPORT_KEY.to_vec(),
                0,
                config.link_parameters.support_type,
                0,
            )?,
            random: SeededRandom::from_u64(config.seed ^ 0x0e0e_0e0e_0e0e_0e0e),
            decoder: FrameDecoder::new(),
            slice: config.link_parameters.slice_size,
        })
    }

    /// Sends one request through the envelope and returns the decrypted reply batch.
    fn exchange(
        &mut self,
        watch: &mut SimWatch,
        request: &Message,
        name: &str,
    ) -> Result<Vec<Message>, ExportError> {
        let sealed = self.cipher.seal(&request.payload, &self.random)?;
        let outbound = Message::new(request.service, request.command, sealed);
        let mut replies = Vec::new();
        for frame in encode_frames(&outbound, self.slice)? {
            let output = watch.receive(&frame)?;
            if output.closed {
                return Err(ExportError::Closed(name.to_owned()));
            }
            replies.extend(self.decoder.push(&output.bytes)?);
        }
        replies
            .into_iter()
            .map(|reply| {
                if is_encrypted_envelope(&reply.payload) {
                    Ok(Message::new(
                        reply.service,
                        reply.command,
                        self.cipher.open(&reply.payload)?,
                    ))
                } else {
                    Ok(reply)
                }
            })
            .collect()
    }
}

fn file_for_area(config: &SimConfig, area: Area) -> Result<ExportedFile, ExportError> {
    let mut watch = SimWatch::with_session(config.clone(), &EXPORT_KEY)?;
    let mut client = ExportClient::new(config)?;
    let dataset = watch.dataset().clone();

    let mut cases = vec![json!({
        "name": format!("{}-dataset", area.name()),
        "source": "huabridge-sim dataset",
        "input": {
            "seed": config.seed,
            "now": config.now.to_rfc3339(),
            "scenario": config.scenario.name(),
        },
        "expected": dataset_truth(area, &dataset),
    })];

    if area == Area::Files {
        // The file areas depend on their own replies (file id, block size), so they drive a real
        // transfer instead of replaying one request at a time.
        cases.extend(files_cases(&mut watch, &mut client, &dataset)?);
    } else {
        for request in area_requests(area, &dataset) {
            let replies = client.exchange(&mut watch, &request.message, request.name)?;
            cases.push(request_case(request.name, &request.message, &replies));
        }
    }

    let suite = format!("sim.{}", area.name());
    let document = json!({
        "schema": EXPORT_SCHEMA,
        "suite": suite,
        "generatedBy": GENERATED_BY,
        "cases": cases,
    });
    let name = format!("{}{EXPORT_SUFFIX}", area.name());
    // Compact output keeps the committed clone small; `activity.json` alone is megabytes of hex.
    // Loaders parse JSON structurally, and the drift test compares these exact bytes.
    let mut text = serde_json::to_string(&document).map_err(|source| ExportError::Json {
        file: name.clone(),
        source,
    })?;
    text.push('\n');
    let count = document["cases"].as_array().map_or(0, std::vec::Vec::len);
    Ok(ExportedFile {
        name,
        json: text,
        cases: count,
    })
}

/// One exported request and the decrypted reply batch the virtual watch produced.
fn request_case(name: &str, request: &Message, replies: &[Message]) -> Value {
    json!({
        "name": name,
        "source": "huabridge-sim engine (decrypted)",
        "input": {
            "service": request.service,
            "command": request.command,
            "payloadHex": hex::encode(&request.payload),
            "encrypted": true,
        },
        "expected": {
            "services": replies.iter().map(|reply| reply.service).collect::<Vec<_>>(),
            "commands": replies.iter().map(|reply| reply.command).collect::<Vec<_>>(),
            "payloadsHex": replies.iter().map(|reply| hex::encode(&reply.payload)).collect::<Vec<_>>(),
        },
    })
}

/// The documented requests of one area, in the order a reader sends them.
fn area_requests(area: Area, dataset: &SimDataset) -> Vec<AreaRequest> {
    match area {
        Area::Capabilities => capabilities_requests(dataset),
        Area::Device => device_requests(),
        Area::Activity => activity_requests(dataset),
        Area::Sleep => sleep_requests(dataset),
        Area::Workouts => workouts_requests(dataset),
        Area::Alarms => vec![
            AreaRequest::new("event-alarms", 0x08, 0x03, Tlv::encode_empty_tags(&[0x01])),
            AreaRequest::new("smart-alarm", 0x08, 0x04, Tlv::encode_empty_tags(&[0x01])),
        ],
        Area::Watchfaces => watchface_requests(),
        Area::Apps => vec![
            AreaRequest::new(
                "app-parameters",
                0x2a,
                0x06,
                Tlv::encode_empty_tags(&[0x81]),
            ),
            AreaRequest::new(
                "installed-apps",
                0x2a,
                0x03,
                Tlv::encode_empty_tags(&[0x81]),
            ),
        ],
        Area::Music => vec![
            AreaRequest::new(
                "music-parameters",
                0x25,
                0x04,
                Tlv::encode_empty_tags(&[0x01, 0x02, 0x03]),
            ),
            AreaRequest::new(
                "music-tracks",
                0x25,
                0x05,
                Tlv::encode(&[
                    TlvField::new(0x01, 0_u16.to_be_bytes()),
                    TlvField::new(0x04, u16::MAX.to_be_bytes()),
                ]),
            ),
            AreaRequest::new(
                "music-playlists",
                0x25,
                0x06,
                Tlv::encode_empty_tags(&[0x01]),
            ),
        ],
        Area::Contacts => vec![AreaRequest::new(
            "contact-capacity",
            0x03,
            0x02,
            Tlv::encode(&[
                TlvField::new(0x01, Vec::new()),
                TlvField::new(0x02, Vec::new()),
            ]),
        )],
        // The files suite drives complete transfers (init → info → every block → complete) so the
        // client can reassemble and hash each file; `files_cases` owns those requests.
        Area::Files => Vec::new(),
        Area::P2p => p2p_requests(dataset),
    }
}

/// `01/02`, `01/03` and `01/37` exactly as `HuaweiCapabilityProbe.discoverAll` sends them.
///
/// Gadgetbridge's `DeviceConfig.SupportedCommands.Request.serialize` puts every requested service
/// inside one `0x81`; the export used to open one container per service.
fn capabilities_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let mut command_fields = Vec::new();
    let services =
        std::iter::once(0x01_u8).chain(KNOWN_SERVICES.iter().copied().filter(|service| {
            dataset.capabilities.supports_service(*service) && known_commands(*service).is_some()
        }));
    for service in services {
        command_fields.push(TlvField::new(0x02, vec![service]));
        command_fields.push(TlvField::new(
            0x03,
            known_commands(service).unwrap_or(&[]).to_vec(),
        ));
    }
    vec![
        AreaRequest::new(
            "supported-services",
            0x01,
            0x02,
            Tlv::encode(&[TlvField::new(0x01, KNOWN_SERVICES.to_vec())]),
        ),
        AreaRequest::new(
            "supported-commands",
            0x01,
            0x03,
            Tlv::encode(&[TlvField::new(0x81, Tlv::encode(&command_fields))]),
        ),
        AreaRequest::new(
            "expanded-capabilities",
            0x01,
            0x37,
            Tlv::encode_empty_tags(&[0x01]),
        ),
    ]
}

fn device_requests() -> Vec<AreaRequest> {
    vec![
        AreaRequest::new(
            "product-information",
            0x01,
            0x07,
            Tlv::encode_empty_tags(&[
                0x01, 0x02, 0x07, 0x09, 0x0a, 0x11, 0x12, 0x16, 0x1a, 0x1d, 0x1e, 0x1f, 0x20, 0x21,
                0x22, 0x23,
            ]),
        ),
        AreaRequest::new("battery", 0x01, 0x08, Tlv::encode_empty_tags(&[0x01])),
        AreaRequest::new(
            "file-sync-flags",
            0x01,
            0x31,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x06]),
        ),
        AreaRequest::new("wear-status", 0x01, 0x3d, Tlv::encode_empty_tags(&[0x01])),
        AreaRequest::new(
            "connect-status",
            0x01,
            0x35,
            Tlv::encode(&[TlvField::new(0x01, vec![0x01])]),
        ),
    ]
}

fn activity_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let (since, until) = activity_window(dataset);
    let mut requests = vec![
        AreaRequest::new(
            "activity-totals",
            0x07,
            0x03,
            Tlv::encode_empty_tags(&[0x01]),
        ),
        AreaRequest::new(
            "activity-record-count",
            0x07,
            0x0a,
            window_request(since, until),
        ),
    ];
    for index in 0_u16..10 {
        requests.push(AreaRequest::new(
            "activity-step-records",
            0x07,
            0x0b,
            index_request(index),
        ));
    }
    requests
}

fn sleep_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let mut requests = vec![AreaRequest::new(
        "sleep-record-count",
        0x07,
        0x0c,
        window_request(dataset.sleep.since, dataset.sleep.until),
    )];
    for index in 0_u16..10 {
        requests.push(AreaRequest::new(
            "sleep-record",
            0x07,
            0x0d,
            index_request(index),
        ));
    }
    requests
}

fn workouts_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let first_workout = dataset.workouts.workouts.first();
    let since = first_workout.map_or(0, |workout| workout.start);
    let until = dataset
        .workouts
        .workouts
        .last()
        .map_or(since, |workout| workout.end);
    let first = first_workout.map(|workout| workout.number);
    let mut requests = vec![
        AreaRequest::new(
            "workout-capability",
            0x17,
            0x15,
            Tlv::encode_empty_tags(&[0x01]),
        ),
        AreaRequest::new(
            "workout-count",
            0x17,
            0x07,
            Tlv::encode(&[TlvField::new(
                0x81,
                Tlv::encode(&[
                    TlvField::new(0x03, since.to_be_bytes()),
                    TlvField::new(0x04, until.to_be_bytes()),
                ]),
            )]),
        ),
    ];
    let Some(first) = first else {
        return requests;
    };
    requests.push(AreaRequest::new(
        "workout-summary",
        0x17,
        0x08,
        workout_request(first, &[0x02]),
    ));
    requests.push(AreaRequest::new(
        "workout-samples",
        0x17,
        0x0a,
        Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[
                TlvField::new(0x02, first.to_be_bytes()),
                TlvField::new(0x03, 0_u16.to_be_bytes()),
                TlvField::new(0x06, vec![0x01]),
                TlvField::new(0x07, Vec::new()),
            ]),
        )]),
    ));
    requests.push(AreaRequest::new(
        "workout-pace",
        0x17,
        0x0c,
        Tlv::encode(&[TlvField::new(
            0x81,
            Tlv::encode(&[
                TlvField::new(0x02, first.to_be_bytes()),
                TlvField::new(0x08, 0_u16.to_be_bytes()),
            ]),
        )]),
    ));
    for (command, name) in [(0x14_u8, "workout-spo2"), (0x16, "workout-sections")] {
        requests.push(AreaRequest::new(
            name,
            0x17,
            command,
            Tlv::encode(&[
                TlvField::new(0x01, first.to_be_bytes()),
                TlvField::new(0x02, 0_u16.to_be_bytes()),
                TlvField::new(0x03, Vec::new()),
            ]),
        ));
    }
    requests
}

fn watchface_requests() -> Vec<AreaRequest> {
    let faces = other::watchfaces();
    let entries: Vec<u8> = faces
        .iter()
        .flat_map(|face| {
            Tlv::encode(&[TlvField::new(
                0x83,
                Tlv::encode(&[TlvField::new(0x04, face.file_name.as_bytes().to_vec())]),
            )])
        })
        .collect();
    let names = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x82, entries),
    ]);
    vec![
        AreaRequest::new(
            "watchface-parameters",
            0x27,
            0x01,
            Tlv::encode_empty_tags(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x0e, 0x0f]),
        ),
        AreaRequest::new(
            "installed-watchfaces",
            0x27,
            0x02,
            Tlv::encode(&[
                TlvField::new(0x01, Vec::new()),
                TlvField::new(0x06, vec![0x03]),
            ]),
        ),
        AreaRequest::new("watchface-names", 0x27, 0x06, names),
    ]
}

/// P2P ping and one dictionary request, in the shape `HuaweiP2PReader` sends.
///
/// `P2P.java` (and `docs/data/p2p.md`) put the sequence in a two-byte short; the exported ping
/// used to send four bytes. The watch's ack echoes the request sequence, so the reply is two bytes
/// wide too. The dataset has no `cmd 2` data pages, so the dictionary request is answered with an
/// empty ack (Fit 4 quirk 6) and no data case is exported.
fn p2p_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let start_ms = u64::from(
        dataset
            .activity
            .records
            .first()
            .map_or(0, |record| record.base_timestamp),
    )
    .saturating_mul(1_000);
    let now_ms = u64::try_from(dataset.generated_at.timestamp_millis()).unwrap_or(0);
    let inner = Tlv::encode(&[
        TlvField::new(0x01, vec![0x01]),
        TlvField::new(0x02, minimal_be(p2p::HRV_CLASS)),
        TlvField::new(0x05, start_ms.to_be_bytes().to_vec()),
        TlvField::new(0x06, now_ms.to_be_bytes().to_vec()),
        TlvField::new(0x0d, vec![0x01]),
    ]);
    let mut data = vec![0x01];
    data.extend_from_slice(&inner);
    vec![
        AreaRequest::new(
            "p2p-ping",
            0x34,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x01, vec![p2p::COMMAND_PING]),
                TlvField::new(0x02, 1_u16.to_be_bytes()),
                TlvField::new(0x03, p2p::PING_PACKAGE.as_bytes().to_vec()),
                TlvField::new(0x04, p2p::FILESYNC_PACKAGE.as_bytes().to_vec()),
            ]),
        ),
        AreaRequest::new(
            "p2p-dictionary-request",
            0x34,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x01, vec![p2p::COMMAND_DATA]),
                TlvField::new(0x02, 2_u16.to_be_bytes()),
                TlvField::new(0x03, p2p::DICTIONARY_MODULE.as_bytes().to_vec()),
                TlvField::new(0x04, p2p::FILESYNC_PACKAGE.as_bytes().to_vec()),
                TlvField::new(0x05, b"UniteDeviceManagement".to_vec()),
                TlvField::new(0x06, b"SystemApp".to_vec()),
                TlvField::new(0x07, data),
            ]),
        ),
    ]
}

/// Big-endian bytes of a dictionary class without leading zeros, exactly as
/// `HuaweiP2PReader.minimalBytes` encodes it.
fn minimal_be(value: u32) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let start = bytes.iter().position(|byte| *byte != 0).unwrap_or(3);
    bytes[start..].to_vec()
}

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
fn files_cases(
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

fn window_request(since: u32, until: u32) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x81, Vec::new()),
        TlvField::new(0x03, since.to_be_bytes()),
        TlvField::new(0x04, until.to_be_bytes()),
    ])
}

fn index_request(index: u16) -> Vec<u8> {
    Tlv::encode(&[TlvField::new(
        0x81,
        Tlv::encode(&[TlvField::new(0x02, index.to_be_bytes())]),
    )])
}

fn workout_request(number: u16, tags: &[u8]) -> Vec<u8> {
    let fields: Vec<TlvField> = tags
        .iter()
        .map(|tag| match *tag {
            0x02 => TlvField::new(0x02, number.to_be_bytes()),
            tag => TlvField::new(tag, Vec::new()),
        })
        .collect();
    Tlv::encode(&[TlvField::new(0x81, Tlv::encode(&fields))])
}

/// Ground truth for one area, in the dataset's own terms.
fn dataset_truth(area: Area, dataset: &SimDataset) -> Value {
    match area {
        Area::Capabilities => capabilities_truth(dataset),
        Area::Device => device_truth(dataset),
        Area::Activity => activity_truth(dataset),
        Area::Sleep => sleep_truth(dataset),
        Area::Workouts => workouts_truth(dataset),
        Area::Alarms => json!({
            "eventAlarms": 0,
            "smartAlarmAdvertised": dataset.capabilities.supports_command(0x08, 0x04),
        }),
        Area::Watchfaces => watchface_truth(),
        Area::Apps => apps_truth(dataset),
        Area::Music => music_truth(),
        Area::Contacts => json!({
            "serviceAdvertised": dataset.capabilities.supports_service(0x03),
            "maxContacts": other::MAX_CONTACTS,
        }),
        Area::Files => files_truth(dataset),
        Area::P2p => p2p_truth(),
    }
}

fn capabilities_truth(dataset: &SimDataset) -> Value {
    let services: Vec<u8> = dataset.capabilities.services.iter().copied().collect();
    let mut commands = serde_json::Map::new();
    for (service, supported) in &dataset.capabilities.commands {
        commands.insert(
            format!("0x{service:02x}"),
            Value::from(supported.iter().copied().collect::<Vec<_>>()),
        );
    }
    json!({
        "services": services,
        "commands": commands,
        "expandedBits": dataset.capabilities.expanded.iter().copied().collect::<Vec<_>>(),
    })
}

fn device_truth(dataset: &SimDataset) -> Value {
    let device = &dataset.device;
    json!({
        "productModel": device.product_model,
        "hardwareVersion": device.hardware_version,
        "firmwareVersion": device.firmware_version,
        "serialNumber": device.serial_number,
        "deviceName": device.device_name,
        "packageName": device.package_name,
        "regionCode": device.region_code,
        "otaSignatureLength": device.ota_signature_length,
        "batteryLevel": device.battery_level,
        "componentLevels": device.component_levels,
        "componentStatus": device.component_status,
        // `01/31` (docs/data/files.md): bit 1 truSleep, bit 2 RRI, bit 3 GPS; tag 03 is the
        // firmware version. `01/3D` and `01/35` are the raw TLVs the CLI reports because
        // Gadgetbridge does not decode them.
        "fileSyncFlags": 0x0e,
        "smartWatchVersion": device.firmware_version,
        "wearStatus": [
            {"tag": "0x01", "length": 1, "value": 0},
            {"tag": "0x02", "length": 2, "value": 0x0102},
        ],
        "connectStatus": [
            {"tag": "0x01", "length": 1, "value": 1},
        ],
    })
}

fn activity_truth(dataset: &SimDataset) -> Value {
    let (since, until) = activity_window(dataset);
    let records: Vec<Value> = dataset
        .activity
        .records
        .iter()
        .map(|record| {
            let samples: Vec<Value> = record
                .samples
                .iter()
                .map(|sample| {
                    json!({
                        "timestamp": sample.timestamp,
                        "steps": sample.steps,
                        "caloriesMillicalories": sample.calories_millicalories,
                        "distanceMeters": sample.distance_meters,
                        "heartRate": sample.heart_rate,
                        "spo2": sample.spo2,
                        "restingHeartRate": sample.resting_heart_rate,
                    })
                })
                .collect();
            json!({
                "index": record.index,
                "baseTimestamp": record.base_timestamp,
                "samples": samples,
            })
        })
        .collect();
    json!({
        "totals": {
            "steps": dataset.activity.totals.steps,
            "calories": dataset.activity.totals.calories,
            "distanceMeters": dataset.activity.totals.distance_meters,
        },
        "since": since,
        "until": until,
        "records": records,
    })
}

fn activity_window(dataset: &SimDataset) -> (u32, u32) {
    let since = dataset
        .activity
        .records
        .first()
        .map_or(0, |record| record.base_timestamp);
    let until = dataset
        .activity
        .records
        .last()
        .map_or(since.saturating_add(1), |record| record.end());
    (since, until)
}

fn sleep_truth(dataset: &SimDataset) -> Value {
    let records: Vec<Value> = dataset
        .sleep
        .records
        .iter()
        .map(|record| {
            let periods: Vec<Value> = record
                .periods
                .iter()
                .map(|period| {
                    json!({
                        "typeCode": period.type_code,
                        "start": period.start,
                        "minutes": period.minutes,
                    })
                })
                .collect();
            json!({"index": record.index, "periods": periods})
        })
        .collect();
    json!({
        "since": dataset.sleep.since,
        "until": dataset.sleep.until,
        "records": records,
    })
}

fn workouts_truth(dataset: &SimDataset) -> Value {
    let workouts: Vec<Value> = dataset
        .workouts
        .workouts
        .iter()
        .map(|workout| {
            json!({
                "number": workout.number,
                "activityType": workout.activity_type,
                "status": workout.status,
                "start": workout.start,
                "end": workout.end,
                "calories": workout.calories,
                "distanceMeters": workout.distance_meters,
                "steps": workout.steps,
                "totalTime": workout.total_time,
                "durationSeconds": workout.duration_seconds,
                "elevationGainTenths": workout.elevation_gain_tenths,
                "elevationLossTenths": workout.elevation_loss_tenths,
                "maxAltitudeTenths": workout.max_altitude_tenths,
                "minAltitudeTenths": workout.min_altitude_tenths,
                "minHeartRate": workout.min_heart_rate,
                "maxHeartRate": workout.max_heart_rate,
                "workoutLoad": workout.workout_load,
                "aerobicEffectTenths": workout.aerobic_effect_tenths,
                "anaerobicEffectTenths": workout.anaerobic_effect_tenths,
                "maxMet": workout.max_met,
                "vo2Max": workout.vo2_max_ml_kg_min(),
                "recoveryTimeMinutes": workout.recovery_time_minutes,
                "dataPageCount": workout.data_pages.len(),
                "pacePageCount": workout.pace_pages.len(),
                "spo2PageCount": workout.spo2_pages.len(),
                "sectionsPageCount": workout.sections_pages.len(),
                "gpsPointCount": workout.gps_track.len(),
                "pdrPointCount": workout.pdr_track.len(),
                "pdrFileMissing": workout.pdr_file_missing,
            })
        })
        .collect();
    let pages = dataset
        .workouts
        .workouts
        .first()
        .map(workout_pages_truth)
        .unwrap_or(Value::Null);
    json!({
        "supportsNewSteps": dataset.workouts.supports_new_steps,
        "workouts": workouts,
        "pages": pages,
    })
}

/// Ground truth for the `17/0A`, `17/0C`, `17/14` and `17/16` pages the suite replays (workout 1).
fn workout_pages_truth(workout: &WorkoutTruth) -> Value {
    let data: Vec<Value> = workout
        .data_pages
        .iter()
        .map(|page| {
            let samples: Vec<Value> = page
                .samples
                .iter()
                .map(|sample| {
                    json!({
                        "timestamp": sample.timestamp,
                        "heartRate": sample.heart_rate,
                        "speedTenthsMps": sample.speed_tenths_mps,
                        "altitudeTenthsM": sample.altitude_tenths_m,
                    })
                })
                .collect();
            json!({
                "baseTimestamp": page.base_timestamp,
                "intervalSeconds": page.interval_seconds,
                "samples": samples,
            })
        })
        .collect();
    let pace: Vec<Value> = workout
        .pace_pages
        .iter()
        .map(|page| {
            Value::Array(
                page.iter()
                    .map(|block| {
                        json!({
                            "distance": block.distance,
                            "unit": block.unit,
                            "paceSeconds": block.pace_seconds,
                            "pointIndex": block.point_index,
                            "correction": block.correction,
                        })
                    })
                    .collect(),
            )
        })
        .collect();
    let spo2: Vec<Value> = workout
        .spo2_pages
        .iter()
        .map(|page| {
            Value::Array(
                page.iter()
                    .map(|point| json!({"interval": point.interval, "value": point.value}))
                    .collect(),
            )
        })
        .collect();
    let sections: Vec<Value> = workout
        .sections_pages
        .iter()
        .map(|page| {
            Value::Array(
                page.iter()
                    .map(|section| {
                        json!({
                            "number": section.number,
                            "timeSeconds": section.time_seconds,
                            "distanceMeters": section.distance_meters,
                            "paceSeconds": section.pace_seconds,
                            "heartRate": section.heart_rate,
                            "cadence": section.cadence,
                            "stepLength": section.step_length,
                            "totalRise": section.total_rise,
                            "totalDescend": section.total_descend,
                            "groundContactTime": section.ground_contact_time,
                            "groundImpact": section.ground_impact,
                            "swingAngle": section.swing_angle,
                            "eversion": section.eversion,
                            "averageCadence": section.average_cadence,
                            "intervalType": section.interval_type,
                        })
                    })
                    .collect(),
            )
        })
        .collect();
    json!({
        "workoutNumber": workout.number,
        "data": data,
        "pace": pace,
        "spo2": spo2,
        "sections": sections,
    })
}

fn watchface_truth() -> Value {
    let faces: Vec<Value> = other::watchfaces()
        .iter()
        .map(|face| {
            json!({
                "fileName": face.file_name,
                "version": face.version,
                "typeFlags": face.type_flags,
                "expandedType": face.expanded_type,
                "displayName": face.display_name,
            })
        })
        .collect();
    json!({
        "parameters": {
            "maxVersion": other::WATCHFACE_MAX_VERSION,
            "width": other::WATCHFACE_WIDTH,
            "height": other::WATCHFACE_HEIGHT,
            "fileType": other::WATCHFACE_FILE_TYPE,
            "sort": other::WATCHFACE_SORT,
            "otherVersions": other::WATCHFACE_OTHER_VERSIONS,
        },
        "faces": faces,
    })
}

fn apps_truth(dataset: &SimDataset) -> Value {
    let apps: Vec<Value> = other::App::observed(dataset)
        .iter()
        .map(|app| {
            json!({
                "package": app.package,
                "version": app.version,
                "size": app.size,
                "name": app.name,
                "installTime": app.install_time,
                "versionCode": app.version_code,
                "packageType": app.package_type,
            })
        })
        .collect();
    json!({
        "platform": {
            "platformType": other::APP_PLATFORM_TYPE,
            "osApiLevel": other::APP_OS_API_LEVEL,
            "osVersion": other::APP_OS_VERSION,
            "screenShape": other::APP_SCREEN_SHAPE,
            "width": other::APP_WIDTH,
            "height": other::APP_HEIGHT,
            "buildLevel": other::APP_BUILD_LEVEL,
            "buildType": other::APP_BUILD_TYPE,
        },
        "apps": apps,
    })
}

fn music_truth() -> Value {
    json!({
        "frameCount": other::MUSIC_FRAME_COUNT,
        "availableSpace": other::MUSIC_AVAILABLE_SPACE,
        "formatBits": other::MUSIC_FORMAT_BITS,
        "maxCount": other::MUSIC_MAX_COUNT,
        "currentCount": other::MUSIC_CURRENT_COUNT,
        "playlists": [{"id": other::PLAYLIST_ID, "name": other::PLAYLIST_NAME, "frameCount": other::MUSIC_FRAME_COUNT}],
    })
}

fn files_truth(dataset: &SimDataset) -> Value {
    let tru_sleep_records: Vec<Value> = dataset
        .tru_sleep
        .records
        .iter()
        .map(|record| {
            let summary: Vec<Value> = record
                .summary
                .iter()
                .map(|value| {
                    json!({
                        "dictId": value.dict_id,
                        "value": tru_sleep_value(&value.value),
                    })
                })
                .collect();
            let stages: Vec<Value> = record
                .stages
                .iter()
                .map(|stage| {
                    json!({
                        "durationSeconds": stage.duration_seconds,
                        "status": stage.status,
                    })
                })
                .collect();
            json!({"start": record.start, "end": record.end, "summary": summary, "stages": stages})
        })
        .collect();

    let files = vec![
        file_truth("sequence_data", &generate::sequence_data(dataset)),
        file_truth("rrisqi_data.bin", &generate::stress(dataset)),
        file_truth("sleep_state.bin", &generate::sleep_state(dataset)),
        file_truth("sleep_data.bin", &generate::sleep_data(dataset)),
    ];
    let tracks: Vec<Value> = dataset.workouts.workouts.iter().map(track_truth).collect();

    json!({
        "truSleep": {
            "dictId": dataset.tru_sleep.dict_id,
            "fileType": dataset.tru_sleep.file_type,
            "records": tru_sleep_records,
        },
        "files": files,
        "tracks": tracks,
    })
}

/// One workout's GPS/PDR file truth: bytes, hash, point counts and the first/last encoded point.
///
/// The file header carries the first track point as its origin and the records describe the rest,
/// so `pointsInFile = track.len() - 1`. The Swift GPS reader double-adds that origin (~1 m) and the
/// suite asserts every decoded point within 2 m of this truth.
fn track_truth(workout: &WorkoutTruth) -> Value {
    let gps = generate::gps(workout);
    let pdr = generate::pdr(workout);
    json!({
        "workoutNumber": workout.number,
        "gpsFile": format!("{}_gps.bin", workout.number),
        "gpsLength": gps.len(),
        "gpsSha256": hash_or_null(&gps),
        "gpsPointCount": workout.gps_track.len(),
        "gpsPointsInFile": workout.gps_track.len().saturating_sub(1),
        "gpsFirstPoint": workout.gps_track.get(1).map(|point| json!({
            "timestamp": point.timestamp,
            "latitudeDegrees": point.latitude_degrees,
            "longitudeDegrees": point.longitude_degrees,
            "altitudeMeters": point.altitude_meters,
            "paused": point.paused,
        })),
        "gpsLastPoint": workout.gps_track.last().map(|point| json!({
            "timestamp": point.timestamp,
            "latitudeDegrees": point.latitude_degrees,
            "longitudeDegrees": point.longitude_degrees,
            "altitudeMeters": point.altitude_meters,
            "paused": point.paused,
        })),
        "pdrFile": format!("{}_pdr.bin", workout.number),
        "pdrLength": pdr.len(),
        "pdrSha256": hash_or_null(&pdr),
        "pdrPointCount": workout.pdr_track.len(),
        "pdrPointsInFile": workout.pdr_track.len().saturating_sub(1),
        "pdrFirstPoint": workout.pdr_track.get(1).map(|point| json!({
            "timestamp": point.timestamp,
            "yawDegrees": point.yaw_degrees,
            "distanceMeters": point.distance_meters,
            "quality": point.quality,
        })),
        "pdrLastPoint": workout.pdr_track.last().map(|point| json!({
            "timestamp": point.timestamp,
            "yawDegrees": point.yaw_degrees,
            "distanceMeters": point.distance_meters,
            "quality": point.quality,
        })),
        "pdrFileMissing": workout.pdr_file_missing,
    })
}

/// Hash of a generated file, or JSON null when the watch has no such file.
fn hash_or_null(bytes: &[u8]) -> Value {
    if bytes.is_empty() {
        Value::Null
    } else {
        Value::from(hex::encode(sha256(bytes)))
    }
}

fn tru_sleep_value(value: &TruSleepValue) -> Value {
    match value {
        TruSleepValue::Int(value) => Value::from(*value),
        TruSleepValue::Long(value) => Value::from(*value),
        TruSleepValue::String(value) => Value::from(value.clone()),
        TruSleepValue::Double(value) => Value::from(*value),
    }
}

fn file_truth(name: &str, bytes: &[u8]) -> Value {
    json!({
        "name": name,
        "length": bytes.len(),
        "sha256": hex::encode(sha256(bytes)),
    })
}

fn p2p_truth() -> Value {
    json!({
        "pingCode": p2p::PING_CODE,
        "ackCode": p2p::ACK_CODE,
        "dataPageCount": 0,
        "dictionaryClasses": p2p::DICTIONARY_CLASSES,
        "skinTemperatureClass": p2p::SKIN_TEMPERATURE_CLASS,
        "hrvClass": p2p::HRV_CLASS,
        "emotionClass": p2p::EMOTION_CLASS,
        "sleepApneaClass": p2p::SLEEP_APNEA_CLASS,
    })
}
