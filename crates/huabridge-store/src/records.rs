//! Stored health records and query types.
//!
//! Every insert is an upsert keyed by the device address plus a natural watch key, so fetching
//! the same window twice updates rows instead of duplicating them. The output types use camelCase
//! keys so the desktop app, the CLI and exported files can be compared.
//!
//! The field meanings come from `docs/data/` and the C1–C4 codecs.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::{DateTime, NaiveDate};
use huabridge_proto::codec::activity::{DailyTotals, StepRecord};
use huabridge_proto::codec::p2p::RecordOutput;
use huabridge_proto::codec::sleep::SleepRecord;
use huabridge_proto::codec::workout::{
    PaceBlock, Section, Spo2Block, WorkoutSample, WorkoutSummary,
};
use huabridge_proto::crypto::primitives::sha256;
use huabridge_proto::parsers::gps::GpsPoint;
use huabridge_proto::parsers::pdr::PdrPoint;
use huabridge_proto::policy::Area;
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

use crate::schema::Database;

/// Sleep type code for light sleep (`docs/data/sleep.md`).
const LIGHT_SLEEP_CODE: i64 = 0x06;
/// Sleep type code for deep sleep (`docs/data/sleep.md`).
const DEEP_SLEEP_CODE: i64 = 0x07;

/// Offset that makes a sleep period belong to the night it started in.
///
/// A period that starts before noon belongs to the previous calendar day, so a night from 23:00
/// to 07:00 is one `SleepNight` instead of two days.
const NIGHT_SHIFT_SECONDS: i64 = 12 * 60 * 60;

/// Counter for temporary files written next to content-addressed raw files.
static RAW_WRITE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Errors from stored records, queries and raw-file handling.
///
/// The errors a statement, a query or a raw-file operation can produce.
#[derive(Debug, Error)]
pub enum RecordError {
    /// A SQLite statement failed.
    #[error("SQLite failure: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A stored JSON payload could not be read or written.
    #[error("stored JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    /// A raw file could not be written.
    #[error("raw file {} could not be accessed: {source}", path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
    /// The caller passed an unusable key or window.
    #[error("invalid store input: {0}")]
    InvalidInput(String),
    /// The row to update does not exist.
    #[error("not found in store: {0}")]
    NotFound(String),
}

/// One watch in the local database.
///
/// Assembled from the `device-info` read and the capability document; `docs/data/device.md` names
/// the fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceRecord {
    /// Bluetooth address (`AA:BB:CC:DD:EE:FF`).
    pub address: String,
    /// Advertised or product name.
    pub name: Option<String>,
    /// Product model string.
    pub model: Option<String>,
    /// Serial number.
    pub serial: Option<String>,
    /// Firmware version.
    pub firmware: Option<String>,
    /// Last time a command succeeded, epoch seconds.
    pub last_seen: Option<i64>,
}

impl DeviceRecord {
    /// A record with only the address filled in.
    #[must_use]
    pub fn new(address: impl Into<String>) -> Self {
        Self {
            address: address.into(),
            name: None,
            model: None,
            serial: None,
            firmware: None,
            last_seen: None,
        }
    }
}

/// Outcome of one area run.
///
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncOutcome {
    /// A run is in progress; written by [`Database::start_sync`].
    Pending,
    /// Every record was read.
    Ok,
    /// The area was skipped by a capability gate.
    Skipped,
    /// The area failed; `SyncRun::message` explains why.
    Error,
}

impl SyncOutcome {
    /// On-disk name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            SyncOutcome::Pending => "pending",
            SyncOutcome::Ok => "ok",
            SyncOutcome::Skipped => "skipped",
            SyncOutcome::Error => "error",
        }
    }

    fn parse(name: &str) -> Self {
        match name {
            "ok" => SyncOutcome::Ok,
            "skipped" => SyncOutcome::Skipped,
            "error" => SyncOutcome::Error,
            _ => SyncOutcome::Pending,
        }
    }
}

/// One area run, finished or in progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncRun {
    /// Row id.
    pub id: i64,
    /// Area name (`activity`, `sleep`, …).
    pub area: String,
    /// Start, epoch seconds.
    pub started_at: i64,
    /// Finish, epoch seconds; `None` while the run is in progress.
    pub finished_at: Option<i64>,
    /// Outcome.
    pub outcome: SyncOutcome,
    /// Error or skip explanation.
    pub message: Option<String>,
    /// Number of records stored.
    pub record_count: Option<i64>,
}

/// Continuous window coverage of one durable data source.
///
/// The desktop's incremental sync narrows a source only when this interval starts at or before the
/// run's requested `since`, so an unknown, first, wider or partial read keeps the full window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCoverage {
    /// Start of the continuous interval that ends at [`Self::covered_to`].
    pub continuous_from: i64,
    /// End of the last successfully stored window in that interval.
    pub covered_to: i64,
}

/// Durable source key for the per-minute activity stream.
pub const SOURCE_ACTIVITY: &str = "activity";
/// Durable source key for the basic sleep stream (`07/0D`).
pub const SOURCE_SLEEP_BASIC: &str = "sleep-basic";
/// Durable source key for the Files sleep document (dictionary or legacy fallback).
pub const SOURCE_FILES_SLEEP: &str = "files-sleep";
/// Durable source key for the Files stress document.
pub const SOURCE_STRESS: &str = "stress";
/// Durable source key for the Files workout-trajectory listing.
pub const SOURCE_TRAJECTORIES: &str = "trajectories";

/// What the last read of one data source produced.
///
/// This is a read outcome, not a data value: `Empty` means the watch answered successfully and had
/// nothing for the window, `Stale` means it held records but none covered that window, while
/// `Unsupported`, `Unrecognized` and `Failed` all mean no usable answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceState {
    /// Records were parsed and stored.
    Ok,
    /// The watch answered successfully and had no records in the window.
    Empty,
    /// The payload held records, but none of them covered the requested window.
    Stale,
    /// The watch does not advertise this source.
    Unsupported,
    /// The file or document format is not one this app decodes.
    Unrecognized,
    /// The transfer or parse failed, or the read was interrupted.
    Failed,
    /// The source was not attempted in the latest run.
    NotSynced,
}

impl SourceState {
    /// The on-disk string.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Empty => "empty",
            Self::Stale => "stale",
            Self::Unsupported => "unsupported",
            Self::Unrecognized => "unrecognized",
            Self::Failed => "failed",
            Self::NotSynced => "not-synced",
        }
    }

    /// Parses an on-disk state, or returns `None` for an unknown value.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "ok" => Some(Self::Ok),
            "empty" => Some(Self::Empty),
            "stale" => Some(Self::Stale),
            "unsupported" => Some(Self::Unsupported),
            "unrecognized" => Some(Self::Unrecognized),
            "failed" => Some(Self::Failed),
            "not-synced" => Some(Self::NotSynced),
            _ => None,
        }
    }

    /// True when the attempt proved the requested window was read.
    #[must_use]
    pub const fn is_success(self) -> bool {
        matches!(self, Self::Ok | Self::Empty)
    }
}

/// One source's stored read status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatusRecord {
    /// What the latest attempt produced.
    pub state: SourceState,
    /// Redacted reason or explanation for the latest attempt.
    pub detail: Option<String>,
    /// Origin of the latest attempt's payload (`07/0D`, `TruSleep dictionary`, …).
    pub origin: Option<String>,
    /// Start of the window the latest attempt requested.
    pub window_since: Option<i64>,
    /// End of the window the latest attempt requested.
    pub window_until: Option<i64>,
    /// When the latest attempt finished.
    pub attempted_at: i64,
    /// When a read last proved the source over a window.
    pub last_success_at: Option<i64>,
    /// Origin of that successful read.
    pub last_success_origin: Option<String>,
    /// Start of the window that successful read requested.
    pub last_success_window_since: Option<i64>,
    /// End of the window that successful read requested.
    pub last_success_window_until: Option<i64>,
}

/// The raw row behind [`SourceStatusRecord`], before the state string is parsed.
struct StoredSourceStatus {
    state: String,
    detail: Option<String>,
    origin: Option<String>,
    window_since: Option<i64>,
    window_until: Option<i64>,
    attempted_at: i64,
    last_success_at: Option<i64>,
    last_success_origin: Option<String>,
    last_success_window_since: Option<i64>,
    last_success_window_until: Option<i64>,
}

/// One attempt to store for a data source.
///
/// `last_success_at` is not a field: [`Database::record_source_status`] updates it only for
/// [`SourceState::Ok`] and [`SourceState::Empty`], so a later failure keeps the earlier proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatusUpdate {
    /// What this attempt produced.
    pub state: SourceState,
    /// Redacted reason or explanation.
    pub detail: Option<String>,
    /// Origin of this attempt's payload.
    pub origin: Option<String>,
    /// Start of the requested window.
    pub window_since: Option<i64>,
    /// End of the requested window.
    pub window_until: Option<i64>,
    /// When the attempt finished.
    pub attempted_at: i64,
}

/// Metric the dashboard can chart from per-minute activity rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Metric {
    /// Steps in the bucket.
    Steps,
    /// Kilocalories in the bucket.
    Calories,
    /// Metres in the bucket.
    DistanceMeters,
    /// Average heart rate.
    HeartRate,
    /// Average blood oxygen saturation.
    Spo2,
    /// Average resting heart rate.
    RestingHeartRate,
}

impl Metric {
    /// Every metric.
    pub const ALL: [Metric; 6] = [
        Metric::Steps,
        Metric::Calories,
        Metric::DistanceMeters,
        Metric::HeartRate,
        Metric::Spo2,
        Metric::RestingHeartRate,
    ];

    /// camelCase name used by the CLI and the UI.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Metric::Steps => "steps",
            Metric::Calories => "calories",
            Metric::DistanceMeters => "distanceMeters",
            Metric::HeartRate => "heartRate",
            Metric::Spo2 => "spo2",
            Metric::RestingHeartRate => "restingHeartRate",
        }
    }

    /// Column in `activity_minutes`.
    fn column(self) -> &'static str {
        match self {
            Metric::Steps => "steps",
            Metric::Calories => "kcal",
            Metric::DistanceMeters => "distance_meters",
            Metric::HeartRate => "heart_rate",
            Metric::Spo2 => "spo2",
            Metric::RestingHeartRate => "resting_heart_rate",
        }
    }

    /// True when buckets add up, false when they average.
    #[must_use]
    pub fn is_sum(self) -> bool {
        matches!(
            self,
            Metric::Steps | Metric::Calories | Metric::DistanceMeters
        )
    }
}

/// Bucket width for [`Database::metric_range`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Bucket {
    /// One minute.
    Minute,
    /// One hour.
    Hour,
    /// One day.
    Day,
}

impl Bucket {
    /// Width in seconds.
    #[must_use]
    pub fn seconds(self) -> i64 {
        match self {
            Bucket::Minute => 60,
            Bucket::Hour => 3_600,
            Bucket::Day => 86_400,
        }
    }
}

/// One aggregated point in a metric series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricPoint {
    /// Bucket start, epoch seconds (UTC-aligned).
    pub start: i64,
    /// Bucket start in ISO 8601.
    pub start_iso: String,
    /// Samples that contributed to the value.
    pub count: i64,
    /// Sum or average, depending on [`Metric::is_sum`].
    pub value: f64,
}

/// One day's headline numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaySummary {
    /// UTC day, `YYYY-MM-DD`.
    pub day: String,
    /// Steps, from the daily totals row when present, else summed per-minute rows.
    pub steps: i64,
    /// Kilocalories, same source rule.
    pub calories: i64,
    /// Metres, same source rule.
    pub distance_meters: i64,
    /// Minutes with at least one activity sample.
    pub active_minutes: i64,
    /// Average heart rate over the day's samples.
    pub average_heart_rate: Option<f64>,
    /// Minutes of basic sleep overlapping the day (only light and deep periods).
    pub sleep_minutes: i64,
}

/// One stored basic-sleep period.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepPeriodRow {
    /// Start, epoch seconds.
    pub start: i64,
    /// End, epoch seconds.
    pub end: i64,
    /// Length in minutes as the watch reported it.
    pub minutes: i64,
    /// Raw type code (`6` light, `7` deep; the Fit 4 also sends undocumented codes).
    pub type_code: i64,
    /// `light`, `deep` or `unknown`.
    pub type_name: String,
    /// Index of the `07/0D` record the period came from.
    pub record_index: i64,
}

/// All basic-sleep periods that belong to one night.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SleepNight {
    /// Night date (`YYYY-MM-DD`): a period that starts before noon belongs to the previous day.
    pub night: String,
    /// Earliest period start, epoch seconds.
    pub start: i64,
    /// Latest period end, epoch seconds.
    pub end: i64,
    /// Sum of the light and deep periods; unclassified periods are excluded.
    pub total_minutes: i64,
    /// Minutes of light sleep (type code 6).
    pub light_minutes: i64,
    /// Minutes of deep sleep (type code 7).
    pub deep_minutes: i64,
    /// Periods in start order.
    pub periods: Vec<SleepPeriodRow>,
}

/// One row of the workout list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutRow {
    /// Workout number from `17/08`.
    pub number: i64,
    /// Start, epoch seconds.
    pub start: Option<i64>,
    /// Start in ISO 8601.
    pub start_iso: Option<String>,
    /// End, epoch seconds.
    pub end: Option<i64>,
    /// End in ISO 8601.
    pub end_iso: Option<String>,
    /// `docs/data/workouts.md` type name (`running`, …).
    pub type_name: Option<String>,
    /// Raw activity type code.
    pub activity_type: Option<i64>,
    /// Distance in metres.
    pub distance_meters: Option<i64>,
    /// Duration in seconds.
    pub duration_seconds: Option<i64>,
    /// Kilocalories.
    pub calories: Option<i64>,
}

/// Everything stored for one workout.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutDetail {
    /// The complete `17/08` summary.
    pub summary: WorkoutSummary,
    /// Samples decoded from `17/0A`.
    pub samples: Vec<WorkoutSample>,
    /// `17/0C` pace blocks.
    pub pace: Vec<PaceBlock>,
    /// `17/14` SpO₂ blocks.
    pub spo2: Vec<Spo2Block>,
    /// `17/16` sections.
    pub sections: Vec<Section>,
    /// Whether the watch announced a GPS and/or PDR file (`17/07` tag `0e`), when known.
    pub has_trajectory_file: Option<bool>,
    /// GPS points from `<n>_gps.bin`.
    pub gps: Vec<GpsPoint>,
    /// PDR points from `<n>_pdr.bin`.
    pub pdr: Vec<PdrPoint>,
}

/// One TruSleep dictionary night (`sequence_data`, dictionary 700013) as stored.
///
/// The summary stays a JSON object so a dictionary id this build does not name survives. Score,
/// efficiency and the deep/light fallback are read from it when the night is queried
/// (`docs/data/sleep.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TruSleepNight {
    /// Window start, epoch seconds; the natural key.
    pub start: i64,
    /// Window end, epoch seconds.
    pub end: i64,
    /// Named summary values (`sleepScore`, `sleepEfficiency`, `deepPart`, …).
    pub summary: Value,
    /// Merged stages in file order.
    pub stages: Vec<TruSleepStage>,
}

/// One merged TruSleep stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TruSleepStage {
    /// Start of the merged stage, epoch seconds.
    pub start: i64,
    /// Length in minutes.
    pub minutes: i64,
    /// Raw stage code (1 light, 2 REM, 3 deep, 4 awake, 5 nap).
    pub status: i64,
}

/// One stress interval from `rrisqi_data.bin`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StressInterval {
    /// Measurement start, epoch seconds.
    pub start: i64,
    /// Measurement end, epoch seconds.
    pub end: i64,
    /// Stress score.
    pub score: i64,
    /// Watch-reported level, when the entry carried one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<i64>,
    /// Algorithm id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub algorithm: Option<i64>,
    /// Entry type byte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_code: Option<i64>,
    /// The complete entry object, so undocumented features survive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub payload: Option<Value>,
}

/// The per-workout detail that has no column of its own plus the fallback summary/samples a legacy
/// cache document can still carry.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DurableWorkoutDetail {
    /// Workout number from `17/08`.
    pub workout_number: i64,
    /// `17/08` summary, inserted only when the store has no row for that number yet.
    pub summary: Option<WorkoutSummary>,
    /// `17/0A` samples, inserted only when their timestamp is not stored yet.
    pub samples: Vec<WorkoutSample>,
    /// `17/0C` pace blocks.
    pub pace: Vec<PaceBlock>,
    /// `17/14` SpO₂ blocks.
    pub spo2: Vec<Spo2Block>,
    /// `17/16` sections.
    pub sections: Vec<Section>,
    /// `17/07` tag `0e`: a trajectory file was announced.
    pub has_trajectory_file: Option<bool>,
}

