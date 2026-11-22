//! Fixture export from the simulator. Lane S3.
//!
//! `huawei-sim-helper export --out <dir>` writes one Phase 0b-style suite per area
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

use huawei_proto::ProtoError;
use huawei_proto::crypto::envelope::{EnvelopeCipher, EnvelopeError, is_encrypted_envelope};
use huawei_proto::crypto::primitives::sha256;
use huawei_proto::crypto::random::SeededRandom;
use huawei_proto::frame::{FrameDecoder, encode as encode_frames};
use huawei_proto::message::Message;
use huawei_proto::policy::Area;
use huawei_proto::tlv::{Tlv, TlvField};

use crate::areas::other;
use crate::areas::p2p;
use crate::dataset::{KNOWN_SERVICES, SimDataset, TruSleepValue, known_commands};
use crate::engine::{EngineError, SimConfig, SimWatch};
use crate::generate::files as generate;

/// Envelope key the export uses on both ends. Obviously fake.
pub const EXPORT_KEY: [u8; 32] = [0x6b; 32];
/// Fixture schema version, matching `fixtures/README.md` and the loader.
pub const EXPORT_SCHEMA: u32 = 1;
/// File name suffix.
pub const EXPORT_SUFFIX: &str = ".json";
/// Value that identifies the generator in every suite.
pub const GENERATED_BY: &str = "huawei-sim-helper export";

/// Byte length of the synthetic objectives written into the `files` suite.
const EXPORT_FILE_BLOCK: u32 = 64;

/// One exported suite file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedFile {
    /// File name inside the output directory, for example `activity.json`.
    pub name: String,
    /// Pretty-printed JSON content, newline-terminated.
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
        "source": "huawei-sim dataset",
        "input": {
            "seed": config.seed,
            "now": config.now.to_rfc3339(),
            "scenario": config.scenario.name(),
        },
        "expected": dataset_truth(area, &dataset),
    })];

    for request in area_requests(area, &dataset) {
        let replies = client.exchange(&mut watch, &request.message, request.name)?;
        cases.push(json!({
            "name": request.name,
            "source": "huawei-sim engine (decrypted)",
            "input": {
                "service": request.message.service,
                "command": request.message.command,
                "payloadHex": hex::encode(&request.message.payload),
                "encrypted": true,
            },
            "expected": {
                "services": replies.iter().map(|reply| reply.service).collect::<Vec<_>>(),
                "commands": replies.iter().map(|reply| reply.command).collect::<Vec<_>>(),
                "payloadsHex": replies.iter().map(|reply| hex::encode(&reply.payload)).collect::<Vec<_>>(),
            },
        }));
    }

    let suite = format!("sim.{}", area.name());
    let document = json!({
        "schema": EXPORT_SCHEMA,
        "suite": suite,
        "generatedBy": GENERATED_BY,
        "cases": cases,
    });
    let name = format!("{}{EXPORT_SUFFIX}", area.name());
    let mut text = serde_json::to_string_pretty(&document).map_err(|source| ExportError::Json {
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

/// The documented requests of one area, in the order a reader sends them.
fn area_requests(area: Area, dataset: &SimDataset) -> Vec<AreaRequest> {
    match area {
        Area::Capabilities => capabilities_requests(),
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
                Tlv::encode_empty_tags(&[0x01]),
            ),
            AreaRequest::new(
                "installed-apps",
                0x2a,
                0x03,
                Tlv::encode_empty_tags(&[0x01]),
            ),
        ],
        Area::Music => vec![
            AreaRequest::new(
                "music-parameters",
                0x25,
                0x04,
                Tlv::encode_empty_tags(&[0x01]),
            ),
            AreaRequest::new("music-tracks", 0x25, 0x05, Tlv::encode_empty_tags(&[0x01])),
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
            Tlv::encode_empty_tags(&[0x01]),
        )],
        Area::Files => files_requests(dataset),
        Area::P2p => p2p_requests(),
    }
}

