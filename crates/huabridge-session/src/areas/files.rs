//! Files area (`2C` new sync and `0A` old sync): TruSleep, stress, ECG and workout tracks.
//!
//! Fit 4 behaviour reproduced here:
//!
//! - quirk 2: every `sequence_data` block request repeats the dictionary id `04 = 700013`; without
//!   it the watch pushes nothing;
//! - quirk 4: the dictionary contains only stale nights, so the `07/0D` records from the sleep
//!   area are kept as well (the caller runs both areas);
//! - quirk 7: an old workout's PDR file answers `2C/01` without a file id, so that workout reports
//!   `pdrError` while its GPS file still downloads (not reproduced live after 2026-11-22; the
//!   earlier observation was most likely the `0x000186A4` session refusal);
//! - the old-sync `0A/05` packet numbering starts at zero for every block while the Swift client
//!   keeps one expected number, so a second block of `sleep_state.bin` fails with a packet-number
//!   mismatch. That failure is the documented fallback failure and is reported, not fixed.
//!
//! `settings decide new vs old sync`: `01/31` bits `0x02` (TruSleep) and `0x04` (RRI). A failed
//! settings read falls back to new sync, like the Swift `?? true`.
//!
//! The area only runs on positive new-sync evidence ([`crate::capabilities::SessionCapabilities::supports_new_sync_files`]):
//! `0x2C` is not part of the `01/02` query, so a watch with neither an advertised `0x2C` nor the
//! dictionary-sleep bit 143 is skipped (`service 0x2c`) rather than probed with `2C/01`. That wait
//! is what timed out on the Honor MagicWatch 2, which advertises `0x0A` but not its download
//! commands.
//!
//! Long reads resume across connections: [`read_resuming`] keeps every finished
//! sub-read, the workout list and each finished GPS/PDR entry in a [`FilesResume`], so a live
//! connection can end after the watch's 26–30 s limit and the next one continues with the next
//! file. A file interrupted mid-transfer is downloaded again from the start (block-level resume is
//! out of scope); it is only pushed into `raw_files` once complete.
//!
//! Raw bytes are returned alongside the parsed results ([`RawFile`]) so the CLI can store them
//! verbatim; they are skipped in the JSON serialization.

use std::time::{Duration, Instant as StdInstant};

use serde::Serialize;
use tokio::time::Instant;

use huabridge_proto::codec::capabilities::ExpandedCapability;
use huabridge_proto::codec::device::SettingRelated;
use huabridge_proto::codec::file_transfer::{
    self, FileTransferError, FileType, LegacyFileKind, LegacyReassembly, Reassembly,
    ReassemblyProgress,
};
use huabridge_proto::codec::workout::WorkoutNumbers;
use huabridge_proto::parsers::ecg::{self, EcgFile};
use huabridge_proto::parsers::gps::{self, GpsTrack};
use huabridge_proto::parsers::pdr::{self, PdrTrack};
use huabridge_proto::parsers::sequence::{self, SleepStage, SleepSummary};
use huabridge_proto::parsers::stress::{self, StressCompleteness, StressEntry, StressParse};

use super::{AreaError, ConnectionBudget, ReaderOptions, epoch_seconds, iso};
use crate::areas::device::setting_related;
use crate::channel::{ChannelError, EncryptedRequest};
use crate::connect::AuthenticatedSession;
use crate::fetch::{FetchEvent, FetchProgressSink, FetchWindow, NullFetchProgress};

/// Timeout the Swift downloader applies to `2C/01` and `2C/03` (`timeout: 12`).
const INIT_TIMEOUT: Duration = Duration::from_secs(12);

/// Bytes one `2C/04` asks for when `2C/03` omitted the block size.
const DEFAULT_BLOCK_SIZE: usize = 4_096;

/// Largest number of block requests one file may need, from the Swift `blocks <= 10_000` guard.
const MAXIMUM_BLOCKS: usize = 10_000;

/// Why the ECG sub-read did not run when the caller opted out of the file.
///
/// Distinct from the capability-gate sentence: on a watch that does advertise bit 106 the file
/// would have been read, and saying "not set" would be false.
pub const ECG_FILE_NOT_REQUESTED: &str = "ECG file was not requested by this sync";

/// One raw file the reader stored in memory for the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawFile {
    /// File name the watch used, safe to use as a path component once slashes are removed.
    pub name: String,
    /// Verbatim bytes the watch sent.
    pub data: Vec<u8>,
}

/// Timing for one Files sub-read, collected only for the opt-in sync timing summary.
///
/// A sub-read is one of the documents the files area reports (`sleep`, `sleepLegacy`, `stress`,
/// `ecg`, `workoutFiles`) or one of its protocol steps (`settings`, `workoutList`). Durations and
/// counts only: no file name, workout number or health value reaches this type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FilesSubreadTiming {
    /// Sub-read label (`sleep`, `sleepLegacy`, `stress`, `stressLegacy`, `ecg`, `settings`,
    /// `workoutList`, `workoutFiles`).
    pub subread: &'static str,
    /// `ok`, `error` or `skipped`.
    pub outcome: &'static str,
    /// Wall time from the sub-read's first request to its result. **Includes `wait`.**
    pub elapsed: Duration,
    /// Time inside block-push reads for this sub-read. It is a subset of `elapsed`, not an
    /// additional bucket.
    pub wait: Duration,
    /// Files received completely while this sub-read ran. A resumed file can be counted once per
    /// attempt, so this is a transfer count rather than a unique-payload count.
    pub files: u32,
    /// Bytes those transfers carried; the same transfer-count caveat applies.
    pub bytes: u64,
}

/// Timing for one GPS or PDR file transfer.
///
/// Only the files with one entry per workout are split this way, because their names carry a
/// workout number. The label is the file kind (`gps`, `pdr`), never the file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileTransferTiming {
    /// `gps` or `pdr`.
    pub kind: &'static str,
    /// `ok` or `error`.
    pub outcome: &'static str,
    /// Wall time from the block request to the verified `file complete`. **Includes `wait`.**
    pub elapsed: Duration,
    /// Time inside block-push reads. It is a subset of `elapsed`, not an additional bucket.
    pub wait: Duration,
    /// Files completed by this transfer (zero for a failed transfer).
    pub files: u32,
    /// Bytes this transfer carried (zero for a failed transfer).
    pub bytes: u64,
}

