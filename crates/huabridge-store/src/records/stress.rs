//! Stress intervals from the Files `rrisqi_data.bin` document.

use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;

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

impl Database {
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
}

/// Inserts or revises one stress interval, keeping a newer row's values.
pub(super) fn write_stress_interval(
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