fn capabilities_requests() -> Vec<AreaRequest> {
    let mut command_fields = Vec::new();
    for service in [0x01_u8, 0x1a] {
        command_fields.push(TlvField::new(
            0x81,
            Tlv::encode(&[
                TlvField::new(0x02, vec![service]),
                TlvField::new(0x03, known_commands(service).unwrap_or(&[]).to_vec()),
            ]),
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
            Tlv::encode(&command_fields),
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
    for index in [0_u16, 1] {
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
    for index in [0_u16, 1] {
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
    let now = u32::try_from(dataset.generated_at.timestamp()).unwrap_or(0);
    let since = now.saturating_sub(7 * 24 * 60 * 60);
    let first = dataset
        .workouts
        .workouts
        .first()
        .map(|workout| workout.number);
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
                    TlvField::new(0x04, now.to_be_bytes()),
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
    let first = other::watchfaces()
        .first()
        .map(|face| face.file_name.clone())
        .unwrap_or_default();
    let names = Tlv::encode(&[TlvField::new(
        0x82,
        Tlv::encode(&[TlvField::new(
            0x83,
            Tlv::encode(&[TlvField::new(0x04, first.into_bytes())]),
        )]),
    )]);
    vec![
        AreaRequest::new(
            "watchface-parameters",
            0x27,
            0x01,
            Tlv::encode_empty_tags(&[0x01]),
        ),
        AreaRequest::new(
            "installed-watchfaces",
            0x27,
            0x02,
            Tlv::encode_empty_tags(&[0x01]),
        ),
        AreaRequest::new("watchface-names", 0x27, 0x06, names),
    ]
}

fn files_requests(dataset: &SimDataset) -> Vec<AreaRequest> {
    let since = dataset
        .tru_sleep
        .records
        .first()
        .map_or(0, |record| record.start);
    let until = dataset
        .tru_sleep
        .records
        .last()
        .map_or(since, |record| record.end);
    let init = Tlv::encode(&[
        TlvField::new(0x01, b"sequence_data".to_vec()),
        TlvField::new(
            0x02,
            vec![u8::try_from(dataset.tru_sleep.file_type).unwrap_or(0)],
        ),
        TlvField::new(0x05, since.to_be_bytes()),
        TlvField::new(0x06, until.to_be_bytes()),
        TlvField::new(0x0c, dataset.tru_sleep.dict_id.to_be_bytes()),
    ]);
    let block = Tlv::encode(&[
        TlvField::new(0x01, vec![1]),
        TlvField::new(0x02, 0_u32.to_be_bytes()),
        TlvField::new(0x03, EXPORT_FILE_BLOCK.to_be_bytes()),
        TlvField::new(0x04, dataset.tru_sleep.dict_id.to_be_bytes()),
    ]);
    let legacy_init = Tlv::encode(&[
        TlvField::new(0x02, vec![0x01]),
        TlvField::new(
            0x83,
            Tlv::encode(&[
                TlvField::new(0x04, since.to_be_bytes()),
                TlvField::new(0x05, until.to_be_bytes()),
            ]),
        ),
    ]);
    vec![
        AreaRequest::new("file-init", 0x2c, 0x01, init),
        AreaRequest::new(
            "file-info",
            0x2c,
            0x03,
            Tlv::encode(&[TlvField::new(0x01, vec![1])]),
        ),
        AreaRequest::new("file-block", 0x2c, 0x04, block),
        AreaRequest::new(
            "file-complete",
            0x2c,
            0x06,
            Tlv::encode(&[
                TlvField::new(0x01, vec![1]),
                TlvField::new(0x02, vec![0x01]),
            ]),
        ),
        AreaRequest::new("legacy-init", 0x0a, 0x01, legacy_init),
        AreaRequest::new(
            "legacy-parameters",
            0x0a,
            0x02,
            Tlv::encode_empty_tags(&[0x01]),
        ),
        AreaRequest::new(
            "legacy-info",
            0x0a,
            0x03,
            Tlv::encode(&[TlvField::new(0x01, b"sleep_state.bin".to_vec())]),
        ),
        AreaRequest::new(
            "legacy-block",
            0x0a,
            0x04,
            Tlv::encode(&[
                TlvField::new(0x01, b"sleep_state.bin".to_vec()),
                TlvField::new(0x02, 0_u32.to_be_bytes()),
                TlvField::new(0x03, 128_u32.to_be_bytes()),
            ]),
        ),
        AreaRequest::new(
            "legacy-complete",
            0x0a,
            0x06,
            Tlv::encode(&[TlvField::new(0x01, b"sleep_state.bin".to_vec())]),
        ),
    ]
}

fn p2p_requests() -> Vec<AreaRequest> {
    let sequence = [0x00, 0x00, 0x00, 0x01];
    vec![
        AreaRequest::new(
            "p2p-ping",
            0x34,
            0x01,
            Tlv::encode(&[
                TlvField::new(0x01, vec![p2p::COMMAND_PING]),
                TlvField::new(0x02, sequence.to_vec()),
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
                TlvField::new(0x02, sequence.to_vec()),
                TlvField::new(0x03, p2p::DICTIONARY_MODULE.as_bytes().to_vec()),
                TlvField::new(0x04, p2p::FILESYNC_PACKAGE.as_bytes().to_vec()),
            ]),
        ),
    ]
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
    json!({
        "supportsNewSteps": dataset.workouts.supports_new_steps,
        "workouts": workouts,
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
    // Workout tracks are not encoded here: the counts are the ground truth the file responder
    // serves, and hashing 40-odd multi-thousand-point tracks would dominate the export.
    let tracks: Vec<Value> = dataset
        .workouts
        .workouts
        .iter()
        .map(|workout| {
            json!({
                "gpsFile": format!("{}_gps.bin", workout.number),
                "gpsPointCount": workout.gps_track.len(),
                "pdrFile": format!("{}_pdr.bin", workout.number),
                "pdrPointCount": workout.pdr_track.len(),
                "pdrFileMissing": workout.pdr_file_missing,
            })
        })
        .collect();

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
        "dictionaryClasses": p2p::DICTIONARY_CLASSES,
        "skinTemperatureClass": p2p::SKIN_TEMPERATURE_CLASS,
        "hrvClass": p2p::HRV_CLASS,
        "emotionClass": p2p::EMOTION_CLASS,
        "sleepApneaClass": p2p::SLEEP_APNEA_CLASS,
    })
}