/// Every timing record the files area collected, across reconnects.
///
/// The files area keeps this across connections like [`FilesResume`]: a resumed file appears once
/// as the failed attempt and once as the successful one, so `files` and `bytes` count transfers
/// rather than payloads. It is carried alongside the result for the opt-in
/// [`crate::fetch::SYNC_TIMING_ENV`] summary and is never serialised or stored.
///
/// `FilesTiming::default()` is the enabled ledger used by tests and the timed fetch path;
/// [`FilesTiming::disabled`] makes every recording method a no-op and is what the untimed
/// [`read_resuming`] wrapper uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FilesTiming {
    enabled: bool,
    /// One entry per protocol step or sub-read that ran on a connection.
    pub subreads: Vec<FilesSubreadTiming>,
    /// One entry per GPS or PDR file transfer.
    pub transfers: Vec<FileTransferTiming>,
}

impl Default for FilesTiming {
    fn default() -> Self {
        Self::enabled()
    }
}

impl FilesTiming {
    /// A ledger that records every sub-read and transfer.
    #[must_use]
    pub fn enabled() -> Self {
        Self {
            enabled: true,
            subreads: Vec::new(),
            transfers: Vec::new(),
        }
    }

    /// A ledger whose recording methods do nothing.
    ///
    /// The empty vectors do not allocate until something is pushed, and nothing is pushed in this
    /// mode.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            subreads: Vec::new(),
            transfers: Vec::new(),
        }
    }

    /// True when sub-reads and transfers are being recorded.
    #[must_use]
    pub(crate) const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Files received completely, summed over sub-reads.
    #[must_use]
    pub fn total_files(&self) -> u32 {
        self.subreads
            .iter()
            .fold(0_u32, |total, entry| total.saturating_add(entry.files))
    }

    /// Bytes received, summed over sub-reads.
    #[must_use]
    pub fn total_bytes(&self) -> u64 {
        self.subreads
            .iter()
            .fold(0_u64, |total, entry| total.saturating_add(entry.bytes))
    }

    /// Time spent inside block-push reads, summed over sub-reads.
    #[must_use]
    pub fn total_wait(&self) -> Duration {
        self.subreads
            .iter()
            .fold(Duration::ZERO, |total, entry| total + entry.wait)
    }

    /// Records one sub-read, when timing is collected.
    fn record_subread(
        &mut self,
        subread: &'static str,
        outcome: &'static str,
        elapsed: Duration,
        stats: TransferStats,
    ) {
        if !self.enabled {
            return;
        }
        self.subreads.push(FilesSubreadTiming {
            subread,
            outcome,
            elapsed,
            wait: stats.wait,
            files: stats.files,
            bytes: stats.bytes,
        });
    }
}

/// Per-connection transfer counters, used to attribute one sub-read's bytes and waits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct TransferStats {
    files: u32,
    bytes: u64,
    wait: Duration,
}

impl TransferStats {
    /// The part of `self` that happened after `before`.
    fn since(self, before: Self) -> Self {
        Self {
            files: self.files.saturating_sub(before.files),
            bytes: self.bytes.saturating_sub(before.bytes),
            wait: self.wait.saturating_sub(before.wait),
        }
    }
}

/// A sub-read that can be parsed, skipped by its gate, or failed.
///
/// Serialized untagged so the JSON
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
    /// It sits next to the dictionary's "empty file" error instead of replacing it, so recent
    /// nights are still reachable.
    #[serde(rename = "sleepLegacy", skip_serializing_if = "Option::is_none")]
    pub sleep_legacy: Option<SubRead<LegacySleep>>,
    /// Stress (`rrisqi_data.bin`, new or old sync).
    pub stress: SubRead<StressResult>,
    /// ECG, only when expanded bit 106 is set.
    pub ecg: SubRead<EcgFile>,
    /// GPS and PDR tracks, one entry per workout with a trajectory file.
    pub workout_files: SubRead<Vec<WorkoutFiles>>,
}

/// The TruSleep dictionary (`sequence_data`, dictionary 700013).
///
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
#[derive(Debug, Clone, PartialEq)]
pub enum StressResult {
    /// New sync: `HuaweiFileParsers.parseStress`'s dictionary.
    Parsed(StressParse),
    /// Old sync: `["entries": …]`.
    Legacy {
        /// Entries merged from every old-sync file that decoded.
        entries: Vec<StressEntry>,
        /// The conservative decode/completeness evidence across every file.
        completeness: StressCompleteness,
        /// At least one file used a format this parser does not decode.
        unrecognized: bool,
    },
}

/// Conservative evidence gathered from the old-sync RRI files.
///
/// A complete transport proves the bytes arrived, not that every file decoded. Readable entries
/// from every valid file are kept; one truncated, incomplete or unknown file keeps the source from
/// claiming a complete window, and one unsupported version keeps it `unrecognized`.
#[derive(Debug, Clone, PartialEq)]
struct LegacyStressEvidence {
    entries: Vec<StressEntry>,
    completeness: StressCompleteness,
    unrecognized: bool,
}

impl Default for LegacyStressEvidence {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            completeness: StressCompleteness::Complete,
            unrecognized: false,
        }
    }
}

impl LegacyStressEvidence {
    /// Add one old-sync file's decode evidence.
    fn add(&mut self, data: &[u8]) {
        match stress::parse(data) {
            StressParse::Parsed(file) => {
                self.entries.extend(file.entries);
                self.completeness = merge_completeness(self.completeness, file.completeness);
            }
            StressParse::UnsupportedVersion { .. } => {
                self.unrecognized = true;
                self.completeness =
                    merge_completeness(self.completeness, StressCompleteness::Unknown);
            }
            StressParse::TooShort => {
                self.completeness =
                    merge_completeness(self.completeness, StressCompleteness::Incomplete);
            }
        }
    }
}