/// The durable data recovered from a `workouts`/`files` area document.
///
/// A single batch keeps the import transactional: either every row in it lands or none does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DurableBatch {
    /// Pace, SpO₂ and section rows keyed by workout number.
    pub workouts: Vec<DurableWorkoutDetail>,
    /// TruSleep dictionary nights keyed by their window start.
    pub truesleep: Vec<TruSleepNight>,
    /// Stress intervals keyed by `(start, end)`.
    pub stress: Vec<StressInterval>,
}

impl DurableBatch {
    /// True when the batch carries nothing to write.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.workouts.is_empty() && self.truesleep.is_empty() && self.stress.is_empty()
    }
}

/// How many rows one durable import wrote.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DurableImportSummary {
    /// Workout extras rows (pace + SpO₂ + sections).
    pub workout_rows: usize,
    /// TruSleep nights updated or inserted.
    pub truesleep_nights: usize,
    /// Stress intervals updated or inserted.
    pub stress_intervals: usize,
}

impl DurableImportSummary {
    /// Total rows written.
    #[must_use]
    pub fn total(self) -> usize {
        self.workout_rows + self.truesleep_nights + self.stress_intervals
    }
}

/// The cache marker written with a durable import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DurableImportMarker<'a> {
    /// Marker name, for example `legacy-cache`.
    pub source: &'a str,
    /// Cheap document identity that caused this import.
    pub fingerprint: &'a str,
    /// Import time, epoch seconds.
    pub imported_at: i64,
}

/// A raw protocol file stored beside the database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawFileRef {
    /// Lower-case SHA-256 of the content; also the file name.
    pub sha256: String,
    /// Absolute path of the stored file.
    pub path: PathBuf,
    /// Content length in bytes.
    pub byte_length: i64,
}

/// One stored P2P dictionary record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pRecordRow {
    /// Dictionary class name, for example `skinTemperature`.
    pub class: String,
    /// Start, milliseconds since the epoch (the P2P frame's unit).
    pub start: i64,
    /// Start in ISO 8601.
    #[serde(rename = "startISO")]
    pub start_iso: String,
    /// End, milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
    /// End in ISO 8601.
    #[serde(rename = "endISO", skip_serializing_if = "Option::is_none")]
    pub end_iso: Option<String>,
    /// Modification time, milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub modify: Option<i64>,
    /// Dictionary values.
    pub values: Vec<P2pValue>,
}

/// One value inside a P2P record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pValue {
    /// Value id.
    pub id: u32,
    /// Human name, or `unknown(<id>)`.
    pub name: String,
    /// Double value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// String value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub string: Option<String>,
}

/// JSON snapshot the watch returned for a read-only listing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SnapshotKind {
    /// `watchfaces` area output.
    Watchfaces,
    /// `apps` area output.
    Apps,
    /// `music` area output.
    Music,
}

impl SnapshotKind {
    /// Area name, matching `huabridge_proto::policy::Area::name`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            SnapshotKind::Watchfaces => "watchfaces",
            SnapshotKind::Apps => "apps",
            SnapshotKind::Music => "music",
        }
    }
}

/// One stored snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Which listing this is.
    pub kind: SnapshotKind,
    /// Capture time, epoch seconds.
    pub captured_at: i64,
    /// The area output exactly as the CLI emitted it.
    pub payload: Value,
}

/// Track kind for [`Database::upsert_gps_points`] and [`Database::upsert_pdr_points`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackKind {
    /// `<n>_gps.bin`.
    Gps,
    /// `<n>_pdr.bin`.
    Pdr,
}

impl TrackKind {
    fn as_str(self) -> &'static str {
        match self {
            TrackKind::Gps => "gps",
            TrackKind::Pdr => "pdr",
        }
    }
}

/// The payload stored in `p2p_records.payload_json`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct P2pPayload {
    start: i64,
    #[serde(rename = "startISO")]
    start_iso: String,
    end: Option<i64>,
    #[serde(rename = "endISO")]
    end_iso: Option<String>,
    modify: Option<i64>,
    values: Vec<P2pValue>,
}

