//! Workout summaries, samples, extras and trajectories.

use huabridge_proto::codec::workout::{
    PaceBlock, Section, Spo2Block, WorkoutSample, WorkoutSummary,
};
use huabridge_proto::parsers::gps::GpsPoint;
use huabridge_proto::parsers::pdr::PdrPoint;
use rusqlite::{Row, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::*;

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

impl Database {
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
pub(super) fn write_workout_trajectory_flag(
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
pub(super) fn insert_workout_summary_if_absent(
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
pub(super) fn insert_workout_samples_if_absent(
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

/// Merges a revised summary over the stored one, so keys a partial read omitted survive.
pub(super) fn merge_summary_json(old: &str, new: &Value) -> Result<String, RecordError> {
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

mod extras;

pub(super) use extras::write_workout_extras;

use extras::read_workout_extras;

#[cfg(test)]
mod tests;