/// Keep the weakest completeness evidence across files.
fn merge_completeness(left: StressCompleteness, right: StressCompleteness) -> StressCompleteness {
    match (left, right) {
        (StressCompleteness::Incomplete, _) | (_, StressCompleteness::Incomplete) => {
            StressCompleteness::Incomplete
        }
        (StressCompleteness::Unknown, _) | (_, StressCompleteness::Unknown) => {
            StressCompleteness::Unknown
        }
        (StressCompleteness::Complete, StressCompleteness::Complete) => {
            StressCompleteness::Complete
        }
    }
}

impl Serialize for StressResult {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Parsed(parse) => {
                let mut value = serde_json::to_value(parse).map_err(serde::ser::Error::custom)?;
                if let Some(object) = value.as_object_mut() {
                    object.insert(
                        "completeness".to_owned(),
                        serde_json::Value::String(parse.completeness().as_str().to_owned()),
                    );
                }
                value.serialize(serializer)
            }
            Self::Legacy {
                entries,
                completeness,
                unrecognized,
            } => {
                use serde::ser::SerializeStruct;
                let mut state = serializer.serialize_struct("LegacyStress", 3)?;
                state.serialize_field("entries", entries)?;
                state.serialize_field("completeness", completeness.as_str())?;
                if *unrecognized {
                    state.serialize_field("unrecognized", &true)?;
                }
                state.end()
            }
        }
    }
}

/// One workout's GPS and PDR tracks.
///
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
    /// PDR download/parse failure text; the historical missing-file-id observation lands here.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pdr_error: Option<String>,
}

/// One workout file entry that is not finished yet.
#[derive(Debug)]
struct PartialWorkoutFiles {
    /// The result entry under construction; `gps`/`gps_error` is filled first.
    entry: WorkoutFiles,
    /// True once the GPS file is done (downloaded or recorded as failed).
    gps_done: bool,
}

/// Everything one files read has completed so far.
///
/// Every gated sub-read is stored once it finishes (a `skipped` marker when the gate is off), so a
/// connection that ends mid-area leaves the completed work here. `current` holds the workout entry
/// whose GPS file is done and whose PDR file is still pending.
#[derive(Debug, Default)]
pub struct FilesResume {
    settings_done: bool,
    sync_settings: Option<SettingRelated>,
    sleep: Option<SubRead<LegacyOrDictionarySleep>>,
    sleep_legacy: Option<SubRead<LegacySleep>>,
    needs_legacy_sleep: bool,
    stress: Option<SubRead<StressResult>>,
    ecg: Option<SubRead<EcgFile>>,
    numbers: Option<Vec<WorkoutNumbers>>,
    workout_files: Vec<WorkoutFiles>,
    workout_files_error: Option<String>,
    current: Option<PartialWorkoutFiles>,
}

impl FilesResume {
    /// Finished items, used by [`crate::fetch`] to detect progress between connections.
    ///
    /// Counts each finished sub-read (the settings read, sleep and its legacy fallback, stress,
    /// ECG, the listed workout numbers), each finished workout entry and one for the current
    /// entry once its GPS file is done.
    #[must_use]
    pub fn completed(&self) -> usize {
        let mut completed = usize::from(self.settings_done)
            + usize::from(self.sleep.is_some())
            + usize::from(self.sleep_legacy.is_some())
            + usize::from(self.stress.is_some())
            + usize::from(self.ecg.is_some())
            + usize::from(self.numbers.is_some())
            + self.workout_files.len();
        if self
            .current
            .as_ref()
            .is_some_and(|partial| partial.gps_done)
        {
            completed += 1;
        }
        completed
    }
}

/// Reads the files areas inside the window.
///
/// The workout numbers can be passed in
/// (the `fetch` run already read them in the workouts area); without them the reader lists them on
/// this connection, as the Swift `readWorkoutFiles` does.
///
/// Sub-read failures keep the Swift shape: a failed TruSleep, legacy sleep, stress, ECG or workout
/// list becomes `{"error": …}` under its key and the area still succeeds. Only a transport failure
/// (link closed, deadline, session refused) stops the area. Raw bytes are appended to `raw_files`
/// as soon as a transfer completes, before parsing, so a later failure never loses an earlier file.
///
/// This wrapper is one connection with no budget and no resume state; `fetch` uses
/// [`read_resuming`].
///
/// # Errors
///
/// [`AreaError::Channel`] or [`AreaError::SessionTooLong`] only; every codec or transfer error is
/// reported inside the matching sub-read.
pub async fn read(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    options: ReaderOptions,
    numbers: Option<&[WorkoutNumbers]>,
    progress: &mut dyn FetchProgressSink,
    raw_files: &mut Vec<RawFile>,
) -> Result<FilesRead, AreaError> {
    let mut state = FilesResume::default();
    let mut budget = ConnectionBudget::unlimited();
    read_resuming(
        session,
        window,
        options,
        numbers,
        progress,
        raw_files,
        &mut state,
        &mut budget,
    )
    .await
}

/// Reads (or continues reading) the files area, keeping every completed file in `state`.
///
/// Each connection skips whatever `state` already holds and checks `budget` before each file
/// download, never inside one: a live GPS file took 2.5–6 s, so the orchestrator gives the files
/// area a starting margin ([`crate::fetch::FILE_START_MARGIN`]). A resumable error returns before
/// the next download; a file that was interrupted is downloaded again from the start.
///
/// # Errors
///
/// The same errors as [`read`]. A resumable error leaves the completed sub-reads, the workout list
/// and the finished workout entries in `state`.
#[expect(
    clippy::too_many_arguments,
    reason = "the reader carries the file, run and progress state"
)]
pub async fn read_resuming(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    options: ReaderOptions,
    numbers: Option<&[WorkoutNumbers]>,
    progress: &mut dyn FetchProgressSink,
    raw_files: &mut Vec<RawFile>,
    state: &mut FilesResume,
    budget: &mut ConnectionBudget,
) -> Result<FilesRead, AreaError> {
    let mut timing = FilesTiming::disabled();
    read_resuming_timed(
        session,
        window,
        options,
        numbers,
        &[],
        progress,
        raw_files,
        state,
        budget,
        &mut timing,
    )
    .await
}

