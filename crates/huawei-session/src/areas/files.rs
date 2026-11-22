//! Files area (`2C` new sync and `0A` old sync): TruSleep, stress, ECG and workout tracks.
//!
//! Port of `HuaweiFileReader.read`, `readDictionarySleep`, `readLegacyTruSleep`, `readStress`,
//! `readECG` and `readWorkoutFiles` (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`) plus
//! `HuaweiFileDownloader.download`/`downloadLegacy`
//! (`macos/Sources/HuaweiWatchData/HuaweiFileDownloader.swift`); spec:
//! `service/devices/huawei/HuaweiFileDownloadManager.java`,
//! `devices/huawei/packets/FileDownloadService2C.java`, `FileDownloadService0A.java` and
//! `docs/data/files.md`.
//!
//! Fit 4 behaviour reproduced here:
//!
//! - quirk 2: every `sequence_data` block request repeats the dictionary id `04 = 700013`; without
//!   it the watch pushes nothing;
//! - quirk 4: the dictionary contains only stale nights, so the `07/0D` records from the sleep
//!   area are kept as well (the caller runs both areas);
//! - quirk 7: an old workout's PDR file answers `2C/01` without a file id, so that workout reports
//!   `pdrError` while its GPS file still downloads;
//! - the old-sync `0A/05` packet numbering starts at zero for every block while the Swift client
//!   keeps one expected number, so a second block of `sleep_state.bin` fails with a packet-number
//!   mismatch. That failure is the documented fallback failure and is reported, not fixed.
//!
//! `settings decide new vs old sync`: `01/31` bits `0x02` (TruSleep) and `0x04` (RRI). A failed
//! settings read falls back to new sync, like the Swift `?? true`.
//!
//! Raw bytes are returned alongside the parsed results ([`RawFile`]) so the CLI can store them
//! verbatim; they are skipped in the JSON serialization.

use std::time::Duration;

use serde::Serialize;
use tokio::time::Instant;

use huawei_proto::codec::capabilities::ExpandedCapability;
use huawei_proto::codec::device::SettingRelated;
use huawei_proto::codec::file_transfer::{
    self, FileTransferError, FileType, LegacyFileKind, LegacyReassembly, Reassembly,
    ReassemblyProgress,
};
use huawei_proto::codec::workout::WorkoutNumbers;
use huawei_proto::parsers::ecg::{self, EcgFile};
use huawei_proto::parsers::gps::{self, GpsTrack};
use huawei_proto::parsers::pdr::{self, PdrTrack};
use huawei_proto::parsers::sequence::{self, SleepStage, SleepSummary};
use huawei_proto::parsers::stress::{self, StressEntry, StressParse};
use huawei_proto::tlv::{Tlv, TlvField};

use super::{AreaError, ReaderOptions, epoch_seconds, iso};
use crate::areas::device::setting_related;
use crate::channel::{ChannelError, EncryptedRequest};
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow};

/// Timeout the Swift downloader applies to `2C/01` and `2C/03` (`timeout: 12`).
const INIT_TIMEOUT: Duration = Duration::from_secs(12);

/// Bytes one `2C/04` asks for when `2C/03` omitted the block size.
const DEFAULT_BLOCK_SIZE: usize = 4_096;

/// Largest number of block requests one file may need, from the Swift `blocks <= 10_000` guard.
const MAXIMUM_BLOCKS: usize = 10_000;

/// The workout list the files area uses to find `<number>_gps.bin` / `<number>_pdr.bin`.
///
/// The files intent may not send `17/07` (`huawei_proto::policy`), so [`crate::fetch`] supplies the
/// list from the workouts area or from its own read-only workouts connection. When that list is
/// unavailable the workout tracks are reported as an error while the rest of the area is read,
/// like the Swift `try/catch` around `readWorkoutFiles`.
#[derive(Debug, Clone, Copy)]
pub enum WorkoutList<'a> {
    /// The workouts that announced a trajectory file, in `17/07` order.
    Numbers(&'a [WorkoutNumbers]),
    /// The list could not be read; the string is the reason.
    Unavailable(&'a str),
}

/// One raw file the reader stored in memory for the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFile {
    /// File name the watch used, safe to use as a path component once slashes are removed.
    pub name: String,
    /// Verbatim bytes the watch sent.
    pub data: Vec<u8>,
}

