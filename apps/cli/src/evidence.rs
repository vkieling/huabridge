//! `diagnose --evidence`: the diagnostic evidence bundle and its runbook output.
//!
//! The bundle is written by [`write_bundle`] and is safe to paste back: it only carries protocol
//! shapes (see `huabridge_proto::evidence`), the model id, the window and connection facts. Free
//! text passes through [`crate::report::redact_text`] before it touches the file.
//!
//! Raw watch bytes are different: they are health data. They are written only when the caller
//! passes `--keep-raw`, into a `raw/` directory created with mode 0700, as mode 0600 files beside a
//! `PRIVATE-NEVER-COMMIT.txt` marker. `docs/evidence.md` tells the user to put that directory under
//! their private data directory and never to share or commit it.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use huabridge_session::areas::files::RawFile;
use huabridge_session::evidence::{
    AccountEvidence, EvidenceOutcome as Outcome, EvidenceReport, FileEvidence, FileShape,
};

use crate::report::redact_text;

/// Name of the privacy-safe document.
pub const REPORT_FILE: &str = "evidence.json";
/// Name of the paste-able summary.
pub const SUMMARY_FILE: &str = "summary.txt";
/// Marker written beside raw bytes.
pub const RAW_MARKER_FILE: &str = "PRIVATE-NEVER-COMMIT.txt";
/// Raw directory name inside the bundle.
pub const RAW_DIRECTORY: &str = "raw";

/// Where a bundle went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenBundle {
    /// The bundle directory.
    pub directory: PathBuf,
    /// The raw directory, when `--keep-raw` wrote one.
    pub raw_directory: Option<PathBuf>,
    /// Raw files written.
    pub raw_files: usize,
}

/// Writes the bundle, tightening every created directory to 0700 and file to 0600.
///
/// # Errors
///
/// Any filesystem error, or the JSON serialisation failure.
pub fn write_bundle(
    directory: &Path,
    report: &EvidenceReport,
    raw_files: &[RawFile],
    keep_raw: bool,
) -> io::Result<WrittenBundle> {
    fs::create_dir_all(directory)?;
    set_mode(directory, 0o700);

    // The report is built from typed fields, and free text is redacted again here so an error
    // string from a codec can never carry an address or an id into a reusable file.
    let mut value = serde_json::to_value(report).map_err(io::Error::other)?;
    redact_value(&mut value);
    write_file(&directory.join(REPORT_FILE), value.to_string().as_bytes())?;

    let mut summary = render_summary(report, directory, keep_raw && !raw_files.is_empty());
    summary.push('\n');
    write_file(&directory.join(SUMMARY_FILE), summary.as_bytes())?;

    let raw_directory = if keep_raw && !raw_files.is_empty() {
        let raw = directory.join(RAW_DIRECTORY);
        fs::create_dir_all(&raw)?;
        set_mode(&raw, 0o700);
        for (index, file) in raw_files.iter().enumerate() {
            let name = format!("{index:02}-{}", safe_file_name(&file.name));
            write_file(&raw.join(name), &file.data)?;
        }
        write_file(
            &raw.join(RAW_MARKER_FILE),
            b"PRIVATE HEALTH DATA - NEVER COMMIT OR SHARE.\n\
              These are verbatim watch files downloaded by huabridge-fit diagnose --evidence\n\
              --keep-raw. Delete this directory after the evidence bundle has been reviewed.\n\
              The evidence.json and summary.txt beside it are the shareable, redacted artifacts.\n",
        )?;
        Some(raw)
    } else {
        None
    };

    Ok(WrittenBundle {
        directory: directory.to_path_buf(),
        raw_directory,
        raw_files: if keep_raw { raw_files.len() } else { 0 },
    })
}

fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    fs::write(path, bytes)?;
    set_mode(path, 0o600);
    Ok(())
}

/// Keeps a watch-provided name inside the raw directory.
fn safe_file_name(name: &str) -> String {
    let name = name.replace(['/', '\\'], "_");
    if name.is_empty() || name == "." || name == ".." {
        "file.bin".to_owned()
    } else {
        name
    }
}

fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

/// Redacts every string in the document, including nested notes and error detail.
fn redact_value(value: &mut Value) {
    match value {
        Value::String(text) => *text = redact_text(text),
        Value::Array(items) => items.iter_mut().for_each(redact_value),
        Value::Object(object) => object.values_mut().for_each(redact_value),
        _ => {}
    }
}

/// The bundle as JSON, redacted, for `--json` stdout.
///
/// # Errors
///
/// The serialisation failure only.
pub fn to_json(report: &EvidenceReport) -> Result<Map<String, Value>, serde_json::Error> {
    let mut value = serde_json::to_value(report)?;
    redact_value(&mut value);
    Ok(value.as_object().cloned().unwrap_or_default())
}