/// [`read_resuming`] with the opt-in timing ledger filled in.
///
/// The collector only observes durations, counts and byte sizes; it sends no command and changes
/// no deadline, gate, fallback or file order. It is `pub(crate)` because
/// [`crate::fetch`] is the only caller that can enable the diagnostic summary.
///
/// `skip_trajectories` lists workout numbers whose GPS/PDR files the caller already stored; the
/// reader still lists them and simply does not transfer them again.
#[expect(
    clippy::too_many_arguments,
    reason = "the reader carries the file, run and progress state"
)]
pub(crate) async fn read_resuming_timed(
    session: &mut AuthenticatedSession,
    window: &FetchWindow,
    options: ReaderOptions,
    numbers: Option<&[WorkoutNumbers]>,
    skip_trajectories: &[i64],
    progress: &mut dyn FetchProgressSink,
    raw_files: &mut Vec<RawFile>,
    state: &mut FilesResume,
    budget: &mut ConnectionBudget,
    timing: &mut FilesTiming,
) -> Result<FilesRead, AreaError> {
    // `0x2C` cannot be discovered through `01/02`, so the gate uses the new-sync evidence the
    // capabilities do carry (the service itself, or bit 143). A watch without it (the Honor
    // MagicWatch 2) must never be probed with `2C/01`: the watch does not answer and the area used
    // to fail on a timeout instead of skipping.
    if !session.capabilities().supports_new_sync_files() {
        return Err(AreaError::Unsupported("service 0x2c".to_owned()));
    }

    let capabilities = &session.capabilities().capabilities;
    let tru_sleep_supported = capabilities.supports_command(0x07, 0x16);
    let stress_supported = capabilities.supports_command(0x20, 0x09);
    let has_dictionary_sleep = capabilities.has_bit(ExpandedCapability::DICT_SLEEP_SYNC);
    let has_ecg = capabilities.has_bit(ExpandedCapability::ECG);
    let has_bed_time = capabilities.has_bit(ExpandedCapability::BED_TIME);

    if !state.settings_done {
        let started = StdInstant::now();
        let settings = setting_related(session).await;
        timing.record_subread(
            "settings",
            result_outcome(&settings),
            started.elapsed(),
            TransferStats::default(),
        );
        match settings {
            Ok(settings) => state.sync_settings = Some(settings),
            Err(error) if error.is_transport() => return Err(error),
            // The Swift reader's `try?`: new sync is the fallback.
            Err(_) => {}
        }
        state.settings_done = true;
    }
    let new_rri_sync = state
        .sync_settings
        .as_ref()
        .and_then(|settings| settings.rri_new_sync)
        .unwrap_or(true);

    {
        let mut transfer = Transfer {
            session,
            since: epoch_seconds(window.since),
            until: epoch_seconds(window.until),
            stats: TransferStats::default(),
            timing_enabled: timing.is_enabled(),
        };

        if tru_sleep_supported {
            if state.sleep.is_none() {
                budget.check()?;
                let started = StdInstant::now();
                let before = transfer.stats;
                if has_dictionary_sleep {
                    let result =
                        read_dictionary_sleep(&mut transfer, has_bed_time, progress, raw_files)
                            .await;
                    let outcome = match &result {
                        Ok((sleep, _)) => subread_outcome(sleep),
                        Err(_) => "error",
                    };
                    timing.record_subread(
                        "sleep",
                        outcome,
                        started.elapsed(),
                        transfer.stats.since(before),
                    );
                    let (sleep, needs_legacy) = result?;
                    state.sleep = Some(sleep);
                    state.needs_legacy_sleep = needs_legacy;
                } else {
                    let result = read_legacy_sleep(&mut transfer, progress, raw_files).await;
                    let outcome = result
                        .as_ref()
                        .map_or("error", |sleep| subread_outcome(sleep));
                    timing.record_subread(
                        "sleep",
                        outcome,
                        started.elapsed(),
                        transfer.stats.since(before),
                    );
                    state.sleep = Some(result?.map_legacy());
                }
                budget.completed_one();
            }
            if state.needs_legacy_sleep && state.sleep_legacy.is_none() {
                budget.check()?;
                let started = StdInstant::now();
                let before = transfer.stats;
                let result = read_legacy_sleep(&mut transfer, progress, raw_files).await;
                let outcome = result
                    .as_ref()
                    .map_or("error", |sleep| subread_outcome(sleep));
                timing.record_subread(
                    "sleepLegacy",
                    outcome,
                    started.elapsed(),
                    transfer.stats.since(before),
                );
                state.sleep_legacy = Some(result?);
                budget.completed_one();
            }
        } else if state.sleep.is_none() {
            state.sleep = Some(SubRead::skipped("07/16 TruSleep is not advertised"));
        }

        if stress_supported {
            if state.stress.is_none() {
                budget.check()?;
                let started = StdInstant::now();
                let before = transfer.stats;
                let result = if new_rri_sync {
                    read_stress_new(&mut transfer, progress, raw_files).await
                } else {
                    read_stress_legacy(&mut transfer, progress, raw_files).await
                };
                let outcome = result
                    .as_ref()
                    .map_or("error", |stress| subread_outcome(stress));
                timing.record_subread(
                    if new_rri_sync {
                        "stress"
                    } else {
                        "stressLegacy"
                    },
                    outcome,
                    started.elapsed(),
                    transfer.stats.since(before),
                );
                state.stress = Some(result?);
                budget.completed_one();
            }
        } else if state.stress.is_none() {
            state.stress = Some(SubRead::skipped("20/09 auto stress is not advertised"));
        }

        if has_ecg {
            if state.ecg.is_none() {
                if options.include_ecg_file {
                    budget.check()?;
                    let started = StdInstant::now();
                    let before = transfer.stats;
                    let result = read_ecg(&mut transfer, options, progress, raw_files).await;
                    let outcome = result.as_ref().map_or("error", |ecg| subread_outcome(ecg));
                    timing.record_subread(
                        "ecg",
                        outcome,
                        started.elapsed(),
                        transfer.stats.since(before),
                    );
                    state.ecg = Some(result?);
                    budget.completed_one();
                } else {
                    // The caller opted out of the file itself (the desktop: no screen consumes
                    // it). Bit 106 may still be set, so name the reason that actually applies.
                    let started = StdInstant::now();
                    state.ecg = Some(SubRead::skipped(ECG_FILE_NOT_REQUESTED));
                    timing.record_subread(
                        "ecg",
                        "skipped",
                        started.elapsed(),
                        TransferStats::default(),
                    );
                }
            }
        } else if state.ecg.is_none() {
            state.ecg = Some(SubRead::skipped("expanded capability 106 (ECG) is not set"));
        }
    }

    // The files intent may send `17/07` (policy row from the Swift reader), so a standalone
    // `fetch files` lists the workouts on this same read-only connection.
    if state.numbers.is_none() {
        let listed = match numbers {
            Some(numbers) => numbers.to_vec(),
            None => {
                let started = StdInstant::now();
                let result = super::workouts::number_list(session, window).await;
                timing.record_subread(
                    "workoutList",
                    result_outcome(&result),
                    started.elapsed(),
                    TransferStats::default(),
                );
                match result {
                    Ok(list) => list,
                    Err(error) if error.is_transport() => return Err(error),
                    Err(error) => {
                        state.workout_files_error = Some(error.to_string());
                        return Ok(assemble(window, state));
                    }
                }
            }
        };
        state.numbers = Some(listed);
    }

    if state.workout_files_error.is_none() {
        let mut transfer = Transfer {
            session,
            since: epoch_seconds(window.since),
            until: epoch_seconds(window.until),
            stats: TransferStats::default(),
            timing_enabled: timing.is_enabled(),
        };
        let numbers = state.numbers.clone().unwrap_or_default();
        let started = StdInstant::now();
        let before = transfer.stats;
        let result = read_workout_files(
            &mut transfer,
            window.max_records,
            &numbers,
            options,
            skip_trajectories,
            progress,
            raw_files,
            state,
            budget,
            timing,
        )
        .await;
        timing.record_subread(
            "workoutFiles",
            result_outcome(&result),
            started.elapsed(),
            transfer.stats.since(before),
        );
        result?;
    }
    Ok(assemble(window, state))
}

