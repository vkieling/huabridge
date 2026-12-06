//! Diagnostic evidence collection over one read-only `files` connection.
//!
//! This is the orchestration behind `huabridge-cli diagnose --evidence <dir>`
//! (`docs/evidence.md`). It answers three open questions without exporting health data:
//!
//! - the Fit 4 stress file reports format version 3584, which this build does not parse
//!   (`docs/data/files.md`): the bundle carries its documented header fields and structural hints;
//! - recent detailed sleep is missing: the bundle carries the TruSleep dictionary header, record
//!   count and how many records fall inside the window, the `01/31` sync bits, and the legacy
//!   `sleep_state.bin` outcome;
//! - the `1a/05` account reply was never captured: [`AuthenticatedSession::account_report`] now
//!   keeps a privacy-safe shape of the reply from the connection that opened this session.
//!
//! The run is one connection with one attempt. It sends only the `Files` area's policy rows
//! (`01/31`, `2C/01`, `2C/03`, `2C/04`, `2C/06`, `0A/01`–`0A/06`) plus the handshake and the
//! account submission every authenticated connection sends; it never binds, never writes a
//! setting and never widens `huabridge_proto::policy`.
//!
//! Raw file bytes never enter the report. They are returned to the caller, which writes them only
//! behind the CLI's explicit `--keep-raw` switch, with mode 0600 in a 0700 directory.

use serde::Serialize;

use huabridge_proto::codec::device::SettingRelated;
use huabridge_proto::codec::file_transfer::{FileType, LegacyFileKind};
use huabridge_proto::evidence::{
    self as shape, LegacySleepShape, OpaqueShape, PayloadShape, SequenceShape, StressShape,
};
use huabridge_proto::parsers::sequence::parse_sequence;
use huabridge_proto::policy::Area;

use crate::areas::files::{self, RawFile};
use crate::areas::{self, epoch_seconds};
use crate::connect::{AuthenticatedSession, SessionIntent};
use crate::fetch::FetchWindow;

/// Version of the evidence document. Bump it when a field is renamed or removed.
pub const FORMAT_VERSION: u32 = 1;

/// The one connection's evidence report.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceReport {
    /// Shape version of this document.
    pub format_version: u32,
    /// Window start in ISO 8601.
    pub since: String,
    /// Window end in ISO 8601.
    pub until: String,
    /// Registry model id, never the Bluetooth name.
    pub model: String,
    /// What the session negotiated.
    pub connection: ConnectionEvidence,
    /// The `1a/05` submission.
    pub account: AccountEvidence,
    /// Advertised services, commands and the bits these three gaps depend on.
    pub capabilities: CapabilityEvidence,
    /// The files area's diagnostic reads.
    pub files: FilesEvidence,
    /// Protocol-level observations (no values).
    pub notes: Vec<String>,
}

/// The negotiated connection facts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionEvidence {
    /// `firstBind`, `resumeBind` or `reconnect`.
    pub pairing_intent: String,
    /// `legacy`, `hiChainLite` or `hiChain`.
    pub authentication_path: String,
    /// LinkParams device support type.
    pub support_type: u8,
    /// LinkParams authentication version.
    pub authentication_version: u8,
    /// The `01/33` auth-mode byte.
    pub authentication_mode: u8,
    /// `aesCbc` or `aesGcm`.
    pub encryption_method: &'static str,
    /// Whether post-auth payloads were sealed.
    pub transactions_encrypted: bool,
}

/// The `1a/05` reply, described by shape only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountEvidence {
    /// `receivedButUnclassified` or `sentNoReplyBeforeTimeout`.
    pub response: String,
    /// Payload length, TLV tags/lengths/classes and the `7f` code; `None` on a timeout.
    pub reply: Option<PayloadShape>,
}

/// The capability facts that decide the three reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityEvidence {
    /// Number of advertised services.
    pub service_count: usize,
    /// Number of advertised commands over every service.
    pub command_count: usize,
    /// Expanded `01/37` bits, as protocol ids.
    pub expanded_bits: Vec<u16>,
    /// `07/16` (TruSleep) advertised.
    pub tru_sleep_command: bool,
    /// `20/09` (auto stress) advertised.
    pub auto_stress_command: bool,
    /// Expanded bit 143 (`dictSleepSync`).
    pub dictionary_sleep_bit: bool,
    /// Expanded bit 199 (`bedTime`).
    pub bed_time_bit: bool,
}

/// The `01/31` sync switches, without the smartwatch version string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSettingsEvidence {
    /// Tag `02` bit `0x02`.
    pub tru_sleep_new_sync: Option<bool>,
    /// Tag `02` bit `0x04`.
    pub rri_new_sync: Option<bool>,
    /// Tag `02` bit `0x08`.
    pub gps_new_sync: Option<bool>,
}