impl Database {
    /// Inserts or updates a watch, keeping fields the caller left empty.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn upsert_device(&self, device: &DeviceRecord) -> Result<(), RecordError> {
        self.connection().execute(
            "INSERT INTO devices (address, name, model, serial, firmware, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(address) DO UPDATE SET
                 name = COALESCE(excluded.name, devices.name),
                 model = COALESCE(excluded.model, devices.model),
                 serial = COALESCE(excluded.serial, devices.serial),
                 firmware = COALESCE(excluded.firmware, devices.firmware),
                 last_seen = COALESCE(excluded.last_seen, devices.last_seen)",
            params![
                device.address,
                device.name,
                device.model,
                device.serial,
                device.firmware,
                device.last_seen
            ],
        )?;
        Ok(())
    }

    /// Reads one watch.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn device(&self, address: &str) -> Result<Option<DeviceRecord>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT address, name, model, serial, firmware, last_seen
                 FROM devices WHERE address = ?1",
                [address],
                |row| {
                    Ok(DeviceRecord {
                        address: row.get(0)?,
                        name: row.get(1)?,
                        model: row.get(2)?,
                        serial: row.get(3)?,
                        firmware: row.get(4)?,
                        last_seen: row.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    /// Records the start of an area run and returns its row id.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn start_sync(
        &self,
        device_address: &str,
        area: Area,
        started_at: i64,
    ) -> Result<i64, RecordError> {
        self.connection().execute(
            "INSERT INTO sync_runs (device_address, area, started_at, outcome)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                device_address,
                area.name(),
                started_at,
                SyncOutcome::Pending.as_str()
            ],
        )?;
        Ok(self.connection().last_insert_rowid())
    }

    /// Records the end of an area run.
    ///
    /// # Errors
    ///
    /// [`RecordError::NotFound`] when `run_id` does not exist, else [`RecordError::Sqlite`].
    pub fn finish_sync(
        &self,
        run_id: i64,
        outcome: SyncOutcome,
        record_count: Option<i64>,
        message: Option<&str>,
        finished_at: i64,
    ) -> Result<(), RecordError> {
        let changed = self.connection().execute(
            "UPDATE sync_runs
             SET finished_at = ?2, outcome = ?3, record_count = ?4, message = ?5
             WHERE id = ?1",
            params![run_id, finished_at, outcome.as_str(), record_count, message],
        )?;
        if changed == 0 {
            return Err(RecordError::NotFound(format!("sync run {run_id}")));
        }
        Ok(())
    }

    /// The most recent finished run for one area.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn last_sync(
        &self,
        device_address: &str,
        area: Area,
    ) -> Result<Option<SyncRun>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT id, area, started_at, finished_at, outcome, message, record_count
                 FROM sync_runs
                 WHERE device_address = ?1 AND area = ?2 AND finished_at IS NOT NULL
                 ORDER BY started_at DESC, id DESC
                 LIMIT 1",
                params![device_address, area.name()],
                sync_run_row,
            )
            .optional()?)
    }

    /// The last finished run of `area` that actually read it.
    ///
    /// `last_sync` returns the newest attempt even when it failed, which is what the screens need
    /// to report a failure. This one answers the separate question "has this area ever been read
    /// on this Mac?": a later failed run must not hide data from an earlier successful one.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn last_ok_sync(
        &self,
        device_address: &str,
        area: Area,
    ) -> Result<Option<SyncRun>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT id, area, started_at, finished_at, outcome, message, record_count
                 FROM sync_runs
                 WHERE device_address = ?1 AND area = ?2 AND finished_at IS NOT NULL
                   AND outcome = 'ok'
                 ORDER BY started_at DESC, id DESC
                 LIMIT 1",
                params![device_address, area.name()],
                sync_run_row,
            )
            .optional()?)
    }

    /// Stores the `07/03` daily totals for one UTC day.
    ///
    /// # Errors
    ///
    /// [`RecordError::InvalidInput`] for a malformed day, else [`RecordError::Sqlite`].
    pub fn upsert_daily_totals(
        &self,
        device_address: &str,
        day: &str,
        totals: &DailyTotals,
    ) -> Result<(), RecordError> {
        day_bounds(day)?;
        self.connection().execute(
            "INSERT INTO daily_totals (device_address, day, steps, calories, distance_meters)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(device_address, day) DO UPDATE SET
                 steps = excluded.steps,
                 calories = excluded.calories,
                 distance_meters = excluded.distance_meters",
            params![
                device_address,
                day,
                totals.steps,
                totals.calories,
                totals.distance_meters
            ],
        )?;
        Ok(())
    }

    /// Stores per-minute activity samples; returns the number of rows written.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn upsert_activity(
        &self,
        device_address: &str,
        records: &[StepRecord],
    ) -> Result<usize, RecordError> {
        let transaction = self.connection().unchecked_transaction()?;
        let mut written = 0;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO activity_minutes
                     (device_address, ts, steps, kcal, kcal_raw, distance_meters,
                      heart_rate, spo2, resting_heart_rate)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(device_address, ts) DO UPDATE SET
                     steps = COALESCE(excluded.steps, activity_minutes.steps),
                     kcal = COALESCE(excluded.kcal, activity_minutes.kcal),
                     kcal_raw = COALESCE(excluded.kcal_raw, activity_minutes.kcal_raw),
                     distance_meters = COALESCE(
                         excluded.distance_meters, activity_minutes.distance_meters),
                     heart_rate = COALESCE(excluded.heart_rate, activity_minutes.heart_rate),
                     spo2 = COALESCE(excluded.spo2, activity_minutes.spo2),
                     resting_heart_rate = COALESCE(
                         excluded.resting_heart_rate, activity_minutes.resting_heart_rate)",
            )?;
            for record in records {
                for sample in &record.samples {
                    statement.execute(params![
                        device_address,
                        sample.t,
                        sample.steps.map(i64::from),
                        sample.kcal.map(|kcal| kcal.value()),
                        sample.kcal_raw.map(i64::from),
                        sample.metres.map(i64::from),
                        sample.hr.map(i64::from),
                        // Bitmap 2 bit `0x01` is the SpO₂ percentage and is simply absent for a
                        // minute without a reading; reject an impossible 0 or 0xFF as well, so a
                        // day's mean only uses real measurements (`docs/data/activity.md`).
                        sample
                            .spo2
                            .filter(|value| (1..=100).contains(value))
                            .map(i64::from),
                        // Bitmap 2 bit `0x02` carries `0` whenever the watch has no resting value
                        // for the minute. Keep the sentinel as absent so `AVG` skips it
                        // (`docs/data/activity.md`).
                        sample.rhr.filter(|value| *value > 0).map(i64::from),
                    ])?;
                    written += 1;
                }
            }
        }
        transaction.commit()?;
        Ok(written)
    }

    /// Stores basic sleep records and their periods; returns the number of periods written.
    ///
    /// A re-sync replaces the periods inside the same span, so a corrected night cannot keep stale
    /// spans there, but it never deletes periods outside that span. The watch's record index is
    /// window-relative (the same index names a different night in a narrower window), so keying the
    /// delete by index alone would erase history when the desktop re-reads only the last 36 hours.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn upsert_sleep(
        &self,
        device_address: &str,
        records: &[SleepRecord],
    ) -> Result<usize, RecordError> {
        let transaction = self.connection().unchecked_transaction()?;
        let mut written = 0;
        for record in records {
            transaction.execute(
                "INSERT INTO sleep_records (device_address, record_index) VALUES (?1, ?2)
                 ON CONFLICT(device_address, record_index) DO NOTHING",
                params![device_address, record.index],
            )?;
            if let (Some(first), Some(last)) = (
                record.periods.iter().map(|period| period.start).min(),
                record.periods.iter().map(|period| period.end).max(),
            ) {
                transaction.execute(
                    "DELETE FROM sleep_periods
                     WHERE device_address = ?1 AND record_index = ?2
                       AND start_ts >= ?3 AND start_ts < ?4",
                    params![device_address, record.index, first, last],
                )?;
            }
            for period in &record.periods {
                transaction.execute(
                    "INSERT INTO sleep_periods
                         (device_address, start_ts, end_ts, minutes, type_code, type_name,
                          record_index)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(device_address, start_ts, type_code) DO UPDATE SET
                         end_ts = excluded.end_ts,
                         minutes = excluded.minutes,
                         type_name = excluded.type_name,
                         record_index = excluded.record_index",
                    params![
                        device_address,
                        period.start,
                        period.end,
                        i64::from(period.minutes),
                        period.type_code,
                        period.type_name,
                        record.index
                    ],
                )?;
                written += 1;
            }
        }
        transaction.commit()?;
        Ok(written)
    }

    /// Stores a workout summary, merging fields a partial later read omitted.
    ///
    /// The complete summary is kept as JSON as well as in columns, so fields this table does not
    /// name (swim, jump rope, extra map) survive a round trip. A `None` column in the new summary
    /// keeps the stored value instead of clearing it.
    ///
    /// # Errors
    ///
    /// [`RecordError::InvalidInput`] when the summary has no number, else
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn upsert_workout(
        &self,
        device_address: &str,
        summary: &WorkoutSummary,
    ) -> Result<i64, RecordError> {
        write_workout_summary(self.connection(), device_address, summary)?;
        summary
            .number
            .ok_or_else(|| RecordError::InvalidInput("workout summary has no number".to_owned()))
    }

    /// Marks one workout's detail as completely stored.
    ///
    /// The desktop's incremental sync only asks the watch for a workout whose detail is not marked,
    /// so an overlapping window never re-downloads an old summary or sample series. A no-op when
    /// the workout row does not exist (the summary read failed, so there is nothing to skip yet).
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn set_workout_detail_complete(
        &self,
        device_address: &str,
        workout_number: i64,
    ) -> Result<(), RecordError> {
        self.connection().execute(
            "UPDATE workouts SET detail_complete = 1
             WHERE device_address = ?1 AND workout_number = ?2",
            params![device_address, workout_number],
        )?;
        Ok(())
    }

    /// Marks one workout's trajectory (GPS, and PDR when it was requested) as completely stored.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn set_workout_trajectory_complete(
        &self,
        device_address: &str,
        workout_number: i64,
    ) -> Result<(), RecordError> {
        self.connection().execute(
            "UPDATE workouts SET trajectory_complete = 1
             WHERE device_address = ?1 AND workout_number = ?2",
            params![device_address, workout_number],
        )?;
        Ok(())
    }

    /// Workout numbers whose detail is already stored completely.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn workout_numbers_with_detail(
        &self,
        device_address: &str,
    ) -> Result<Vec<i64>, RecordError> {
        self.connection()
            .prepare(
                "SELECT workout_number FROM workouts
                 WHERE device_address = ?1 AND detail_complete = 1
                 ORDER BY workout_number",
            )?
            .query_map([device_address], |row| row.get(0))?
            .collect::<Result<Vec<i64>, _>>()
            .map_err(RecordError::from)
    }

    /// Workout numbers whose trajectory files are already stored completely.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn workout_numbers_with_trajectory(
        &self,
        device_address: &str,
    ) -> Result<Vec<i64>, RecordError> {
        self.connection()
            .prepare(
                "SELECT workout_number FROM workouts
                 WHERE device_address = ?1 AND trajectory_complete = 1
                 ORDER BY workout_number",
            )?
            .query_map([device_address], |row| row.get(0))?
            .collect::<Result<Vec<i64>, _>>()
            .map_err(RecordError::from)
    }

    /// The newest stored per-minute activity timestamp.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn latest_activity_timestamp(
        &self,
        device_address: &str,
    ) -> Result<Option<i64>, RecordError> {
        Ok(self.connection().query_row(
            "SELECT MAX(ts) FROM activity_minutes WHERE device_address = ?1",
            [device_address],
            |row| row.get(0),
        )?)
    }

    /// The newest stored basic-sleep (`07/0D`) period end.
    ///
    /// This is the Sleep area's own stream. It deliberately does not include
    /// [`Self::latest_truesleep_timestamp`]: the Files dictionary is a separate source with its own
    /// coverage, and one stream must never narrow the other's first read.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn latest_sleep_basic_timestamp(
        &self,
        device_address: &str,
    ) -> Result<Option<i64>, RecordError> {
        Ok(self.connection().query_row(
            "SELECT MAX(end_ts) FROM sleep_periods WHERE device_address = ?1",
            [device_address],
            |row| row.get(0),
        )?)
    }

    /// The newest stored Files dictionary (`sequence_data`) night end.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn latest_truesleep_timestamp(
        &self,
        device_address: &str,
    ) -> Result<Option<i64>, RecordError> {
        Ok(self.connection().query_row(
            "SELECT MAX(end_ts) FROM truesleep_nights WHERE device_address = ?1",
            [device_address],
            |row| row.get(0),
        )?)
    }

    /// The newest stored stress interval end.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn latest_stress_timestamp(
        &self,
        device_address: &str,
    ) -> Result<Option<i64>, RecordError> {
        Ok(self.connection().query_row(
            "SELECT MAX(end_ts) FROM stress_intervals WHERE device_address = ?1",
            [device_address],
            |row| row.get(0),
        )?)
    }

    /// The stored continuous window coverage of one data source, if any.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn coverage(
        &self,
        device_address: &str,
        source: &str,
    ) -> Result<Option<SourceCoverage>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT continuous_from, covered_to FROM source_coverage
                 WHERE device_address = ?1 AND source = ?2",
                params![device_address, source],
                |row| {
                    Ok(SourceCoverage {
                        continuous_from: row.get(0)?,
                        covered_to: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// Records that `source` was successfully stored over `[since, until]`.
    ///
    /// The interval is merged with the stored one only when it touches or overlaps it. A read that
    /// starts after the stored `covered_to` is a gap, so the continuous interval restarts there; a
    /// disconnected older read is not folded into the recent tail (the tail is what a narrowed
    /// sync relies on). Keeping only one continuous interval per source is intentional: the desktop
    /// narrows only against the interval that ends at the newest stored data.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn record_coverage(
        &self,
        device_address: &str,
        source: &str,
        since: i64,
        until: i64,
        updated_at: i64,
    ) -> Result<(), RecordError> {
        let existing = self.coverage(device_address, source)?;
        let (continuous_from, covered_to) = match existing {
            None => (since, until),
            Some(existing) if until < existing.continuous_from => {
                // A disconnected older read: keep the recent tail, which is the interval a
                // narrower sync can rely on. The older part is read again if it is ever requested.
                (existing.continuous_from, existing.covered_to)
            }
            Some(existing) if since > existing.covered_to => {
                // A forward gap: continuity restarts at the new read.
                (since, until.max(existing.covered_to))
            }
            Some(existing) => (
                existing.continuous_from.min(since),
                existing.covered_to.max(until),
            ),
        };
        self.connection().execute(
            "INSERT INTO source_coverage
                 (device_address, source, continuous_from, covered_to, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(device_address, source) DO UPDATE SET
                 continuous_from = excluded.continuous_from,
                 covered_to = excluded.covered_to,
                 updated_at = excluded.updated_at",
            params![
                device_address,
                source,
                continuous_from,
                covered_to,
                updated_at
            ],
        )?;
        Ok(())
    }

    /// The stored read status of one source, if it has ever been attempted.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::InvalidInput`] for an unknown stored state.
    pub fn source_status(
        &self,
        device_address: &str,
        source: &str,
    ) -> Result<Option<SourceStatusRecord>, RecordError> {
        let row: Option<StoredSourceStatus> = self
            .connection()
            .query_row(
                "SELECT state, detail, origin, window_since, window_until, attempted_at,
                        last_success_at, last_success_origin, last_success_window_since,
                        last_success_window_until
                 FROM source_status
                 WHERE device_address = ?1 AND source = ?2",
                params![device_address, source],
                |row| {
                    Ok(StoredSourceStatus {
                        state: row.get(0)?,
                        detail: row.get(1)?,
                        origin: row.get(2)?,
                        window_since: row.get(3)?,
                        window_until: row.get(4)?,
                        attempted_at: row.get(5)?,
                        last_success_at: row.get(6)?,
                        last_success_origin: row.get(7)?,
                        last_success_window_since: row.get(8)?,
                        last_success_window_until: row.get(9)?,
                    })
                },
            )
            .optional()?;
        let Some(row) = row else {
            return Ok(None);
        };
        let state = SourceState::parse(&row.state).ok_or_else(|| {
            RecordError::InvalidInput(format!("unknown stored source state {}", row.state))
        })?;
        Ok(Some(SourceStatusRecord {
            state,
            detail: row.detail,
            origin: row.origin,
            window_since: row.window_since,
            window_until: row.window_until,
            attempted_at: row.attempted_at,
            last_success_at: row.last_success_at,
            last_success_origin: row.last_success_origin,
            last_success_window_since: row.last_success_window_since,
            last_success_window_until: row.last_success_window_until,
        }))
    }

    /// Records one attempt for a source and keeps its last successful read.
    ///
    /// Only [`SourceState::Ok`] and [`SourceState::Empty`] replace the success fields. A later
    /// `Unsupported`, `Unrecognized`, `Failed` or `NotSynced` attempt keeps the earlier success, so
    /// the screens can say "the last read failed, the previous one was at …" without claiming the
    /// failed attempt covered anything. This is independent of [`Self::record_coverage`].
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn record_source_status(
        &self,
        device_address: &str,
        source: &str,
        update: &SourceStatusUpdate,
    ) -> Result<(), RecordError> {
        let existing = self.source_status(device_address, source)?;
        let success = if update.state.is_success() {
            Some((&update.origin, update.window_since, update.window_until))
        } else {
            None
        };
        let (
            last_success_at,
            last_success_origin,
            last_success_window_since,
            last_success_window_until,
        ) = match (success, existing.as_ref()) {
            (Some((origin, since, until)), _) => {
                (Some(update.attempted_at), origin.clone(), since, until)
            }
            (None, Some(existing)) => (
                existing.last_success_at,
                existing.last_success_origin.clone(),
                existing.last_success_window_since,
                existing.last_success_window_until,
            ),
            (None, None) => (None, None, None, None),
        };
        self.connection().execute(
            "INSERT INTO source_status
                 (device_address, source, state, detail, origin, window_since, window_until,
                  attempted_at, last_success_at, last_success_origin, last_success_window_since,
                  last_success_window_until)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(device_address, source) DO UPDATE SET
                 state = excluded.state,
                 detail = excluded.detail,
                 origin = excluded.origin,
                 window_since = excluded.window_since,
                 window_until = excluded.window_until,
                 attempted_at = excluded.attempted_at,
                 last_success_at = excluded.last_success_at,
                 last_success_origin = excluded.last_success_origin,
                 last_success_window_since = excluded.last_success_window_since,
                 last_success_window_until = excluded.last_success_window_until",
            params![
                device_address,
                source,
                update.state.as_str(),
                update.detail,
                update.origin,
                update.window_since,
                update.window_until,
                update.attempted_at,
                last_success_at,
                last_success_origin,
                last_success_window_since,
                last_success_window_until,
            ],
        )?;
        Ok(())
    }

    /// The start of the oldest workout whose trajectory is not stored completely, if any.
    ///
    /// The Files area's `2C/01` init carries one window for every file, so the desktop widens that
    /// window to include a route that is still missing instead of narrowing it past that workout.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn oldest_incomplete_trajectory_start(
        &self,
        device_address: &str,
    ) -> Result<Option<i64>, RecordError> {
        Ok(self.connection().query_row(
            "SELECT MIN(start_ts) FROM workouts
             WHERE device_address = ?1
               AND has_trajectory_file = 1
               AND trajectory_complete = 0
               AND start_ts IS NOT NULL",
            [device_address],
            |row| row.get(0),
        )?)
    }

    /// Stores workout samples keyed by their timestamp, merging a partial sample over the old one.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn upsert_workout_samples(
        &self,
        device_address: &str,
        workout_number: i64,
        samples: &[WorkoutSample],
    ) -> Result<usize, RecordError> {
        let transaction = self.connection().unchecked_transaction()?;
        let mut written = 0;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO workout_samples (device_address, workout_number, ts, payload_json)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(device_address, workout_number, ts) DO UPDATE SET
                     payload_json = json_patch(workout_samples.payload_json, excluded.payload_json)",
            )?;
            for sample in samples {
                statement.execute(params![
                    device_address,
                    workout_number,
                    sample.t,
                    serde_json::to_string(sample)?
                ])?;
                written += 1;
            }
        }
        transaction.commit()?;
        Ok(written)
    }

    /// Replaces the GPS points of one workout. An empty list is a no-op, never a delete.
    ///
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn upsert_gps_points(
        &self,
        device_address: &str,
        workout_number: i64,
        points: &[GpsPoint],
    ) -> Result<usize, RecordError> {
        // An empty read carries no points to replace: keep the earlier track instead of deleting
        // it and inserting nothing.
        if points.is_empty() {
            return Ok(0);
        }
        let transaction = self.connection().unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM track_points
             WHERE device_address = ?1 AND workout_number = ?2 AND kind = ?3",
            params![device_address, workout_number, TrackKind::Gps.as_str()],
        )?;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO track_points
                     (device_address, workout_number, kind, seq, ts, latitude, longitude,
                      altitude, pause)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )?;
            for (sequence, point) in points.iter().enumerate() {
                statement.execute(params![
                    device_address,
                    workout_number,
                    TrackKind::Gps.as_str(),
                    i64::try_from(sequence)
                        .map_err(|_| RecordError::InvalidInput("too many points".to_owned()))?,
                    point.t,
                    point.latitude,
                    point.longitude,
                    point.altitude,
                    point.pause,
                ])?;
            }
        }
        transaction.commit()?;
        Ok(points.len())
    }

    /// Replaces the PDR points of one workout. An empty list is a no-op, never a delete.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn upsert_pdr_points(
        &self,
        device_address: &str,
        workout_number: i64,
        points: &[PdrPoint],
    ) -> Result<usize, RecordError> {
        // See `upsert_gps_points`: an empty read never erases an earlier track.
        if points.is_empty() {
            return Ok(0);
        }
        let transaction = self.connection().unchecked_transaction()?;
        transaction.execute(
            "DELETE FROM track_points
             WHERE device_address = ?1 AND workout_number = ?2 AND kind = ?3",
            params![device_address, workout_number, TrackKind::Pdr.as_str()],
        )?;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO track_points
                     (device_address, workout_number, kind, seq, ts, yaw_degrees,
                      distance_meters, quality)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            )?;
            for (sequence, point) in points.iter().enumerate() {
                statement.execute(params![
                    device_address,
                    workout_number,
                    TrackKind::Pdr.as_str(),
                    i64::try_from(sequence)
                        .map_err(|_| RecordError::InvalidInput("too many points".to_owned()))?,
                    point.t,
                    point.yaw_degrees,
                    point.distance_meters,
                    point.quality,
                ])?;
            }
        }
        transaction.commit()?;
        Ok(points.len())
    }

    /// Writes a raw protocol file next to the database and records where it came from.
    ///
    /// The file name is its SHA-256, so fetching the same bytes twice keeps one file even when the
    /// watch reports it under a new name. See `docs/data/samples.md`.
    ///
    /// # Errors
    ///
    /// [`RecordError::Io`] or [`RecordError::Sqlite`].
    pub fn store_raw_file(
        &self,
        device_address: &str,
        area: Area,
        name: &str,
        bytes: &[u8],
        fetched_at: i64,
    ) -> Result<RawFileRef, RecordError> {
        let hash = hex_lower(&sha256(bytes));
        let directory = self.raw_dir();
        fs::create_dir_all(&directory).map_err(|source| RecordError::Io {
            path: directory.clone(),
            source,
        })?;
        set_mode(&directory, 0o700);
        let path = directory.join(format!("{hash}.bin"));
        if !path.exists() {
            let temporary = directory.join(format!(
                ".{hash}.{}.{}.tmp",
                std::process::id(),
                RAW_WRITE_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let write_result = (|| {
                fs::write(&temporary, bytes).map_err(|source| RecordError::Io {
                    path: temporary.clone(),
                    source,
                })?;
                set_mode(&temporary, 0o600);
                fs::rename(&temporary, &path).map_err(|source| RecordError::Io {
                    path: path.clone(),
                    source,
                })?;
                Ok::<(), RecordError>(())
            })();
            if write_result.is_err() {
                let _ = fs::remove_file(&temporary);
            }
            write_result?;
        }
        self.connection().execute(
            "INSERT INTO raw_files
                 (device_address, area, name, sha256, byte_length, stored_path, fetched_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(device_address, area, name) DO UPDATE SET
                 sha256 = excluded.sha256,
                 byte_length = excluded.byte_length,
                 stored_path = excluded.stored_path,
                 fetched_at = excluded.fetched_at",
            params![
                device_address,
                area.name(),
                name,
                hash,
                i64::try_from(bytes.len())
                    .map_err(|_| RecordError::InvalidInput("file is too large".to_owned()))?,
                path.to_string_lossy(),
                fetched_at
            ],
        )?;
        Ok(RawFileRef {
            sha256: hash,
            path,
            byte_length: i64::try_from(bytes.len())
                .map_err(|_| RecordError::InvalidInput("file is too large".to_owned()))?,
        })
    }

    /// Looks up one stored raw file reference.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn raw_file(
        &self,
        device_address: &str,
        area: Area,
        name: &str,
    ) -> Result<Option<RawFileRef>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT sha256, stored_path, byte_length FROM raw_files
                 WHERE device_address = ?1 AND area = ?2 AND name = ?3",
                params![device_address, area.name(), name],
                |row| {
                    Ok(RawFileRef {
                        sha256: row.get(0)?,
                        path: PathBuf::from(row.get::<_, String>(1)?),
                        byte_length: row.get(2)?,
                    })
                },
            )
            .optional()?)
    }

    /// Stores P2P dictionary records for one class.
    ///
    /// Times stay
    /// in the frame's millisecond unit.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn upsert_p2p_records(
        &self,
        device_address: &str,
        class: &str,
        records: &[RecordOutput],
    ) -> Result<usize, RecordError> {
        let transaction = self.connection().unchecked_transaction()?;
        let mut written = 0;
        {
            let mut statement = transaction.prepare(
                "INSERT INTO p2p_records
                     (device_address, class, start_ms, end_ms, modify_ms, payload_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(device_address, class, start_ms, end_ms) DO UPDATE SET
                     modify_ms = excluded.modify_ms,
                     payload_json = excluded.payload_json",
            )?;
            for record in records {
                statement.execute(params![
                    device_address,
                    class,
                    record.start,
                    record.end.unwrap_or(0),
                    record.modify,
                    serde_json::to_string(record)?
                ])?;
                written += 1;
            }
        }
        transaction.commit()?;
        Ok(written)
    }

    /// Reads P2P records, optionally for one class only.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn p2p_records(
        &self,
        device_address: &str,
        class: Option<&str>,
    ) -> Result<Vec<P2pRecordRow>, RecordError> {
        let mut statement = self.connection().prepare(
            "SELECT class, payload_json FROM p2p_records
             WHERE device_address = ?1 AND (?2 IS NULL OR class = ?2)
             ORDER BY class, start_ms, end_ms",
        )?;
        let rows = statement.query_map(params![device_address, class], |row| {
            let class: String = row.get(0)?;
            let payload: String = row.get(1)?;
            Ok((class, payload))
        })?;
        let mut records = Vec::new();
        for row in rows {
            let (class, payload) = row?;
            let payload: P2pPayload = serde_json::from_str(&payload)?;
            records.push(P2pRecordRow {
                class,
                start: payload.start,
                start_iso: payload.start_iso,
                end: payload.end,
                end_iso: payload.end_iso,
                modify: payload.modify,
                values: payload.values,
            });
        }
        Ok(records)
    }

    /// Replaces the JSON snapshot of one listing.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn upsert_snapshot(
        &self,
        device_address: &str,
        kind: SnapshotKind,
        captured_at: i64,
        payload: &Value,
    ) -> Result<(), RecordError> {
        self.connection().execute(
            "INSERT INTO snapshots (device_address, kind, captured_at, payload_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(device_address, kind) DO UPDATE SET
                 captured_at = excluded.captured_at,
                 payload_json = excluded.payload_json",
            params![
                device_address,
                kind.name(),
                captured_at,
                serde_json::to_string(payload)?
            ],
        )?;
        Ok(())
    }

    /// Reads the snapshot of one listing.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn snapshot(
        &self,
        device_address: &str,
        kind: SnapshotKind,
    ) -> Result<Option<Snapshot>, RecordError> {
        let row: Option<(i64, String)> = self
            .connection()
            .query_row(
                "SELECT captured_at, payload_json FROM snapshots
                 WHERE device_address = ?1 AND kind = ?2",
                params![device_address, kind.name()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        row.map(|(captured_at, payload)| {
            Ok(Snapshot {
                kind,
                captured_at,
                payload: serde_json::from_str(&payload)?,
            })
        })
        .transpose()
    }

    /// The `07/03` daily totals row for one day, when the watch reported one.
    ///
    /// The row is evidence that all three sums were recorded, including a legitimate all-zero
    /// day. A caller uses the presence of this row and each metric's own non-null per-minute
    /// rows, never another metric, to tell a recorded zero from a missing value.
    ///
    /// # Errors
    ///
    /// [`RecordError::InvalidInput`] for a malformed day, else [`RecordError::Sqlite`].
    pub fn daily_totals(
        &self,
        device_address: &str,
        day: &str,
    ) -> Result<Option<DailyTotals>, RecordError> {
        day_bounds(day)?;
        let totals = self
            .connection()
            .query_row(
                "SELECT steps, calories, distance_meters FROM daily_totals
                 WHERE device_address = ?1 AND day = ?2",
                params![device_address, day],
                |row| {
                    Ok(DailyTotals {
                        steps: row.get(0)?,
                        calories: row.get(1)?,
                        distance_meters: row.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(totals)
    }

    /// Day headline numbers for the dashboard.
    ///
    /// Steps, calories and distance come from the `07/03` totals row when the watch reported one,
    /// else from the per-minute rows. Sleep minutes are basic-sleep periods clipped to the day.
    ///
    /// # Errors
    ///
    /// [`RecordError::InvalidInput`] for a malformed day, else [`RecordError::Sqlite`].
    pub fn day_summary(&self, device_address: &str, day: &str) -> Result<DaySummary, RecordError> {
        let (day_start, day_end) = day_bounds(day)?;
        let totals: Option<(i64, i64, i64)> = self
            .connection()
            .query_row(
                "SELECT steps, calories, distance_meters FROM daily_totals
                 WHERE device_address = ?1 AND day = ?2",
                params![device_address, day],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let (sum_steps, sum_kcal, sum_distance, samples, average_heart_rate): (
            i64,
            f64,
            i64,
            i64,
            Option<f64>,
        ) = self.connection().query_row(
            "SELECT COALESCE(SUM(steps), 0), COALESCE(SUM(kcal), 0.0),
                    COALESCE(SUM(distance_meters), 0), COUNT(*), AVG(heart_rate)
             FROM activity_minutes
             WHERE device_address = ?1 AND ts >= ?2 AND ts < ?3",
            params![device_address, day_start, day_end],
            |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            },
        )?;
        let sleep_seconds: i64 = self.connection().query_row(
            "SELECT COALESCE(SUM(MIN(end_ts, ?3) - MAX(start_ts, ?2)), 0)
             FROM sleep_periods
             WHERE device_address = ?1 AND end_ts > ?2 AND start_ts < ?3
               AND type_code IN (?4, ?5)",
            params![
                device_address,
                day_start,
                day_end,
                LIGHT_SLEEP_CODE,
                DEEP_SLEEP_CODE
            ],
            |row| row.get(0),
        )?;
        let (steps, calories, distance_meters) =
            totals.unwrap_or((sum_steps, kcal_to_i64(sum_kcal), sum_distance));
        Ok(DaySummary {
            day: day.to_owned(),
            steps,
            calories,
            distance_meters,
            active_minutes: samples,
            average_heart_rate,
            sleep_minutes: sleep_seconds / 60,
        })
    }

    /// A metric series grouped into fixed UTC buckets.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::InvalidInput`] when a timestamp is not
    /// representable.
    pub fn metric_range(
        &self,
        device_address: &str,
        metric: Metric,
        from: i64,
        to: i64,
        bucket: Bucket,
    ) -> Result<Vec<MetricPoint>, RecordError> {
        if to <= from {
            return Ok(Vec::new());
        }
        let aggregate = if metric.is_sum() { "SUM" } else { "AVG" };
        let sql = format!(
            "SELECT (ts / ?2) * ?2 AS bucket, {aggregate}(CAST({column} AS REAL)),
                    COUNT({column})
             FROM activity_minutes
             WHERE device_address = ?1 AND ts >= ?3 AND ts < ?4 AND {column} IS NOT NULL
             GROUP BY bucket
             ORDER BY bucket",
            column = metric.column()
        );
        let mut statement = self.connection().prepare(&sql)?;
        let rows =
            statement.query_map(params![device_address, bucket.seconds(), from, to], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, f64>(1)?,
                    row.get::<_, i64>(2)?,
                ))
            })?;
        let mut points = Vec::new();
        for row in rows {
            let (start, value, count) = row?;
            points.push(MetricPoint {
                start,
                start_iso: iso(start)?,
                count,
                value,
            });
        }
        Ok(points)
    }

    /// Basic-sleep nights between two night dates, oldest first.
    ///
    /// A period belongs to the night of `date(start - 12h)`, so a night that crosses midnight is
    /// one entry. Only the two type codes named as sleep (`0x06` light, `0x07` deep) contribute:
    /// every other code is normalised to
    /// `ActivityKind.UNKNOWN`, so the Fit 4's daytime 1/2/3 periods are not nights
    /// (`docs/data/fit4-observed.md` quirk 5). The raw periods stay in `sleep_periods` for
    /// inspection; this query and `day_summary` ignore them.
    ///
    /// # Errors
    ///
    /// [`RecordError::InvalidInput`] for a malformed date, else [`RecordError::Sqlite`].
    pub fn sleep_nights(
        &self,
        device_address: &str,
        from_night: &str,
        to_night: &str,
    ) -> Result<Vec<SleepNight>, RecordError> {
        NaiveDate::parse_from_str(from_night, "%Y-%m-%d")
            .map_err(|error| RecordError::InvalidInput(format!("night {from_night}: {error}")))?;
        NaiveDate::parse_from_str(to_night, "%Y-%m-%d")
            .map_err(|error| RecordError::InvalidInput(format!("night {to_night}: {error}")))?;
        let mut statement = self.connection().prepare(
            "SELECT start_ts, end_ts, minutes, type_code, type_name, record_index,
                    date(start_ts - ?4, 'unixepoch') AS night
             FROM sleep_periods
             WHERE device_address = ?1
               AND date(start_ts - ?4, 'unixepoch') BETWEEN ?2 AND ?3
               AND type_code IN (?5, ?6)
             ORDER BY night, start_ts, type_code",
        )?;
        let rows = statement.query_map(
            params![
                device_address,
                from_night,
                to_night,
                NIGHT_SHIFT_SECONDS,
                LIGHT_SLEEP_CODE,
                DEEP_SLEEP_CODE
            ],
            |row| {
                Ok((
                    row.get::<_, String>(6)?,
                    SleepPeriodRow {
                        start: row.get(0)?,
                        end: row.get(1)?,
                        minutes: row.get(2)?,
                        type_code: row.get(3)?,
                        type_name: row.get(4)?,
                        record_index: row.get(5)?,
                    },
                ))
            },
        )?;
        let mut grouped: BTreeMap<String, Vec<SleepPeriodRow>> = BTreeMap::new();
        for row in rows {
            let (night, period) = row?;
            grouped.entry(night).or_default().push(period);
        }
        let mut nights = Vec::new();
        for (night, periods) in grouped {
            let start = periods
                .iter()
                .map(|period| period.start)
                .min()
                .ok_or_else(|| RecordError::InvalidInput("empty night".to_owned()))?;
            let end = periods
                .iter()
                .map(|period| period.end)
                .max()
                .ok_or_else(|| RecordError::InvalidInput("empty night".to_owned()))?;
            let total_minutes = periods.iter().map(|period| period.minutes).sum();
            let light_minutes = periods
                .iter()
                .filter(|period| period.type_code == LIGHT_SLEEP_CODE)
                .map(|period| period.minutes)
                .sum();
            let deep_minutes = periods
                .iter()
                .filter(|period| period.type_code == DEEP_SLEEP_CODE)
                .map(|period| period.minutes)
                .sum();
            nights.push(SleepNight {
                night,
                start,
                end,
                total_minutes,
                light_minutes,
                deep_minutes,
                periods,
            });
        }
        Ok(nights)
    }

    /// Workouts newest first. A non-positive `limit` returns every workout.
    ///
    /// # Errors
    ///
    /// [`RecordError::InvalidInput`] for a negative offset, else [`RecordError::Sqlite`].
    pub fn workout_list(
        &self,
        device_address: &str,
        limit: i64,
        offset: i64,
    ) -> Result<Vec<WorkoutRow>, RecordError> {
        if offset < 0 {
            return Err(RecordError::InvalidInput(format!(
                "negative workout offset {offset}"
            )));
        }
        let limit = if limit <= 0 { -1 } else { limit };
        let mut statement = self.connection().prepare(
            "SELECT workout_number, start_ts, end_ts, type_name, activity_type,
                    distance_meters, duration_seconds, calories
             FROM workouts
             WHERE device_address = ?1
             ORDER BY start_ts DESC NULLS LAST, workout_number DESC
             LIMIT ?2 OFFSET ?3",
        )?;
        let rows = statement.query_map(params![device_address, limit, offset], |row| {
            let start: Option<i64> = row.get(1)?;
            let end: Option<i64> = row.get(2)?;
            Ok(WorkoutRow {
                number: row.get(0)?,
                start,
                start_iso: start.and_then(iso_opt),
                end,
                end_iso: end.and_then(iso_opt),
                type_name: row.get(3)?,
                activity_type: row.get(4)?,
                distance_meters: row.get(5)?,
                duration_seconds: row.get(6)?,
                calories: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// The full detail of one workout, or `None` when it is not stored.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`] for a corrupted summary payload.
    pub fn workout_detail(
        &self,
        device_address: &str,
        workout_number: i64,
    ) -> Result<Option<WorkoutDetail>, RecordError> {
        let row: Option<(String, Option<bool>)> = self
            .connection()
            .query_row(
                "SELECT detail_json, has_trajectory_file FROM workouts
                 WHERE device_address = ?1 AND workout_number = ?2",
                params![device_address, workout_number],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((detail, has_trajectory_file)) = row else {
            return Ok(None);
        };
        let summary: WorkoutSummary = serde_json::from_str(&detail)?;

        let mut sample_statement = self.connection().prepare(
            "SELECT payload_json FROM workout_samples
             WHERE device_address = ?1 AND workout_number = ?2 ORDER BY ts",
        )?;
        let sample_rows = sample_statement
            .query_map(params![device_address, workout_number], |row| {
                row.get::<_, String>(0)
            })?;
        let mut samples = Vec::new();
        for payload in sample_rows {
            samples.push(serde_json::from_str(&payload?)?);
        }

        let (pace, spo2, sections) =
            read_workout_extras(self.connection(), device_address, workout_number)?;

        let mut track_statement = self.connection().prepare(
            "SELECT kind, ts, latitude, longitude, altitude, pause, yaw_degrees,
                    distance_meters, quality
             FROM track_points
             WHERE device_address = ?1 AND workout_number = ?2
             ORDER BY kind, seq",
        )?;
        let mut gps = Vec::new();
        let mut pdr = Vec::new();
        let track_rows =
            track_statement.query_map(params![device_address, workout_number], track_row)?;
        for row in track_rows {
            match row? {
                TrackRow::Gps(point) => gps.push(point),
                TrackRow::Pdr(point) => pdr.push(point),
            }
        }
        Ok(Some(WorkoutDetail {
            summary,
            samples,
            pace,
            spo2,
            sections,
            has_trajectory_file,
            gps,
            pdr,
        }))
    }

    /// Imports one batch of durable per-record detail in a single transaction.
    ///
    /// A non-empty list replaces only that workout's rows; an empty list leaves the previous rows
    /// alone, so a partial, narrow or failed read never erases a detail the watch supplied earlier.
    /// A row whose stored `captured_at` is newer than this batch is kept, which is what lets an
    /// older cache document migrate without regressing a newer typed read. The optional marker is
    /// written inside the same transaction.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn import_durable_batch(
        &self,
        device_address: &str,
        batch: &DurableBatch,
        captured_at: i64,
        marker: Option<&DurableImportMarker<'_>>,
    ) -> Result<DurableImportSummary, RecordError> {
        let transaction = self.connection().unchecked_transaction()?;
        let mut imported = DurableImportSummary::default();
        for detail in &batch.workouts {
            if let Some(summary) = &detail.summary {
                imported.workout_rows =
                    imported
                        .workout_rows
                        .saturating_add(insert_workout_summary_if_absent(
                            &transaction,
                            device_address,
                            summary,
                        )?);
            }
            if !detail.samples.is_empty() {
                imported.workout_rows =
                    imported
                        .workout_rows
                        .saturating_add(insert_workout_samples_if_absent(
                            &transaction,
                            device_address,
                            detail.workout_number,
                            &detail.samples,
                        )?);
            }
            if let Some(flag) = detail.has_trajectory_file {
                imported.workout_rows =
                    imported
                        .workout_rows
                        .saturating_add(write_workout_trajectory_flag(
                            &transaction,
                            device_address,
                            detail.workout_number,
                            flag,
                        )?);
            }
            imported.workout_rows = imported.workout_rows.saturating_add(write_workout_extras(
                &transaction,
                device_address,
                detail,
                captured_at,
            )?);
        }
        for night in &batch.truesleep {
            if write_truesleep_night(&transaction, device_address, night, captured_at)? {
                imported.truesleep_nights += 1;
            }
        }
        for entry in &batch.stress {
            if write_stress_interval(&transaction, device_address, entry, captured_at)? {
                imported.stress_intervals += 1;
            }
        }
        if let Some(marker) = marker {
            transaction.execute(
                "INSERT INTO durable_imports (device_address, source, fingerprint, imported_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(device_address, source) DO UPDATE SET
                     fingerprint = excluded.fingerprint,
                     imported_at = excluded.imported_at",
                params![
                    device_address,
                    marker.source,
                    marker.fingerprint,
                    marker.imported_at
                ],
            )?;
        }
        transaction.commit()?;
        Ok(imported)
    }

    /// The fingerprint of the last durable import from `source` for this watch.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`].
    pub fn durable_import_fingerprint(
        &self,
        device_address: &str,
        source: &str,
    ) -> Result<Option<String>, RecordError> {
        Ok(self
            .connection()
            .query_row(
                "SELECT fingerprint FROM durable_imports
                 WHERE device_address = ?1 AND source = ?2",
                params![device_address, source],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every TruSleep dictionary night for one watch, oldest first.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn truesleep_nights(
        &self,
        device_address: &str,
    ) -> Result<Vec<TruSleepNight>, RecordError> {
        let mut stage_statement = self.connection().prepare(
            "SELECT start_ts, stage_start_ts, minutes, status
                 FROM truesleep_stages
                 WHERE device_address = ?1
                 ORDER BY start_ts, seq",
        )?;
        let stage_rows = stage_statement.query_map([device_address], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                TruSleepStage {
                    start: row.get(1)?,
                    minutes: row.get(2)?,
                    status: row.get(3)?,
                },
            ))
        })?;
        let mut stages: BTreeMap<i64, Vec<TruSleepStage>> = BTreeMap::new();
        for row in stage_rows {
            let (night, stage) = row?;
            stages.entry(night).or_default().push(stage);
        }

        let mut statement = self.connection().prepare(
            "SELECT start_ts, end_ts, summary_json
             FROM truesleep_nights
             WHERE device_address = ?1
             ORDER BY start_ts",
        )?;
        let rows = statement.query_map([device_address], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
            ))
        })?;
        let mut nights = Vec::new();
        for row in rows {
            let (start, end, summary) = row?;
            nights.push(TruSleepNight {
                start,
                end,
                summary: serde_json::from_str(&summary)?,
                stages: stages.remove(&start).unwrap_or_default(),
            });
        }
        Ok(nights)
    }

    /// Stress intervals overlapping `[from, to)`, oldest first.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`].
    pub fn stress_intervals(
        &self,
        device_address: &str,
        from: i64,
        to: i64,
    ) -> Result<Vec<StressInterval>, RecordError> {
        if to <= from {
            return Ok(Vec::new());
        }
        let mut statement = self.connection().prepare(
            "SELECT start_ts, end_ts, score, level, algorithm, type_code, payload_json
             FROM stress_intervals
             WHERE device_address = ?1 AND end_ts > ?2 AND start_ts < ?3
             ORDER BY start_ts, end_ts",
        )?;
        let rows = statement.query_map(params![device_address, from, to], |row| {
            Ok((
                StressInterval {
                    start: row.get(0)?,
                    end: row.get(1)?,
                    score: row.get(2)?,
                    level: row.get(3)?,
                    algorithm: row.get(4)?,
                    type_code: row.get(5)?,
                    payload: None,
                },
                row.get::<_, Option<String>>(6)?,
            ))
        })?;
        let mut intervals = Vec::new();
        for row in rows {
            let (mut interval, payload) = row?;
            if let Some(payload) = payload {
                interval.payload = serde_json::from_str(&payload).ok();
            }
            intervals.push(interval);
        }
        Ok(intervals)
    }

    /// Every stored workout summary, newest first.
    ///
    /// # Errors
    ///
    /// [`RecordError::Sqlite`] or [`RecordError::Json`] for a corrupted summary payload.
    pub fn workout_summaries(
        &self,
        device_address: &str,
    ) -> Result<Vec<WorkoutSummary>, RecordError> {
        let mut statement = self.connection().prepare(
            "SELECT detail_json FROM workouts
             WHERE device_address = ?1
             ORDER BY start_ts DESC NULLS LAST, workout_number DESC",
        )?;
        let rows = statement.query_map([device_address], |row| row.get::<_, String>(0))?;
        let mut summaries = Vec::new();
        for payload in rows {
            summaries.push(serde_json::from_str(&payload?)?);
        }
        Ok(summaries)
    }
}

/// Inserts or replaces a workout summary.
fn write_workout_summary(
    connection: &rusqlite::Connection,
    device_address: &str,
    summary: &WorkoutSummary,
) -> Result<i64, RecordError> {
    let number = summary
        .number
        .ok_or_else(|| RecordError::InvalidInput("workout summary has no number".to_owned()))?;
    let incoming = serde_json::to_value(summary)?;
    let existing: Option<String> = connection
        .query_row(
            "SELECT detail_json FROM workouts
             WHERE device_address = ?1 AND workout_number = ?2",
            params![device_address, number],
            |row| row.get(0),
        )
        .optional()?;
    let detail = match existing {
        Some(existing) => merge_summary_json(&existing, &incoming)?,
        None => serde_json::to_string(&incoming)?,
    };
    connection.execute(
        "INSERT INTO workouts
             (device_address, workout_number, status, start_ts, end_ts, activity_type,
              type_name, calories, distance_meters, steps, duration_seconds, total_time,
              elevation_gain_meters, elevation_loss_meters, max_altitude_meters,
              min_altitude_meters, min_heart_rate, max_heart_rate, workout_load,
              training_effect_aerobic, training_effect_anaerobic, max_met,
              vo2_max_ml_kg_min, recovery_time_minutes, detail_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                 ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25)
         ON CONFLICT(device_address, workout_number) DO UPDATE SET
             status = COALESCE(excluded.status, workouts.status),
             start_ts = COALESCE(excluded.start_ts, workouts.start_ts),
             end_ts = COALESCE(excluded.end_ts, workouts.end_ts),
             activity_type = COALESCE(excluded.activity_type, workouts.activity_type),
             type_name = COALESCE(excluded.type_name, workouts.type_name),
             calories = COALESCE(excluded.calories, workouts.calories),
             distance_meters = COALESCE(excluded.distance_meters, workouts.distance_meters),
             steps = COALESCE(excluded.steps, workouts.steps),
             duration_seconds = COALESCE(excluded.duration_seconds, workouts.duration_seconds),
             total_time = COALESCE(excluded.total_time, workouts.total_time),
             elevation_gain_meters = COALESCE(
                 excluded.elevation_gain_meters, workouts.elevation_gain_meters),
             elevation_loss_meters = COALESCE(
                 excluded.elevation_loss_meters, workouts.elevation_loss_meters),
             max_altitude_meters = COALESCE(
                 excluded.max_altitude_meters, workouts.max_altitude_meters),
             min_altitude_meters = COALESCE(
                 excluded.min_altitude_meters, workouts.min_altitude_meters),
             min_heart_rate = COALESCE(excluded.min_heart_rate, workouts.min_heart_rate),
             max_heart_rate = COALESCE(excluded.max_heart_rate, workouts.max_heart_rate),
             workout_load = COALESCE(excluded.workout_load, workouts.workout_load),
             training_effect_aerobic = COALESCE(
                 excluded.training_effect_aerobic, workouts.training_effect_aerobic),
             training_effect_anaerobic = COALESCE(
                 excluded.training_effect_anaerobic, workouts.training_effect_anaerobic),
             max_met = COALESCE(excluded.max_met, workouts.max_met),
             vo2_max_ml_kg_min = COALESCE(excluded.vo2_max_ml_kg_min, workouts.vo2_max_ml_kg_min),
             recovery_time_minutes = COALESCE(
                 excluded.recovery_time_minutes, workouts.recovery_time_minutes),
             detail_json = excluded.detail_json",
        params![
            device_address,
            number,
            summary.status,
            summary.start,
            summary.end,
            summary.activity_type,
            summary.type_name,
            summary.calories,
            summary.distance_meters,
            summary.steps,
            summary.duration_seconds,
            summary.total_time,
            summary.elevation_gain_meters,
            summary.elevation_loss_meters,
            summary.max_altitude_meters,
            summary.min_altitude_meters,
            summary.min_heart_rate,
            summary.max_heart_rate,
            summary.workout_load,
            summary.training_effect_aerobic,
            summary.training_effect_anaerobic,
            summary.max_met,
            summary.vo2_max_ml_kg_min,
            summary.recovery_time_minutes,
            detail,
        ],
    )?;
    Ok(number)
}

/// Records the `17/07` trajectory announcement. A `true` value is sticky, because a later partial
/// read that omits the flag must not erase the fact that the watch once announced a file.
fn write_workout_trajectory_flag(
    connection: &rusqlite::Connection,
    device_address: &str,
    workout_number: i64,
    announced: bool,
) -> Result<usize, RecordError> {
    Ok(connection.execute(
        "UPDATE workouts
         SET has_trajectory_file = CASE
             WHEN ?3 = 1 THEN 1
             ELSE COALESCE(has_trajectory_file, ?3)
         END
         WHERE device_address = ?1 AND workout_number = ?2",
        params![device_address, workout_number, announced],
    )?)
}

/// Inserts a summary, or fills only the fields an existing row is missing.
///
/// A legacy cache document is older than the typed row it means to recover, so its non-null values
/// must never replace what the store already has. When the row exists, its own values win and only
/// keys it lacks are added.
fn insert_workout_summary_if_absent(
    connection: &rusqlite::Connection,
    device_address: &str,
    summary: &WorkoutSummary,
) -> Result<usize, RecordError> {
    let Some(number) = summary.number else {
        return Ok(0);
    };
    let existing: Option<String> = connection
        .query_row(
            "SELECT detail_json FROM workouts WHERE device_address = ?1 AND workout_number = ?2",
            params![device_address, number],
            |row| row.get(0),
        )
        .optional()?;
    let Some(existing) = existing else {
        write_workout_summary(connection, device_address, summary)?;
        return Ok(1);
    };
    let incoming = serde_json::to_value(summary)?;
    let merged = fill_missing_summary_json(&existing, &incoming);
    match serde_json::from_value::<WorkoutSummary>(merged) {
        Ok(merged) => {
            write_workout_summary(connection, device_address, &merged)?;
        }
        Err(_) => {
            write_workout_summary(connection, device_address, summary)?;
        }
    }
    Ok(1)
}

/// Adds keys from `incoming` that `existing` does not have (or holds as `null`).
fn fill_missing_summary_json(existing: &str, incoming: &Value) -> Value {
    let Ok(existing) = serde_json::from_str::<Value>(existing) else {
        return incoming.clone();
    };
    let (Some(mut merged), Some(incoming)) = (existing.as_object().cloned(), incoming.as_object())
    else {
        return incoming.clone();
    };
    for (key, value) in incoming {
        if value.is_null() {
            continue;
        }
        if merged.get(key).is_none_or(Value::is_null) {
            merged.insert(key.clone(), value.clone());
        }
    }
    Value::Object(merged)
}

/// Inserts samples that are missing; never replaces a stored sample.
fn insert_workout_samples_if_absent(
    connection: &rusqlite::Connection,
    device_address: &str,
    workout_number: i64,
    samples: &[WorkoutSample],
) -> Result<usize, RecordError> {
    let mut statement = connection.prepare(
        "INSERT INTO workout_samples (device_address, workout_number, ts, payload_json)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(device_address, workout_number, ts) DO NOTHING",
    )?;
    let mut written = 0;
    for sample in samples {
        written += statement.execute(params![
            device_address,
            workout_number,
            sample.t,
            serde_json::to_string(sample)?
        ])?;
    }
    Ok(written)
}

/// The three per-workout detail tables.
#[derive(Debug, Clone, Copy)]
enum WorkoutExtraKind {
    Pace,
    Spo2,
    Sections,
}

impl WorkoutExtraKind {
    fn table(self) -> &'static str {
        match self {
            Self::Pace => "workout_pace",
            Self::Spo2 => "workout_spo2",
            Self::Sections => "workout_sections",
        }
    }
}

/// The three lists stored for one workout's extra detail.
type WorkoutExtras = (Vec<PaceBlock>, Vec<Spo2Block>, Vec<Section>);

/// Reads the pace, SpO₂ and section rows of one workout.
fn read_workout_extras(
    connection: &rusqlite::Connection,
    device_address: &str,
    workout_number: i64,
) -> Result<WorkoutExtras, RecordError> {
    let mut pace_statement = connection.prepare(
        "SELECT distance, unit, pace_seconds, point_index, correction
         FROM workout_pace
         WHERE device_address = ?1 AND workout_number = ?2
         ORDER BY seq",
    )?;
    let pace_rows = pace_statement.query_map(params![device_address, workout_number], |row| {
        Ok(PaceBlock {
            distance: row.get(0)?,
            unit: row.get(1)?,
            pace_seconds: row.get(2)?,
            point_index: row.get(3)?,
            correction: row.get(4)?,
        })
    })?;
    let mut pace = Vec::new();
    for row in pace_rows {
        pace.push(row?);
    }

    let mut spo2_statement = connection.prepare(
        "SELECT interval, value FROM workout_spo2
         WHERE device_address = ?1 AND workout_number = ?2
         ORDER BY seq",
    )?;
    let spo2_rows = spo2_statement.query_map(params![device_address, workout_number], |row| {
        Ok(Spo2Block {
            interval: row.get(0)?,
            value: row.get(1)?,
        })
    })?;
    let mut spo2 = Vec::new();
    for row in spo2_rows {
        spo2.push(row?);
    }

    let mut section_statement = connection.prepare(
        "SELECT number, time_seconds, distance_meters, pace, heart_rate, cadence,
                step_length, total_rise, total_descend, ground_contact_time, ground_impact,
                swing_angle, eversion, avg_cadence, interval_type, dive_max_depth,
                underwater_time, break_time
         FROM workout_sections
         WHERE device_address = ?1 AND workout_number = ?2
         ORDER BY seq",
    )?;
    let section_rows =
        section_statement.query_map(params![device_address, workout_number], |row| {
            Ok(Section {
                number: row.get(0)?,
                time: row.get(1)?,
                distance: row.get(2)?,
                pace: row.get(3)?,
                heart_rate: row.get(4)?,
                cadence: row.get(5)?,
                step_length: row.get(6)?,
                total_rise: row.get(7)?,
                total_descend: row.get(8)?,
                ground_contact_time: row.get(9)?,
                ground_impact: row.get(10)?,
                swing_angle: row.get(11)?,
                eversion: row.get(12)?,
                avg_cadence: row.get(13)?,
                interval_type: row.get(14)?,
                dive_max_depth: row.get(15)?,
                underwater_time: row.get(16)?,
                break_time: row.get(17)?,
            })
        })?;
    let mut sections = Vec::new();
    for row in section_rows {
        sections.push(row?);
    }

    Ok((pace, spo2, sections))
}

/// The newest `captured_at` in one of a workout's extra tables.
fn newest_workout_extra_capture(
    connection: &rusqlite::Connection,
    kind: WorkoutExtraKind,
    device_address: &str,
    workout_number: i64,
) -> Result<Option<i64>, RecordError> {
    let sql = format!(
        "SELECT MAX(captured_at) FROM {} WHERE device_address = ?1 AND workout_number = ?2",
        kind.table()
    );
    Ok(connection
        .query_row(&sql, params![device_address, workout_number], |row| {
            row.get(0)
        })
        .optional()?
        .flatten())
}

/// Writes a non-empty extra list, unless a newer read already owns that workout's rows.
fn write_workout_extras(
    connection: &rusqlite::Connection,
    device_address: &str,
    detail: &DurableWorkoutDetail,
    captured_at: i64,
) -> Result<usize, RecordError> {
    let mut written = 0;
    if !detail.pace.is_empty()
        && newest_workout_extra_capture(
            connection,
            WorkoutExtraKind::Pace,
            device_address,
            detail.workout_number,
        )?
        .is_none_or(|old| old <= captured_at)
    {
        connection.execute(
            "DELETE FROM workout_pace WHERE device_address = ?1 AND workout_number = ?2",
            params![device_address, detail.workout_number],
        )?;
        let mut statement = connection.prepare(
            "INSERT INTO workout_pace
                 (device_address, workout_number, seq, distance, unit, pace_seconds,
                  point_index, correction, captured_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        )?;
        for (sequence, block) in detail.pace.iter().enumerate() {
            statement.execute(params![
                device_address,
                detail.workout_number,
                i64::try_from(sequence)
                    .map_err(|_| RecordError::InvalidInput("too many pace blocks".to_owned()))?,
                block.distance,
                block.unit,
                block.pace_seconds,
                block.point_index,
                block.correction,
                captured_at
            ])?;
            written += 1;
        }
    }

    if !detail.spo2.is_empty()
        && newest_workout_extra_capture(
            connection,
            WorkoutExtraKind::Spo2,
            device_address,
            detail.workout_number,
        )?
        .is_none_or(|old| old <= captured_at)
    {
        connection.execute(
            "DELETE FROM workout_spo2 WHERE device_address = ?1 AND workout_number = ?2",
            params![device_address, detail.workout_number],
        )?;
        let mut statement = connection.prepare(
            "INSERT INTO workout_spo2
                 (device_address, workout_number, seq, interval, value, captured_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (sequence, block) in detail.spo2.iter().enumerate() {
            statement.execute(params![
                device_address,
                detail.workout_number,
                i64::try_from(sequence)
                    .map_err(|_| RecordError::InvalidInput("too many SpO2 blocks".to_owned()))?,
                block.interval,
                block.value,
                captured_at
            ])?;
            written += 1;
        }
    }

    if !detail.sections.is_empty()
        && newest_workout_extra_capture(
            connection,
            WorkoutExtraKind::Sections,
            device_address,
            detail.workout_number,
        )?
        .is_none_or(|old| old <= captured_at)
    {
        connection.execute(
            "DELETE FROM workout_sections WHERE device_address = ?1 AND workout_number = ?2",
            params![device_address, detail.workout_number],
        )?;
        let mut statement = connection.prepare(
            "INSERT INTO workout_sections
                 (device_address, workout_number, seq, number, time_seconds, distance_meters,
                  pace, heart_rate, cadence, step_length, total_rise, total_descend,
                  ground_contact_time, ground_impact, swing_angle, eversion, avg_cadence,
                  interval_type, dive_max_depth, underwater_time, break_time, captured_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16,
                     ?17, ?18, ?19, ?20, ?21, ?22)",
        )?;
        for (sequence, section) in detail.sections.iter().enumerate() {
            statement.execute(params![
                device_address,
                detail.workout_number,
                i64::try_from(sequence)
                    .map_err(|_| RecordError::InvalidInput("too many sections".to_owned()))?,
                section.number,
                section.time,
                section.distance,
                section.pace,
                section.heart_rate,
                section.cadence,
                section.step_length,
                section.total_rise,
                section.total_descend,
                section.ground_contact_time,
                section.ground_impact,
                section.swing_angle,
                section.eversion,
                section.avg_cadence,
                section.interval_type,
                section.dive_max_depth,
                section.underwater_time,
                section.break_time,
                captured_at
            ])?;
            written += 1;
        }
    }

    Ok(written)
}

/// True when a summary carries no named values.
fn summary_is_empty(summary: &Value) -> bool {
    summary.is_null() || summary.as_object().is_some_and(serde_json::Map::is_empty)
}

/// Merges a revised summary over the stored one, so keys a partial read omitted survive.
fn merge_summary_json(old: &str, new: &Value) -> Result<String, RecordError> {
    let Ok(old) = serde_json::from_str::<Value>(old) else {
        return Ok(serde_json::to_string(new)?);
    };
    let (Some(old), Some(new)) = (old.as_object(), new.as_object()) else {
        return Ok(serde_json::to_string(new)?);
    };
    let mut merged = old.clone();
    merged.extend(new.clone());
    Ok(serde_json::to_string(&Value::Object(merged))?)
}

/// Inserts or revises one TruSleep night, keeping newer rows and older/hidden detail.
fn write_truesleep_night(
    connection: &rusqlite::Connection,
    device_address: &str,
    night: &TruSleepNight,
    captured_at: i64,
) -> Result<bool, RecordError> {
    let existing: Option<(i64, i64, String)> = connection
        .query_row(
            "SELECT captured_at, end_ts, summary_json
             FROM truesleep_nights
             WHERE device_address = ?1 AND start_ts = ?2",
            params![device_address, night.start],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    if let Some((old_captured_at, _, _)) = &existing
        && *old_captured_at > captured_at
    {
        return Ok(false);
    }
    let summary = if summary_is_empty(&night.summary) {
        existing
            .as_ref()
            .map(|(_, _, summary)| summary.clone())
            .unwrap_or_else(|| "{}".to_owned())
    } else if let Some((_, _, old)) = &existing {
        merge_summary_json(old, &night.summary)?
    } else {
        serde_json::to_string(&night.summary)?
    };
    let end = if night.end > 0 {
        night.end
    } else {
        existing.as_ref().map_or(0, |(_, end, _)| *end)
    };
    connection.execute(
        "INSERT INTO truesleep_nights (device_address, start_ts, end_ts, summary_json, captured_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(device_address, start_ts) DO UPDATE SET
             end_ts = excluded.end_ts,
             summary_json = excluded.summary_json,
             captured_at = excluded.captured_at",
        params![device_address, night.start, end, summary, captured_at],
    )?;
    if !night.stages.is_empty() {
        connection.execute(
            "DELETE FROM truesleep_stages WHERE device_address = ?1 AND start_ts = ?2",
            params![device_address, night.start],
        )?;
        let mut statement = connection.prepare(
            "INSERT INTO truesleep_stages
                 (device_address, start_ts, seq, stage_start_ts, minutes, status)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        for (sequence, stage) in night.stages.iter().enumerate() {
            statement.execute(params![
                device_address,
                night.start,
                i64::try_from(sequence)
                    .map_err(|_| RecordError::InvalidInput("too many sleep stages".to_owned()))?,
                stage.start,
                stage.minutes,
                stage.status
            ])?;
        }
    }
    Ok(true)
}

/// Inserts or revises one stress interval, keeping a newer row's values.
fn write_stress_interval(
    connection: &rusqlite::Connection,
    device_address: &str,
    entry: &StressInterval,
    captured_at: i64,
) -> Result<bool, RecordError> {
    let old: Option<i64> = connection
        .query_row(
            "SELECT captured_at FROM stress_intervals
             WHERE device_address = ?1 AND start_ts = ?2 AND end_ts = ?3",
            params![device_address, entry.start, entry.end],
            |row| row.get(0),
        )
        .optional()?;
    if old.is_some_and(|old| old > captured_at) {
        return Ok(false);
    }
    let payload = entry
        .payload
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    connection.execute(
        "INSERT INTO stress_intervals
             (device_address, start_ts, end_ts, score, level, algorithm, type_code,
              payload_json, captured_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(device_address, start_ts, end_ts) DO UPDATE SET
             score = excluded.score,
             level = excluded.level,
             algorithm = excluded.algorithm,
             type_code = excluded.type_code,
             payload_json = excluded.payload_json,
             captured_at = excluded.captured_at",
        params![
            device_address,
            entry.start,
            entry.end,
            entry.score,
            entry.level,
            entry.algorithm,
            entry.type_code,
            payload,
            captured_at
        ],
    )?;
    Ok(true)
}

/// One decoded track row.
enum TrackRow {
    Gps(GpsPoint),
    Pdr(PdrPoint),
}

fn track_row(row: &Row<'_>) -> rusqlite::Result<TrackRow> {
    let kind: String = row.get(0)?;
    let ts: i64 = row.get(1)?;
    match kind.as_str() {
        "pdr" => Ok(TrackRow::Pdr(PdrPoint {
            t: ts,
            yaw_degrees: row.get(6)?,
            distance_meters: row.get(7)?,
            quality: row.get::<_, Option<u8>>(8)?.unwrap_or_default(),
        })),
        _ => Ok(TrackRow::Gps(GpsPoint {
            t: ts,
            latitude: row.get::<_, Option<f64>>(2)?.unwrap_or_default(),
            longitude: row.get::<_, Option<f64>>(3)?.unwrap_or_default(),
            pause: row.get::<_, Option<bool>>(5)?.unwrap_or_default(),
            altitude: row.get(4)?,
        })),
    }
}

fn sync_run_row(row: &Row<'_>) -> rusqlite::Result<SyncRun> {
    let outcome: String = row.get(4)?;
    Ok(SyncRun {
        id: row.get(0)?,
        area: row.get(1)?,
        started_at: row.get(2)?,
        finished_at: row.get(3)?,
        outcome: SyncOutcome::parse(&outcome),
        message: row.get(5)?,
        record_count: row.get(6)?,
    })
}

/// UTC midnight bounds of a `YYYY-MM-DD` day.
fn day_bounds(day: &str) -> Result<(i64, i64), RecordError> {
    let date = NaiveDate::parse_from_str(day, "%Y-%m-%d")
        .map_err(|error| RecordError::InvalidInput(format!("day {day}: {error}")))?;
    let start = date
        .and_hms_opt(0, 0, 0)
        .ok_or_else(|| RecordError::InvalidInput(format!("day {day} has no midnight")))?
        .and_utc()
        .timestamp();
    Ok((start, start + 86_400))
}

/// ISO 8601 UTC with the same shape the Swift readers emit.
fn iso(timestamp: i64) -> Result<String, RecordError> {
    DateTime::from_timestamp(timestamp, 0)
        .map(|value| value.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .ok_or_else(|| RecordError::InvalidInput(format!("timestamp {timestamp} is out of range")))
}

/// [`iso`] for optional columns; an unrepresentable value renders as absent.
fn iso_opt(timestamp: i64) -> Option<String> {
    DateTime::from_timestamp(timestamp, 0)
        .map(|value| value.format("%Y-%m-%dT%H:%M:%SZ").to_string())
}

/// Rounds a sum of kilocalories to the integer column representation.
fn kcal_to_i64(kcal: f64) -> i64 {
    kcal.round() as i64
}

/// Lower-case hex; used for the SHA-256 raw-file name.
fn hex_lower(bytes: &[u8]) -> String {
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut text, byte| {
            // Writing into a `String` cannot fail.
            let _ = write!(text, "{byte:02x}");
            text
        })
}

/// Sets POSIX permissions where the platform has them.
#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt as _;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

/// Permissions are not modelled on non-Unix platforms.
#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) {}

#[cfg(test)]
mod tests {
    use super::*;
    use huabridge_proto::codec::activity::{Kcal, StepSample};
    use huabridge_proto::codec::p2p::ValueOutput;
    use huabridge_proto::codec::sleep::{SleepPeriod, SleepRecord};

    const DEVICE: &str = "AA:BB:CC:DD:EE:FF";
    const OTHER_DEVICE: &str = "FF:FF:FF:00:00:01";
    const DAY: &str = "2026-11-21";

    fn day_start(day: &str) -> i64 {
        day_bounds(day).expect("valid day").0
    }

    fn database() -> (tempfile::TempDir, Database) {
        let directory = tempfile::tempdir().expect("temp dir");
        let database =
            Database::open(directory.path().join("store.sqlite3")).expect("open database");
        (directory, database)
    }

    fn sample_record(base: i64) -> StepRecord {
        StepRecord {
            index: 0,
            base_timestamp: base,
            samples: vec![
                StepSample {
                    t: base,
                    steps: Some(100),
                    kcal: Some(Kcal::from_millicalories(1_000)),
                    kcal_raw: Some(1_000),
                    metres: Some(10),
                    hr: Some(60),
                    ..StepSample::default()
                },
                StepSample {
                    t: base + 60,
                    steps: Some(100),
                    kcal: Some(Kcal::from_millicalories(1_000)),
                    metres: Some(10),
                    hr: Some(80),
                    ..StepSample::default()
                },
                StepSample {
                    t: base + 120,
                    steps: Some(100),
                    kcal: Some(Kcal::from_millicalories(1_000)),
                    metres: Some(10),
                    hr: Some(70),
                    spo2: Some(98),
                    rhr: Some(55),
                    ..StepSample::default()
                },
                StepSample {
                    t: base + 180,
                    steps: Some(100),
                    kcal: Some(Kcal::from_millicalories(1_000)),
                    metres: Some(10),
                    hr: Some(70),
                    ..StepSample::default()
                },
            ],
        }
    }

    fn sleep_period(start: i64, minutes: u16, type_code: i64, name: &str) -> SleepPeriod {
        SleepPeriod {
            type_name: name.to_owned(),
            type_code,
            is_sleep: Some(huabridge_proto::codec::sleep::is_sleep(type_code)),
            start,
            start_iso: iso(start).expect("iso"),
            minutes,
            end: start + i64::from(minutes) * 60,
            end_iso: iso(start + i64::from(minutes) * 60).expect("iso"),
        }
    }

    #[test]
    fn devices_upsert_without_clearing_known_fields() {
        let (_directory, database) = database();
        let mut device = DeviceRecord::new(DEVICE);
        device.name = Some("Watch Fit 4".to_owned());
        device.serial = Some("synthetic-serial".to_owned());
        database.upsert_device(&device).expect("insert device");
        let mut update = DeviceRecord::new(DEVICE);
        update.firmware = Some("1.0.0".to_owned());
        update.last_seen = Some(1_700_000_000);
        database.upsert_device(&update).expect("update device");
        let stored = database
            .device(DEVICE)
            .expect("read device")
            .expect("device");
        assert_eq!(stored.name.as_deref(), Some("Watch Fit 4"));
        assert_eq!(stored.serial.as_deref(), Some("synthetic-serial"));
        assert_eq!(stored.firmware.as_deref(), Some("1.0.0"));
        assert_eq!(stored.last_seen, Some(1_700_000_000));
        assert!(database.device(OTHER_DEVICE).expect("read").is_none());
    }

    #[test]
    fn activity_upserts_are_idempotent_and_feed_a_day_summary() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        let record = sample_record(base);
        assert_eq!(
            database
                .upsert_activity(DEVICE, std::slice::from_ref(&record))
                .expect("first upsert"),
            4
        );
        assert_eq!(
            database
                .upsert_activity(DEVICE, std::slice::from_ref(&record))
                .expect("second upsert"),
            4
        );
        let rows: i64 = database
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM activity_minutes WHERE device_address = ?1",
                [DEVICE],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(rows, 4);

        let summary = database.day_summary(DEVICE, DAY).expect("day summary");
        assert_eq!(summary.steps, 400);
        assert_eq!(summary.calories, 4);
        assert_eq!(summary.distance_meters, 40);
        assert_eq!(summary.active_minutes, 4);
        assert_eq!(summary.average_heart_rate, Some(70.0));
        assert_eq!(summary.sleep_minutes, 0);

        database
            .upsert_sleep(
                DEVICE,
                &[SleepRecord {
                    index: 0,
                    periods: vec![sleep_period(base - 1_800, 60, LIGHT_SLEEP_CODE, "light")],
                }],
            )
            .expect("sleep");
        let summary = database.day_summary(DEVICE, DAY).expect("day summary");
        assert_eq!(summary.sleep_minutes, 30);

        // The `07/03` totals win over the per-minute sums when they exist.
        database
            .upsert_daily_totals(
                DEVICE,
                DAY,
                &DailyTotals {
                    steps: 1_000,
                    calories: 200,
                    distance_meters: 3_000,
                },
            )
            .expect("totals");
        let summary = database.day_summary(DEVICE, DAY).expect("day summary");
        assert_eq!(summary.steps, 1_000);
        assert_eq!(summary.calories, 200);
        assert_eq!(summary.distance_meters, 3_000);
        assert_eq!(summary.active_minutes, 4);
    }

    #[test]
    fn metric_ranges_sum_or_average_per_bucket() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        let record = sample_record(base);
        database
            .upsert_activity(DEVICE, &[record])
            .expect("activity");
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 1,
                    base_timestamp: base + 3_600,
                    samples: vec![StepSample {
                        t: base + 3_600,
                        steps: Some(7),
                        hr: Some(100),
                        ..StepSample::default()
                    }],
                }],
            )
            .expect("second hour");

        let steps = database
            .metric_range(DEVICE, Metric::Steps, base, base + 7_200, Bucket::Minute)
            .expect("minute steps");
        assert_eq!(steps.len(), 5);
        assert_eq!(steps[0].value, 100.0);
        assert_eq!(steps[4].value, 7.0);
        assert_eq!(steps[0].start_iso, "2026-11-21T00:00:00Z");

        let hours = database
            .metric_range(DEVICE, Metric::Steps, base, base + 7_200, Bucket::Hour)
            .expect("hour steps");
        assert_eq!(hours.len(), 2);
        assert_eq!(hours[0].value, 400.0);
        assert_eq!(hours[0].count, 4);
        assert_eq!(hours[1].value, 7.0);

        let heart = database
            .metric_range(DEVICE, Metric::HeartRate, base, base + 60, Bucket::Minute)
            .expect("heart rate");
        assert_eq!(heart.len(), 1);
        assert_eq!(heart[0].value, 60.0);
        assert!(heart[0].start_iso.ends_with('Z'));

        assert!(
            database
                .metric_range(DEVICE, Metric::Steps, base, base, Bucket::Day)
                .expect("empty range")
                .is_empty()
        );
        assert!(
            database
                .metric_range(OTHER_DEVICE, Metric::Steps, base, base + 7_200, Bucket::Day)
                .expect("other device")
                .is_empty()
        );
    }

    #[test]
    fn resting_heart_rate_sentinels_are_stored_as_missing() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        // The watch writes `0` in bitmap 2 bit `0x02` when it has no resting value for the
        // minute (`docs/data/activity.md`); only the middle minute carries a real reading.
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: base,
                    samples: vec![
                        StepSample {
                            t: base,
                            hr: Some(70),
                            rhr: Some(0),
                            ..StepSample::default()
                        },
                        StepSample {
                            t: base + 60,
                            hr: Some(72),
                            rhr: Some(55),
                            ..StepSample::default()
                        },
                        StepSample {
                            t: base + 120,
                            hr: Some(74),
                            rhr: Some(0),
                            ..StepSample::default()
                        },
                    ],
                }],
            )
            .expect("activity");

        let stored_nulls: i64 = database
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM activity_minutes
                 WHERE device_address = ?1 AND resting_heart_rate IS NULL",
                [DEVICE],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(stored_nulls, 2);

        let resting = database
            .metric_range(
                DEVICE,
                Metric::RestingHeartRate,
                base,
                base + 180,
                Bucket::Day,
            )
            .expect("resting heart rate");
        assert_eq!(resting.len(), 1);
        assert_eq!(resting[0].count, 1);
        assert_eq!(resting[0].value, 55.0);
    }

    #[test]
    fn spo2_outside_a_percentage_is_stored_as_missing() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        // The bit is absent when the watch has no reading, so the store sees `None`; a `0` or
        // `0xFF` byte is not a percentage either (`docs/data/activity.md`).
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: base,
                    samples: vec![
                        StepSample {
                            t: base,
                            spo2: Some(0),
                            ..StepSample::default()
                        },
                        StepSample {
                            t: base + 60,
                            spo2: Some(97),
                            ..StepSample::default()
                        },
                        StepSample {
                            t: base + 120,
                            spo2: Some(0xff),
                            ..StepSample::default()
                        },
                    ],
                }],
            )
            .expect("activity");

        let stored_nulls: i64 = database
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM activity_minutes
                 WHERE device_address = ?1 AND spo2 IS NULL",
                [DEVICE],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(stored_nulls, 2);

        let spo2 = database
            .metric_range(DEVICE, Metric::Spo2, base, base + 180, Bucket::Day)
            .expect("spo2");
        assert_eq!(spo2.len(), 1);
        assert_eq!(spo2[0].count, 1);
        assert_eq!(spo2[0].value, 97.0);
    }

    #[test]
    fn a_three_day_window_averages_only_days_with_readings() {
        let (_directory, database) = database();
        let first = day_start("2026-11-20");
        let second = day_start("2026-11-21");
        let third = day_start("2026-11-22");
        // Day one has two readings, day two only steps (no heart rate), day three one reading.
        for (base, samples) in [
            (
                first,
                vec![
                    StepSample {
                        t: first,
                        steps: Some(10),
                        hr: Some(60),
                        ..StepSample::default()
                    },
                    StepSample {
                        t: first + 60,
                        steps: Some(20),
                        hr: Some(80),
                        ..StepSample::default()
                    },
                ],
            ),
            (
                second,
                vec![StepSample {
                    t: second,
                    steps: Some(30),
                    ..StepSample::default()
                }],
            ),
            (
                third,
                vec![StepSample {
                    t: third,
                    steps: Some(40),
                    hr: Some(70),
                    ..StepSample::default()
                }],
            ),
        ] {
            database
                .upsert_activity(
                    DEVICE,
                    &[StepRecord {
                        index: 0,
                        base_timestamp: base,
                        samples,
                    }],
                )
                .expect("activity");
        }

        let points = database
            .metric_range(
                DEVICE,
                Metric::HeartRate,
                first,
                third + 86_400,
                Bucket::Day,
            )
            .expect("heart rate");
        assert_eq!(points.len(), 2, "the empty day has no bucket");
        let mean = points.iter().map(|point| point.value).sum::<f64>() / points.len() as f64;
        assert_eq!(mean, 70.0, "divide by the days that have a reading");
    }

    #[test]
    fn sleep_upserts_are_idempotent_and_nights_group_across_midnight() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        let night_start = base - 2 * 3_600;
        let records = vec![SleepRecord {
            index: 3,
            periods: vec![
                sleep_period(night_start, 90, LIGHT_SLEEP_CODE, "light"),
                sleep_period(night_start + 90 * 60, 30, DEEP_SLEEP_CODE, "deep"),
                sleep_period(night_start + 120 * 60, 15, 2, "unknown"),
            ],
        }];
        assert_eq!(database.upsert_sleep(DEVICE, &records).expect("first"), 3);
        assert_eq!(database.upsert_sleep(DEVICE, &records).expect("second"), 3);
        let rows: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM sleep_periods", [], |row| row.get(0))
            .expect("count");
        assert_eq!(rows, 3, "the raw unclassified period is still stored");

        let nights = database
            .sleep_nights(DEVICE, "2026-11-20", DAY)
            .expect("nights");
        assert_eq!(nights.len(), 1);
        let night = &nights[0];
        assert_eq!(night.night, "2026-11-20");
        // The Fit 4's code 2 is a daytime watch state, not sleep, so it is not part of the night.
        assert_eq!(night.total_minutes, 120);
        assert_eq!(night.light_minutes, 90);
        assert_eq!(night.deep_minutes, 30);
        assert_eq!(night.start, night_start);
        assert_eq!(night.end, night_start + 120 * 60);
        assert_eq!(night.periods.len(), 2);
        assert!(
            night
                .periods
                .iter()
                .all(|period| period.type_code == LIGHT_SLEEP_CODE
                    || period.type_code == DEEP_SLEEP_CODE)
        );
    }

    #[test]
    fn overlapping_activity_windows_upsert_without_losing_minutes() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        let mut first = sample_record(base);
        first.samples.truncate(3);
        let mut second = sample_record(base + 120);
        second.samples[0].steps = Some(7);
        second.samples.push(StepSample {
            t: base + 300,
            steps: Some(50),
            ..StepSample::default()
        });

        database
            .upsert_activity(DEVICE, std::slice::from_ref(&first))
            .expect("first window");
        database
            .upsert_activity(DEVICE, std::slice::from_ref(&second))
            .expect("overlapping window");

        let rows: i64 = database
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM activity_minutes WHERE ts BETWEEN ?1 AND ?2",
                [base, base + 300],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(rows, 6, "overlapping minutes are one row each");
        let steps: i64 = database
            .connection()
            .query_row(
                "SELECT steps FROM activity_minutes WHERE ts = ?1",
                [base + 120],
                |row| row.get(0),
            )
            .expect("overlapping minute");
        assert_eq!(
            steps, 7,
            "the later read updates the minute instead of appending"
        );
    }

    #[test]
    fn overlapping_truesleep_and_stress_windows_upsert_and_never_shrink() {
        let (_directory, database) = database();
        let night_start = day_start(DAY) - 8 * 3_600;
        let first = DurableBatch {
            truesleep: vec![TruSleepNight {
                start: night_start,
                end: night_start + 6 * 3_600,
                summary: serde_json::json!({ "sleepScore": 80 }),
                stages: Vec::new(),
            }],
            stress: vec![StressInterval {
                start: night_start + 9 * 3_600,
                end: night_start + 10 * 3_600,
                score: 40,
                level: Some(1),
                algorithm: None,
                type_code: None,
                payload: None,
            }],
            ..DurableBatch::default()
        };
        database
            .import_durable_batch(DEVICE, &first, 1_700_000_000, None)
            .expect("first window");
        // The overlap re-reads the same night and interval with fresher values; the end may be
        // longer (a later finalisation) but never shorter.
        let second = DurableBatch {
            truesleep: vec![TruSleepNight {
                start: night_start,
                end: night_start + 7 * 3_600,
                summary: serde_json::json!({ "sleepScore": 90 }),
                stages: Vec::new(),
            }],
            stress: vec![StressInterval {
                start: night_start + 9 * 3_600,
                end: night_start + 10 * 3_600,
                score: 55,
                level: Some(2),
                algorithm: None,
                type_code: None,
                payload: None,
            }],
            ..DurableBatch::default()
        };
        database
            .import_durable_batch(DEVICE, &second, 1_700_000_600, None)
            .expect("overlapping window");

        let nights: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM truesleep_nights", [], |row| {
                row.get(0)
            })
            .expect("night count");
        assert_eq!(nights, 1, "the same night start is one row");
        let nights = database.truesleep_nights(DEVICE).expect("nights");
        assert_eq!(nights[0].end, night_start + 7 * 3_600);
        assert_eq!(
            nights[0]
                .summary
                .get("sleepScore")
                .and_then(serde_json::Value::as_i64),
            Some(90)
        );
        let stress: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM stress_intervals", [], |row| {
                row.get(0)
            })
            .expect("stress count");
        assert_eq!(stress, 1, "the same interval is one row");
        let intervals = database
            .stress_intervals(DEVICE, 0, i64::MAX)
            .expect("intervals");
        assert_eq!(intervals[0].score, 55);
    }

    #[test]
    fn coverage_merges_only_continuous_windows() {
        let (_directory, database) = database();
        let coverage = |source| {
            database
                .coverage(DEVICE, source)
                .expect("coverage")
                .expect("row")
        };
        database
            .record_coverage(DEVICE, "activity", 1_000, 2_000, 1)
            .expect("first");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 1_000,
                covered_to: 2_000
            }
        );

        // A later run that touches the stored tail extends it and keeps the early start.
        database
            .record_coverage(DEVICE, "activity", 1_500, 2_500, 2)
            .expect("forward");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 1_000,
                covered_to: 2_500
            }
        );

        // A backfill that touches the stored start extends it backwards.
        database
            .record_coverage(DEVICE, "activity", 500, 1_200, 3)
            .expect("backfill");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 500,
                covered_to: 2_500
            }
        );

        // A forward gap restarts continuity; the tail is what narrowing trusts.
        database
            .record_coverage(DEVICE, "activity", 3_000, 3_500, 4)
            .expect("gap");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 3_000,
                covered_to: 3_500
            }
        );

        // A disconnected older read does not displace the recent tail.
        database
            .record_coverage(DEVICE, "activity", 100, 450, 5)
            .expect("old");
        assert_eq!(
            coverage("activity"),
            SourceCoverage {
                continuous_from: 3_000,
                covered_to: 3_500
            }
        );

        // Sources never share a row.
        assert!(
            database
                .coverage(DEVICE, "sleep-basic")
                .expect("missing")
                .is_none()
        );
    }

    #[test]
    fn source_status_keeps_the_last_success_across_later_failures_and_empty_reads() {
        let (_directory, database) = database();
        assert!(
            database
                .source_status(DEVICE, SOURCE_STRESS)
                .expect("missing")
                .is_none(),
            "a source never attempted has no row"
        );

        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Ok,
                    detail: None,
                    origin: Some("rrisqi_data.bin".to_owned()),
                    window_since: Some(1_000),
                    window_until: Some(2_000),
                    attempted_at: 2_100,
                },
            )
            .expect("first success");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Ok);
        assert_eq!(stored.last_success_at, Some(2_100));
        assert_eq!(
            stored.last_success_origin.as_deref(),
            Some("rrisqi_data.bin")
        );
        assert_eq!(stored.last_success_window_since, Some(1_000));

        // A failed attempt replaces the current state but never the last successful read.
        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Failed,
                    detail: Some("the transfer was interrupted".to_owned()),
                    origin: None,
                    window_since: Some(3_000),
                    window_until: Some(4_000),
                    attempted_at: 4_100,
                },
            )
            .expect("failure");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Failed);
        assert_eq!(stored.window_since, Some(3_000));
        assert_eq!(stored.last_success_at, Some(2_100));
        assert_eq!(
            stored.last_success_origin.as_deref(),
            Some("rrisqi_data.bin")
        );

        // A successful but empty read is still a success and moves the proof forward.
        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Empty,
                    detail: Some("no stress intervals in the window".to_owned()),
                    origin: Some("rrisqi_data.bin".to_owned()),
                    window_since: Some(5_000),
                    window_until: Some(6_000),
                    attempted_at: 6_100,
                },
            )
            .expect("empty success");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Empty);
        assert_eq!(stored.last_success_at, Some(6_100));
        assert_eq!(stored.last_success_window_since, Some(5_000));
        assert_eq!(stored.last_success_window_until, Some(6_000));

        // A stale payload is not a successful read of the requested window and must keep the
        // earlier proven window.
        database
            .record_source_status(
                DEVICE,
                SOURCE_STRESS,
                &SourceStatusUpdate {
                    state: SourceState::Stale,
                    detail: Some("only older records".to_owned()),
                    origin: Some("rrisqi_data.bin".to_owned()),
                    window_since: Some(7_000),
                    window_until: Some(8_000),
                    attempted_at: 8_100,
                },
            )
            .expect("stale");
        let stored = database
            .source_status(DEVICE, SOURCE_STRESS)
            .expect("status")
            .expect("row");
        assert_eq!(stored.state, SourceState::Stale);
        assert_eq!(stored.last_success_at, Some(6_100));
        assert_eq!(stored.last_success_window_since, Some(5_000));
        assert_eq!(stored.last_success_window_until, Some(6_000));

        // Sources and watches are independent, exactly as coverage is.
        assert!(
            database
                .source_status(DEVICE, SOURCE_FILES_SLEEP)
                .expect("missing")
                .is_none()
        );
        assert!(
            database
                .source_status(OTHER_DEVICE, SOURCE_STRESS)
                .expect("missing")
                .is_none()
        );
    }

    #[test]
    fn basic_sleep_and_dictionary_sleep_report_their_own_latest_timestamps() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        database
            .upsert_sleep(
                DEVICE,
                &[SleepRecord {
                    index: 0,
                    periods: vec![sleep_period(base, 30, LIGHT_SLEEP_CODE, "light")],
                }],
            )
            .expect("basic sleep");
        let night = DurableBatch {
            truesleep: vec![TruSleepNight {
                start: base - 8 * 3_600,
                end: base + 4 * 3_600,
                summary: serde_json::json!({}),
                stages: Vec::new(),
            }],
            ..DurableBatch::default()
        };
        database
            .import_durable_batch(DEVICE, &night, 1_700_000_000, None)
            .expect("dictionary");

        assert_eq!(
            database
                .latest_sleep_basic_timestamp(DEVICE)
                .expect("basic"),
            Some(base + 30 * 60)
        );
        assert_eq!(
            database
                .latest_truesleep_timestamp(DEVICE)
                .expect("dictionary"),
            Some(base + 4 * 3_600)
        );
    }

    #[test]
    fn workout_completeness_markers_answer_the_incremental_queries() {
        let (_directory, database) = database();
        let summary = WorkoutSummary {
            number: Some(7),
            start: Some(1_700_000_000),
            ..WorkoutSummary::default()
        };
        database.upsert_workout(DEVICE, &summary).expect("workout");
        assert!(
            database
                .workout_numbers_with_detail(DEVICE)
                .expect("details")
                .is_empty()
        );
        assert_eq!(
            database
                .oldest_incomplete_trajectory_start(DEVICE)
                .expect("oldest"),
            None,
            "a workout without the trajectory flag is not pending"
        );

        database
            .set_workout_detail_complete(DEVICE, 7)
            .expect("detail");
        database
            .set_workout_trajectory_complete(DEVICE, 7)
            .expect("trajectory");
        assert_eq!(
            database
                .workout_numbers_with_detail(DEVICE)
                .expect("details"),
            vec![7]
        );
        assert_eq!(
            database
                .workout_numbers_with_trajectory(DEVICE)
                .expect("trajectories"),
            vec![7]
        );
        assert_eq!(
            database
                .oldest_incomplete_trajectory_start(DEVICE)
                .expect("oldest"),
            None
        );
    }

    #[test]
    fn unclassified_periods_do_not_make_a_night_or_day_sleep_minutes() {
        let (_directory, database) = database();
        let base = day_start(DAY);
        // The Fit 4's observed daytime codes, all under 30 minutes, starting after 06:00.
        let records = vec![SleepRecord {
            index: 0,
            periods: vec![
                sleep_period(base + 7 * 3_600, 20, 1, "unknown"),
                sleep_period(base + 12 * 3_600, 8, 3, "unknown"),
                sleep_period(base + 18 * 3_600, 3, 2, "unknown"),
            ],
        }];
        assert_eq!(database.upsert_sleep(DEVICE, &records).expect("upsert"), 3);

        assert!(
            database
                .sleep_nights(DEVICE, DAY, DAY)
                .expect("nights")
                .is_empty(),
            "codes 1/2/3 are not sleep"
        );
        let summary = database.day_summary(DEVICE, DAY).expect("day summary");
        assert_eq!(summary.sleep_minutes, 0);
    }

    fn workout_summary() -> WorkoutSummary {
        WorkoutSummary {
            number: Some(7),
            status: Some(1),
            start: Some(day_start(DAY) + 1_000),
            start_iso: iso(day_start(DAY) + 1_000).ok(),
            end: Some(day_start(DAY) + 2_500),
            end_iso: iso(day_start(DAY) + 2_500).ok(),
            calories: Some(300),
            distance_meters: Some(5_000),
            duration_seconds: Some(1_500),
            activity_type: Some(1),
            type_name: Some("running".to_owned()),
            ..WorkoutSummary::default()
        }
    }

    #[test]
    fn workouts_upsert_and_list_with_tracks_and_samples() {
        let (_directory, database) = database();
        let summary = workout_summary();
        assert_eq!(
            database.upsert_workout(DEVICE, &summary).expect("workout"),
            7
        );
        assert_eq!(database.upsert_workout(DEVICE, &summary).expect("again"), 7);
        let samples = vec![
            WorkoutSample {
                t: summary.start.expect("start"),
                heart_rate: Some(120),
                ..WorkoutSample::default()
            },
            WorkoutSample {
                t: summary.start.expect("start") + 10,
                heart_rate: Some(130),
                ..WorkoutSample::default()
            },
        ];
        assert_eq!(
            database
                .upsert_workout_samples(DEVICE, 7, &samples)
                .expect("samples"),
            2
        );
        assert_eq!(
            database
                .upsert_workout_samples(DEVICE, 7, &samples)
                .expect("samples again"),
            2
        );
        let gps = vec![
            GpsPoint {
                t: summary.start.expect("start"),
                latitude: 48.123_456_7,
                longitude: 11.123_456_7,
                pause: false,
                altitude: Some(512.5),
            },
            GpsPoint {
                t: summary.start.expect("start") + 10,
                latitude: 48.123_466_7,
                longitude: 11.123_476_7,
                pause: true,
                altitude: None,
            },
        ];
        assert_eq!(database.upsert_gps_points(DEVICE, 7, &gps).expect("gps"), 2);
        assert_eq!(
            database
                .upsert_gps_points(DEVICE, 7, &gps)
                .expect("gps again"),
            2
        );
        let pdr = vec![PdrPoint {
            t: summary.start.expect("start"),
            yaw_degrees: 90.0,
            distance_meters: 1.5,
            quality: 3,
        }];
        assert_eq!(database.upsert_pdr_points(DEVICE, 7, &pdr).expect("pdr"), 1);

        let list = database.workout_list(DEVICE, 10, 0).expect("list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].number, 7);
        assert_eq!(list[0].type_name.as_deref(), Some("running"));
        assert_eq!(list[0].distance_meters, Some(5_000));
        assert_eq!(list[0].start_iso.as_deref(), Some("2026-11-21T00:16:40Z"));

        let detail = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(detail.summary, summary);
        assert_eq!(detail.samples.len(), 2);
        assert_eq!(detail.samples[1].heart_rate, Some(130));
        assert_eq!(detail.gps, gps);
        assert_eq!(detail.pdr, pdr);
        assert!(
            database
                .workout_detail(DEVICE, 8)
                .expect("missing workout")
                .is_none()
        );
    }

    #[test]
    fn partial_workout_reads_keep_older_summary_samples_and_tracks() {
        let (_directory, database) = database();
        let start = day_start(DAY) + 1_000;
        let full = WorkoutSummary {
            number: Some(7),
            status: Some(1),
            start: Some(start),
            end: Some(start + 1_500),
            calories: Some(300),
            distance_meters: Some(5_000),
            duration_seconds: Some(1_500),
            activity_type: Some(1),
            type_name: Some("running".to_owned()),
            max_heart_rate: Some(180),
            vo2_max_ml_kg_min: Some(45.0),
            elevation_gain_meters: Some(12.5),
            ..WorkoutSummary::default()
        };
        database
            .upsert_workout(DEVICE, &full)
            .expect("full summary");
        database
            .upsert_workout_samples(
                DEVICE,
                7,
                &[WorkoutSample {
                    t: start,
                    heart_rate: Some(120),
                    speed_meters_per_second: Some(2.5),
                    altitude_meters: Some(10.0),
                    ..WorkoutSample::default()
                }],
            )
            .expect("sample");
        let gps = vec![
            GpsPoint {
                t: start,
                latitude: 48.0,
                longitude: 11.0,
                pause: false,
                altitude: Some(500.0),
            },
            GpsPoint {
                t: start + 10,
                latitude: 48.1,
                longitude: 11.1,
                pause: false,
                altitude: Some(501.0),
            },
        ];
        database.upsert_gps_points(DEVICE, 7, &gps).expect("gps");

        // A later, narrow read carries only the calories: every other value must survive.
        database
            .upsert_workout(
                DEVICE,
                &WorkoutSummary {
                    number: Some(7),
                    calories: Some(999),
                    ..WorkoutSummary::default()
                },
            )
            .expect("partial summary");
        let detail = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(detail.summary.calories, Some(999));
        assert_eq!(detail.summary.distance_meters, Some(5_000));
        assert_eq!(detail.summary.type_name.as_deref(), Some("running"));
        assert_eq!(detail.summary.max_heart_rate, Some(180));
        assert_eq!(detail.summary.vo2_max_ml_kg_min, Some(45.0));
        assert_eq!(detail.summary.elevation_gain_meters, Some(12.5));
        assert_eq!(detail.samples[0].heart_rate, Some(120));
        assert_eq!(detail.samples[0].speed_meters_per_second, Some(2.5));

        // A partial sample keeps the fields it did not repeat.
        database
            .upsert_workout_samples(
                DEVICE,
                7,
                &[WorkoutSample {
                    t: start,
                    heart_rate: Some(130),
                    ..WorkoutSample::default()
                }],
            )
            .expect("partial sample");
        let detail = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(detail.samples[0].heart_rate, Some(130));
        assert_eq!(detail.samples[0].speed_meters_per_second, Some(2.5));
        assert_eq!(detail.samples[0].altitude_meters, Some(10.0));

        // An empty track read never deletes a stored track.
        assert_eq!(
            database
                .upsert_gps_points(DEVICE, 7, &[])
                .expect("empty gps"),
            0
        );
        assert_eq!(
            database
                .upsert_pdr_points(DEVICE, 7, &[])
                .expect("empty pdr"),
            0
        );
        let detail = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(detail.gps, gps);
    }

    #[test]
    fn sync_runs_record_each_area_and_the_last_finished_one() {
        let (_directory, database) = database();
        assert!(
            database
                .last_sync(DEVICE, Area::Activity)
                .expect("no run")
                .is_none()
        );
        let first = database
            .start_sync(DEVICE, Area::Activity, 1_700_000_000)
            .expect("start");
        database
            .finish_sync(first, SyncOutcome::Ok, Some(4), None, 1_700_000_100)
            .expect("finish");
        let second = database
            .start_sync(DEVICE, Area::Activity, 1_700_001_000)
            .expect("start second");
        database
            .finish_sync(
                second,
                SyncOutcome::Error,
                Some(0),
                Some("timed out"),
                1_700_001_100,
            )
            .expect("finish second");
        let last = database
            .last_sync(DEVICE, Area::Activity)
            .expect("last")
            .expect("run");
        assert_eq!(last.id, second);
        assert_eq!(last.outcome, SyncOutcome::Error);
        assert_eq!(last.message.as_deref(), Some("timed out"));
        assert_eq!(last.record_count, Some(0));
        assert_eq!(last.finished_at, Some(1_700_001_100));
        // The failed attempt is the newest run, but the earlier success is still the last read:
        // screens use this to keep the data from a failed run's shadow.
        let last_ok = database
            .last_ok_sync(DEVICE, Area::Activity)
            .expect("last ok")
            .expect("the first run");
        assert_eq!(last_ok.id, first);
        assert_eq!(last_ok.outcome, SyncOutcome::Ok);
        assert_eq!(last_ok.record_count, Some(4));
        assert!(
            database
                .last_ok_sync(DEVICE, Area::Sleep)
                .expect("other area")
                .is_none()
        );
        assert!(
            database
                .last_sync(DEVICE, Area::Sleep)
                .expect("other area")
                .is_none()
        );

        let pending = database
            .start_sync(OTHER_DEVICE, Area::Sleep, 1_700_002_000)
            .expect("pending");
        assert!(
            database
                .last_sync(OTHER_DEVICE, Area::Sleep)
                .expect("pending not finished")
                .is_none()
        );
        assert!(matches!(
            database.finish_sync(pending + 100, SyncOutcome::Ok, None, None, 1),
            Err(RecordError::NotFound(_))
        ));
    }

    #[test]
    fn raw_files_are_content_addressed_and_referenced_by_hash() {
        let (directory, database) = database();
        let first = database
            .store_raw_file(
                DEVICE,
                Area::Files,
                "sequence_data.bin",
                b"raw sleep",
                1_700_000_000,
            )
            .expect("store raw");
        assert_eq!(first.sha256.len(), 64);
        assert_eq!(first.byte_length, 9);
        assert_eq!(
            first.path,
            database.raw_dir().join(format!("{}.bin", first.sha256))
        );
        assert!(first.path.exists());
        assert_eq!(fs::read(&first.path).expect("read raw"), b"raw sleep");
        assert_eq!(
            database
                .raw_file(DEVICE, Area::Files, "sequence_data.bin")
                .expect("lookup")
                .expect("reference"),
            first
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::metadata(&first.path)
                    .expect("metadata")
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }

        // A second fetch of the same bytes (another device or name) shares the file.
        let second = database
            .store_raw_file(
                OTHER_DEVICE,
                Area::Files,
                "42_gps.bin",
                b"raw sleep",
                1_700_000_100,
            )
            .expect("store raw again");
        assert_eq!(second.sha256, first.sha256);
        assert_eq!(second.path, first.path);
        let files: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM raw_files", [], |row| row.get(0))
            .expect("count");
        assert_eq!(files, 2);
        assert!(
            database
                .raw_file(DEVICE, Area::Files, "missing.bin")
                .expect("missing raw file")
                .is_none()
        );
        assert!(directory.path().join("raw").exists());
    }

    #[test]
    fn p2p_records_and_snapshots_round_trip() {
        let (_directory, database) = database();
        let record = RecordOutput {
            start: 1_700_000_000_000,
            start_iso: "2023-11-14T22:13:20Z".to_owned(),
            end: Some(1_700_000_060_000),
            end_iso: Some("2023-11-14T22:14:20Z".to_owned()),
            modify: Some(1_700_000_030_000),
            values: vec![ValueOutput {
                id: 400_012_430,
                name: "temperatureCelsius".to_owned(),
                value: Some(33.7),
                string: None,
            }],
        };
        assert_eq!(
            database
                .upsert_p2p_records(DEVICE, "skinTemperature", std::slice::from_ref(&record))
                .expect("p2p"),
            1
        );
        assert_eq!(
            database
                .upsert_p2p_records(DEVICE, "skinTemperature", std::slice::from_ref(&record))
                .expect("p2p again"),
            1
        );
        let rows = database
            .p2p_records(DEVICE, Some("skinTemperature"))
            .expect("rows");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].class, "skinTemperature");
        assert_eq!(rows[0].start, record.start);
        assert_eq!(rows[0].start_iso, record.start_iso);
        assert_eq!(rows[0].end, record.end);
        assert_eq!(rows[0].modify, record.modify);
        assert_eq!(rows[0].values[0].name, "temperatureCelsius");
        assert_eq!(rows[0].values[0].value, Some(33.7));
        assert!(
            database
                .p2p_records(DEVICE, Some("hrv"))
                .expect("other class")
                .is_empty()
        );
        assert_eq!(
            database
                .p2p_records(DEVICE, None)
                .expect("all classes")
                .len(),
            1
        );

        let payload = serde_json::json!({
            "parameters": {"width": 480, "height": 480},
            "faces": [{"fileName": "watchface_1", "version": "1.0"}],
            "names": {"watchface_1": "Synthetic"}
        });
        database
            .upsert_snapshot(DEVICE, SnapshotKind::Watchfaces, 1_700_000_000, &payload)
            .expect("snapshot");
        let snapshot = database
            .snapshot(DEVICE, SnapshotKind::Watchfaces)
            .expect("read snapshot")
            .expect("snapshot");
        assert_eq!(snapshot.kind, SnapshotKind::Watchfaces);
        assert_eq!(snapshot.captured_at, 1_700_000_000);
        assert_eq!(snapshot.payload, payload);

        let updated = serde_json::json!({"faces": []});
        database
            .upsert_snapshot(DEVICE, SnapshotKind::Watchfaces, 1_700_000_100, &updated)
            .expect("replace snapshot");
        let snapshot = database
            .snapshot(DEVICE, SnapshotKind::Watchfaces)
            .expect("read snapshot")
            .expect("snapshot");
        assert_eq!(snapshot.captured_at, 1_700_000_100);
        assert_eq!(snapshot.payload, updated);

        assert!(
            database
                .snapshot(DEVICE, SnapshotKind::Apps)
                .expect("missing snapshot")
                .is_none()
        );
    }

    #[test]
    fn workout_extras_round_trip_and_partial_reads_keep_older_detail() {
        let (_directory, database) = database();
        let summary = workout_summary();
        let samples = vec![WorkoutSample {
            t: summary.start.expect("start"),
            heart_rate: Some(120),
            ..WorkoutSample::default()
        }];
        let pace = vec![PaceBlock {
            distance: Some(1_000),
            unit: Some("km".to_owned()),
            pace_seconds: Some(300),
            point_index: Some(0),
            correction: Some(1),
        }];
        let spo2 = vec![Spo2Block {
            interval: Some(60),
            value: Some(97),
        }];
        let sections = vec![Section {
            number: Some(1),
            time: Some(300),
            distance: Some(1_000),
            heart_rate: Some(140),
            ..Section::default()
        }];
        let detail = DurableWorkoutDetail {
            workout_number: 7,
            summary: Some(summary.clone()),
            samples: samples.clone(),
            pace: pace.clone(),
            spo2: spo2.clone(),
            sections: sections.clone(),
            has_trajectory_file: Some(true),
        };
        let batch = DurableBatch {
            workouts: vec![detail.clone()],
            ..DurableBatch::default()
        };
        let first = database
            .import_durable_batch(DEVICE, &batch, 100, None)
            .expect("first import");
        assert_eq!(
            first.workout_rows, 6,
            "summary, sample, flag, pace, spo2, section"
        );

        let stored = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(stored.summary, summary);
        assert_eq!(stored.samples, samples);
        assert_eq!(stored.pace, pace);
        assert_eq!(stored.spo2, spo2);
        assert_eq!(stored.sections, sections);
        assert_eq!(stored.has_trajectory_file, Some(true));

        // A later read that carried no extras must not erase them.
        let without_extras = DurableWorkoutDetail {
            workout_number: 7,
            summary: Some(summary.clone()),
            samples: Vec::new(),
            pace: Vec::new(),
            spo2: Vec::new(),
            sections: Vec::new(),
            has_trajectory_file: None,
        };
        database
            .import_durable_batch(
                DEVICE,
                &DurableBatch {
                    workouts: vec![without_extras],
                    ..DurableBatch::default()
                },
                200,
                None,
            )
            .expect("partial import");
        let stored = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(stored.pace, pace);
        assert_eq!(stored.sections, sections);

        // A revised, newer section list replaces the old one.
        let revised = vec![Section {
            number: Some(2),
            time: Some(120),
            ..Section::default()
        }];
        let revised_batch = DurableBatch {
            workouts: vec![DurableWorkoutDetail {
                workout_number: 7,
                summary: Some(summary.clone()),
                samples: Vec::new(),
                pace: Vec::new(),
                spo2: Vec::new(),
                sections: revised.clone(),
                has_trajectory_file: Some(true),
            }],
            ..DurableBatch::default()
        };
        database
            .import_durable_batch(DEVICE, &revised_batch, 300, None)
            .expect("revised import");
        let stored = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(stored.sections, revised);

        // An older cache document cannot replace the newer rows.
        let older = vec![Section {
            number: Some(9),
            ..Section::default()
        }];
        database
            .import_durable_batch(
                DEVICE,
                &DurableBatch {
                    workouts: vec![DurableWorkoutDetail {
                        workout_number: 7,
                        summary: Some(summary),
                        samples: Vec::new(),
                        pace: Vec::new(),
                        spo2: Vec::new(),
                        sections: older,
                        has_trajectory_file: Some(false),
                    }],
                    ..DurableBatch::default()
                },
                50,
                None,
            )
            .expect("older import");
        let stored = database
            .workout_detail(DEVICE, 7)
            .expect("detail")
            .expect("workout");
        assert_eq!(stored.sections, revised);
        assert_eq!(stored.has_trajectory_file, Some(true));
    }

    #[test]
    fn truesleep_and_stress_imports_are_idempotent_per_watch_and_keep_detail() {
        let (_directory, database) = database();
        let night = TruSleepNight {
            start: 1_700_000_000,
            end: 1_700_025_200,
            summary: serde_json::json!({
                "sleepScore": 80,
                "sleepEfficiency": 90,
                "deepPart": 90,
                "lightPart": 240,
            }),
            stages: vec![
                TruSleepStage {
                    start: 1_700_000_000,
                    minutes: 120,
                    status: 1,
                },
                TruSleepStage {
                    start: 1_700_007_200,
                    minutes: 60,
                    status: 3,
                },
            ],
        };
        let stress = StressInterval {
            start: 1_700_000_000,
            end: 1_700_000_600,
            score: 42,
            level: Some(2),
            algorithm: Some(1),
            type_code: Some(3),
            payload: Some(serde_json::json!({"start": 1_700_000_000})),
        };
        let batch = DurableBatch {
            truesleep: vec![night.clone()],
            stress: vec![stress.clone()],
            ..DurableBatch::default()
        };
        let first = database
            .import_durable_batch(
                DEVICE,
                &batch,
                100,
                Some(&DurableImportMarker {
                    source: "legacy-cache",
                    fingerprint: "abc",
                    imported_at: 100,
                }),
            )
            .expect("first import");
        assert_eq!(first.truesleep_nights, 1);
        assert_eq!(first.stress_intervals, 1);
        assert_eq!(
            database
                .durable_import_fingerprint(DEVICE, "legacy-cache")
                .expect("fingerprint"),
            Some("abc".to_owned())
        );

        // Repeating the same batch is idempotent.
        database
            .import_durable_batch(DEVICE, &batch, 100, None)
            .expect("duplicate import");
        let nights = database.truesleep_nights(DEVICE).expect("nights");
        assert_eq!(nights.len(), 1);
        assert_eq!(nights[0], night);
        let intervals = database
            .stress_intervals(DEVICE, 1_699_999_000, 1_700_001_000)
            .expect("stress");
        assert_eq!(intervals.len(), 1);
        assert_eq!(intervals[0].score, 42);

        // A later night with an empty summary and no stages keeps both.
        database
            .import_durable_batch(
                DEVICE,
                &DurableBatch {
                    truesleep: vec![TruSleepNight {
                        start: night.start,
                        end: night.end,
                        summary: serde_json::json!({}),
                        stages: Vec::new(),
                    }],
                    ..DurableBatch::default()
                },
                200,
                None,
            )
            .expect("empty summary");
        let nights = database.truesleep_nights(DEVICE).expect("nights");
        assert_eq!(nights[0].summary, night.summary);
        assert_eq!(nights[0].stages, night.stages);

        // A partial revision keeps the keys it did not carry.
        database
            .import_durable_batch(
                DEVICE,
                &DurableBatch {
                    truesleep: vec![TruSleepNight {
                        start: night.start,
                        end: night.end,
                        summary: serde_json::json!({ "sleepScore": 81 }),
                        stages: Vec::new(),
                    }],
                    ..DurableBatch::default()
                },
                300,
                None,
            )
            .expect("partial summary");
        let nights = database.truesleep_nights(DEVICE).expect("nights");
        assert_eq!(nights[0].summary["sleepScore"], 81);
        assert_eq!(nights[0].summary["sleepEfficiency"], 90);
        assert_eq!(nights[0].summary["deepPart"], 90);

        // Another watch never sees these rows.
        assert!(
            database
                .truesleep_nights(OTHER_DEVICE)
                .expect("other")
                .is_empty()
        );
        assert!(
            database
                .stress_intervals(OTHER_DEVICE, 0, i64::MAX)
                .expect("other")
                .is_empty()
        );
        assert!(
            database
                .stress_intervals(DEVICE, 1_700_000_600, i64::MAX)
                .expect("after the interval")
                .is_empty()
        );
    }

    #[test]
    fn invalid_days_and_inputs_are_rejected() {
        let (_directory, database) = database();
        assert!(matches!(
            database.day_summary(DEVICE, "2026-13-01"),
            Err(RecordError::InvalidInput(_))
        ));
        assert!(matches!(
            database.upsert_daily_totals(
                DEVICE,
                "not-a-day",
                &DailyTotals {
                    steps: 0,
                    calories: 0,
                    distance_meters: 0
                }
            ),
            Err(RecordError::InvalidInput(_))
        ));
        assert!(matches!(
            database.sleep_nights(DEVICE, "2026-11-21", "nope"),
            Err(RecordError::InvalidInput(_))
        ));
        assert!(matches!(
            database.workout_list(DEVICE, 10, -1),
            Err(RecordError::InvalidInput(_))
        ));
        assert!(matches!(
            database.upsert_workout(DEVICE, &WorkoutSummary::default()),
            Err(RecordError::InvalidInput(_))
        ));
    }
}