/// A sub-read that can be parsed, skipped by its gate, or failed.
///
/// Port of the three dictionary shapes the Swift file reader assigns: a parsed value,
/// `["error": …]` and `["skipped": …]` (`HuaweiFileReader.swift`). Serialized untagged so the JSON
/// has exactly those keys.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum SubRead<T> {
    /// The sub-read parsed.
    Parsed(T),
    /// The sub-read failed; the string is its redacted message.
    Error {
        /// The Swift `error.localizedDescription` text.
        error: String,
    },
    /// The capability gate is not set.
    Skipped {
        /// Why the sub-read did not run.
        skipped: String,
    },
}

impl<T> SubRead<T> {
    /// Builds the `skipped` shape.
    #[must_use]
    pub fn skipped(reason: impl Into<String>) -> Self {
        Self::Skipped {
            skipped: reason.into(),
        }
    }

    /// Builds the `error` shape.
    #[must_use]
    pub fn error(reason: impl Into<String>) -> Self {
        Self::Error {
            error: reason.into(),
        }
    }
}

/// Result of the files area.
///
/// Port of the dictionary `HuaweiFileReader.read` builds
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilesRead {
    /// Window start in ISO 8601.
    pub since: String,
    /// Window end in ISO 8601.
    pub until: String,
    /// `01/31` flags, when they parsed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sync_settings: Option<SettingRelated>,
    /// TruSleep: the dictionary (`sequence_data`) or the legacy `sleep_state.bin`.
    pub sleep: SubRead<LegacyOrDictionarySleep>,
    /// `sleepLegacy`: the legacy file read when the dictionary was empty.
    ///
    /// The Swift reader adds this next to the dictionary's "empty file" error instead of replacing
    /// it (`HuaweiFileReader.swift`), so recent nights are still reachable.
    #[serde(rename = "sleepLegacy", skip_serializing_if = "Option::is_none")]
    pub sleep_legacy: Option<LegacySleep>,
    /// Stress (`rrisqi_data.bin`, new or old sync).
    pub stress: SubRead<StressResult>,
    /// ECG, only when expanded bit 106 is set.
    pub ecg: SubRead<EcgFile>,
    /// GPS and PDR tracks, one entry per workout with a trajectory file.
    pub workout_files: SubRead<Vec<WorkoutFiles>>,
    /// Raw bytes for the CLI's sample store; never serialized.
    #[serde(skip)]
    pub raw_files: Vec<RawFile>,
}

/// The TruSleep dictionary (`sequence_data`, dictionary 700013).
///
/// Port of `HuaweiFileReader.readDictionarySleep`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DictionarySleep {
    /// Source marker printed by the Swift reader.
    pub source: String,
    /// File header fields.
    pub header: SequenceHeaderOut,
    /// One entry per dictionary night.
    pub sleeps: Vec<DictionarySleepNight>,
}

/// The fields of a `sequence_data` header the Swift reader prints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceHeaderOut {
    /// Dictionary id (`700013` for sleep).
    #[serde(rename = "dictID")]
    pub dict_id: u32,
    /// File type (`1` for the sleep dictionary).
    pub file_type: u16,
    /// File format version.
    pub file_version: u16,
    /// Declared payload size.
    pub data_size: u32,
}

/// One dictionary night.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionarySleepNight {
    /// Window start, epoch seconds.
    pub start: u32,
    /// Window start in ISO 8601.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// Window end, epoch seconds.
    pub end: u32,
    /// Window end in ISO 8601.
    #[serde(rename = "endISO")]
    pub end_iso: String,
    /// Named dictionary values.
    pub summary: SleepSummary,
    /// Merged stages, when the detail block carried any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stages: Option<Vec<SleepStage>>,
}

/// The legacy `sleep_state.bin` fallback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LegacySleep {
    /// Source marker printed by the Swift reader.
    pub source: String,
    /// Sleep windows from every `sleep_state.bin` record.
    pub periods: Vec<LegacyPeriod>,
    /// File names the watch offered.
    pub files: Vec<String>,
}

