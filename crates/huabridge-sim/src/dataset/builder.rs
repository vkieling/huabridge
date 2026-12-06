//! Deterministic dataset assembly: device identity, activity, sleep and TruSleep.

use chrono::{DateTime, Utc};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha20Rng;

use super::activity::{
    ACTIVITY_DAYS, ACTIVITY_RECORD_MINUTES, ActivityRecordTruth, ActivitySampleTruth,
    ActivityTotalsTruth, ActivityTruth,
};
use super::device::{
    CapabilitiesTruth, DeviceTruth, SIM_BATTERY_PERCENT, SIM_DEVICE_NAME, SIM_FIRMWARE_VERSION,
    SIM_HARDWARE_VERSION, SIM_OTA_SIGNATURE_LENGTH, SIM_PACKAGE_NAME, SIM_PRODUCT_MODEL,
    SIM_REGION_CODE, SIM_SERIAL_NUMBER,
};
use super::sleep::{SleepPeriodTruth, SleepRecordTruth, SleepTruth};
use super::trusleep::{
    TRU_SLEEP_AGE_DAYS, TRU_SLEEP_DICT_ID, TRU_SLEEP_FILE_TYPE, TRU_SLEEP_RECORD_COUNT,
    TruSleepRecordTruth, TruSleepStageTruth, TruSleepSummaryValue, TruSleepTruth, TruSleepValue,
};
use super::{MINUTES_PER_DAY, SECONDS_PER_DAY, SimDataset, epoch, index_of};

impl SimDataset {
    /// Builds the deterministic dataset for `seed`, dated relative to `now`.
    ///
    pub fn generate(seed: u64, now: DateTime<Utc>) -> Self {
        let mut builder = Builder {
            rng: ChaCha20Rng::seed_from_u64(seed),
            now_epoch: epoch(now.timestamp()),
        };
        builder.now_epoch -= builder.now_epoch % 60;

        let device = DeviceTruth {
            product_model: SIM_PRODUCT_MODEL.to_owned(),
            hardware_version: SIM_HARDWARE_VERSION.to_owned(),
            firmware_version: SIM_FIRMWARE_VERSION.to_owned(),
            serial_number: SIM_SERIAL_NUMBER.to_owned(),
            device_name: SIM_DEVICE_NAME.to_owned(),
            package_name: SIM_PACKAGE_NAME.to_owned(),
            region_code: SIM_REGION_CODE,
            ota_signature_length: SIM_OTA_SIGNATURE_LENGTH,
            battery_level: SIM_BATTERY_PERCENT,
            component_levels: vec![SIM_BATTERY_PERCENT, 100],
            component_status: vec![0, 0],
        };
        let capabilities = CapabilitiesTruth::observed();
        let activity = builder.activity();
        let sleep = builder.sleep();
        let tru_sleep = builder.tru_sleep();
        let workouts = builder.workouts();

        Self {
            seed,
            generated_at: now,
            device,
            capabilities,
            activity,
            sleep,
            tru_sleep,
            workouts,
        }
    }
}

/// Generation state.
pub(super) struct Builder {
    rng: ChaCha20Rng,
    now_epoch: u32,
}

impl Builder {
    /// Inclusive random integer.
    pub(super) fn between(&mut self, low: u32, high: u32) -> u32 {
        debug_assert!(low <= high);
        if low >= high {
            return low;
        }
        self.rng.random_range(low..=high)
    }

    /// Midnight (UTC) of the day `now` falls in.
    pub(super) fn today_start(&self) -> u32 {
        self.now_epoch - self.now_epoch % SECONDS_PER_DAY
    }