/// Renders the paste-able summary, with an explicit warning for the raw directory.
#[must_use]
pub fn render_summary(report: &EvidenceReport, directory: &Path, wrote_raw: bool) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let _ = writeln!(
        out,
        "HuaBridge evidence bundle (format {})",
        report.format_version
    );
    let _ = writeln!(out, "Model: {}", report.model);
    let _ = writeln!(out, "Window: {} .. {}", report.since, report.until);
    let _ = writeln!(
        out,
        "Connection: intent={} / authPath={} / supportType={} / authVersion={} / authMode={} / encryption={} / sealed={}",
        report.connection.pairing_intent,
        report.connection.authentication_path,
        report.connection.support_type,
        report.connection.authentication_version,
        report.connection.authentication_mode,
        report.connection.encryption_method,
        report.connection.transactions_encrypted,
    );
    let _ = writeln!(out, "Account 1a/05: {}", account_line(&report.account));
    let capabilities = &report.capabilities;
    let _ = writeln!(
        out,
        "Capabilities: services={} / commands={} / expandedBits={} / truSleepCommand={} / autoStressCommand={} / dictSleepBit={} / bedTimeBit={}",
        capabilities.service_count,
        capabilities.command_count,
        capabilities
            .expanded_bits
            .iter()
            .map(u16::to_string)
            .collect::<Vec<_>>()
            .join(","),
        capabilities.tru_sleep_command,
        capabilities.auto_stress_command,
        capabilities.dictionary_sleep_bit,
        capabilities.bed_time_bit,
    );
    match &report.files.sync_settings {
        Some(settings) => {
            let _ = writeln!(
                out,
                "01/31: truSleepNewSync={} / rriNewSync={} / gpsNewSync={}",
                option_bool(settings.tru_sleep_new_sync),
                option_bool(settings.rri_new_sync),
                option_bool(settings.gps_new_sync),
            );
        }
        None => {
            let _ = writeln!(out, "01/31: not read");
        }
    }

    let sleep = &report.files.sleep;
    match &sleep.dictionary {
        Some(file) => {
            let _ = writeln!(
                out,
                "Sleep dictionary: {} / bytes={} / records={} / insideWindow={}",
                file_line(file),
                file.raw_bytes,
                option_count(sleep.dictionary_records),
                option_count(sleep.dictionary_records_in_window),
            );
        }
        None => {
            let _ = writeln!(out, "Sleep dictionary: not requested");
        }
    }
    match &sleep.legacy {
        Some(file) => {
            let _ = writeln!(out, "Sleep legacy: {}", file_line(file));
        }
        None => {
            let _ = writeln!(
                out,
                "Sleep legacy: not attempted / {}",
                sleep
                    .legacy_reason
                    .as_deref()
                    .unwrap_or("no reason recorded")
            );
        }
    }
    if !sleep.legacy_names.is_empty() {
        let _ = writeln!(
            out,
            "Legacy files offered: {}",
            sleep.legacy_names.join(",")
        );
    }

    match &report.files.stress {
        Some(stress) => {
            for file in &stress.files {
                let _ = writeln!(out, "Stress ({}): {}", stress.source, file_line(file));
                if let Some(FileShape::Stress(shape)) = &file.shape {
                    let _ = writeln!(
                        out,
                        "  stress shape: version={} / fileSize={} / bitmap={} / body={} / dividingStrides={} / beStrides={} / leStrides={}",
                        shape.version,
                        shape.file_size,
                        shape.bitmap,
                        shape.body_length,
                        join_usize(&shape.dividing_strides),
                        join_strides(&shape.big_endian_strides),
                        join_strides(&shape.little_endian_strides),
                    );
                }
            }
        }
        None => {
            let _ = writeln!(
                out,
                "Stress: not requested (20/09 auto stress not advertised)"
            );
        }
    }

    for note in &report.notes {
        let _ = writeln!(out, "Note: {}", redact_text(note));
    }
    let _ = writeln!(out, "Bundle: {}", directory.display());
    if wrote_raw {
        let _ = writeln!(
            out,
            "Raw files: {} (mode 0600, directory 0700) - PRIVATE HEALTH DATA, NEVER COMMIT OR SHARE. Delete after review.",
            directory.join(RAW_DIRECTORY).display()
        );
    } else {
        let _ = writeln!(
            out,
            "Raw files: not written (pass --keep-raw only when the stress layout needs raw bytes)"
        );
    }
    let _ = writeln!(
        out,
        "Check: open Huawei Health on the phone and confirm it still reconnects to the watch."
    );
    out
}

