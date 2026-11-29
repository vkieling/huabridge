//! Turns the session's `fetch` report into store rows and one raw area document per area.
//!
//! `huabridge_session::fetch` serialises each area with the CLI's camelCase keys, so this module
//! reads those documents back into the few shapes `huabridge-store` upserts:
//!
//! - activity: daily totals and per-minute samples (`activity_minutes`);
//! - sleep: `07/0D` records and periods (`sleep_periods`);
//! - workouts: summaries and sample pages (`workouts`, `workout_samples`);
//! - files: GPS/PDR tracks (`track_points`) and the verbatim raw files (`raw_files`);
//! - p2p: dictionary records (`p2p_records`);
//! - device: the watch row (`devices`).
//!
//! Every successful area document is also written to the [`AreaCache`], because several view-model
//! fields (capabilities, alarms, contacts, watchfaces, apps and music) still have no store table.
//! Per-workout pace/SpO₂/sections, TruSleep nights and stress intervals are recovered from the
//! `workouts` and `files` documents into the typed tables below, so a later snapshot cannot erase
//! them. A failed or skipped area leaves the previous rows alone.

use serde::Deserialize;
use serde_json::Value;

use huabridge_proto::codec::activity::{DailyTotals, Kcal, StepRecord, StepSample};
use huabridge_proto::codec::p2p::{RecordOutput, ValueOutput};
use huabridge_proto::codec::sleep::{SleepPeriod, SleepRecord};
use huabridge_proto::codec::workout::{
    PaceBlock, SamplePage, Section, Spo2Block, WorkoutSample, WorkoutSummary,
};
use huabridge_proto::parsers::gps::GpsTrack;
use huabridge_proto::parsers::pdr::PdrTrack;
use huabridge_proto::policy::Area;
use huabridge_session::fetch::{AreaOutcome, FetchReport};
use huabridge_store::records::{
    DeviceRecord, DurableBatch, DurableImportMarker, DurableImportSummary, DurableWorkoutDetail,
    StressInterval, SyncOutcome, TruSleepNight, TruSleepStage,
};
use huabridge_store::schema::Database;

use crate::cache::AreaCache;
use crate::error::{CommandError, CommandResult};