/// One legacy sleep window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyPeriod {
    /// Start, epoch seconds.
    pub start: u32,
    /// Start in ISO 8601.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// End, epoch seconds.
    pub end: u32,
    /// End in ISO 8601.
    #[serde(rename = "endISO")]
    pub end_iso: String,
}

/// Either TruSleep source, chosen by the capability bit and the sync flag.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum LegacyOrDictionarySleep {
    /// The dictionary (`sequence_data`, bit 143).
    Dictionary(DictionarySleep),
    /// The legacy `sleep_state.bin`.
    Legacy(LegacySleep),
}

/// The stress result: the new-sync parser output or the old-sync entry list.
///
/// Port of the two shapes `HuaweiFileReader.readStress` returns
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`).
#[derive(Debug, Clone, PartialEq)]
pub enum StressResult {
    /// New sync: `HuaweiFileParsers.parseStress`'s dictionary.
    Parsed(StressParse),
    /// Old sync: `["entries": …]`.
    Legacy {
        /// Entries merged from every old-sync file.
        entries: Vec<StressEntry>,
    },
}

impl Serialize for StressResult {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Parsed(parse) => parse.serialize(serializer),
            Self::Legacy { entries } => {
                use serde::ser::SerializeStruct;
                let mut state = serializer.serialize_struct("LegacyStress", 1)?;
                state.serialize_field("entries", entries)?;
                state.end()
            }
        }
    }
}

/// One workout's GPS and PDR tracks.
///
/// Port of one element of `HuaweiFileReader.readWorkoutFiles`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutFiles {
    /// Workout number from `17/07`.
    pub workout_number: i64,
    /// Parsed GPS track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gps: Option<GpsTrack>,
    /// GPS download/parse failure text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gps_error: Option<String>,
    /// Parsed PDR track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdr: Option<PdrTrack>,
    /// PDR download/parse failure text; the documented missing-file-id quirk lands here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdr_error: Option<String>,
}

/// Reads the files areas inside the window.
///
/// Port of `HuaweiFileReader.read(using:capabilities:options:)`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`). The workout numbers come from the
/// caller because the files intent cannot send `17/07`; see [`crate::fetch`].
///
/// # Errors
///
/// A channel failure, or a failed TruSleep/stress/ECG transfer (the lane requires the files area to
/// report a transfer failure as its error rather than hiding it in a sub-read). Per-workout
/// GPS/PDR failures stay in their own entries, which keeps the documented PDR quirk visible while
/// the GPS file downloads.
pub async fn read(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    options: ReaderOptions,
    workouts: WorkoutList<'_>,
    progress: &mut dyn FetchProgressSink,
) -> Result<FilesRead, AreaError> {
    let capabilities = &session.capabilities().capabilities;
    let tru_sleep_supported = capabilities.supports_command(0x07, 0x16);
    let stress_supported = capabilities.supports_command(0x20, 0x09);
    let has_dictionary_sleep = capabilities.has_bit(ExpandedCapability::DICT_SLEEP_SYNC);
    let has_ecg = capabilities.has_bit(ExpandedCapability::ECG);
    let has_bed_time = capabilities.has_bit(ExpandedCapability::BED_TIME);

    let mut result = FilesRead {
        since: iso(window.since.timestamp()),
        until: iso(window.until.timestamp()),
        sync_settings: None,
        sleep: SubRead::skipped("07/16 TruSleep is not advertised"),
        sleep_legacy: None,
        stress: SubRead::skipped("20/09 auto stress is not advertised"),
        ecg: SubRead::skipped("expanded capability 106 (ECG) is not set"),
        workout_files: SubRead::Parsed(Vec::new()),
        raw_files: Vec::new(),
    };

    match setting_related(session).await {
        Ok(settings) => result.sync_settings = Some(settings),
        Err(error) if error.is_session_too_long() => return Err(error),
        // The Swift reader's `try?`: new sync is the fallback.
        Err(_) => {}
    }
    let new_rri_sync = result
        .sync_settings
        .as_ref()
        .and_then(|settings| settings.rri_new_sync)
        .unwrap_or(true);

    let mut transfer = Transfer {
        session,
        since: epoch_seconds(window.since),
        until: epoch_seconds(window.until),
    };

    if tru_sleep_supported {
        if has_dictionary_sleep {
            let (sleep, legacy) =
                read_dictionary_sleep(&mut transfer, has_bed_time, progress, &mut result.raw_files)
                    .await?;
            result.sleep = sleep;
            result.sleep_legacy = legacy;
        } else {
            result.sleep = read_legacy_sleep(&mut transfer, progress, &mut result.raw_files)
                .await?
                .map_legacy();
        }
    }

    if stress_supported {
        result.stress = if new_rri_sync {
            read_stress_new(&mut transfer, progress, &mut result.raw_files).await?
        } else {
            read_stress_legacy(&mut transfer, progress, &mut result.raw_files).await?
        };
    }

    if has_ecg {
        result.ecg = read_ecg(&mut transfer, options, progress, &mut result.raw_files).await?;
    }

    result.workout_files = match workouts {
        WorkoutList::Numbers(numbers) => SubRead::Parsed(
            read_workout_files(
                &mut transfer,
                window.max_records,
                numbers,
                progress,
                &mut result.raw_files,
            )
            .await?,
        ),
        WorkoutList::Unavailable(reason) => SubRead::error(reason.to_owned()),
    };
    Ok(result)
}