/// One downloaded file, or the reason it did not arrive.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEvidence {
    /// Protocol file name (`sequence_data`, `rrisqi_data.bin`, …).
    pub name: String,
    /// `ok`, `error` or `skipped`.
    pub outcome: EvidenceOutcome,
    /// The redacted failure text, when the read failed.
    pub detail: Option<String>,
    /// Bytes received.
    pub raw_bytes: usize,
    /// Shape, when bytes arrived and this reader knows the format.
    pub shape: Option<FileShape>,
}

/// How one diagnostic read ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EvidenceOutcome {
    /// The file arrived and was described.
    Ok,
    /// The request or transfer failed.
    Error,
    /// The capability gate or a documented fallback rule kept it from running.
    Skipped,
}

/// A privacy-safe file description.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "format", rename_all = "camelCase")]
pub enum FileShape {
    /// `sequence_data` (TruSleep dictionary).
    Sequence(SequenceShape),
    /// `rrisqi_data.bin` stress container.
    Stress(StressShape),
    /// `sleep_state.bin`.
    LegacySleep(LegacySleepShape),
    /// A file this build does not parse.
    Opaque(OpaqueShape),
}

/// The two sleep sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepEvidence {
    /// The dictionary download, when bit 143 selected it.
    pub dictionary: Option<FileEvidence>,
    /// Records the dictionary parsed.
    pub dictionary_records: Option<usize>,
    /// Those of them whose window overlaps the requested one; zero is the missing-recent-sleep
    /// evidence.
    pub dictionary_records_in_window: Option<usize>,
    /// Whether the legacy fallback was attempted.
    pub legacy_attempted: bool,
    /// Why it was or was not attempted.
    pub legacy_reason: Option<String>,
    /// The files the legacy init offered.
    pub legacy_names: Vec<String>,
    /// The legacy `sleep_state.bin` shape, or its failure.
    pub legacy: Option<FileEvidence>,
}

/// The stress read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StressEvidence {
    /// `newSync` or `oldSync`, from `01/31`.
    pub source: &'static str,
    /// Files read on this connection.
    pub files: Vec<FileEvidence>,
}

/// The files area's diagnostic reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesEvidence {
    /// The `01/31` switches, when they parsed.
    pub sync_settings: Option<SyncSettingsEvidence>,
    /// TruSleep evidence.
    pub sleep: SleepEvidence,
    /// Stress evidence, absent when `20/09` is not advertised.
    pub stress: Option<StressEvidence>,
}

/// The report plus the bytes a `--keep-raw` run may write.
#[derive(Debug, Clone, PartialEq)]
pub struct EvidenceBundle {
    /// The privacy-safe document.
    pub report: EvidenceReport,
    /// Verbatim files; never serialised.
    pub raw_files: Vec<RawFile>,
}

