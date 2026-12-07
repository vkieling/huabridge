//! One export per area: a virtual watch, a sealing client and the suite's first dataset case.

use serde_json::Value;
use serde_json::json;

use huabridge_proto::crypto::envelope::{EnvelopeCipher, is_encrypted_envelope};
use huabridge_proto::crypto::random::SeededRandom;
use huabridge_proto::frame::{FrameDecoder, encode as encode_frames};
use huabridge_proto::message::Message;
use huabridge_proto::policy::Area;

use crate::engine::{SimConfig, SimWatch};

use super::files::files_cases;
use super::requests::area_requests;
use super::truth::dataset_truth;
use super::{EXPORT_KEY, EXPORT_SCHEMA, EXPORT_SUFFIX, ExportError, ExportedFile, GENERATED_BY};

/// Client side of the export: seals requests exactly as a session would.
pub(super) struct ExportClient {
    cipher: EnvelopeCipher,
    random: SeededRandom,
    decoder: FrameDecoder,
    slice: u16,
}

impl ExportClient {
    pub(super) fn new(config: &SimConfig) -> Result<Self, ExportError> {
        Ok(Self {
            cipher: EnvelopeCipher::new(
                EXPORT_KEY.to_vec(),
                0,
                config.link_parameters.support_type.unwrap_or_default(),
                0,
            )?,
            random: SeededRandom::from_u64(config.seed ^ 0x0e0e_0e0e_0e0e_0e0e),
            decoder: FrameDecoder::new(),
            slice: config.link_parameters.slice_size,
        })
    }

    /// Sends one request through the envelope and returns the decrypted reply batch.
    pub(super) fn exchange(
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

pub(super) fn file_for_area(config: &SimConfig, area: Area) -> Result<ExportedFile, ExportError> {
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
pub(super) fn request_case(name: &str, request: &Message, replies: &[Message]) -> Value {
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