/// The dictionary TruSleep read, plus the legacy fallback when the dictionary is empty.
///
/// Port of `HuaweiFileReader.readDictionarySleep` and the `sleepLegacy` branch of
/// `HuaweiFileReader.read` (`HuaweiFileReader.swift`): an "empty file"/"0 of" dictionary transfer
/// leaves the dictionary's error in `sleep` and adds the legacy file as `sleepLegacy`.
async fn read_dictionary_sleep(
    transfer: &mut Transfer<'_>,
    has_bed_time: bool,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<(SubRead<LegacyOrDictionarySleep>, Option<LegacySleep>), AreaError> {
    let data = match transfer
        .download(
            "sequence_data",
            FileType::SequenceData,
            file_transfer::SEQUENCE_DATA_DICTIONARY_ID,
            progress,
        )
        .await
    {
        Ok(data) => data,
        Err(AreaError::Transfer(error)) if is_empty_dictionary(&error) => {
            let legacy = match read_legacy_sleep(transfer, progress, raw).await? {
                SubRead::Parsed(sleep) => Some(sleep),
                SubRead::Error { .. } | SubRead::Skipped { .. } => None,
            };
            return Ok((SubRead::error(error.to_string()), legacy));
        }
        Err(error) => return Err(error),
    };
    raw.push(RawFile {
        name: "sequence_data.bin".to_owned(),
        data: data.clone(),
    });
    let parsed = sequence::parse_sequence(&data)?;

    let mut sleeps = Vec::with_capacity(parsed.records.len());
    for record in &parsed.records {
        let summary = sequence::sleep_summary(&record.summary)?;
        let fall_asleep = summary
            .integer("fallAsleepTime")
            .unwrap_or(i64::from(record.start));
        let bed_time = summary.integer("bedTime").unwrap_or(0);
        let valid = summary.integer("validData");
        let stage_start = if has_bed_time && valid != Some(-1) && bed_time > 0 {
            bed_time
        } else {
            (fall_asleep / 60) * 60
        };
        let stages = sequence::sleep_stages(&record.details, stage_start);
        sleeps.push(DictionarySleepNight {
            start: record.start,
            start_iso: iso(i64::from(record.start)),
            end: record.end,
            end_iso: iso(i64::from(record.end)),
            summary,
            stages: (!stages.is_empty()).then_some(stages),
        });
    }

    Ok((
        SubRead::Parsed(LegacyOrDictionarySleep::Dictionary(DictionarySleep {
            source: "sequence_data (dictionary 700013)".to_owned(),
            header: SequenceHeaderOut {
                dict_id: parsed.header.dict_id,
                file_type: parsed.header.file_type,
                file_version: parsed.header.file_version,
                data_size: parsed.header.data_size,
            },
            sleeps,
        })),
        None,
    ))
}

/// True when a dictionary transfer failed in a way that makes the legacy file worth trying.
fn is_empty_dictionary(error: &FileTransferError) -> bool {
    match error {
        FileTransferError::NoData => true,
        FileTransferError::Incomplete { received, .. } => *received == 0,
        _ => false,
    }
}

/// The legacy `sleep_state.bin` read.
///
/// Port of `HuaweiFileReader.readLegacyTruSleep`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`): little-endian 16-byte records with a
/// start/end pair, only for names containing `sleep_state`.
async fn read_legacy_sleep(
    transfer: &mut Transfer<'_>,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<LegacySleep>, AreaError> {
    let files = transfer
        .download_legacy(FileType::SleepState, LegacyFileKind::Sleep, progress)
        .await?;
    let mut periods = Vec::new();
    let mut names = Vec::with_capacity(files.len());
    for (name, data) in files {
        raw.push(RawFile {
            name: name.clone(),
            data: data.clone(),
        });
        names.push(name.clone());
        if !name.contains("sleep_state") {
            continue;
        }
        let mut offset = 0_usize;
        while data.len().saturating_sub(offset) >= 16 {
            let start = u32::from_le_bytes([
                data[offset],
                data[offset + 1],
                data[offset + 2],
                data[offset + 3],
            ]);
            let end = u32::from_le_bytes([
                data[offset + 4],
                data[offset + 5],
                data[offset + 6],
                data[offset + 7],
            ]);
            offset += 16;
            if end <= start {
                continue;
            }
            periods.push(LegacyPeriod {
                start,
                start_iso: iso(i64::from(start)),
                end,
                end_iso: iso(i64::from(end)),
            });
        }
    }
    Ok(SubRead::Parsed(LegacySleep {
        source: "sleep_state.bin".to_owned(),
        periods,
        files: names,
    }))
}

/// New-sync stress (`rrisqi_data.bin`).
///
/// Port of the `newSync` branch of `HuaweiFileReader.readStress`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`).
async fn read_stress_new(
    transfer: &mut Transfer<'_>,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<StressResult>, AreaError> {
    let data = transfer
        .download("rrisqi_data.bin", FileType::Rri, 0, progress)
        .await?;
    raw.push(RawFile {
        name: "rrisqi_data.bin".to_owned(),
        data: data.clone(),
    });
    Ok(SubRead::Parsed(StressResult::Parsed(stress::parse(&data))))
}

/// Old-sync stress: every named file, merged into one entry list.
///
/// Port of the old-sync branch of `HuaweiFileReader.readStress`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`).
async fn read_stress_legacy(
    transfer: &mut Transfer<'_>,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<StressResult>, AreaError> {
    let files = transfer
        .download_legacy(FileType::Rri, LegacyFileKind::Rri, progress)
        .await?;
    let mut entries = Vec::new();
    for (name, data) in files {
        raw.push(RawFile {
            name,
            data: data.clone(),
        });
        entries.extend_from_slice(stress::parse(&data).entries());
    }
    Ok(SubRead::Parsed(StressResult::Legacy { entries }))
}

/// `ecg_analysis_data.bin`, only when expanded bit 106 is set.
///
/// Port of `HuaweiFileReader.readECG`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`).
async fn read_ecg(
    transfer: &mut Transfer<'_>,
    options: ReaderOptions,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<EcgFile>, AreaError> {
    let data = transfer
        .download("ecg_analysis_data.bin", FileType::Ecg, 0, progress)
        .await?;
    raw.push(RawFile {
        name: "ecg_analysis_data.bin".to_owned(),
        data: data.clone(),
    });
    Ok(SubRead::Parsed(ecg::parse(
        &data,
        options.include_ecg_samples,
    )))
}

/// GPS and PDR tracks for every workout that announced a trajectory file.
///
/// Port of `HuaweiFileReader.readWorkoutFiles`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileReader.swift`). A failed file is reported in its
/// `gpsError`/`pdrError` entry so the other suffix still downloads (Fit 4 quirk 7).
async fn read_workout_files(
    transfer: &mut Transfer<'_>,
    max_records: usize,
    numbers: &[WorkoutNumbers],
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<Vec<WorkoutFiles>, AreaError> {
    let mut result = Vec::new();
    for workout in numbers
        .iter()
        .take(max_records)
        .filter(|workout| workout.has_trajectories)
    {
        let mut entry = WorkoutFiles {
            workout_number: workout.number,
            gps: None,
            gps_error: None,
            pdr: None,
            pdr_error: None,
        };
        let gps_name = format!("{}_gps.bin", workout.number);
        match transfer
            .download(&gps_name, FileType::Gps, 0, progress)
            .await
        {
            Ok(data) => {
                raw.push(RawFile {
                    name: gps_name.clone(),
                    data: data.clone(),
                });
                entry.gps = Some(gps::parse(&data));
            }
            Err(error) if error.is_session_too_long() => return Err(error),
            Err(error) => entry.gps_error = Some(error.to_string()),
        }
        let pdr_name = format!("{}_pdr.bin", workout.number);
        match transfer
            .download(&pdr_name, FileType::Pdr, 0, progress)
            .await
        {
            Ok(data) => {
                raw.push(RawFile {
                    name: pdr_name.clone(),
                    data: data.clone(),
                });
                entry.pdr = Some(pdr::parse(&data));
            }
            Err(error) if error.is_session_too_long() => return Err(error),
            Err(error) => entry.pdr_error = Some(error.to_string()),
        }
        result.push(entry);
    }
    Ok(result)
}

/// Builds the `2C/04` payload for one block.
///
/// Port of the block fields in `HuaweiFileDownloader.download`
/// (`macos/Sources/HuaweiWatchData/HuaweiFileDownloader.swift`): the dictionary id is repeated on
/// every `sequence_data` block, keyed on the requested file type.
///
/// `huawei_proto::codec::file_transfer::block_request` keys the dictionary id on the *allocated*
/// file id instead (Gadgetbridge's `RequestBlock` does the same), so it drops tag `04` whenever
/// the watch numbers the file anything but `0x16` — which is always. The simulator, Swift and the
/// observed Fit 4 require it (`docs/data/fit4-observed.md` quirk 2), so the correct payload is
/// built here until the codec is fixed; see the lane report's contract request.
fn block_payload(
    file_id: u8,
    offset: u32,
    size: u32,
    dictionary_id: u32,
    file_type: FileType,
) -> Vec<u8> {
    let mut fields = vec![
        TlvField::new(0x01, vec![file_id]),
        TlvField::new(0x02, offset.to_be_bytes().to_vec()),
        TlvField::new(0x03, size.to_be_bytes().to_vec()),
    ];
    if dictionary_id > 0 && file_type.is_sequence_data() {
        fields.push(TlvField::new(0x04, dictionary_id.to_be_bytes().to_vec()));
    }
    Tlv::encode(&fields)
}

/// One connection's file transfers.
struct Transfer<'a> {
    session: &'a mut AuthenticatedSession,
    since: u32,
    until: u32,
}

impl Transfer<'_> {
    /// New-sync download: init, info, blocks and the `file complete` reply.
    ///
    /// Port of `HuaweiFileDownloader.download`
    /// (`macos/Sources/HuaweiWatchData/HuaweiFileDownloader.swift`).
    async fn download(
        &mut self,
        name: &str,
        file_type: FileType,
        dictionary_id: u32,
        progress: &mut dyn FetchProgressSink,
    ) -> Result<Vec<u8>, AreaError> {
        progress.event(FetchEvent::Message(format!("file {name}")));
        let init =
            file_transfer::init_request(name, file_type, self.since, self.until, dictionary_id);
        let reply = self
            .session
            .request(
                EncryptedRequest::new(init.service, init.command, &init.payload)
                    .with_timeout(INIT_TIMEOUT),
            )
            .await?;
        let response = file_transfer::parse_init_response(&reply.payload)?;
        let mut reassembly = Reassembly::new(response.file_id, response.size)?;

        let info = file_transfer::info_request(response.file_id);
        let reply = self
            .session
            .request(
                EncryptedRequest::new(info.service, info.command, &info.payload)
                    .with_timeout(INIT_TIMEOUT),
            )
            .await?;
        let info = file_transfer::parse_info_response(&reply.payload)?;
        let block_size = usize::try_from(info.max_block_size).unwrap_or(DEFAULT_BLOCK_SIZE);
        let timeout = Duration::from_secs(info.timeout_seconds);

        let mut blocks = 0_usize;
        while !reassembly.is_complete() {
            blocks += 1;
            if blocks > MAXIMUM_BLOCKS {
                return Err(FileTransferError::Incomplete {
                    expected: reassembly.expected_size(),
                    received: reassembly.received(),
                }
                .into());
            }
            let want = reassembly.remaining().min(block_size);
            let offset = u32::try_from(reassembly.received()).unwrap_or(u32::MAX);
            let want_u32 = u32::try_from(want).unwrap_or(u32::MAX);
            let payload =
                block_payload(response.file_id, offset, want_u32, dictionary_id, file_type);
            // The block request is write-only: the watch answers with `2C/05` pushes.
            self.session
                .channel_mut()
                .send(
                    file_transfer::SERVICE_NEW_SYNC,
                    file_transfer::COMMAND_BLOCK,
                    &payload,
                    !info.no_encrypt,
                )
                .await?;

            let before = reassembly.received();
            let mut deadline = Instant::now() + timeout;
            while reassembly.received().saturating_sub(before) < want {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                let message = match self.session.channel_mut().read_message(remaining).await {
                    Ok(message) => message,
                    Err(ChannelError::Timeout) => break,
                    Err(error) => return Err(AreaError::Channel(error)),
                };
                if message.service != file_transfer::SERVICE_NEW_SYNC
                    || message.command != file_transfer::COMMAND_DATA
                {
                    continue;
                }
                // Every push restarts the inactivity timeout in Gadgetbridge.
                deadline = Instant::now() + timeout;
                if let ReassemblyProgress::Complete(bytes) = reassembly.push(&message.payload)? {
                    debug_assert_eq!(bytes.len(), reassembly.expected_size());
                }
            }
            if reassembly.received() == before {
                break;
            }
        }

        let data = reassembly.finish()?.to_vec();
        let complete = file_transfer::complete_request(response.file_id);
        self.session
            .channel_mut()
            .send(complete.service, complete.command, &complete.payload, true)
            .await?;
        Ok(data)
    }

    /// Old-sync download: init, params, per-file info and blocks, `file complete` per file.
    ///
    /// Port of `HuaweiFileDownloader.downloadLegacy`
    /// (`macos/Sources/HuaweiWatchData/HuaweiFileDownloader.swift`).
    async fn download_legacy(
        &mut self,
        file_type: FileType,
        kind: LegacyFileKind,
        progress: &mut dyn FetchProgressSink,
    ) -> Result<Vec<(String, Vec<u8>)>, AreaError> {
        let init = file_transfer::legacy_init_request(file_type, self.since, self.until)?;
        let reply = self
            .session
            .request(
                EncryptedRequest::new(init.service, init.command, &init.payload)
                    .with_timeout(INIT_TIMEOUT),
            )
            .await?;
        let names = file_transfer::parse_legacy_init_response(&reply.payload)?;
        if names.is_empty() {
            return Ok(Vec::new());
        }

        let params = file_transfer::legacy_params_request(kind);
        let reply = self
            .session
            .request(EncryptedRequest::new(
                params.service,
                params.command,
                &params.payload,
            ))
            .await?;
        let params = file_transfer::parse_legacy_params_response(&reply.payload)?;
        let block_size = usize::try_from(params.max_block_size).unwrap_or(DEFAULT_BLOCK_SIZE);
        let timeout = Duration::from_secs(params.timeout_seconds);

        let mut files = Vec::with_capacity(names.len());
        for name in names {
            progress.event(FetchEvent::Message(format!("file {name}")));
            let info = file_transfer::legacy_info_request(&name);
            let reply = self
                .session
                .request(EncryptedRequest::new(
                    info.service,
                    info.command,
                    &info.payload,
                ))
                .await?;
            let size = file_transfer::parse_legacy_info_response(&reply.payload)?;
            if size == 0 {
                files.push((name, Vec::new()));
                continue;
            }
            let mut reassembly = LegacyReassembly::new(name.clone(), size)?;
            let mut blocks = 0_usize;
            while !reassembly.is_complete() {
                blocks += 1;
                if blocks > MAXIMUM_BLOCKS {
                    break;
                }
                let want = reassembly
                    .expected_size()
                    .saturating_sub(reassembly.received())
                    .min(block_size);
                let offset = u32::try_from(reassembly.received()).unwrap_or(u32::MAX);
                let block = file_transfer::legacy_block_request(
                    &name,
                    offset,
                    u32::try_from(want).unwrap_or(u32::MAX),
                );
                self.session
                    .channel_mut()
                    .send(block.service, block.command, &block.payload, true)
                    .await?;

                let before = reassembly.received();
                let mut deadline = Instant::now() + timeout;
                while reassembly.received().saturating_sub(before) < want {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        break;
                    }
                    let message = match self.session.channel_mut().read_message(remaining).await {
                        Ok(message) => message,
                        Err(ChannelError::Timeout) => break,
                        Err(error) => return Err(AreaError::Channel(error)),
                    };
                    if message.service != file_transfer::SERVICE_OLD_SYNC
                        || message.command != file_transfer::COMMAND_DATA
                    {
                        continue;
                    }
                    deadline = Instant::now() + timeout;
                    if let ReassemblyProgress::Complete(bytes) =
                        reassembly.push(&message.payload)?
                    {
                        debug_assert_eq!(bytes.len(), reassembly.expected_size());
                    }
                }
                if reassembly.received() == before {
                    break;
                }
            }
            if reassembly.is_complete() {
                let complete = file_transfer::legacy_complete_request();
                self.session
                    .channel_mut()
                    .send(complete.service, complete.command, &complete.payload, true)
                    .await?;
            }
            files.push((name, reassembly.bytes().to_vec()));
        }
        Ok(files)
    }
}