/// True when a sub-read carries a parsed value rather than an error or a gate skip.
const fn subread_outcome<T>(subread: &SubRead<T>) -> &'static str {
    match subread {
        SubRead::Parsed(_) => "ok",
        SubRead::Error { .. } => "error",
        SubRead::Skipped { .. } => "skipped",
    }
}

/// True when a step produced a value rather than an error.
fn result_outcome<T>(result: &Result<T, AreaError>) -> &'static str {
    if result.is_ok() { "ok" } else { "error" }
}

/// Builds the result from the resume state; every gate has written its sub-read by now.
fn assemble(window: &FetchWindow, state: &FilesResume) -> FilesRead {
    FilesRead {
        since: iso(window.since.timestamp()),
        until: iso(window.until.timestamp()),
        sync_settings: state.sync_settings.clone(),
        sleep: state
            .sleep
            .clone()
            .unwrap_or_else(|| SubRead::skipped("07/16 TruSleep is not advertised")),
        sleep_legacy: state.sleep_legacy.clone(),
        stress: state
            .stress
            .clone()
            .unwrap_or_else(|| SubRead::skipped("20/09 auto stress is not advertised")),
        ecg: state
            .ecg
            .clone()
            .unwrap_or_else(|| SubRead::skipped("expanded capability 106 (ECG) is not set")),
        workout_files: match &state.workout_files_error {
            Some(error) => SubRead::error(error.clone()),
            None => SubRead::Parsed(state.workout_files.clone()),
        },
    }
}

/// The dictionary TruSleep read, plus whether the legacy fallback is still needed.
///
/// Any other non-transport failure is returned as the dictionary's `error` and
/// needs no fallback; a transport failure stops the area.
async fn read_dictionary_sleep(
    transfer: &mut Transfer<'_>,
    has_bed_time: bool,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<(SubRead<LegacyOrDictionarySleep>, bool), AreaError> {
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
        Err(error) if error.is_transport() => return Err(error),
        Err(error) if is_empty_dictionary(&error) => {
            return Ok((SubRead::error(error.to_string()), true));
        }
        Err(error) => return Ok((SubRead::error(error.to_string()), false)),
    };
    raw.push(RawFile {
        name: "sequence_data.bin".to_owned(),
        data: data.clone(),
    });

    let parsed = match sequence::parse_sequence(&data) {
        Ok(parsed) => parsed,
        Err(error) => {
            return Ok((SubRead::error(AreaError::from(error).to_string()), false));
        }
    };
    let nights = (|| -> Result<Vec<DictionarySleepNight>, AreaError> {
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
        Ok(sleeps)
    })();
    let sleeps = match nights {
        Ok(sleeps) => sleeps,
        Err(error) if error.is_transport() => return Err(error),
        Err(error) => return Ok((SubRead::error(error.to_string()), false)),
    };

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
        false,
    ))
}

/// True when a dictionary transfer failed in a way that makes the legacy file worth trying.
///
/// `NoData`, a transfer that stopped after zero bytes, and a non-resumable `0x7f` rejection of the
/// dictionary request all mean the watch has nothing for the window: the Fit 4 answered the
/// `sequence_data` init with `7f = 0x00023281` on 2026-11-22 (`docs/data/fit4-observed.md`). A
/// session refusal (`0x000186A4`) is resumable, is returned before this check, and must stay a
/// reconnect rather than a fallback.
pub(crate) fn is_empty_dictionary(error: &AreaError) -> bool {
    match error {
        AreaError::Transfer(FileTransferError::NoData) => true,
        AreaError::Transfer(FileTransferError::Incomplete { received, .. }) => *received == 0,
        AreaError::Watch { .. } => true,
        _ => false,
    }
}