    fn activity(&mut self) -> ActivityTruth {
        let end = self.now_epoch;
        let start = end - ACTIVITY_DAYS * SECONDS_PER_DAY;
        let mut records: Vec<ActivityRecordTruth> = Vec::new();
        let mut pending: Vec<ActivitySampleTruth> = Vec::new();
        let mut base = start;

        for minute in 0..ACTIVITY_DAYS * MINUTES_PER_DAY {
            let timestamp = start + minute * 60;
            if pending.is_empty() {
                base = timestamp;
            }
            pending.push(self.activity_sample(timestamp));
            if pending.len() == ACTIVITY_RECORD_MINUTES {
                records.push(ActivityRecordTruth {
                    index: index_of(records.len()),
                    base_timestamp: base,
                    samples: std::mem::take(&mut pending),
                });
            }
        }
        if !pending.is_empty() {
            records.push(ActivityRecordTruth {
                index: index_of(records.len()),
                base_timestamp: base,
                samples: pending,
            });
        }

        let day_start = end - SECONDS_PER_DAY;
        let mut totals = ActivityTotalsTruth::default();
        let mut millicalories = 0_u64;
        for sample in records
            .iter()
            .flat_map(|record| record.samples.iter())
            .filter(|sample| sample.timestamp >= day_start)
        {
            totals.steps += u32::from(sample.steps);
            totals.distance_meters += u32::from(sample.distance_meters);
            millicalories += u64::from(sample.calories_millicalories);
        }
        totals.calories = u16::try_from(millicalories / 1_000).unwrap_or(u16::MAX);

        ActivityTruth { records, totals }
    }

    fn activity_sample(&mut self, timestamp: u32) -> ActivitySampleTruth {
        let hour = (timestamp % SECONDS_PER_DAY) / 3_600;
        let minute_of_day = (timestamp % SECONDS_PER_DAY) / 60;
        let sleeping = !(6..23).contains(&hour);
        // A 20-minute hard interval every evening exercises the top of the synthetic HR range.
        let hard_interval = (18 * 60..18 * 60 + 20).contains(&minute_of_day);

        let (steps, heart_rate, base_calories) = if sleeping {
            (0, 46 + self.between(0, 10), 950_u32)
        } else if hard_interval {
            let heart_rate = if minute_of_day == 18 * 60 {
                // One peak per day so the generator provably covers the top of its own range.
                176
            } else {
                150 + self.between(0, 23)
            };
            (60 + self.between(0, 80), heart_rate, 9_000)
        } else {
            let daytime = (8..20).contains(&hour);
            let steps = if daytime {
                self.between(0, 70)
            } else {
                self.between(0, 20)
            };
            (steps, 64 + self.between(0, 34), 1_300 + steps * 25)
        };

        let calories_millicalories = if minute_of_day == 18 * 60 {
            // The synthetic brisk-minute ceiling, in millicalories.
            12_840
        } else {
            (base_calories + steps * 55 + self.between(0, 300)).min(12_840)
        };
        let distance_meters = u16::try_from(steps * 7 / 10).unwrap_or(u16::MAX);

        ActivitySampleTruth {
            timestamp,
            steps: u16::try_from(steps).unwrap_or(u16::MAX),
            calories_millicalories: u16::try_from(calories_millicalories).unwrap_or(u16::MAX),
            distance_meters,
            heart_rate: u8::try_from(heart_rate.min(176)).unwrap_or(176),
            spo2: u8::try_from(95 + self.between(0, 4)).unwrap_or(99),
            resting_heart_rate: u8::try_from(52 + self.between(0, 8)).unwrap_or(60),
        }
    }

    fn sleep(&mut self) -> SleepTruth {
        let first_night = self.today_start() - ACTIVITY_DAYS * SECONDS_PER_DAY;
        let mut records = Vec::new();
        let mut cursor;

        for night in 0..ACTIVITY_DAYS {
            let day_start = first_night + night * SECONDS_PER_DAY;
            // Bedtime between 22:00 the previous evening and 23:30.
            cursor = day_start - 2 * 3_600 + self.between(0, 90) * 60;
            let records_tonight = if night % 5 == 0 { 4 } else { 3 };
            for record in 0..records_tonight {
                let periods_tonight = 2 + self.between(0, 1);
                let mut periods = Vec::new();
                for period in 0..periods_tonight {
                    // The `night % 6` branch keeps the generator's random sequence unchanged while
                    // still guaranteeing a light period at the start of some nights.
                    let type_code = if record == 0 && period == 0 && night % 6 == 0 {
                        6
                    } else {
                        self.sleep_stage()
                    };
                    let minutes = u16::try_from(self.between(15, 75)).unwrap_or(60);
                    periods.push(SleepPeriodTruth {
                        type_code,
                        start: cursor,
                        minutes,
                    });
                    cursor += u32::from(minutes) * 60;
                }
                records.push(SleepRecordTruth {
                    index: index_of(records.len()),
                    periods,
                });
            }
            // Daytime watch states a Fit 4 also reports through `07/0D`: short spans with codes
            // 1/2/3 that are normalised to "unknown". They are the noise the
            // sleep filter must drop (`docs/data/fit4-observed.md` quirk 5).
            let noise = [(12, 30, 1, 8), (15, 10, 3, 5), (18, 40, 2, 3)]
                .into_iter()
                .map(|(hour, minute, type_code, minutes)| SleepPeriodTruth {
                    type_code,
                    start: day_start + hour * 3_600 + minute * 60,
                    minutes,
                })
                .collect();
            records.push(SleepRecordTruth {
                index: index_of(records.len()),
                periods: noise,
            });
        }

        let since = records.first().map_or(0, SleepRecordTruth::start);
        let until = records.last().map_or(0, SleepRecordTruth::end);
        SleepTruth {
            records,
            since,
            until,
        }
    }

