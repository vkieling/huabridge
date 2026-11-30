//! Per-minute activity, daily totals, day summaries and metric buckets.

use huabridge_proto::codec::activity::{DailyTotals, StepRecord};
use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::*;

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

impl Database {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::test_support::*;
    use huabridge_proto::codec::activity::{StepRecord, StepSample};
    use huabridge_proto::codec::sleep::SleepRecord;
    use huabridge_proto::codec::workout::WorkoutSummary;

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