/// The legacy `sleep_state.bin` read.
///
async fn read_legacy_sleep(
    transfer: &mut Transfer<'_>,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<LegacySleep>, AreaError> {
    let files = match transfer
        .download_legacy(FileType::SleepState, LegacyFileKind::Sleep, progress)
        .await
    {
        Ok(files) => files,
        Err(error) if error.is_transport() => return Err(error),
        Err(error) => return Ok(SubRead::error(error.to_string())),
    };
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
async fn read_stress_new(
    transfer: &mut Transfer<'_>,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<StressResult>, AreaError> {
    let data = match transfer
        .download("rrisqi_data.bin", FileType::Rri, 0, progress)
        .await
    {
        Ok(data) => data,
        Err(error) if error.is_transport() => return Err(error),
        Err(error) => return Ok(SubRead::error(error.to_string())),
    };
    raw.push(RawFile {
        name: "rrisqi_data.bin".to_owned(),
        data: data.clone(),
    });
    Ok(SubRead::Parsed(StressResult::Parsed(stress::parse(&data))))
}

/// Old-sync stress: every named file, merged into one entry list.
///
async fn read_stress_legacy(
    transfer: &mut Transfer<'_>,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<StressResult>, AreaError> {
    let files = match transfer
        .download_legacy(FileType::Rri, LegacyFileKind::Rri, progress)
        .await
    {
        Ok(files) => files,
        Err(error) if error.is_transport() => return Err(error),
        Err(error) => return Ok(SubRead::error(error.to_string())),
    };
    let mut evidence = LegacyStressEvidence::default();
    for (name, data) in files {
        raw.push(RawFile {
            name,
            data: data.clone(),
        });
        evidence.add(&data);
    }
    Ok(SubRead::Parsed(StressResult::Legacy {
        entries: evidence.entries,
        completeness: evidence.completeness,
        unrecognized: evidence.unrecognized,
    }))
}

/// `ecg_analysis_data.bin`, only when expanded bit 106 is set.
///
async fn read_ecg(
    transfer: &mut Transfer<'_>,
    options: ReaderOptions,
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
) -> Result<SubRead<EcgFile>, AreaError> {
    let data = match transfer
        .download("ecg_analysis_data.bin", FileType::Ecg, 0, progress)
        .await
    {
        Ok(data) => data,
        Err(error) if error.is_transport() => return Err(error),
        Err(error) => return Ok(SubRead::error(error.to_string())),
    };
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
/// A failed file is reported in its
/// `gpsError`/`pdrError` entry so the other suffix still downloads (Fit 4 quirk 7). Finished
/// entries stay in `state`; a resumable error leaves the current entry at the file that failed.
#[expect(
    clippy::too_many_arguments,
    reason = "the reader carries the file, run and progress state"
)]
async fn read_workout_files(
    transfer: &mut Transfer<'_>,
    max_records: usize,
    numbers: &[WorkoutNumbers],
    options: ReaderOptions,
    skip_trajectories: &[i64],
    progress: &mut dyn FetchProgressSink,
    raw: &mut Vec<RawFile>,
    state: &mut FilesResume,
    budget: &mut ConnectionBudget,
    timing: &mut FilesTiming,
) -> Result<(), AreaError> {
    let targets: Vec<i64> = numbers
        .iter()
        .take(max_records)
        .filter(|workout| workout.has_trajectories)
        .filter(|workout| !skip_trajectories.contains(&workout.number))
        .map(|workout| workout.number)
        .collect();
    while state.current.is_some() || state.workout_files.len() < targets.len() {
        if state.current.is_none() {
            let number = targets[state.workout_files.len()];
            state.current = Some(PartialWorkoutFiles {
                entry: WorkoutFiles {
                    workout_number: number,
                    gps: None,
                    gps_error: None,
                    pdr: None,
                    pdr_error: None,
                },
                gps_done: false,
            });
        }
        let Some(partial) = state.current.as_mut() else {
            return Err(AreaError::Malformed(
                "files resume state disappeared".to_owned(),
            ));
        };
        if !partial.gps_done {
            budget.check()?;
            let gps_name = format!("{}_gps.bin", partial.entry.workout_number);
            let started = StdInstant::now();
            let before = transfer.stats;
            let result = transfer
                .download(&gps_name, FileType::Gps, 0, progress)
                .await;
            transfer.record_file(timing, "gps", result_outcome(&result), started, before);
            match result {
                Ok(data) => {
                    raw.push(RawFile {
                        name: gps_name.clone(),
                        data: data.clone(),
                    });
                    partial.entry.gps = Some(gps::parse(&data));
                }
                Err(error) if error.is_resumable() => return Err(error),
                Err(error) => partial.entry.gps_error = Some(error.to_string()),
            }
            partial.gps_done = true;
            budget.completed_one();
        }
        if options.include_pdr_files {
            budget.check()?;
            let pdr_name = format!("{}_pdr.bin", partial.entry.workout_number);
            let started = StdInstant::now();
            let before = transfer.stats;
            let result = transfer
                .download(&pdr_name, FileType::Pdr, 0, progress)
                .await;
            transfer.record_file(timing, "pdr", result_outcome(&result), started, before);
            match result {
                Ok(data) => {
                    raw.push(RawFile {
                        name: pdr_name.clone(),
                        data: data.clone(),
                    });
                    partial.entry.pdr = Some(pdr::parse(&data));
                }
                Err(error) if error.is_resumable() => return Err(error),
                Err(error) => partial.entry.pdr_error = Some(error.to_string()),
            }
            budget.completed_one();
        }
        if let Some(partial) = state.current.take() {
            state.workout_files.push(partial.entry);
        }
    }
    Ok(())
}

/// One connection's file transfers.
///
/// `pub(crate)` since the diagnostic evidence reader (`crate::evidence`) reuses the exact
/// `2C`/`0A` state machine instead of duplicating a second download path.
pub(crate) struct Transfer<'a> {
    session: &'a mut AuthenticatedSession,
    since: u32,
    until: u32,
    stats: TransferStats,
    /// False when the ledger is disabled: skip the per-block `Instant` captures.
    timing_enabled: bool,
}

impl<'a> Transfer<'a> {
    /// A transfer for the diagnostic evidence reader: no timing ledger, no progress events.
    pub(crate) fn for_evidence(
        session: &'a mut AuthenticatedSession,
        since: u32,
        until: u32,
    ) -> Self {
        Self {
            session,
            since,
            until,
            stats: TransferStats::default(),
            timing_enabled: false,
        }
    }

    /// One new-sync file, without progress events.
    pub(crate) async fn download_quiet(
        &mut self,
        name: &str,
        file_type: FileType,
        dictionary_id: u32,
    ) -> Result<Vec<u8>, AreaError> {
        let mut progress = NullFetchProgress;
        self.download(name, file_type, dictionary_id, &mut progress)
            .await
    }