    /// Night-time stage codes: light (`0x06`) dominates, with some deep (`0x07`).
    ///
    /// Only these two codes count as sleep; keeping the generator's single random draw leaves the
    /// rest of the synthetic history unchanged.
    fn sleep_stage(&mut self) -> u8 {
        if self.rng.random_range(0..100_u32) < 80 {
            0x06
        } else {
            0x07
        }
    }

    fn tru_sleep(&mut self) -> TruSleepTruth {
        let start = self
            .now_epoch
            .saturating_sub(TRU_SLEEP_AGE_DAYS * SECONDS_PER_DAY);
        let mut records = Vec::new();

        for index in 0..TRU_SLEEP_RECORD_COUNT {
            let mut stage_records = Vec::new();
            let stage_count = self.between(6, 9);
            let record_start = start
                + u32::try_from(index).unwrap_or(0) * SECONDS_PER_DAY
                + self.between(0, 3_600);
            let mut end = record_start;
            let record_index = u32::try_from(index).unwrap_or(0);
            for position in 0..stage_count {
                let duration_seconds = self.between(600, 3_600);
                // Statuses cycle 1..5 so every night carries the observed TruSleep status 5.
                let status = u8::try_from((record_index + position) % 5 + 1).unwrap_or(5);
                stage_records.push(TruSleepStageTruth {
                    duration_seconds,
                    status,
                });
                end += duration_seconds;
            }
            let deep_periods = stage_records
                .iter()
                .filter(|stage| stage.status == 2)
                .count();
            let deep_minutes = u32::try_from(deep_periods).unwrap_or(0).saturating_mul(20);
            let summary = vec![
                int_value(700_013_686, record_start),          // fallAsleepTime
                int_value(700_013_298, record_start - 600),    // bedTime
                int_value(700_013_973, end),                   // risingTime
                int_value(700_013_156, end - 300),             // wakeupTime
                int_value(700_013_786, 1),                     // validData
                int_value(700_013_679, deep_minutes),          // deepPart (minutes)
                int_value(700_013_245, self.between(70, 95)),  // sleepScore
                int_value(700_013_232, self.between(80, 97)),  // sleepEfficiency
                int_value(700_013_713, self.between(5, 25)),   // sleepLatency
                int_value(700_013_436, self.between(46, 56)),  // minHeartRate
                int_value(700_013_502, self.between(70, 95)),  // maxHeartRate
                int_value(700_013_340, self.between(93, 96)),  // minOxygenSaturation
                int_value(700_013_026, self.between(97, 100)), // maxOxygenSaturation
                int_value(700_013_635, self.between(0, 5)),    // wakeCount
                int_value(700_013_670, self.between(4, 20)),   // turnOverCount
                int_value(700_013_821, self.between(0, 20)),   // prepareSleepTime
                int_value(700_013_925, self.between(1, 5)),    // wakeUpFeeling
                int_value(700_013_697, 1),                     // sleepVersion
                int_value(700_013_759, self.between(0, 3)),    // rdi
            ];
            records.push(TruSleepRecordTruth {
                start: record_start,
                end,
                summary,
                stages: stage_records,
            });
        }

        TruSleepTruth {
            dict_id: TRU_SLEEP_DICT_ID,
            file_type: TRU_SLEEP_FILE_TYPE,
            records,
        }
    }
}

fn int_value(dict_id: u32, value: u32) -> TruSleepSummaryValue {
    TruSleepSummaryValue {
        dict_id,
        value: TruSleepValue::Int(i32::try_from(value).unwrap_or(i32::MAX)),
    }
}
