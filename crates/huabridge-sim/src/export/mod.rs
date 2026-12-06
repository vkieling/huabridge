//! Fixture export from the simulator.
//!
//! `huabridge-sim-helper export --out <dir>` writes one fixture suite per area
//! (`fixtures/sim/<area>.json`). Each suite carries the dataset ground truth as its first case and
//! then, for every documented request of that area, the **decrypted** request payload and the
//! decrypted response payloads the virtual watch produced.
//!
//! The traffic runs through the same [`crate::engine::SimWatch`] the CLI and the helper use,
//! including the transaction envelope, so a test can replay a request and compare the plaintext
//! reply against the client parser without a watch. The handshake itself is not exported: the auth
//! fixtures under `fixtures/auth/` already record it byte for byte.
//!
//! Output is deterministic for a fixed seed and clock: the watch's randomness comes from
//! [`huabridge_proto::crypto::random::SeededRandom`], the export key is a fixed fake constant and
//! no wall-clock value is read.

mod client;
mod files;
mod requests;
mod truth;

use std::path::Path;

use thiserror::Error;

use huabridge_proto::ProtoError;
use huabridge_proto::crypto::envelope::EnvelopeError;
use huabridge_proto::policy::Area;

use crate::engine::{EngineError, SimConfig};

use client::file_for_area;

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
