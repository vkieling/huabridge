//! Per-workout pace, SpO₂ and section rows.

use huabridge_proto::codec::workout::{PaceBlock, Section, Spo2Block};
use rusqlite::params;

use super::*;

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
pub(super) fn read_workout_extras(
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
pub(crate) fn write_workout_extras(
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