fn account_line(account: &AccountEvidence) -> String {
    match &account.reply {
        Some(reply) => {
            let tags = reply.tlv.as_ref().map_or_else(
                || "notTlv".to_owned(),
                |tlv| {
                    tlv.entries
                        .iter()
                        .map(|entry| format!("{:02x}:{}", entry.tag, entry.length))
                        .collect::<Vec<_>>()
                        .join(",")
                },
            );
            format!(
                "{} / bytes={} / tags={} / status={}",
                account.response,
                reply.payload_len,
                tags,
                reply
                    .status_code
                    .map_or_else(|| "ok".to_owned(), |code| format!("0x{code:08x}")),
            )
        }
        None => format!("{} / no reply body", account.response),
    }
}

fn file_line(file: &FileEvidence) -> String {
    let outcome = match file.outcome {
        Outcome::Ok => "ok",
        Outcome::Error => "error",
        Outcome::Skipped => "skipped",
    };
    match &file.detail {
        Some(detail) => format!(
            "{} name={} bytes={} detail={}",
            outcome,
            file.name,
            file.raw_bytes,
            redact_text(detail)
        ),
        None => format!("{} name={} bytes={}", outcome, file.name, file.raw_bytes),
    }
}

fn option_bool(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "true",
        Some(false) => "false",
        None => "unknown",
    }
}

fn option_count(value: Option<usize>) -> String {
    value.map_or_else(|| "unknown".to_owned(), |value| value.to_string())
}

fn join_usize(values: &[usize]) -> String {
    values
        .iter()
        .map(usize::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

fn join_strides(strides: &[huabridge_proto::evidence::CandidateStride]) -> String {
    strides
        .iter()
        .map(|stride| format!("{}x{}", stride.stride, stride.count))
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_session::evidence::{
        CapabilityEvidence, ConnectionEvidence, FilesEvidence, SleepEvidence,
    };

    fn report_with_secret() -> EvidenceReport {
        EvidenceReport {
            format_version: 1,
            since: "2026-11-01T00:00:00Z".to_owned(),
            until: "2026-11-30T00:00:00Z".to_owned(),
            model: "watch-fit-4".to_owned(),
            connection: ConnectionEvidence {
                pairing_intent: "reconnect".to_owned(),
                authentication_path: "hiChain".to_owned(),
                support_type: 4,
                authentication_version: 3,
                authentication_mode: 4,
                encryption_method: "aesGcm",
                transactions_encrypted: true,
            },
            account: AccountEvidence {
                response: "receivedButUnclassified".to_owned(),
                reply: Some(huabridge_proto::evidence::summarize_payload(&[
                    0x01, 0x00, 0x7f, 0x04, 0x00, 0x01, 0x86, 0xa0,
                ])),
            },
            capabilities: CapabilityEvidence {
                service_count: 1,
                command_count: 1,
                expanded_bits: vec![143],
                tru_sleep_command: true,
                auto_stress_command: true,
                dictionary_sleep_bit: true,
                bed_time_bit: true,
            },
            files: FilesEvidence {
                sync_settings: None,
                sleep: SleepEvidence {
                    dictionary: Some(FileEvidence {
                        name: "sequence_data".to_owned(),
                        outcome: Outcome::Error,
                        detail: Some(
                            "transfer failed for AA:BB:CC:DD:EE:FF account 12345678901234567890"
                                .to_owned(),
                        ),
                        raw_bytes: 0,
                        shape: None,
                    }),
                    dictionary_records: None,
                    dictionary_records_in_window: None,
                    legacy_attempted: false,
                    legacy_reason: Some("sequence_data was empty".to_owned()),
                    legacy_names: Vec::new(),
                    legacy: None,
                },
                stress: None,
            },
            notes: vec!["sequence_data was empty or refused".to_owned()],
        }
    }

    #[test]
    fn the_summary_and_json_never_echo_an_address_or_account_id() {
        let report = report_with_secret();
        let summary = render_summary(&report, Path::new("/private/bundle"), false);
        let json = to_json(&report).expect("json");
        let text = Value::Object(json).to_string();
        for secret in ["AA:BB:CC:DD:EE:FF", "12345678901234567890"] {
            assert!(
                !summary.contains(secret),
                "summary leaked {secret}: {summary}"
            );
            assert!(!text.contains(secret), "JSON leaked {secret}: {text}");
        }
        assert!(summary.contains("receivedButUnclassified"));
        assert!(summary.contains("tags=01:0,7f:4"));
        assert!(summary.contains("status=ok"));
    }

    #[test]
    fn raw_file_names_stay_inside_the_raw_directory() {
        assert_eq!(safe_file_name("../../secret"), ".._.._secret");
        assert_eq!(safe_file_name(""), "file.bin");
    }
}