impl SubRead<LegacySleep> {
    /// Rewraps a legacy sleep result as either-source, for the empty-dictionary fallback.
    fn map_legacy(self) -> SubRead<LegacyOrDictionarySleep> {
        match self {
            Self::Parsed(sleep) => SubRead::Parsed(LegacyOrDictionarySleep::Legacy(sleep)),
            Self::Error { error } => SubRead::Error { error },
            Self::Skipped { skipped } => SubRead::Skipped { skipped },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sequence_data_block_carries_the_dictionary_id_by_file_type() {
        // docs/data/fit4-observed.md quirk 2; HuaweiFileDownloader.download keys it on the
        // requested file type, not on the file id the watch allocated.
        let sequence = block_payload(1, 0, 1_022, 700_013, FileType::SequenceData);
        let tlv = Tlv::parse(&sequence).expect("valid TLV");
        assert_eq!(tlv.first(0x01), Some(&[0x01][..]));
        assert_eq!(tlv.first(0x02), Some(&[0, 0, 0, 0][..]));
        assert_eq!(tlv.first(0x03), Some(&[0, 0, 0x03, 0xfe][..]));
        assert_eq!(
            tlv.first(0x04),
            Some(&700_013_u32.to_be_bytes()[..]),
            "tag 04 must repeat the dictionary id"
        );

        // Plain files never carry it.
        for file_type in [FileType::Gps, FileType::Pdr, FileType::Rri, FileType::Ecg] {
            let plain = block_payload(7, 1_024, 512, 700_013, file_type);
            let tlv = Tlv::parse(&plain).expect("valid TLV");
            assert_eq!(tlv.first(0x04), None, "{file_type:?}");
            assert_eq!(tlv.first(0x01), Some(&[0x07][..]));
        }

        // Without a dictionary id the tag stays out even for sequence data.
        let without = block_payload(1, 0, 16, 0, FileType::SequenceData);
        assert_eq!(Tlv::parse(&without).expect("valid TLV").first(0x04), None);
    }

    #[test]
    fn only_an_empty_transfer_falls_back_to_the_legacy_sleep_file() {
        assert!(is_empty_dictionary(&FileTransferError::NoData));
        assert!(is_empty_dictionary(&FileTransferError::Incomplete {
            expected: 100,
            received: 0
        }));
        assert!(!is_empty_dictionary(&FileTransferError::Incomplete {
            expected: 100,
            received: 40
        }));
        assert!(!is_empty_dictionary(&FileTransferError::MissingFileId));
    }
}
