//! Stored health records and query types.
//!
//! Every insert is an upsert keyed by the device address plus a natural watch key, so fetching
//! the same window twice updates rows instead of duplicating them. The output types use camelCase
//! keys so the desktop app, the CLI and exported files can be compared.
//!
//! The field meanings come from `docs/data/` and the C1–C4 codecs.

use std::io;
use std::path::PathBuf;

use chrono::{DateTime, NaiveDate};
use huabridge_proto::policy::Area;
use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::schema::Database;

mod activity;
mod coverage;
mod durable;
mod files;
mod sleep;
mod stress;
mod workouts;

#[cfg(test)]
mod test_support;

pub use activity::{Bucket, DaySummary, Metric, MetricPoint};
pub use coverage::{
    SOURCE_ACTIVITY, SOURCE_FILES_SLEEP, SOURCE_SLEEP_BASIC, SOURCE_STRESS, SOURCE_TRAJECTORIES,
    SourceCoverage, SourceState, SourceStatusRecord, SourceStatusUpdate,
};
pub use durable::{DurableBatch, DurableImportMarker, DurableImportSummary, DurableWorkoutDetail};
pub use files::{P2pRecordRow, P2pValue, RawFileRef, Snapshot, SnapshotKind};
pub use sleep::{SleepNight, SleepPeriodRow, TruSleepNight, TruSleepStage};
pub use stress::StressInterval;
pub use workouts::{TrackKind, WorkoutDetail, WorkoutRow};

/// Sleep type code for light sleep (`docs/data/sleep.md`).
const LIGHT_SLEEP_CODE: i64 = 0x06;
/// Sleep type code for deep sleep (`docs/data/sleep.md`).
const DEEP_SLEEP_CODE: i64 = 0x07;

/// Offset that makes a sleep period belong to the night it started in.
///
/// A period that starts before noon belongs to the previous calendar day, so a night from 23:00
/// to 07:00 is one `SleepNight` instead of two days.
const NIGHT_SHIFT_SECONDS: i64 = 12 * 60 * 60;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::test_support::*;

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
}