/// Collects the evidence over an open `fetch files` session.
///
/// The caller must have opened the session with [`SessionIntent::Fetch`] for [`Area::Files`].
/// Nothing here opens a connection, retries, binds, or sends a command outside that area's policy
/// rows.
pub async fn collect(session: &mut AuthenticatedSession, window: &FetchWindow) -> EvidenceBundle {
    let mut notes = Vec::new();
    let mut raw_files = Vec::new();
    // This connection repeats `2C/01`/`0A/01` for the dictionary and the stress file, exactly as
    // the normal files area does; the framing channel refuses a repeated key until it is told.
    session
        .channel_mut()
        .wire_mut()
        .set_allows_repeated_requests(true);
    let capabilities = session.capabilities().capabilities.clone();
    let account = account_evidence(session);
    let support_type = session.support_type();
    let authentication_version = session.authentication_version();
    let authentication_mode = session.authentication_mode();
    let encryption_method = match session.encryption_method() {
        0x00 => "aesCbc",
        _ => "aesGcm",
    };
    let connection = ConnectionEvidence {
        pairing_intent: session.pairing_intent_name().to_owned(),
        authentication_path: session.authentication_path().as_str().to_owned(),
        support_type,
        authentication_version,
        authentication_mode,
        encryption_method,
        transactions_encrypted: session.channel().transactions_encrypted(),
    };
    let capability_evidence = CapabilityEvidence {
        service_count: capabilities.supported_services.len(),
        command_count: capabilities
            .supported_commands_by_service
            .values()
            .map(std::collections::BTreeSet::len)
            .sum(),
        expanded_bits: capabilities
            .expanded_capability_ids
            .iter()
            .copied()
            .collect(),
        tru_sleep_command: capabilities.supports_command(0x07, 0x16),
        auto_stress_command: capabilities.supports_command(0x20, 0x09),
        dictionary_sleep_bit: capabilities
            .has_bit(huabridge_proto::codec::capabilities::ExpandedCapability::DICT_SLEEP_SYNC),
        bed_time_bit: capabilities
            .has_bit(huabridge_proto::codec::capabilities::ExpandedCapability::BED_TIME),
    };
    if session.request_intent() != SessionIntent::Fetch(Area::Files) {
        notes.push("this session was not opened for the files area; no file was read".to_owned());
    }

    let settings = match areas::device::setting_related(session).await {
        Ok(settings) => Some(settings),
        Err(error) => {
            notes.push(format!("01/31 settings read failed: {error}"));
            None
        }
    };
    let sync_settings = settings.as_ref().map(sync_settings_evidence);
    let new_rri_sync = settings
        .as_ref()
        .and_then(|settings| settings.rri_new_sync)
        .unwrap_or(true);

    let since = epoch_seconds(window.since);
    let until = epoch_seconds(window.until);
    let mut sleep = SleepEvidence {
        dictionary: None,
        dictionary_records: None,
        dictionary_records_in_window: None,
        legacy_attempted: false,
        legacy_reason: None,
        legacy_names: Vec::new(),
        legacy: None,
    };
    let need_legacy;
    if capability_evidence.tru_sleep_command {
        let mut transfer = files::Transfer::for_evidence(session, since, until);
        if capability_evidence.dictionary_sleep_bit {
            match transfer
                .download_quiet(
                    "sequence_data",
                    FileType::SequenceData,
                    huabridge_proto::codec::file_transfer::SEQUENCE_DATA_DICTIONARY_ID,
                )
                .await
            {
                Ok(data) => {
                    let records = parse_sequence(&data).map(|file| file.records);
                    if let Ok(records) = &records {
                        sleep.dictionary_records = Some(records.len());
                        sleep.dictionary_records_in_window = Some(
                            records
                                .iter()
                                .filter(|record| record.end >= since && record.start < until)
                                .count(),
                        );
                    }
                    sleep.dictionary = Some(FileEvidence {
                        name: "sequence_data".to_owned(),
                        outcome: EvidenceOutcome::Ok,
                        detail: None,
                        raw_bytes: data.len(),
                        shape: Some(FileShape::Sequence(shape::describe_sequence(&data))),
                    });
                    raw_files.push(RawFile {
                        name: "sequence_data.bin".to_owned(),
                        data,
                    });
                    if sleep.dictionary_records_in_window == Some(0) {
                        notes.push(
                            "sequence_data parsed records, but none overlaps the requested window"
                                .to_owned(),
                        );
                    }
                    need_legacy = false;
                }
                Err(error) => {
                    let empty = files::is_empty_dictionary(&error);
                    need_legacy = empty;
                    sleep.dictionary = Some(FileEvidence {
                        name: "sequence_data".to_owned(),
                        outcome: EvidenceOutcome::Error,
                        detail: Some(error.to_string()),
                        raw_bytes: 0,
                        shape: None,
                    });
                    if empty {
                        notes.push(
                            "sequence_data was empty or refused; the documented legacy fallback runs"
                                .to_owned(),
                        );
                    }
                }
            }
        } else {
            need_legacy = true;
            sleep.legacy_reason = Some(
                "expanded capability 143 (dictSleepSync) is not set, so the legacy sleep path is the documented source"
                    .to_owned(),
            );
            notes.push(
                "expanded capability 143 (dictSleepSync) is not set; sequence_data was not requested"
                    .to_owned(),
            );
        }

        if need_legacy {
            sleep.legacy_attempted = true;
            let mut transfer = files::Transfer::for_evidence(session, since, until);
            match transfer
                .download_legacy_quiet(FileType::SleepState, LegacyFileKind::Sleep)
                .await
            {
                Ok(files) => {
                    let names: Vec<String> = files.iter().map(|(name, _)| name.clone()).collect();
                    sleep.legacy_names = names;
                    for (name, data) in files {
                        let shape = if name.contains("sleep_state") {
                            FileShape::LegacySleep(shape::describe_legacy_sleep(&data))
                        } else {
                            FileShape::Opaque(shape::describe_opaque(&data))
                        };
                        if sleep.legacy.is_none() || name.contains("sleep_state") {
                            sleep.legacy = Some(FileEvidence {
                                name: name.clone(),
                                outcome: EvidenceOutcome::Ok,
                                detail: None,
                                raw_bytes: data.len(),
                                shape: Some(shape),
                            });
                        }
                        raw_files.push(RawFile { name, data });
                    }
                }
                Err(error) => {
                    sleep.legacy = Some(FileEvidence {
                        name: "sleep_state.bin".to_owned(),
                        outcome: EvidenceOutcome::Error,
                        detail: Some(error.to_string()),
                        raw_bytes: 0,
                        shape: None,
                    });
                }
            }
        } else if sleep.dictionary.is_some() {
            sleep.legacy_reason = Some(
                "the dictionary was read; the documented legacy fallback runs only when it is empty"
                    .to_owned(),
            );
        }
    } else {
        notes.push("07/16 TruSleep is not advertised; no sleep file was requested".to_owned());
        sleep.legacy_reason = Some("07/16 TruSleep is not advertised".to_owned());
    }

    let stress = if capability_evidence.auto_stress_command {
        let source = if new_rri_sync { "newSync" } else { "oldSync" };
        let mut evidence_files = Vec::new();
        let mut transfer = files::Transfer::for_evidence(session, since, until);
        if new_rri_sync {
            match transfer
                .download_quiet("rrisqi_data.bin", FileType::Rri, 0)
                .await
            {
                Ok(data) => {
                    evidence_files.push(FileEvidence {
                        name: "rrisqi_data.bin".to_owned(),
                        outcome: EvidenceOutcome::Ok,
                        detail: None,
                        raw_bytes: data.len(),
                        shape: Some(FileShape::Stress(shape::describe_stress(&data))),
                    });
                    raw_files.push(RawFile {
                        name: "rrisqi_data.bin".to_owned(),
                        data,
                    });
                }
                Err(error) => {
                    evidence_files.push(FileEvidence {
                        name: "rrisqi_data.bin".to_owned(),
                        outcome: EvidenceOutcome::Error,
                        detail: Some(error.to_string()),
                        raw_bytes: 0,
                        shape: None,
                    });
                }
            }
        } else {
            match transfer
                .download_legacy_quiet(FileType::Rri, LegacyFileKind::Rri)
                .await
            {
                Ok(files) => {
                    for (name, data) in files {
                        evidence_files.push(FileEvidence {
                            name: name.clone(),
                            outcome: EvidenceOutcome::Ok,
                            detail: None,
                            raw_bytes: data.len(),
                            shape: Some(FileShape::Stress(shape::describe_stress(&data))),
                        });
                        raw_files.push(RawFile { name, data });
                    }
                }
                Err(error) => {
                    evidence_files.push(FileEvidence {
                        name: "rrisqi_data.bin".to_owned(),
                        outcome: EvidenceOutcome::Error,
                        detail: Some(error.to_string()),
                        raw_bytes: 0,
                        shape: None,
                    });
                }
            }
        }
        Some(StressEvidence {
            source,
            files: evidence_files,
        })
    } else {
        notes.push("20/09 auto stress is not advertised; no stress file was requested".to_owned());
        None
    };

    EvidenceBundle {
        report: EvidenceReport {
            format_version: FORMAT_VERSION,
            since: areas::iso(window.since.timestamp()),
            until: areas::iso(window.until.timestamp()),
            model: session.profile().id.clone(),
            connection,
            account,
            capabilities: capability_evidence,
            files: FilesEvidence {
                sync_settings,
                sleep,
                stress,
            },
            notes,
        },
        raw_files,
    }
}

fn account_evidence(session: &AuthenticatedSession) -> AccountEvidence {
    match session.account_report() {
        Some(report) => AccountEvidence {
            response: report.response.as_str().to_owned(),
            reply: report.reply,
        },
        None => AccountEvidence {
            response: "notSent".to_owned(),
            reply: None,
        },
    }
}

fn sync_settings_evidence(settings: &SettingRelated) -> SyncSettingsEvidence {
    SyncSettingsEvidence {
        tru_sleep_new_sync: settings.tru_sleep_new_sync,
        rri_new_sync: settings.rri_new_sync,
        gps_new_sync: settings.gps_new_sync,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sync_settings_keep_only_the_three_switches() {
        let settings = SettingRelated {
            tru_sleep_new_sync: Some(true),
            rri_new_sync: Some(false),
            gps_new_sync: Some(true),
            raw: Some(0xffff),
            smart_watch_version: Some("SN-0123456789ABCDEF".to_owned()),
        };
        let evidence = sync_settings_evidence(&settings);
        assert_eq!(evidence.tru_sleep_new_sync, Some(true));
        assert_eq!(evidence.rri_new_sync, Some(false));
        assert_eq!(evidence.gps_new_sync, Some(true));
    }
}
