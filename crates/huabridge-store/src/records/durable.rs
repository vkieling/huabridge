//! Transactional import of durable per-record detail.

use huabridge_proto::codec::workout::{
    PaceBlock, Section, Spo2Block, WorkoutSample, WorkoutSummary,
};
use rusqlite::params;

use super::sleep::write_truesleep_night;
use super::stress::write_stress_interval;
use super::workouts::{
    insert_workout_samples_if_absent, insert_workout_summary_if_absent, write_workout_extras,
    write_workout_trajectory_flag,
};
use super::*;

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

impl Database {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::test_support::*;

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
}