/* ---------------------------------------------------------------- documents */

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivityDoc {
    totals: Option<TotalsDoc>,
    records: Vec<ActivityRecordDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct TotalsDoc {
    steps: i64,
    calories: i64,
    distance_meters: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivityRecordDoc {
    index: i64,
    base_timestamp: i64,
    samples: Vec<ActivitySampleDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActivitySampleDoc {
    t: i64,
    steps: Option<u16>,
    kcal: Option<f64>,
    kcal_raw: Option<u16>,
    #[serde(rename = "m")]
    metres: Option<u16>,
    hr: Option<u8>,
    spo2: Option<u8>,
    rhr: Option<u8>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SleepDoc {
    records: Vec<SleepRecordDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SleepRecordDoc {
    index: i64,
    periods: Vec<SleepPeriodDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SleepPeriodDoc {
    #[serde(rename = "type")]
    type_name: String,
    type_code: i64,
    start: i64,
    #[serde(rename = "startISO")]
    start_iso: String,
    minutes: u16,
    end: i64,
    #[serde(rename = "endISO")]
    end_iso: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkoutsDoc {
    workouts: Vec<WorkoutDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkoutDoc {
    number: i64,
    summary: Option<WorkoutSummary>,
    #[serde(default)]
    summary_error: Option<String>,
    #[serde(default)]
    detail_complete: Option<bool>,
    #[serde(default)]
    has_trajectory_file: Option<bool>,
    #[serde(default)]
    data: Option<Vec<SamplePage>>,
    #[serde(default)]
    pace: Option<Vec<PaceBlock>>,
    #[serde(default)]
    #[serde(rename = "spo2")]
    spo2: Option<Vec<Spo2Block>>,
    #[serde(default)]
    sections: Option<Vec<Section>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct FilesDoc {
    workout_files: Option<SubRead<Vec<WorkoutFileDoc>>>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
#[expect(
    dead_code,
    reason = "the variants exist so serde can accept either shape"
)]
enum SubRead<T> {
    Parsed(T),
    Failure { error: String },
    Skipped { skipped: String },
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkoutFileDoc {
    workout_number: i64,
    gps: Option<GpsTrack>,
    pdr: Option<PdrTrack>,
    #[serde(default)]
    pdr_error: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeviceDoc {
    product_information: Option<ProductInfoDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductInfoDoc {
    hardware_version: Option<String>,
    software_version: Option<String>,
    serial_number: Option<String>,
    product_model: Option<String>,
    device_name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct P2pDoc {
    classes: Option<std::collections::BTreeMap<String, P2pClassDoc>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct P2pClassDoc {
    #[serde(default)]
    values: Vec<P2pRecordDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct P2pRecordDoc {
    start: i64,
    #[serde(rename = "startISO")]
    start_iso: String,
    end: Option<i64>,
    #[serde(rename = "endISO")]
    end_iso: Option<String>,
    modify: Option<i64>,
    #[serde(default)]
    values: Vec<P2pValueDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct P2pValueDoc {
    id: u32,
    name: String,
    value: Option<f64>,
    string: Option<String>,
}

/* ------------------------------------------------------------------ results */

/// What one fetch report added to the store.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Persisted {
    /// Rows written across every area.
    pub records: i64,
    /// How many area documents were cached.
    pub areas: u32,
}

/// Persists every successful area of `report`.
///
/// # Errors
///
/// [`CommandError::Store`] for a typed upsert, or [`CommandError::Cache`] when an area document
/// cannot be written.
pub fn persist_report(
    database: &Database,
    cache: &AreaCache,
    device_address: &str,
    captured_at: i64,
    report: &FetchReport,
) -> CommandResult<Persisted> {
    persist_report_skipping(
        database,
        cache,
        device_address,
        captured_at,
        report,
        &[],
        false,
    )
}

/// [`persist_report`] minus the areas a per-area checkpoint already stored.
///
/// The desktop persists each area as soon as it finishes (crash safety), then calls this for the
/// final report. Skipping the checkpointed areas keeps their documents, typed rows and `raw_files`
/// from being written twice; `skip_raw_files` is set when the Files area was checkpointed, because
/// its raw files travelled with it.
///
/// # Errors
///
/// The same errors as [`persist_report`].
pub fn persist_report_skipping(
    database: &Database,
    cache: &AreaCache,
    device_address: &str,
    captured_at: i64,
    report: &FetchReport,
    skip_areas: &[Area],
    skip_raw_files: bool,
) -> CommandResult<Persisted> {
    let mut persisted = Persisted::default();
    // Recover the previous snapshots before any cache write can replace them. A first sync after an
    // upgrade is often narrow, and the pre-upgrade workouts/files documents are the only copy of
    // older sections, TruSleep nights and stress intervals. A database failure here aborts the
    // persist with the cache untouched, so the same documents can be retried.
    let legacy = import_legacy_documents(database, cache, device_address)?;
    persisted.records += i64::try_from(legacy.total()).unwrap_or(i64::MAX);
    // Files run last in the orchestrator, so the workouts area is already stored when the tracks
    // arrive; the loop order is the report's BTreeMap order but the two do not depend on each
    // other for the track upsert.
    for (area_name, outcome) in &report.results {
        let Some(area) = Area::from_name(area_name) else {
            continue;
        };
        if skip_areas.contains(&area) {
            continue;
        }
        let area_persisted = persist_area(
            database,
            cache,
            device_address,
            captured_at,
            area,
            outcome,
            &[],
        )?;
        persisted.records += area_persisted.records;
        persisted.areas += area_persisted.areas;
    }
    if !skip_raw_files {
        for file in &report.raw_files {
            store_raw_file(database, device_address, file, captured_at)?;
            persisted.records += 1;
        }
    }
    Ok(persisted)
}

/// Persists one finished area: its cache document, its typed rows and its raw files.
///
/// This is the per-area checkpoint path: the desktop calls it from the fetch loop as soon as an
/// area completes, so a later failure or cancel cannot lose the areas before it. It is also what
/// [`persist_report_skipping`] calls per area. Calling it twice for the same document is
/// idempotent for every table the store writes (the cache write replaces the document, the typed
/// upserts are keyed by time/number and `store_raw_file` is keyed by name).
///
/// # Errors
///
/// [`CommandError::Store`] for a typed upsert, or [`CommandError::Cache`] when the area document
/// cannot be written.
pub fn persist_area(
    database: &Database,
    cache: &AreaCache,
    device_address: &str,
    captured_at: i64,
    area: Area,
    outcome: &AreaOutcome<Value>,
    raw_files: &[huabridge_session::areas::files::RawFile],
) -> CommandResult<Persisted> {
    let mut persisted = Persisted::default();
    if let AreaOutcome::Ok(value) = outcome {
        cache
            .write(area.name(), value)
            .map_err(|error| CommandError::Cache {
                area: area.name().to_owned(),
                detail: error.detail(),
            })?;
        persisted.areas += 1;
        let mut complete_workouts = Vec::new();
        let records = match area {
            Area::Activity => persist_activity(database, device_address, value, captured_at)?,
            Area::Sleep => persist_sleep(database, device_address, value)?,
            Area::Workouts => {
                let (records, complete) = persist_workouts(database, device_address, value)?;
                complete_workouts = complete;
                records
            }
            Area::Files => persist_files(database, device_address, value, captured_at)?,
            Area::P2p => persist_p2p(database, device_address, value)?,
            Area::Device => persist_device(database, device_address, value, captured_at)?,
            Area::Capabilities
            | Area::Alarms
            | Area::Watchfaces
            | Area::Apps
            | Area::Music
            | Area::Contacts => 0,
        };
        persisted.records += records;
        // Only this report's successful document is imported as current. Untouched documents keep
        // the capture time of their own write, so an unrelated sync cannot re-date stale data.
        if matches!(area, Area::Workouts | Area::Files) {
            persisted.records += i64::try_from(import_current_document(
                database,
                cache,
                device_address,
                area,
                value,
                captured_at,
            )?)
            .unwrap_or(i64::MAX);
        }
        // The completeness marker is the last write: the summary, samples and durable extras
        // (pace/SpO₂/sections) must all be in the store before a later sync may skip this workout.
        for number in complete_workouts {
            database.set_workout_detail_complete(device_address, number)?;
        }
    }
    for file in raw_files {
        store_raw_file(database, device_address, file, captured_at)?;
        persisted.records += 1;
    }
    Ok(persisted)
}

/// Stores one raw file for the Files area.
fn store_raw_file(
    database: &Database,
    device_address: &str,
    file: &huabridge_session::areas::files::RawFile,
    captured_at: i64,
) -> CommandResult<()> {
    database.store_raw_file(
        device_address,
        Area::Files,
        &file.name,
        &file.data,
        captured_at,
    )?;
    Ok(())
}

/// Writes one area's `sync_runs` row and returns its id.
///
/// # Errors
///
/// [`CommandError::Store`].
pub fn record_area(
    database: &Database,
    device_address: &str,
    area: Area,
    times: (i64, i64),
    outcome: SyncOutcome,
    records: i64,
    message: Option<&str>,
) -> CommandResult<()> {
    let (started_at, finished_at) = times;
    let run = database.start_sync(device_address, area, started_at)?;
    database.finish_sync(run, outcome, Some(records), message, finished_at)?;
    Ok(())
}

/* ------------------------------------------------------- durable imports */

/// Per-document marker sources. Each document is ordered by its own write time; a stale files
/// document therefore cannot borrow the moment another area was written.
const DURABLE_SOURCE_WORKOUTS: &str = "legacy-cache:workouts";
const DURABLE_SOURCE_FILES: &str = "legacy-cache:files";

/// The two cache documents that carry durable detail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DurableDocument {
    Workouts,
    Files,
}

impl DurableDocument {
    const ALL: [DurableDocument; 2] = [Self::Workouts, Self::Files];

    fn area(self) -> Area {
        match self {
            Self::Workouts => Area::Workouts,
            Self::Files => Area::Files,
        }
    }

    fn source(self) -> &'static str {
        match self {
            Self::Workouts => DURABLE_SOURCE_WORKOUTS,
            Self::Files => DURABLE_SOURCE_FILES,
        }
    }
}

/// What one cache document offered the importer.
enum DocumentRead {
    /// No document exists.
    Absent,
    /// The document exists but cannot be parsed. It is left in place and its marker is not written,
    /// so a later read can recover it if the problem was transient.
    Malformed,
    /// A parsed batch; it may be empty.
    Parsed(DurableBatch),
}

/// Imports both legacy documents once per document revision.
///
/// The query path calls this before reading the durable views, so a database upgraded by a new
/// build shows the last cache snapshot without waiting for another sync. It records each document's
/// own modification time as the capture time, so stale data cannot displace a newer typed row.
///
/// # Errors
///
/// [`CommandError::Store`] when a transaction fails. A malformed document is skipped and left in
/// place; the other document is still imported.
pub fn ensure_durable_documents(
    database: &Database,
    cache: &AreaCache,
    device_address: &str,
) -> CommandResult<()> {
    let _ = import_legacy_documents(database, cache, device_address)?;
    Ok(())
}

/// Imports the pre-existing cache documents before [`persist_report`] replaces them.
///
/// A database error propagates with the cache untouched, so migration can be retried.
///
/// # Errors
///
/// [`CommandError::Store`] when a transaction fails.
pub fn import_legacy_documents(
    database: &Database,
    cache: &AreaCache,
    device_address: &str,
) -> CommandResult<DurableImportSummary> {
    let mut total = DurableImportSummary::default();
    for document in DurableDocument::ALL {
        let imported = import_legacy_document(database, cache, device_address, document)?;
        total.workout_rows = total.workout_rows.saturating_add(imported.workout_rows);
        total.truesleep_nights = total
            .truesleep_nights
            .saturating_add(imported.truesleep_nights);
        total.stress_intervals = total
            .stress_intervals
            .saturating_add(imported.stress_intervals);
    }
    Ok(total)
}

/// Imports one legacy document when its own fingerprint changed.
fn import_legacy_document(
    database: &Database,
    cache: &AreaCache,
    device_address: &str,
    document: DurableDocument,
) -> CommandResult<DurableImportSummary> {
    let area = document.area();
    let source = document.source();
    let fingerprint = cache.fingerprint(area.name());
    if database
        .durable_import_fingerprint(device_address, source)?
        .as_deref()
        == Some(fingerprint.as_str())
    {
        return Ok(DurableImportSummary::default());
    }
    let batch = match read_document(cache, document) {
        DocumentRead::Absent => DurableBatch::default(),
        DocumentRead::Malformed => return Ok(DurableImportSummary::default()),
        DocumentRead::Parsed(batch) => batch,
    };
    let captured_at = cache
        .modified(area.name())
        .map_or(0, |milliseconds| milliseconds.div_euclid(1_000));
    let marker = DurableImportMarker {
        source,
        fingerprint: &fingerprint,
        imported_at: captured_at,
    };
    Ok(database.import_durable_batch(device_address, &batch, captured_at, Some(&marker))?)
}

/// Imports the document belonging to the report that just finished.
///
/// The capture time is the run's finish time, because this document is current data. Untouched
/// documents are not re-read here; their own write times stay authoritative.
fn import_current_document(
    database: &Database,
    cache: &AreaCache,
    device_address: &str,
    area: Area,
    value: &Value,
    captured_at: i64,
) -> CommandResult<usize> {
    let batch = match area {
        Area::Workouts => {
            let doc: WorkoutsDoc =
                serde_json::from_value(value.clone()).map_err(|error| CommandError::Cache {
                    area: area.name().to_owned(),
                    detail: error.to_string(),
                })?;
            workouts_batch(&doc)
        }
        Area::Files => files_batch(value),
        _ => return Ok(0),
    };
    let fingerprint = cache.fingerprint(area.name());
    let marker = DurableImportMarker {
        source: match area {
            Area::Workouts => DURABLE_SOURCE_WORKOUTS,
            Area::Files => DURABLE_SOURCE_FILES,
            _ => return Ok(0),
        },
        fingerprint: &fingerprint,
        imported_at: captured_at,
    };
    let imported =
        database.import_durable_batch(device_address, &batch, captured_at, Some(&marker))?;
    Ok(imported.total())
}

/// Reads one cache document without letting a parse error abort the other document.
fn read_document(cache: &AreaCache, document: DurableDocument) -> DocumentRead {
    let value = match cache.read(document.area().name()) {
        Ok(Some(value)) => value,
        Ok(None) => return DocumentRead::Absent,
        Err(_) => return DocumentRead::Malformed,
    };
    match document {
        DurableDocument::Workouts => match serde_json::from_value::<WorkoutsDoc>(value) {
            Ok(doc) => DocumentRead::Parsed(workouts_batch(&doc)),
            Err(_) => DocumentRead::Malformed,
        },
        DurableDocument::Files => DocumentRead::Parsed(files_batch(&value)),
    }
}

/// Turns a `workouts` document into its durable batch.
fn workouts_batch(doc: &WorkoutsDoc) -> DurableBatch {
    let mut batch = DurableBatch::default();
    for workout in &doc.workouts {
        let samples = workout
            .data
            .as_ref()
            .map(|pages| {
                pages
                    .iter()
                    .flat_map(|page| page.samples.iter().cloned())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let pace = workout.pace.clone().unwrap_or_default();
        let spo2 = workout.spo2.clone().unwrap_or_default();
        let sections = workout.sections.clone().unwrap_or_default();
        if workout.summary.is_none()
            && samples.is_empty()
            && pace.is_empty()
            && spo2.is_empty()
            && sections.is_empty()
            && workout.has_trajectory_file.is_none()
        {
            continue;
        }
        batch.workouts.push(DurableWorkoutDetail {
            workout_number: workout.number,
            summary: workout.summary.clone(),
            samples,
            pace,
            spo2,
            sections,
            has_trajectory_file: workout.has_trajectory_file,
        });
    }
    batch
}

/// Turns a `files` document into its durable batch.
fn files_batch(value: &Value) -> DurableBatch {
    let mut batch = DurableBatch::default();
    collect_truesleep(value, &mut batch.truesleep);
    collect_stress(value, &mut batch.stress);
    batch
}

/// Reads the dictionary nights out of a `files` document.
fn collect_truesleep(value: &Value, nights: &mut Vec<TruSleepNight>) {
    let Some(sleeps) = value
        .get("sleep")
        .and_then(|sleep| sleep.get("sleeps"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for sleep in sleeps {
        let start = sleep
            .get("start")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        let end = sleep.get("end").and_then(Value::as_i64).unwrap_or_default();
        if start <= 0 || end <= 0 {
            continue;
        }
        let summary = sleep
            .get("summary")
            .cloned()
            .unwrap_or(Value::Object(serde_json::Map::new()));
        let stages = sleep
            .get("stages")
            .and_then(Value::as_array)
            .map(|stages| {
                stages
                    .iter()
                    .filter_map(|stage| {
                        Some(TruSleepStage {
                            start: stage.get("start")?.as_i64()?,
                            minutes: i64::try_from(stage.get("minutes")?.as_u64()?).ok()?,
                            status: stage
                                .get("status")
                                .and_then(Value::as_i64)
                                .unwrap_or_default(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        nights.push(TruSleepNight {
            start,
            end,
            summary,
            stages,
        });
    }
}

/// Reads the stress entries out of a `files` document, keeping the whole entry as payload.
fn collect_stress(value: &Value, entries: &mut Vec<StressInterval>) {
    let Some(items) = value
        .get("stress")
        .and_then(|stress| stress.get("entries"))
        .and_then(Value::as_array)
    else {
        return;
    };
    for entry in items {
        let start = entry
            .get("start")
            .and_then(Value::as_i64)
            .unwrap_or_default();
        let end = entry.get("end").and_then(Value::as_i64).unwrap_or_default();
        if start <= 0 || end <= start {
            continue;
        }
        entries.push(StressInterval {
            start,
            end,
            score: entry
                .get("score")
                .and_then(Value::as_i64)
                .unwrap_or_default(),
            level: entry.get("level").and_then(Value::as_i64),
            algorithm: entry.get("algorithm").and_then(Value::as_i64),
            type_code: entry.get("type").and_then(Value::as_i64),
            payload: Some(entry.clone()),
        });
    }
}

/* --------------------------------------------------------------- area kinds */

fn persist_activity(
    database: &Database,
    device_address: &str,
    value: &Value,
    captured_at: i64,
) -> CommandResult<i64> {
    let doc: ActivityDoc =
        serde_json::from_value(value.clone()).map_err(|error| CommandError::Cache {
            area: "activity".to_owned(),
            detail: error.to_string(),
        })?;
    let mut records = 0;
    if let Some(totals) = doc.totals {
        let day = crate::time::local_date(captured_at);
        database.upsert_daily_totals(
            device_address,
            &day,
            &DailyTotals {
                steps: totals.steps,
                calories: totals.calories,
                distance_meters: totals.distance_meters,
            },
        )?;
    }
    let step_records: Vec<StepRecord> = doc
        .records
        .into_iter()
        .map(|record| StepRecord {
            index: record.index,
            base_timestamp: record.base_timestamp,
            samples: record
                .samples
                .into_iter()
                .map(|sample| StepSample {
                    t: sample.t,
                    steps: sample.steps,
                    kcal: sample.kcal_raw.map(Kcal::from_millicalories).or_else(|| {
                        sample.kcal.map(|value| {
                            #[expect(
                                clippy::cast_possible_truncation,
                                clippy::cast_sign_loss,
                                reason = "the value is clamped to the u16 kilocalorie range first"
                            )]
                            Kcal::from_millicalories(
                                (value * 1000.0).clamp(0.0, f64::from(u16::MAX)) as u16,
                            )
                        })
                    }),
                    kcal_raw: sample.kcal_raw,
                    metres: sample.metres,
                    hr: sample.hr,
                    spo2: sample.spo2,
                    rhr: sample.rhr,
                })
                .collect(),
        })
        .collect();
    records +=
        i64::try_from(database.upsert_activity(device_address, &step_records)?).unwrap_or(i64::MAX);
    Ok(records)
}

fn persist_sleep(database: &Database, device_address: &str, value: &Value) -> CommandResult<i64> {
    let doc: SleepDoc =
        serde_json::from_value(value.clone()).map_err(|error| CommandError::Cache {
            area: "sleep".to_owned(),
            detail: error.to_string(),
        })?;
    let records: Vec<SleepRecord> = doc
        .records
        .into_iter()
        .map(|record| SleepRecord {
            index: record.index,
            periods: record
                .periods
                .into_iter()
                .map(|period| SleepPeriod {
                    type_name: period.type_name,
                    type_code: period.type_code,
                    is_sleep: None,
                    start: period.start,
                    start_iso: period.start_iso,
                    minutes: period.minutes,
                    end: period.end,
                    end_iso: period.end_iso,
                })
                .collect(),
        })
        .collect();
    Ok(i64::try_from(database.upsert_sleep(device_address, &records)?).unwrap_or(i64::MAX))
}

fn persist_workouts(
    database: &Database,
    device_address: &str,
    value: &Value,
) -> CommandResult<(i64, Vec<i64>)> {
    let doc: WorkoutsDoc =
        serde_json::from_value(value.clone()).map_err(|error| CommandError::Cache {
            area: "workouts".to_owned(),
            detail: error.to_string(),
        })?;
    let mut records = 0;
    let mut complete = Vec::new();
    for workout in doc.workouts {
        let Some(summary) = workout.summary else {
            continue;
        };
        let number = database.upsert_workout(device_address, &summary)?;
        records += 1;
        if let Some(pages) = workout.data {
            let samples: Vec<WorkoutSample> =
                pages.into_iter().flat_map(|page| page.samples).collect();
            records += i64::try_from(database.upsert_workout_samples(
                device_address,
                workout.number,
                &samples,
            )?)
            .unwrap_or(i64::MAX);
        }
        // The reader's desktop-only proof that every summary/series/sample page parsed. A missing
        // field (the CLI shape, an old cache document) or `false` means "not proven" and the
        // workout is read again; `persist_area` sets the marker only after the durable extras land.
        if workout.detail_complete == Some(true) && workout.summary_error.is_none() {
            complete.push(workout.number);
        }
        let _ = number;
    }
    Ok((records, complete))
}

fn persist_files(
    database: &Database,
    device_address: &str,
    value: &Value,
    captured_at: i64,
) -> CommandResult<i64> {
    let doc: FilesDoc =
        serde_json::from_value(value.clone()).map_err(|error| CommandError::Cache {
            area: "files".to_owned(),
            detail: error.to_string(),
        })?;
    let mut records = 0;
    if let Some(SubRead::Parsed(files)) = doc.workout_files {
        for file in files {
            let gps_complete = file.gps.is_some();
            if let Some(track) = file.gps
                && let Some(points) = track.points
            {
                records += i64::try_from(database.upsert_gps_points(
                    device_address,
                    file.workout_number,
                    &points,
                )?)
                .unwrap_or(i64::MAX);
            }
            if let Some(track) = file.pdr
                && let Some(points) = track.points
            {
                records += i64::try_from(database.upsert_pdr_points(
                    device_address,
                    file.workout_number,
                    &points,
                )?)
                .unwrap_or(i64::MAX);
            }
            // The desktop fetches only the trajectories not marked here, so the marker means the
            // whole trajectory read finished: GPS parsed and no PDR error. With PDR off (the
            // desktop default) `pdrError` is absent and a parsed GPS is enough.
            if gps_complete && file.pdr_error.is_none() {
                database.set_workout_trajectory_complete(device_address, file.workout_number)?;
            }
        }
    }
    // The files area's own raw files travel separately in `FetchReport::raw_files`; this count
    // only covers parsed tracks.
    let _ = captured_at;
    Ok(records)
}

fn persist_p2p(database: &Database, device_address: &str, value: &Value) -> CommandResult<i64> {
    let doc: P2pDoc =
        serde_json::from_value(value.clone()).map_err(|error| CommandError::Cache {
            area: "p2p".to_owned(),
            detail: error.to_string(),
        })?;
    let mut records = 0;
    if let Some(classes) = doc.classes {
        for (class, output) in classes {
            if output.values.is_empty() {
                continue;
            }
            let rows: Vec<RecordOutput> = output
                .values
                .into_iter()
                .map(|record| RecordOutput {
                    start: record.start,
                    start_iso: record.start_iso,
                    end: record.end,
                    end_iso: record.end_iso,
                    modify: record.modify,
                    values: record
                        .values
                        .into_iter()
                        .map(|value| ValueOutput {
                            id: value.id,
                            name: value.name,
                            value: value.value,
                            string: value.string,
                        })
                        .collect(),
                })
                .collect();
            records += i64::try_from(database.upsert_p2p_records(device_address, &class, &rows)?)
                .unwrap_or(i64::MAX);
        }
    }
    Ok(records)
}

fn persist_device(
    database: &Database,
    device_address: &str,
    value: &Value,
    captured_at: i64,
) -> CommandResult<i64> {
    let doc: DeviceDoc =
        serde_json::from_value(value.clone()).map_err(|error| CommandError::Cache {
            area: "device".to_owned(),
            detail: error.to_string(),
        })?;
    let mut record = DeviceRecord::new(device_address);
    record.last_seen = Some(captured_at);
    if let Some(product) = doc.product_information {
        // `deviceName` in the device document is the product model on the Fit 4 (`SYA-B19`), not
        // the Bluetooth name the user sees. Keep the model in `model` and leave `name` for the
        // name the helper's paired-device list returns; only a value that is not the model and is
        // a real name can be stored. An address-like legacy value must not overwrite a known name
        // (`upsert_device` keeps the old column when the new value is `None`).
        let model = product.product_model;
        record.name = product.device_name.filter(|name| {
            !name.is_empty()
                && model.as_deref() != Some(name.as_str())
                && crate::queries::is_usable_device_name(name)
        });
        record.model = model;
        record.serial = product.serial_number;
        record.firmware = product.software_version.or(product.hardware_version);
    }
    database.upsert_device(&record)?;
    Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEVICE: &str = "AA:BB:CC:DD:EE:FF";

    fn device_document(device_name: &str, product_model: &str) -> Value {
        serde_json::json!({
            "productInformation": {
                "deviceName": device_name,
                "productModel": product_model,
                "serialNumber": "EXAMPLE00000001",
                "softwareVersion": "1.0.0"
            }
        })
    }

    #[test]
    fn the_device_documents_product_model_never_becomes_the_stored_name() {
        let database = Database::open_in_memory().expect("database");
        persist_device(
            &database,
            DEVICE,
            &device_document("SYA-B19", "SYA-B19"),
            1_700_000_000,
        )
        .expect("persist");

        let record = database.device(DEVICE).expect("read").expect("device");
        assert_eq!(record.model.as_deref(), Some("SYA-B19"));
        assert_eq!(record.name, None, "the product model is not a name");

        // A name resolved from the helper's paired-device list survives the next device sync.
        let mut named = DeviceRecord::new(DEVICE);
        named.name = Some("HUAWEI WATCH FIT 4-EXAMPLE".to_owned());
        database.upsert_device(&named).expect("name");
        persist_device(
            &database,
            DEVICE,
            &device_document("SYA-B19", "SYA-B19"),
            1_700_000_100,
        )
        .expect("persist again");
        let record = database.device(DEVICE).expect("read").expect("device");
        assert_eq!(record.name.as_deref(), Some("HUAWEI WATCH FIT 4-EXAMPLE"));
        assert_eq!(record.last_seen, Some(1_700_000_100));
    }

    #[test]
    fn a_device_name_that_differs_from_the_model_is_kept() {
        let database = Database::open_in_memory().expect("database");
        persist_device(
            &database,
            DEVICE,
            &device_document("HUAWEI WATCH FIT 4-EXAMPLE", "SYA-B19"),
            1_700_000_000,
        )
        .expect("persist");
        let record = database.device(DEVICE).expect("read").expect("device");
        assert_eq!(record.name.as_deref(), Some("HUAWEI WATCH FIT 4-EXAMPLE"));
        assert_eq!(record.model.as_deref(), Some("SYA-B19"));
    }

    #[test]
    fn an_address_like_document_name_never_overwrites_a_known_name() {
        let database = Database::open_in_memory().expect("database");
        let mut named = DeviceRecord::new(DEVICE);
        named.name = Some("HUAWEI WATCH FIT 4-EXAMPLE".to_owned());
        database.upsert_device(&named).expect("name");

        for legacy in ["AA:BB:CC:DD:EE:FF", "AA:BB:CC:xx:xx:xx", "Huawei watch", ""] {
            persist_device(
                &database,
                DEVICE,
                &device_document(legacy, "SYA-B19"),
                1_700_000_100,
            )
            .expect("persist");
            let record = database.device(DEVICE).expect("read").expect("device");
            assert_eq!(
                record.name.as_deref(),
                Some("HUAWEI WATCH FIT 4-EXAMPLE"),
                "{legacy:?} is not a name"
            );
        }
    }

    #[test]
    fn persisting_one_area_twice_updates_instead_of_duplicating() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open_in_memory().expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let activity = serde_json::json!({
            "records": [{
                "index": 0,
                "baseTimestamp": 1_700_000_000,
                "samples": [{ "t": 1_700_000_000, "steps": 10 }]
            }]
        });
        let outcome = AreaOutcome::Ok(activity);
        let raw = huabridge_session::areas::files::RawFile {
            name: "1_gps.bin".to_owned(),
            data: vec![1, 2, 3],
        };
        persist_area(
            &database,
            &cache,
            DEVICE,
            1_700_000_100,
            Area::Activity,
            &outcome,
            &[],
        )
        .expect("first checkpoint");
        persist_area(
            &database,
            &cache,
            DEVICE,
            1_700_000_200,
            Area::Activity,
            &outcome,
            std::slice::from_ref(&raw),
        )
        .expect("repeated checkpoint");
        let minutes: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM activity_minutes", [], |row| {
                row.get(0)
            })
            .expect("minutes");
        assert_eq!(minutes, 1, "the repeated area updated one minute");
        let stored: i64 = database
            .connection()
            .query_row("SELECT COUNT(*) FROM raw_files", [], |row| row.get(0))
            .expect("raw files");
        assert_eq!(stored, 1, "the repeated file is one raw row");

        // The final bulk write skips the checkpointed area and its raw file.
        let window = huabridge_session::fetch::FetchWindow::new(
            chrono::Utc::now() - chrono::Duration::days(7),
            chrono::Utc::now(),
            2_000,
        )
        .expect("window");
        let mut report = FetchReport::new(&window);
        report.results.insert(
            Area::Activity.name().to_owned(),
            AreaOutcome::Ok(serde_json::json!({ "records": [] })),
        );
        let persisted = persist_report_skipping(
            &database,
            &cache,
            DEVICE,
            1_700_000_300,
            &report,
            &[Area::Activity],
            true,
        )
        .expect("bulk write");
        assert_eq!(persisted.areas, 0, "the checkpointed area was skipped");
        assert_eq!(
            database
                .connection()
                .query_row("SELECT COUNT(*) FROM activity_minutes", [], |row| {
                    row.get::<_, i64>(0)
                })
                .expect("minutes"),
            1
        );
    }

    #[test]
    fn a_workout_detail_marker_requires_the_readers_proof() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open_in_memory().expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let summary = serde_json::to_value(WorkoutSummary {
            number: Some(7),
            start: Some(1_700_000_000),
            ..WorkoutSummary::default()
        })
        .expect("summary");
        let persist = |detail_complete: Option<bool>| {
            let mut workout = serde_json::json!({
                "number": 7,
                "summary": summary.clone(),
                "hasTrajectoryFile": false
            });
            if let Some(complete) = detail_complete {
                workout["detailComplete"] = serde_json::Value::Bool(complete);
            }
            persist_area(
                &database,
                &cache,
                DEVICE,
                1_700_000_100,
                Area::Workouts,
                &AreaOutcome::Ok(serde_json::json!({ "workouts": [workout] })),
                &[],
            )
            .expect("persist workouts");
        };

        persist(None);
        assert!(
            database
                .workout_numbers_with_detail(DEVICE)
                .expect("details")
                .is_empty(),
            "a document without the reader's proof is not marked complete"
        );
        persist(Some(false));
        assert!(
            database
                .workout_numbers_with_detail(DEVICE)
                .expect("details")
                .is_empty(),
            "a dropped detail page keeps the workout unmarked"
        );
        persist(Some(true));
        assert_eq!(
            database
                .workout_numbers_with_detail(DEVICE)
                .expect("details"),
            vec![7],
            "the proof marks the workout only after its durable write"
        );
    }

    #[test]
    fn a_failed_music_read_keeps_the_previous_snapshot() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open_in_memory().expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let previous = serde_json::json!({
            "capabilities": { "currentMusicCount": 1, "maxMusicCount": 100 },
            "frameCount": 1,
            "tracks": [{
                "index": 0,
                "title": "Glass Harbour",
                "artist": "Neon Ferry",
                "file": "glass_harbour.mp3"
            }],
            "playlists": [{ "id": 1, "name": "Morning", "frameCount": 1 }]
        });
        cache.write("music", &previous).expect("previous snapshot");
        let reported_time = cache.modified("music");

        let window = huabridge_session::fetch::FetchWindow::new(
            chrono::Utc::now() - chrono::Duration::days(7),
            chrono::Utc::now(),
            2_000,
        )
        .expect("window");
        let mut report = FetchReport::new(&window);
        report.results.insert(
            Area::Music.name().to_owned(),
            AreaOutcome::Error("the watch closed the connection".to_owned()),
        );

        persist_report(&database, &cache, DEVICE, 1_700_000_100, &report).expect("persist");

        assert_eq!(
            cache.read("music").expect("read"),
            Some(previous),
            "a failed refresh must not overwrite a good snapshot"
        );
        assert_eq!(cache.modified("music"), reported_time);
    }
}
