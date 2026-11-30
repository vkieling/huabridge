//! Basic sleep and the Files TruSleep dictionary.

use std::collections::BTreeMap;

use chrono::NaiveDate;
use huabridge_proto::codec::sleep::SleepRecord;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::workouts::merge_summary_json;
use super::*;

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

impl Database {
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
}

/// True when a summary carries no named values.
fn summary_is_empty(summary: &Value) -> bool {
    summary.is_null() || summary.as_object().is_some_and(serde_json::Map::is_empty)
}

/// Inserts or revises one TruSleep night, keeping newer rows and older/hidden detail.
pub(super) fn write_truesleep_night(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::records::test_support::*;
    use crate::records::{DEEP_SLEEP_CODE, LIGHT_SLEEP_CODE};
    use huabridge_proto::codec::sleep::SleepRecord;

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
}