    /// One old-sync file list, without progress events.
    pub(crate) async fn download_legacy_quiet(
        &mut self,
        file_type: FileType,
        kind: LegacyFileKind,
    ) -> Result<Vec<(String, Vec<u8>)>, AreaError> {
        let mut progress = NullFetchProgress;
        self.download_legacy(file_type, kind, &mut progress).await
    }
}

impl Transfer<'_> {
    /// New-sync download: init, info, blocks and the `file complete` reply.
    ///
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
            let block = file_transfer::block_request(
                response.file_id,
                file_type,
                offset,
                want_u32,
                dictionary_id,
            );
            // The block request is write-only: the watch answers with `2C/05` pushes.
            self.session
                .channel_mut()
                .send(
                    block.service,
                    block.command,
                    &block.payload,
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
                let wait_started = self.timing_enabled.then(StdInstant::now);
                let message = self.session.channel_mut().read_message(remaining).await;
                if let Some(wait_started) = wait_started {
                    self.stats.wait += wait_started.elapsed();
                }
                let message = match message {
                    Ok(message) => message,
                    Err(ChannelError::Timeout) => {
                        // Nothing arrived for this block: the connection stopped answering (the
                        // watch's per-connection limit), so the next connection retries the file.
                        if reassembly.received() == before {
                            return Err(AreaError::Channel(ChannelError::Timeout));
                        }
                        break;
                    }
                    Err(error) => return Err(AreaError::Channel(error)),
                };
                if message.service != file_transfer::SERVICE_NEW_SYNC
                    || message.command != file_transfer::COMMAND_DATA
                {
                    // A rejected block request arrives as a TLV reply, not a `2C/05` push.
                    file_transfer::check_reply_error(
                        &message.payload,
                        &format!("2C/{:02x}", message.command),
                    )?;
                    continue;
                }
                // Every push restarts the inactivity timeout.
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
        self.stats.files = self.stats.files.saturating_add(1);
        self.stats.bytes = self
            .stats
            .bytes
            .saturating_add(u64::try_from(data.len()).unwrap_or(u64::MAX));
        Ok(data)
    }

    /// Records one completed or failed GPS/PDR transfer without its file name.
    fn record_file(
        &self,
        timing: &mut FilesTiming,
        kind: &'static str,
        outcome: &'static str,
        started: StdInstant,
        before: TransferStats,
    ) {
        if !timing.is_enabled() {
            return;
        }
        let stats = self.stats.since(before);
        timing.transfers.push(FileTransferTiming {
            kind,
            outcome,
            elapsed: started.elapsed(),
            wait: stats.wait,
            files: stats.files,
            bytes: stats.bytes,
        });
    }

    /// Old-sync download: init, params, per-file info and blocks, `file complete` per file.
    ///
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
                self.stats.files = self.stats.files.saturating_add(1);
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
                    let wait_started = self.timing_enabled.then(StdInstant::now);
                    let message = self.session.channel_mut().read_message(remaining).await;
                    if let Some(wait_started) = wait_started {
                        self.stats.wait += wait_started.elapsed();
                    }
                    let message = match message {
                        Ok(message) => message,
                        Err(ChannelError::Timeout) => {
                            // Nothing arrived for this block: the connection stopped answering.
                            if reassembly.received() == before {
                                return Err(AreaError::Channel(ChannelError::Timeout));
                            }
                            break;
                        }
                        Err(error) => return Err(AreaError::Channel(error)),
                    };
                    if message.service != file_transfer::SERVICE_OLD_SYNC
                        || message.command != file_transfer::COMMAND_DATA
                    {
                        // The `0A/04` acknowledgement is a TLV reply; a rejection is resumable.
                        file_transfer::check_reply_error(
                            &message.payload,
                            &format!("0A/{:02x}", message.command),
                        )?;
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
            let data = reassembly.bytes().to_vec();
            self.stats.files = self.stats.files.saturating_add(1);
            self.stats.bytes = self
                .stats
                .bytes
                .saturating_add(u64::try_from(data.len()).unwrap_or(u64::MAX));
            files.push((name, data));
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
    use huabridge_proto::codec::encoding::WatchError;

    #[test]
    fn only_an_empty_transfer_falls_back_to_the_legacy_sleep_file() {
        assert!(is_empty_dictionary(&AreaError::Transfer(
            FileTransferError::NoData
        )));
        assert!(is_empty_dictionary(&AreaError::Transfer(
            FileTransferError::Incomplete {
                expected: 100,
                received: 0
            }
        )));
        assert!(!is_empty_dictionary(&AreaError::Transfer(
            FileTransferError::Incomplete {
                expected: 100,
                received: 40
            }
        )));
        assert!(!is_empty_dictionary(&AreaError::Transfer(
            FileTransferError::MissingFileId
        )));
    }

    #[test]
    fn a_parsed_stress_document_carries_its_completeness_and_no_raw_bytes() {
        // Actual data has one whole entry plus a trailing fragment; declared size is zero.
        let mut bytes = vec![0u8; stress::HEADER_LENGTH + stress::ENTRY_LENGTH + 10];
        bytes[12..14].copy_from_slice(&stress::SUPPORTED_VERSION.to_be_bytes());
        let offset = stress::HEADER_LENGTH;
        bytes[offset..offset + 4].copy_from_slice(&1_u32.to_be_bytes());
        bytes[offset + 4..offset + 8].copy_from_slice(&2_u32.to_be_bytes());

        let value = serde_json::to_value(StressResult::Parsed(stress::parse(&bytes)))
            .expect("stress document serializes");
        assert_eq!(value["completeness"], "incomplete");
        assert_eq!(value["entries"].as_array().map(Vec::len), Some(1));
        assert!(
            !serde_json::to_string(&value)
                .expect("document string")
                .contains("payloadHex"),
            "the status document carries metadata, not the raw payload"
        );

        // A normal complete read still says so after the session adds the metadata.
        let complete_len = stress::HEADER_LENGTH + stress::ENTRY_LENGTH;
        let mut complete = bytes[..complete_len].to_vec();
        complete[0..8].copy_from_slice(&(complete_len as u64).to_be_bytes());
        let value = serde_json::to_value(StressResult::Parsed(stress::parse(&complete)))
            .expect("complete stress document serializes");
        assert_eq!(value["completeness"], "complete");
    }

    fn stress_bytes(version: u16, declared: u64, entries: usize, trailing: usize) -> Vec<u8> {
        let mut bytes =
            vec![0u8; stress::HEADER_LENGTH + entries * stress::ENTRY_LENGTH + trailing];
        bytes[0..8].copy_from_slice(&declared.to_be_bytes());
        bytes[12..14].copy_from_slice(&version.to_be_bytes());
        for index in 0..entries {
            let offset = stress::HEADER_LENGTH + index * stress::ENTRY_LENGTH;
            bytes[offset..offset + 4].copy_from_slice(&1_u32.to_be_bytes());
            bytes[offset + 4..offset + 8].copy_from_slice(&2_u32.to_be_bytes());
        }
        bytes
    }

    #[test]
    fn legacy_stress_keeps_readable_entries_and_aggregates_decode_evidence() {
        let complete_len = stress::HEADER_LENGTH + stress::ENTRY_LENGTH;
        let complete = stress_bytes(stress::SUPPORTED_VERSION, complete_len as u64, 1, 0);
        let incomplete = stress_bytes(
            stress::SUPPORTED_VERSION,
            (stress::HEADER_LENGTH + 2 * stress::ENTRY_LENGTH) as u64,
            1,
            0,
        );
        let unsupported = stress_bytes(3584, stress::HEADER_LENGTH as u64, 0, 0);
        let short = vec![0u8; 10];

        let mut evidence = LegacyStressEvidence::default();
        evidence.add(&complete);
        evidence.add(&incomplete);
        evidence.add(&short);
        assert_eq!(evidence.entries.len(), 2, "readable entries are preserved");
        assert_eq!(evidence.completeness, StressCompleteness::Incomplete);
        assert!(!evidence.unrecognized);

        // One unsupported file stays unrecognized; the entries from the other files survive.
        evidence.add(&unsupported);
        assert!(evidence.unrecognized);
        assert_eq!(evidence.entries.len(), 2);
        assert_eq!(evidence.completeness, StressCompleteness::Incomplete);

        let mut unsupported_only = LegacyStressEvidence::default();
        unsupported_only.add(&unsupported);
        assert!(unsupported_only.unrecognized);
        assert_eq!(
            unsupported_only.completeness,
            StressCompleteness::Unknown,
            "an unsupported file cannot prove completeness"
        );

        let value = serde_json::to_value(StressResult::Legacy {
            entries: evidence.entries,
            completeness: evidence.completeness,
            unrecognized: evidence.unrecognized,
        })
        .expect("legacy stress serializes");
        assert_eq!(value["completeness"], "incomplete");
        assert_eq!(value["unrecognized"], true);
        assert_eq!(value["entries"].as_array().map(Vec::len), Some(2));
    }

    #[test]
    fn legacy_stress_with_only_unknown_or_invalid_files_does_not_claim_complete() {
        let zero_sized = stress_bytes(stress::SUPPORTED_VERSION, 0, 1, 0);
        let short = vec![0u8; 10];
        let mut evidence = LegacyStressEvidence::default();
        evidence.add(&zero_sized);
        evidence.add(&short);
        assert_eq!(
            evidence.entries.len(),
            1,
            "the aligned entry is still readable"
        );
        assert_eq!(evidence.completeness, StressCompleteness::Incomplete);
        assert!(!evidence.unrecognized);

        let mut unknown = LegacyStressEvidence::default();
        unknown.add(&zero_sized);
        assert_eq!(unknown.completeness, StressCompleteness::Unknown);
    }

    #[test]
    fn files_timing_totals_subread_bytes_and_waits() {
        let mut timing = FilesTiming::default();
        timing.record_subread(
            "sleep",
            "ok",
            Duration::from_millis(10),
            TransferStats {
                files: 1,
                bytes: 100,
                wait: Duration::from_millis(2),
            },
        );
        timing.record_subread(
            "ecg",
            "skipped",
            Duration::from_millis(20),
            TransferStats::default(),
        );
        timing.record_subread(
            "workoutFiles",
            "ok",
            Duration::from_millis(30),
            TransferStats {
                files: 2,
                bytes: 40,
                wait: Duration::from_millis(3),
            },
        );

        assert_eq!(timing.total_files(), 3);
        assert_eq!(timing.total_bytes(), 140);
        assert_eq!(timing.total_wait(), Duration::from_millis(5));
        assert_eq!(
            timing
                .subreads
                .iter()
                .map(|entry| entry.subread)
                .collect::<Vec<_>>(),
            vec!["sleep", "ecg", "workoutFiles"]
        );
    }

    #[test]
    fn transfer_stats_only_count_what_happened_since_the_snapshot() {
        let before = TransferStats {
            files: 1,
            bytes: 100,
            wait: Duration::from_millis(10),
        };
        let after = TransferStats {
            files: 3,
            bytes: 250,
            wait: Duration::from_millis(17),
        };
        assert_eq!(
            after.since(before),
            TransferStats {
                files: 2,
                bytes: 150,
                wait: Duration::from_millis(7),
            }
        );
        // A snapshot taken after the counters saturates rather than wrapping.
        assert_eq!(before.since(after), TransferStats::default());
    }

    #[test]
    fn a_rejected_dictionary_init_counts_as_empty_but_a_session_refusal_does_not() {
        // The Fit 4 answered the `sequence_data` init with this code on 2026-11-22.
        let rejected = AreaError::Watch {
            code: WatchError::NO_DATA.code(),
            request: "2C/01".to_owned(),
        };
        assert!(is_empty_dictionary(&rejected));
        // Any other non-session rejection means the same: nothing for this window.
        assert!(is_empty_dictionary(&AreaError::Watch {
            code: 0x0001_E079,
            request: "2C/01".to_owned(),
        }));

        // A session refusal is resumable and is returned before the fallback decision.
        let refused = AreaError::SessionTooLong(WatchError::SESSION_TOO_LONG.code());
        assert!(refused.is_resumable());
        assert!(!is_empty_dictionary(&refused));
    }
}
