//! Store and raw-area-cache queries behind the dashboard commands.
//!
//! The typed tables hold the real reads (activity minutes, sleep periods, workouts, tracks, P2P
//! rows); the raw area documents hold what has no table. This module turns both into the view
//! models in `apps/desktop/ui/src/data/types.ts`.
//!
//! Sources for the arithmetic:
//!
//! - `apps/desktop/ui/src/data/derive.ts` for the daily/hourly shape the screens expect;
//! - `docs/data/sleep.md` and `docs/data/workouts.md` for the units, the "dictionary wins over
//!   basic sleep" rule, the stage codes, the VO₂max formula and the workout kinds.

use std::collections::BTreeMap;

use chrono::Timelike as _;
use serde::Deserialize;
use serde_json::Value;

use huabridge_devices::Registry;
use huabridge_proto::codec::alarms::{AlarmsRead, EventAlarm};
use huabridge_proto::codec::apps::AppsRead;
use huabridge_proto::codec::contacts::ContactCapacity;
use huabridge_proto::codec::music::MusicRead;
use huabridge_proto::codec::watchface::WatchfacesRead;
use huabridge_proto::codec::workout::{
    Section, WorkoutSample as RawWorkoutSample, WorkoutSummary as RawWorkoutSummary,
};
use huabridge_proto::parsers::gps::GpsPoint;
use huabridge_proto::policy::Area;
use huabridge_store::export::{gpx_available, tcx_preflight};
use huabridge_store::records::{
    Metric, SOURCE_FILES_SLEEP, SOURCE_SLEEP_BASIC, SOURCE_STRESS, SleepNight as StoreSleepNight,
    SourceState as StoreSourceState, TruSleepNight,
};
use huabridge_store::schema::Database;

use crate::cache::AreaCache;
use crate::dto::*;
use crate::error::{CommandError, CommandResult};
use crate::persist::ensure_durable_documents;
use crate::time;

/// Night shift the store uses: a period that starts before noon belongs to the previous day.
const NIGHT_SHIFT_SECONDS: i64 = 12 * 60 * 60;

/* ------------------------------------------------------------------ helpers */

fn cached(cache: &AreaCache, area: &str) -> CommandResult<Option<Value>> {
    cache.read(area).map_err(|error| CommandError::Cache {
        area: area.to_owned(),
        detail: error.detail(),
    })
}

fn require_cached(cache: &AreaCache, area: &str) -> CommandResult<Value> {
    cached(cache, area)?.ok_or_else(|| CommandError::NotRead(area.to_owned()))
}

fn points(
    database: &Database,
    device: &str,
    metric: Metric,
    from: i64,
    to: i64,
) -> CommandResult<Vec<huabridge_store::records::MetricPoint>> {
    Ok(database.metric_range(
        device,
        metric,
        from,
        to,
        huabridge_store::records::Bucket::Minute,
    )?)
}

fn weighted(points: &[huabridge_store::records::MetricPoint]) -> Option<f64> {
    let mut total = 0.0;
    let mut count = 0i64;
    for point in points {
        total += point.value * point.count as f64;
        count += point.count;
    }
    (count > 0).then_some(total / count as f64)
}

fn rounded(value: f64) -> i64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the rounded value is a count or timestamp"
    )]
    let rounded = value.round() as i64;
    rounded
}

/// One day's aggregates from the per-minute rows.
#[derive(Debug, Default, Clone, Copy)]
struct DayAgg {
    steps: i64,
    kcal: i64,
    distance_meters: i64,
    steps_recorded: bool,
    kcal_recorded: bool,
    distance_recorded: bool,
    active_minutes: i64,
    heart_min: Option<i64>,
    heart_max: Option<i64>,
    heart_avg: Option<f64>,
    resting_avg: Option<f64>,
    spo2_min: Option<i64>,
    spo2_avg: Option<f64>,
    spo2_latest: Option<i64>,
}

fn day_aggregate(
    database: &Database,
    device: &str,
    day: &str,
    start: i64,
    end: i64,
) -> CommandResult<DayAgg> {
    let totals = database.daily_totals(device, day)?;
    let steps = points(database, device, Metric::Steps, start, end)?;
    let calories = points(database, device, Metric::Calories, start, end)?;
    let distance = points(database, device, Metric::DistanceMeters, start, end)?;
    let heart = points(database, device, Metric::HeartRate, start, end)?;
    let resting = points(database, device, Metric::RestingHeartRate, start, end)?;
    let spo2 = points(database, device, Metric::Spo2, start, end)?;
    // A zero is not a measurement: the store already keeps NULL heart-rate rows out, and this
    // guard covers a watch that writes 0 instead of leaving the field absent.
    let heart: Vec<huabridge_store::records::MetricPoint> = heart
        .into_iter()
        .filter(|point| point.value > 0.0)
        .collect();
    // SpO₂ is a percentage; the bit is absent when the watch has no reading, and the store already
    // rejects 0 and 0xFF. Keep the same guard here so no layer can average an impossible value.
    let spo2: Vec<huabridge_store::records::MetricPoint> = spo2
        .into_iter()
        .filter(|point| (1.0..=100.0).contains(&point.value))
        .collect();

    // The `07/03` totals row is the watch's own day summary and wins over the per-minute sums, as
    // the store's `day_summary` already does. Its presence also records all three sums, including
    // a legitimate all-zero day. Without it, each metric is recorded only when its own points
    // exist; another metric's rows never make this one recorded.
    let steps_recorded = totals.is_some() || !steps.is_empty();
    let kcal_recorded = totals.is_some() || !calories.is_empty();
    let distance_recorded = totals.is_some() || !distance.is_empty();
    let active_minutes =
        i64::try_from(steps.iter().filter(|point| point.value > 0.0).count()).unwrap_or(i64::MAX);
    let (steps, kcal, distance_meters) = totals.map_or_else(
        || {
            (
                rounded(steps.iter().map(|point| point.value).sum()),
                rounded(calories.iter().map(|point| point.value).sum()),
                rounded(distance.iter().map(|point| point.value).sum()),
            )
        },
        |totals| (totals.steps, totals.calories, totals.distance_meters),
    );
    let aggregate = DayAgg {
        steps,
        kcal,
        distance_meters,
        steps_recorded,
        kcal_recorded,
        distance_recorded,
        active_minutes,
        heart_min: heart.iter().map(|point| rounded(point.value)).min(),
        heart_max: heart.iter().map(|point| rounded(point.value)).max(),
        heart_avg: weighted(&heart),
        resting_avg: weighted(&resting),
        spo2_min: spo2.iter().map(|point| rounded(point.value)).min(),
        spo2_avg: weighted(&spo2),
        spo2_latest: spo2.last().map(|point| rounded(point.value)),
    };
    Ok(aggregate)
}

/* --------------------------------------------------------------------- day */

/// Day headline numbers for the Today screen.
///
/// # Errors
///
/// [`CommandError::BadDate`] for a malformed day, or a store error.
pub fn day_summary(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    day: &str,
) -> CommandResult<DaySummary> {
    let (start, end) = time::day_bounds(day).map_err(CommandError::BadDate)?;
    ensure_durable_documents(database, cache, device)?;
    let aggregate = day_aggregate(database, device, day, start, end)?;
    let stress_entries = stress_entries(database, device, start, end)?;
    let today = time::local_date(time::now_utc().timestamp());
    let is_today = day == today;
    let now_hour = chrono::Local::now().hour();

    let steps_points = points(database, device, Metric::Steps, start, end)?;
    let calorie_points = points(database, device, Metric::Calories, start, end)?;
    let distance_points = points(database, device, Metric::DistanceMeters, start, end)?;
    let heart_points = points(database, device, Metric::HeartRate, start, end)?;
    let spo2_points = points(database, device, Metric::Spo2, start, end)?;

    let mut hourly: Vec<HourlySample> = (0..24)
        .map(|hour| HourlySample {
            hour,
            steps: if is_today && hour > now_hour {
                None
            } else {
                Some(0)
            },
            kcal: if is_today && hour > now_hour {
                None
            } else {
                Some(0)
            },
            distance_meters: if is_today && hour > now_hour {
                None
            } else {
                Some(0)
            },
            heart_rate: None,
            stress: None,
            spo2: None,
        })
        .collect();

    let hour_of = |timestamp: i64| {
        chrono::DateTime::<chrono::Utc>::from_timestamp(timestamp, 0)
            .map(|instant| instant.with_timezone(&chrono::Local).hour())
            .unwrap_or(0) as usize
    };
    for point in &steps_points {
        let index = hour_of(point.start);
        if let Some(slot) = hourly.get_mut(index)
            && let Some(value) = slot.steps.as_mut()
        {
            *value += rounded(point.value);
        }
    }
    for point in &calorie_points {
        let index = hour_of(point.start);
        if let Some(slot) = hourly.get_mut(index)
            && let Some(value) = slot.kcal.as_mut()
        {
            *value += rounded(point.value);
        }
    }
    for point in &distance_points {
        let index = hour_of(point.start);
        if let Some(slot) = hourly.get_mut(index)
            && let Some(value) = slot.distance_meters.as_mut()
        {
            *value += rounded(point.value);
        }
    }
    let mut heart_by_hour: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for point in &heart_points {
        heart_by_hour
            .entry(hour_of(point.start))
            .or_default()
            .push(point.value);
    }
    for (hour, values) in heart_by_hour {
        if let Some(slot) = hourly.get_mut(hour) {
            slot.heart_rate = Some(rounded(values.iter().sum::<f64>() / values.len() as f64));
        }
    }
    let mut spo2_by_hour: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    for point in &spo2_points {
        spo2_by_hour
            .entry(hour_of(point.start))
            .or_default()
            .push(point.value);
    }
    for (hour, values) in spo2_by_hour {
        if let Some(slot) = hourly.get_mut(hour) {
            slot.spo2 = Some(rounded(values.iter().sum::<f64>() / values.len() as f64));
        }
    }
    let stress = day_stress(&stress_entries, start, end);
    for entry in &stress_entries {
        if entry.end <= start || entry.start >= end {
            continue;
        }
        let index = hour_of(entry.start.clamp(start, end - 1));
        if let Some(slot) = hourly.get_mut(index) {
            slot.stress = Some(i64::from(entry.score));
        }
    }

    // Today shows the most recent real night even when it is months old, with its date: the Fit 4's
    // basic records carry only daytime watch states, so the last real night is a dictionary night
    // (`docs/data/fit4-observed.md` quirk 5). Other dates keep their own night only.
    let night = match night_for(database, cache, device, day)? {
        Some(night) => Some(night),
        None if is_today => sleep_nights(database, cache, device, 1)?.into_iter().next(),
        None => None,
    };
    let sleep = night.map(|night| SleepNightSummary {
        date: night.date,
        score: night.score,
        efficiency: night.efficiency,
        asleep_minutes: night.asleep_minutes,
        bed_time: night.bed_time,
        wake_time: night.wake_time,
    });

    let last_sync = database
        .last_sync(device, Area::Activity)
        .ok()
        .flatten()
        .and_then(|run| run.finished_at)
        .map(time::local_iso);

    let battery = device_battery(cache)?;

    Ok(DaySummary {
        date: day.to_owned(),
        steps: aggregate.steps,
        steps_goal: 10_000,
        kcal: aggregate.kcal,
        distance_meters: aggregate.distance_meters,
        steps_recorded: aggregate.steps_recorded,
        kcal_recorded: aggregate.kcal_recorded,
        distance_recorded: aggregate.distance_recorded,
        active_minutes: aggregate.active_minutes,
        heart_rate: DayHeartRate {
            min: aggregate.heart_min,
            avg: aggregate.heart_avg.map(rounded),
            resting: aggregate.resting_avg.map(rounded),
            max: aggregate.heart_max,
        },
        stress: stress.map(|stress| DayStress {
            avg: stress.avg,
            max: stress.max,
            level: stress.level,
        }),
        spo2: DaySpo2 {
            avg: aggregate.spo2_avg.map(rounded),
            min: aggregate.spo2_min,
            latest: aggregate.spo2_latest,
        },
        sleep,
        battery_percent: battery.map(|(level, _)| level),
        last_sync_at: last_sync,
        hourly,
    })
}

/* ------------------------------------------------------------ day details */

/// The band a stress score falls into, with the same thresholds as [`day_stress`].
fn stress_level(score: i64) -> StressLevel {
    match score {
        value if value < 30 => StressLevel::Low,
        value if value < 60 => StressLevel::Normal,
        _ => StressLevel::High,
    }
}

/// The night a day view should show: the one that woke on this morning when it is stored, else the
/// night that starts on this date (the key `day_summary` uses).
fn detail_night(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    day: &str,
) -> CommandResult<Option<SleepNight>> {
    let previous = time::shift_day(day, -1).map_err(CommandError::BadDate)?;
    let nights = sleep_nights(database, cache, device, 400)?;
    if let Some(night) = nights.iter().find(|night| night.date == previous) {
        return Ok(Some(night.clone()));
    }
    Ok(nights.into_iter().find(|night| night.date == day))
}

/// One minute's row, created empty so a measure from any column can fill only its own field.
fn minute_row(rows: &mut BTreeMap<i64, DayDetailMinute>, timestamp: i64) -> &mut DayDetailMinute {
    rows.entry(timestamp).or_insert_with(|| DayDetailMinute {
        ts: time::local_iso(timestamp),
        steps: None,
        kcal: None,
        distance_meters: None,
        heart_rate: None,
        spo2: None,
        resting_heart_rate: None,
    })
}

/// Minute rows for the day, unioned across each measure so a gap stays a gap.
fn detail_minutes(
    database: &Database,
    device: &str,
    start: i64,
    end: i64,
) -> CommandResult<Vec<DayDetailMinute>> {
    let mut rows: BTreeMap<i64, DayDetailMinute> = BTreeMap::new();

    for point in points(database, device, Metric::Steps, start, end)? {
        minute_row(&mut rows, point.start).steps = Some(rounded(point.value));
    }
    for point in points(database, device, Metric::Calories, start, end)? {
        minute_row(&mut rows, point.start).kcal = Some(rounded(point.value));
    }
    for point in points(database, device, Metric::DistanceMeters, start, end)? {
        minute_row(&mut rows, point.start).distance_meters = Some(rounded(point.value));
    }
    for point in points(database, device, Metric::HeartRate, start, end)? {
        if point.value <= 0.0 {
            continue;
        }
        minute_row(&mut rows, point.start).heart_rate = Some(rounded(point.value));
    }
    for point in points(database, device, Metric::Spo2, start, end)? {
        if !(1.0..=100.0).contains(&point.value) {
            continue;
        }
        minute_row(&mut rows, point.start).spo2 = Some(rounded(point.value));
    }
    for point in points(database, device, Metric::RestingHeartRate, start, end)? {
        if point.value <= 0.0 {
            continue;
        }
        minute_row(&mut rows, point.start).resting_heart_rate = Some(rounded(point.value));
    }
    Ok(rows.into_values().collect())
}

/// Workouts overlapping the day, clipped to its local midnight bounds.
fn detail_workouts(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    start: i64,
    end: i64,
) -> CommandResult<Vec<DayDetailWorkout>> {
    let mut workouts: Vec<DayDetailWorkout> = workouts_durable(database, cache, device)?
        .into_iter()
        .filter_map(|workout| {
            let started = chrono::DateTime::parse_from_rfc3339(&workout.start)
                .ok()?
                .timestamp();
            let finished = started + workout.duration_seconds.max(0);
            if finished <= start || started >= end {
                return None;
            }
            Some(DayDetailWorkout {
                id: workout.id,
                kind: workout.kind,
                kind_label: workout.kind_label,
                start_ts: time::local_iso(started.max(start)),
                end_ts: time::local_iso(finished.min(end)),
                duration_seconds: workout.duration_seconds,
                distance_meters: workout.distance_meters,
                kcal: workout.kcal,
            })
        })
        .collect();
    workouts.sort_by(|left, right| left.start_ts.cmp(&right.start_ts));
    Ok(workouts)
}

/// One minute's stored workout samples, accumulated for the Day details gap fill.
#[derive(Default)]
struct WorkoutMinuteSamples {
    heart_sum: i64,
    heart_count: i64,
    step_sum: i64,
    step_count: i64,
    kcal_sum: i64,
    kcal_seen: bool,
}

/// The day's stored workout samples, bucketed into local minutes.
///
/// Heart rate is the mean of the valid readings in the minute (zero and values outside a byte are
/// ignored), steps is the mean step rate in steps per minute, and kcal is the sum of the samples'
/// per-sample calories. Those per-sample calories are increments into the workout total in kcal,
/// not a running total.
///
/// Samples are clipped to `[start, end)`; a workout with no stored samples contributes nothing.
/// These minutes never overwrite `detail_minutes`; the screen draws them only where the daily
/// minute has no reading.
fn detail_workout_minutes(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    start: i64,
    end: i64,
) -> CommandResult<Vec<DayDetailWorkoutMinute>> {
    let docs = workout_docs(cache)?;
    let mut minutes: BTreeMap<i64, WorkoutMinuteSamples> = BTreeMap::new();
    for workout in workouts_durable(database, cache, device)? {
        let samples = database
            .workout_detail(device, workout.number)
            .ok()
            .flatten()
            .map(|detail| detail.samples)
            .filter(|samples| !samples.is_empty())
            .or_else(|| {
                docs.iter()
                    .find(|doc| doc.number == workout.number)
                    .map(samples_of)
            })
            .unwrap_or_default();
        for sample in samples {
            if sample.t < start || sample.t >= end {
                continue;
            }
            if sample.heart_rate.is_none()
                && sample.step_rate.is_none()
                && sample.calories.is_none()
            {
                continue;
            }
            let minute_start = sample.t.div_euclid(60) * 60;
            let entry = minutes.entry(minute_start).or_default();
            if let Some(heart_rate) = sample.heart_rate.filter(|value| (1..=255).contains(value)) {
                entry.heart_sum += heart_rate;
                entry.heart_count += 1;
            }
            if let Some(step_rate) = sample.step_rate {
                entry.step_sum += step_rate;
                entry.step_count += 1;
            }
            if let Some(calories) = sample.calories {
                entry.kcal_sum += calories;
                entry.kcal_seen = true;
            }
        }
    }
    Ok(minutes
        .into_iter()
        .map(|(minute_start, sample)| DayDetailWorkoutMinute {
            ts: time::local_iso(minute_start),
            heart_rate: (sample.heart_count > 0)
                .then(|| rounded(sample.heart_sum as f64 / sample.heart_count as f64)),
            steps: (sample.step_count > 0)
                .then(|| rounded(sample.step_sum as f64 / sample.step_count as f64)),
            kcal: sample.kcal_seen.then_some(sample.kcal_sum),
        })
        .collect())
}

/// One day at minute resolution for the Day details screen.
///
/// # Errors
///
/// [`CommandError::BadDate`] for a malformed day, or a store/cache error.
pub fn day_detail(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    day: &str,
) -> CommandResult<DayDetail> {
    let (start, end) = time::day_bounds(day).map_err(CommandError::BadDate)?;
    ensure_durable_documents(database, cache, device)?;
    let minutes = detail_minutes(database, device, start, end)?;
    let stress = stress_entries(database, device, start, end)?
        .into_iter()
        .filter_map(|entry| {
            let clipped_start = entry.start.max(start);
            let clipped_end = entry.end.min(end);
            if clipped_end <= clipped_start {
                return None;
            }
            let score = i64::from(entry.score);
            Some(DayDetailStress {
                start_ts: time::local_iso(clipped_start),
                end_ts: time::local_iso(clipped_end),
                score,
                level: stress_level(score),
                clipped: entry.start < start || entry.end > end,
            })
        })
        .collect();
    let sleep = detail_night(database, cache, device, day)?;
    let workouts = detail_workouts(database, cache, device, start, end)?;
    let workout_minutes = detail_workout_minutes(database, cache, device, start, end)?;
    Ok(DayDetail {
        date: day.to_owned(),
        minutes,
        stress,
        sleep,
        workouts,
        workout_minutes,
    })
}

/// One day of metric values for the trends windows.
///
/// # Errors
///
/// [`CommandError::BadDate`] or a store error.
pub fn daily_metrics(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    from: &str,
    to: &str,
) -> CommandResult<Vec<DayMetric>> {
    let days = time::day_range(from, to).map_err(CommandError::BadDate)?;
    ensure_durable_documents(database, cache, device)?;
    let mut metrics = Vec::with_capacity(days.len());
    for day in days {
        let (start, end) = time::day_bounds(&day).map_err(CommandError::BadDate)?;
        let aggregate = day_aggregate(database, device, &day, start, end)?;
        let stress = day_stress(&stress_entries(database, device, start, end)?, start, end);
        let score = night_for(database, cache, device, &day)?.and_then(|night| night.score);
        metrics.push(DayMetric {
            date: day,
            steps: aggregate.steps,
            kcal: aggregate.kcal,
            distance_meters: aggregate.distance_meters,
            steps_recorded: aggregate.steps_recorded,
            kcal_recorded: aggregate.kcal_recorded,
            distance_recorded: aggregate.distance_recorded,
            heart_rate_avg: aggregate.heart_avg,
            resting_heart_rate: aggregate.resting_avg,
            stress_avg: stress.map(|stress| stress.avg as f64),
            spo2_avg: aggregate.spo2_avg,
            sleep_score: score,
        });
    }
    Ok(metrics)
}

/* ------------------------------------------------------------------- sleep */

/// The last `limit` nights, newest first, dictionary nights winning over basic ones.
///
/// # Errors
///
/// A store error.
pub fn sleep_nights(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    limit: usize,
) -> CommandResult<Vec<SleepNight>> {
    ensure_durable_documents(database, cache, device)?;
    let today = time::local_date(time::now_utc().timestamp());
    let from = time::shift_day(&today, -400).map_err(CommandError::BadDate)?;
    let basic = database.sleep_nights(device, &from, &today)?;
    let dictionary = dictionary_nights(database, device)?;

    let mut by_date: BTreeMap<String, SleepNight> = BTreeMap::new();
    for night in &basic {
        by_date.insert(night.night.clone(), basic_night(database, device, night)?);
    }
    for night in dictionary {
        by_date.insert(night.date.clone(), night);
    }
    let mut nights: Vec<SleepNight> = by_date.into_values().collect();
    nights.sort_by(|left, right| right.date.cmp(&left.date));
    if limit > 0 {
        nights.truncate(limit);
    }
    Ok(nights)
}

/// One night.
///
/// # Errors
///
/// [`CommandError::SleepNightNotFound`] when the watch has no record for that date.
pub fn sleep_night(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    date: &str,
) -> CommandResult<SleepNight> {
    let nights = sleep_nights(database, cache, device, 400)?;
    nights
        .into_iter()
        .find(|night| night.date == date)
        .ok_or_else(|| CommandError::SleepNightNotFound(date.to_owned()))
}

fn night_for(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    date: &str,
) -> CommandResult<Option<SleepNight>> {
    let nights = sleep_nights(database, cache, device, 400)?;
    Ok(nights.into_iter().find(|night| night.date == date))
}

fn basic_night(
    database: &Database,
    device: &str,
    night: &StoreSleepNight,
) -> CommandResult<SleepNight> {
    let span_minutes = (night.end - night.start).div_euclid(60);
    let awake_minutes = (span_minutes - night.total_minutes).max(0);
    let stages: Vec<SleepStageRun> = night
        .periods
        .iter()
        .map(|period| SleepStageRun {
            start: time::local_iso(period.start),
            end: time::local_iso(period.end),
            code: period.type_code,
            label: stage_label(period.type_code, "basic"),
        })
        .collect();
    let heart = points(database, device, Metric::HeartRate, night.start, night.end)?;
    let spo2 = points(database, device, Metric::Spo2, night.start, night.end)?;
    let hr_values: Vec<i64> = heart
        .iter()
        .map(|point| rounded(point.value))
        .filter(|value| *value > 0)
        .collect();
    let spo2_values: Vec<i64> = spo2
        .iter()
        .map(|point| rounded(point.value))
        .filter(|value| *value > 0)
        .collect();
    Ok(SleepNight {
        date: night.night.clone(),
        score: None,
        efficiency: None,
        asleep_minutes: night.total_minutes,
        bed_time: time::local_iso(night.start),
        wake_time: time::local_iso(night.end),
        source: "basic".to_owned(),
        stage_source: "basic".to_owned(),
        awake_minutes,
        latency_minutes: 0,
        resting_hr: (!hr_values.is_empty()).then(|| HrRange {
            min: hr_values.iter().copied().min().unwrap_or_default(),
            avg: rounded(
                hr_values.iter().sum::<i64>() as f64 / hr_values.len() as f64,
            ),
            max: hr_values.iter().copied().max().unwrap_or_default(),
        }),
        spo2: (!spo2_values.is_empty()).then(|| Spo2Range {
            min: spo2_values.iter().copied().min().unwrap_or_default(),
            avg: rounded(
                spo2_values.iter().sum::<i64>() as f64 / spo2_values.len() as f64,
            ),
        }),
        breath_rate: None,
        hrv: None,
        stages,
        notes: vec![
            "Only light and deep spans were available for this night, with no score or efficiency."
                .to_owned(),
            "The watch had no detailed record for this night, so only the start and end times were used."
                .to_owned(),
        ],
    })
}

fn stage_label(code: i64, source: &str) -> String {
    if source == "basic" {
        return match code {
            6 => "Light".to_owned(),
            7 => "Deep".to_owned(),
            other => format!("Stage {other}"),
        };
    }
    // The dictionary's stage numbers are 1 light, 2 REM, 3 deep, 4 awake, 5 nap.
    match code {
        1 => "Light".to_owned(),
        2 => "REM".to_owned(),
        3 => "Deep".to_owned(),
        4 => "Awake".to_owned(),
        5 => "Nap".to_owned(),
        other => format!("Stage {other}"),
    }
}

/// One TruSleep night from the durable store.
fn dictionary_nights(database: &Database, device: &str) -> CommandResult<Vec<SleepNight>> {
    Ok(database
        .truesleep_nights(device)?
        .iter()
        .map(dictionary_night)
        .collect())
}

fn dictionary_night(night: &TruSleepNight) -> SleepNight {
    let score = night
        .summary
        .get("sleepScore")
        .and_then(Value::as_i64)
        .filter(|score| *score >= 0);
    let efficiency = night
        .summary
        .get("sleepEfficiency")
        .and_then(Value::as_i64)
        .filter(|value| *value >= 0);
    let stages: Vec<SleepStageRun> = night
        .stages
        .iter()
        .map(|stage| SleepStageRun {
            start: time::local_iso(stage.start),
            end: time::local_iso(stage.start + stage.minutes * 60),
            code: stage.status,
            label: stage_label(stage.status, "truSleep"),
        })
        .collect();
    let asleep_minutes = if stages.is_empty() {
        night
            .summary
            .get("deepPart")
            .and_then(Value::as_i64)
            .unwrap_or_default()
            + night
                .summary
                .get("lightPart")
                .and_then(Value::as_i64)
                .unwrap_or_default()
    } else {
        night.stages.iter().map(|stage| stage.minutes).sum()
    };
    SleepNight {
        date: time::local_date(night.start - NIGHT_SHIFT_SECONDS),
        score,
        efficiency,
        asleep_minutes,
        bed_time: time::local_iso(night.start),
        wake_time: time::local_iso(night.end),
        source: "dictionary".to_owned(),
        stage_source: "truSleep".to_owned(),
        awake_minutes: ((night.end - night.start).div_euclid(60) - asleep_minutes).max(0),
        latency_minutes: 0,
        resting_hr: None,
        spo2: None,
        breath_rate: None,
        hrv: None,
        stages,
        notes: vec![
            "The night comes from the watch's detailed sleep file.".to_owned(),
            "Stages are named from this file's numbers: light, REM, deep, awake and nap."
                .to_owned(),
        ],
    }
}

/* ---------------------------------------------------------------- stress */

/// One stress interval from `rrisqi_data.bin`.
#[derive(Debug, Clone, Copy)]
struct StressSpan {
    start: i64,
    end: i64,
    score: u8,
}

fn stress_entries(
    database: &Database,
    device: &str,
    start: i64,
    end: i64,
) -> CommandResult<Vec<StressSpan>> {
    Ok(database
        .stress_intervals(device, start, end)?
        .into_iter()
        .map(|entry| StressSpan {
            start: entry.start,
            end: entry.end,
            score: u8::try_from(entry.score).unwrap_or(u8::MAX),
        })
        .collect())
}

#[derive(Debug, Clone, Copy)]
struct StressSummary {
    avg: i64,
    max: i64,
    level: StressLevel,
}

fn day_stress(entries: &[StressSpan], start: i64, end: i64) -> Option<StressSummary> {
    let scores: Vec<u8> = entries
        .iter()
        .filter(|entry| entry.end > start && entry.start < end)
        .map(|entry| entry.score)
        .collect();
    if scores.is_empty() {
        return None;
    }
    let avg =
        rounded(scores.iter().map(|score| f64::from(*score)).sum::<f64>() / scores.len() as f64);
    Some(StressSummary {
        avg,
        max: i64::from(scores.iter().copied().max().unwrap_or_default()),
        level: match avg {
            value if value < 30 => StressLevel::Low,
            value if value < 60 => StressLevel::Normal,
            _ => StressLevel::High,
        },
    })
}

/* --------------------------------------------------------------- workouts */

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkoutsDoc {
    workouts: Vec<WorkoutDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkoutDoc {
    number: i64,
    summary: Option<RawWorkoutSummary>,
    #[serde(default)]
    has_trajectory_file: bool,
    #[serde(default)]
    data: Option<Vec<huabridge_proto::codec::workout::SamplePage>>,
    #[serde(default)]
    sections: Option<Vec<huabridge_proto::codec::workout::Section>>,
}

fn workout_docs(cache: &AreaCache) -> CommandResult<Vec<WorkoutDoc>> {
    let Some(value) = cached(cache, "workouts")? else {
        return Ok(Vec::new());
    };
    let doc: WorkoutsDoc = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "workouts".to_owned(),
        detail: error.to_string(),
    })?;
    Ok(doc.workouts)
}

fn kind_of(summary: &RawWorkoutSummary) -> WorkoutKind {
    match summary.type_name.as_deref().unwrap_or_default() {
        "running" => WorkoutKind::Running,
        "trailRun" => WorkoutKind::TrailRun,
        "indoorRun" => WorkoutKind::IndoorRun,
        "walking" | "indoorWalk" => WorkoutKind::Walking,
        "hiking" | "mountainHike" => WorkoutKind::Hiking,
        "cycling" => WorkoutKind::Cycling,
        "indoorCycle" | "spinning" => WorkoutKind::IndoorCycle,
        "poolSwim" => WorkoutKind::PoolSwim,
        "openWaterSwim" => WorkoutKind::OpenWaterSwim,
        "strengthTraining" => WorkoutKind::StrengthTraining,
        "yoga" => WorkoutKind::Yoga,
        "hiit" => WorkoutKind::Hiit,
        "rowingMachine" => WorkoutKind::RowingMachine,
        "elliptical" => WorkoutKind::Elliptical,
        _ => WorkoutKind::Unknown,
    }
}

fn kind_label(kind: WorkoutKind) -> &'static str {
    match kind {
        WorkoutKind::Running => "Running",
        WorkoutKind::TrailRun => "Trail run",
        WorkoutKind::IndoorRun => "Indoor run",
        WorkoutKind::Walking => "Walking",
        WorkoutKind::Hiking => "Hiking",
        WorkoutKind::Cycling => "Cycling",
        WorkoutKind::IndoorCycle => "Indoor cycling",
        WorkoutKind::PoolSwim => "Pool swim",
        WorkoutKind::OpenWaterSwim => "Open-water swim",
        WorkoutKind::StrengthTraining => "Strength training",
        WorkoutKind::Yoga => "Yoga",
        WorkoutKind::Hiit => "HIIT",
        WorkoutKind::RowingMachine => "Rowing machine",
        WorkoutKind::Elliptical => "Elliptical",
        WorkoutKind::Unknown => "Unknown",
    }
}

fn is_distance_kind(kind: WorkoutKind) -> bool {
    matches!(
        kind,
        WorkoutKind::Running
            | WorkoutKind::TrailRun
            | WorkoutKind::IndoorRun
            | WorkoutKind::Walking
            | WorkoutKind::Hiking
            | WorkoutKind::Cycling
            | WorkoutKind::IndoorCycle
    )
}

fn samples_of(workout: &WorkoutDoc) -> Vec<huabridge_proto::codec::workout::WorkoutSample> {
    workout
        .data
        .as_ref()
        .map(|pages| {
            pages
                .iter()
                .flat_map(|page| page.samples.iter().cloned())
                .collect()
        })
        .unwrap_or_default()
}

fn average_heart_rate(samples: &[huabridge_proto::codec::workout::WorkoutSample]) -> Option<i64> {
    let values: Vec<i64> = samples
        .iter()
        .filter_map(|sample| sample.heart_rate)
        .collect();
    (!values.is_empty()).then(|| rounded(values.iter().sum::<i64>() as f64 / values.len() as f64))
}

fn summary_of(workout: &WorkoutDoc) -> WorkoutSummary {
    let summary = workout.summary.clone().unwrap_or_default();
    summary_from(&summary, &samples_of(workout), workout.has_trajectory_file)
}

fn summary_from(
    summary: &RawWorkoutSummary,
    samples: &[RawWorkoutSample],
    has_trajectory_file: bool,
) -> WorkoutSummary {
    let kind = kind_of(summary);
    let start = summary.start.unwrap_or_default();
    let duration = summary
        .duration_seconds
        .or_else(|| {
            summary
                .end
                .zip(summary.start)
                .map(|(end, start)| end - start)
        })
        .unwrap_or_default();
    let distance = summary.distance_meters.unwrap_or_default();
    let pace = (distance > 0 && duration > 0 && is_distance_kind(kind))
        .then(|| (duration * 1000).div_euclid(distance));
    WorkoutSummary {
        id: summary.number.unwrap_or_default().to_string(),
        number: summary.number.unwrap_or_default(),
        kind,
        kind_label: kind_label(kind).to_owned(),
        start: time::local_iso(start),
        duration_seconds: duration,
        distance_meters: distance,
        elevation_gain_meters: summary.elevation_gain_meters,
        kcal: summary.calories.unwrap_or_default(),
        avg_heart_rate: average_heart_rate(samples),
        max_heart_rate: summary.max_heart_rate,
        min_heart_rate: summary.min_heart_rate,
        pace_seconds_per_km: pace,
        vo2_max: summary.vo2_max_ml_kg_min,
        max_met: summary.max_met,
        load: summary.workout_load,
        aerobic_te: summary.training_effect_aerobic,
        anaerobic_te: summary.training_effect_anaerobic,
        has_route: has_trajectory_file,
    }
}

/// The workout list, newest first.
///
/// # Errors
///
/// A cache or store error.
pub fn workouts(cache: &AreaCache) -> CommandResult<Vec<WorkoutSummary>> {
    Ok(workout_rows(&workout_docs(cache)?))
}

/// Builds the list rows from raw workout documents.
fn workout_rows(docs: &[WorkoutDoc]) -> Vec<WorkoutSummary> {
    let mut rows: Vec<WorkoutSummary> = docs
        .iter()
        .filter(|workout| workout.summary.is_some())
        .map(summary_of)
        .collect();
    rows.sort_by(|left, right| right.start.cmp(&left.start));
    rows
}

/// The durable workout list, newest first.
///
/// Reads the stored summaries and samples, so a later, narrower sync no longer shrinks the list.
/// The raw `workouts` document is only a fallback for a store that has no workout rows yet.
///
/// # Errors
///
/// A store error, or a cache error while importing the legacy documents.
pub fn workouts_durable(
    database: &Database,
    cache: &AreaCache,
    device: &str,
) -> CommandResult<Vec<WorkoutSummary>> {
    ensure_durable_documents(database, cache, device)?;
    let summaries = database.workout_summaries(device)?;
    if summaries.is_empty() {
        return Ok(workout_rows(&workout_docs(cache).unwrap_or_default()));
    }
    let docs = workout_docs(cache).unwrap_or_default();
    let mut rows = Vec::with_capacity(summaries.len());
    for summary in &summaries {
        let number = summary.number.unwrap_or_default();
        let doc = docs.iter().find(|doc| doc.number == number);
        let stored = database.workout_detail(device, number).ok().flatten();
        let samples = stored
            .as_ref()
            .map(|detail| detail.samples.clone())
            .filter(|samples| !samples.is_empty())
            .or_else(|| doc.map(samples_of))
            .unwrap_or_default();
        let has_route = stored
            .as_ref()
            .and_then(|detail| detail.has_trajectory_file)
            .unwrap_or(false)
            || stored
                .as_ref()
                .is_some_and(|detail| !detail.gps.is_empty() || !detail.pdr.is_empty())
            || doc.is_some_and(|doc| doc.has_trajectory_file);
        rows.push(summary_from(summary, &samples, has_route));
    }
    rows.sort_by(|left, right| right.start.cmp(&left.start));
    Ok(rows)
}

/// One workout with the series the detail screen derives from.
///
/// # Errors
///
/// A cache or store error.
pub fn workout_detail(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    id: &str,
) -> CommandResult<WorkoutDetailPayload> {
    ensure_durable_documents(database, cache, device)?;
    let Ok(number) = id.parse::<i64>() else {
        return Ok(empty_workout());
    };
    let docs = workout_docs(cache).unwrap_or_default();
    let doc = docs.iter().find(|workout| workout.number == number);
    let stored = database.workout_detail(device, number)?;
    if stored.is_none() && doc.is_none() {
        return Ok(empty_workout());
    }
    let summary_raw = stored
        .as_ref()
        .map(|detail| detail.summary.clone())
        .or_else(|| doc.and_then(|doc| doc.summary.clone()))
        .unwrap_or_default();
    let samples = stored
        .as_ref()
        .map(|detail| detail.samples.clone())
        .filter(|samples| !samples.is_empty())
        .or_else(|| doc.map(samples_of))
        .unwrap_or_default();
    let stored_sections = stored
        .as_ref()
        .map(|detail| detail.sections.clone())
        .filter(|sections| !sections.is_empty())
        .or_else(|| doc.and_then(|doc| doc.sections.clone()))
        .unwrap_or_default();
    let has_trajectory_file = stored
        .as_ref()
        .and_then(|detail| detail.has_trajectory_file)
        .unwrap_or(false)
        || stored
            .as_ref()
            .is_some_and(|detail| !detail.gps.is_empty() || !detail.pdr.is_empty())
        || doc.is_some_and(|doc| doc.has_trajectory_file);
    let export = workout_export_availability(
        &summary_raw,
        &samples,
        &stored_sections,
        stored
            .as_ref()
            .map_or(&[][..], |detail| detail.gps.as_slice()),
    );
    let summary = summary_from(&summary_raw, &samples, has_trajectory_file);
    let start = summary_raw.start.unwrap_or_default();
    let samples: Vec<WorkoutSample> = samples
        .into_iter()
        .map(|sample| WorkoutSample {
            t: sample.t - start,
            heart_rate: sample.heart_rate,
            speed_mps: sample.speed_meters_per_second,
            altitude_meters: sample.altitude_meters,
            cadence: sample.step_rate.or(sample.cadence),
        })
        .collect();
    let route: Vec<GeoPoint> = stored
        .as_ref()
        .map(|detail| {
            detail
                .gps
                .iter()
                .map(|point| GeoPoint {
                    lat: point.latitude,
                    lon: point.longitude,
                    t: point.t - start,
                })
                .collect()
        })
        .unwrap_or_default();
    let sections: Vec<WorkoutSection> = stored_sections
        .iter()
        .enumerate()
        .map(|(index, section)| WorkoutSection {
            index: u32::try_from(index + 1).unwrap_or(u32::MAX),
            label: section_label(index),
            seconds: section.time.unwrap_or_default(),
            distance_meters: section.distance,
            avg_heart_rate: section.heart_rate,
        })
        .collect();
    let elevation = summary_raw
        .elevation_gain_meters
        .zip(summary_raw.elevation_loss_meters)
        .map(|(gain, loss)| WorkoutElevation {
            gain_meters: gain,
            loss_meters: loss,
            min_meters: summary_raw.min_altitude_meters.unwrap_or_default(),
            max_meters: summary_raw.max_altitude_meters.unwrap_or_default(),
        });
    let mut summaries = database.workout_summaries(device)?;
    if summaries.is_empty() {
        summaries = docs
            .iter()
            .filter_map(|workout| workout.summary.clone())
            .collect();
    }
    let (vo2_baseline, hr_baseline) = baselines(&summaries, &summary);
    let mut notes = Vec::new();
    if summary.vo2_max.is_some() {
        notes.push(
            "VO₂max is derived from the maximum MET the watch recorded (maxMET × 3.5 ÷ 65536)."
                .to_owned(),
        );
    }
    if route.is_empty() && has_trajectory_file {
        notes.push("The watch announced a track, but no GPS points were stored for it.".to_owned());
    }
    if samples.is_empty() {
        notes.push("The sample series was not read for this session.".to_owned());
    }
    Ok(WorkoutDetailPayload {
        summary,
        samples,
        route,
        sections,
        elevation,
        vo2_max_baseline: vo2_baseline,
        hr_max_baseline: hr_baseline,
        export,
        notes,
    })
}

/// Which export formats can represent the stored workout without inventing a measurement.
fn workout_export_availability(
    summary: &RawWorkoutSummary,
    samples: &[RawWorkoutSample],
    sections: &[Section],
    gps: &[GpsPoint],
) -> WorkoutExportAvailability {
    let tcx_reason = tcx_preflight(summary, samples, sections, gps).err();
    WorkoutExportAvailability {
        gpx: gpx_available(gps),
        tcx: tcx_reason.is_none(),
        tcx_reason: tcx_reason.map(|issue| issue.reason().to_owned()),
    }
}

fn section_label(index: usize) -> String {
    format!("Section {}", index + 1)
}

fn baselines(
    summaries: &[RawWorkoutSummary],
    summary: &WorkoutSummary,
) -> (Option<f64>, Option<i64>) {
    let mut same_kind: Vec<f64> = summaries
        .iter()
        .filter(|raw| kind_of(raw) == summary.kind)
        .filter_map(|raw| raw.vo2_max_ml_kg_min)
        .collect();
    same_kind.sort_by(|left, right| left.total_cmp(right));
    let baseline = if same_kind.is_empty() {
        None
    } else {
        let middle = same_kind.len() / 2;
        Some(if same_kind.len().is_multiple_of(2) {
            (same_kind[middle - 1] + same_kind[middle]) / 2.0
        } else {
            same_kind[middle]
        })
    };
    let hr = summaries.iter().filter_map(|raw| raw.max_heart_rate).max();
    (baseline, hr)
}

fn empty_workout() -> WorkoutDetailPayload {
    WorkoutDetailPayload {
        summary: WorkoutSummary {
            id: "0".to_owned(),
            number: 0,
            kind: WorkoutKind::Unknown,
            kind_label: "Unknown".to_owned(),
            start: time::now_iso(),
            duration_seconds: 0,
            distance_meters: 0,
            elevation_gain_meters: None,
            kcal: 0,
            avg_heart_rate: None,
            max_heart_rate: None,
            min_heart_rate: None,
            pace_seconds_per_km: None,
            vo2_max: None,
            max_met: None,
            load: None,
            aerobic_te: None,
            anaerobic_te: None,
            has_route: false,
        },
        samples: Vec::new(),
        route: Vec::new(),
        sections: Vec::new(),
        elevation: None,
        vo2_max_baseline: None,
        hr_max_baseline: None,
        export: WorkoutExportAvailability {
            gpx: false,
            tcx: false,
            tcx_reason: Some("no workout with that id is stored".to_owned()),
        },
        notes: vec!["No workout with that id is stored.".to_owned()],
    }
}

/* ------------------------------------------------------------------ device */

fn device_battery(cache: &AreaCache) -> CommandResult<Option<(u32, bool)>> {
    let Some(value) = cached(cache, "device")? else {
        return Ok(None);
    };
    let level = value
        .get("battery")
        .and_then(|battery| battery.get("level"))
        .and_then(Value::as_u64)
        .and_then(|level| u32::try_from(level).ok());
    let charging = value
        .get("battery")
        .and_then(|battery| battery.get("componentStatus"))
        .and_then(Value::as_array)
        .is_some_and(|status| status.iter().any(|value| value.as_u64() == Some(1)));
    Ok(level.map(|level| (level, charging)))
}

/// The Device and Watch-settings screens' data.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first device sync, or a cache error.
pub fn device_info(
    database: &Database,
    cache: &AreaCache,
    device: &str,
    device_name: &str,
) -> CommandResult<DeviceInfo> {
    let value = require_cached(cache, "device")?;
    let product = value.get("productInformation").cloned().unwrap_or_default();
    let battery = device_battery(cache)?;
    let stored = database.device(device)?;
    let watchfaces = watchfaces(cache)?;
    let apps = apps(cache)?;
    let music = music(cache)?;
    let contacts = contacts(cache)?;
    let alarms = alarms(cache)?;
    let capabilities = cached(cache, "capabilities")?.unwrap_or_default();
    let service_count = capabilities
        .get("services")
        .and_then(Value::as_array)
        .map_or(0, |services| services.len() as u32);
    let expanded = expanded_map(&capabilities);
    let read_at = time::now_iso();
    let model = stored
        .as_ref()
        .and_then(|record| record.model.clone())
        .or_else(|| text(&product, "productModel"))
        .unwrap_or_else(|| device_name.to_owned());
    let serial = stored
        .as_ref()
        .and_then(|record| record.serial.clone())
        .or_else(|| text(&product, "serialNumber"))
        .unwrap_or_default();
    let settings = settings_groups(&product, &watchfaces, &apps, &contacts, &alarms, &expanded);
    Ok(DeviceInfo {
        device_id: device.to_owned(),
        product_model: model,
        firmware: text(&product, "softwareVersion").unwrap_or_default(),
        hardware: text(&product, "hardwareVersion").unwrap_or_default(),
        package_name: text(&product, "packageName").unwrap_or_default(),
        region: region_name(
            product
                .get("regionCode")
                .and_then(Value::as_u64)
                .unwrap_or_default(),
        ),
        serial_masked: time::mask_serial(&serial),
        battery_percent: battery.map(|(level, _)| level),
        charging: battery.is_some_and(|(_, charging)| charging),
        service_count,
        watchfaces,
        apps,
        music,
        contacts,
        alarms,
        smart_alarm_supported: false,
        wear_status: "Read-only model; wear status is not interpreted".to_owned(),
        settings,
        read_at,
    })
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn region_name(code: u64) -> String {
    match code {
        1 => "Europe".to_owned(),
        0 => "Not reported".to_owned(),
        other => format!("Region {other}"),
    }
}

pub(crate) fn watchfaces(cache: &AreaCache) -> CommandResult<Vec<WatchfaceInfo>> {
    let Some(value) = cached(cache, "watchfaces")? else {
        return Ok(Vec::new());
    };
    let read: WatchfacesRead =
        serde_json::from_value(value).map_err(|error| CommandError::Cache {
            area: "watchfaces".to_owned(),
            detail: error.to_string(),
        })?;
    Ok(watchface_infos(&read))
}

/// Maps one `27` read to the screen's rows.
///
/// The flags come from tag `05`; tag `07` (`expandedType`) is a different field and must not be
/// read as a family flag (`docs/data/watchfaces.md`). Shared with the manage command so its
/// post-operation list is built exactly like a cached read.
pub(crate) fn watchface_infos(read: &WatchfacesRead) -> Vec<WatchfaceInfo> {
    let names = read.names.clone().unwrap_or_default();
    read.faces
        .iter()
        .map(|face| {
            let file_name = face.file_name.clone().unwrap_or_default();
            let name = names.get(&file_name).cloned().unwrap_or_else(|| {
                if file_name.is_empty() {
                    "Unnamed face".to_owned()
                } else {
                    file_name.clone()
                }
            });
            let type_byte = face.r#type.unwrap_or(0);
            let active = type_byte & 0x01 != 0;
            let factory = type_byte & 0x02 != 0;
            let editable = type_byte & 0x08 != 0;
            let video = type_byte & 0x10 != 0;
            let photo = type_byte & 0x20 != 0;
            let trial = type_byte & 0x40 != 0;
            let kaleidoscope = type_byte & 0x80 != 0;
            let kind = if trial {
                WatchfaceKind::Trial
            } else if video {
                WatchfaceKind::Video
            } else if photo {
                WatchfaceKind::Photo
            } else if editable {
                WatchfaceKind::Editable
            } else if factory {
                WatchfaceKind::Factory
            } else {
                WatchfaceKind::Other
            };
            WatchfaceInfo {
                name,
                file_name,
                current: active,
                active,
                version: face.version.clone().unwrap_or_default(),
                factory,
                editable,
                photo,
                video,
                trial,
                kaleidoscope,
                kind,
            }
        })
        .collect()
}

fn apps(cache: &AreaCache) -> CommandResult<Vec<WatchAppInfo>> {
    let Some(value) = cached(cache, "apps")? else {
        return Ok(Vec::new());
    };
    let read: AppsRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "apps".to_owned(),
        detail: error.to_string(),
    })?;
    Ok(read
        .apps
        .into_iter()
        .map(|app| WatchAppInfo {
            name: app
                .name
                .or(app.package)
                .unwrap_or_else(|| "Unnamed".to_owned()),
            version: app.version.unwrap_or_default(),
            size_kb: i64::try_from(app.size.unwrap_or_default() / 1024).unwrap_or_default(),
        })
        .collect())
}

fn music(cache: &AreaCache) -> CommandResult<MusicStorage> {
    let Some(value) = cached(cache, "music")? else {
        return Ok(MusicStorage {
            tracks: 0,
            playlists: Vec::new(),
            available_space_mb: 0,
        });
    };
    let read: MusicRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "music".to_owned(),
        detail: error.to_string(),
    })?;
    Ok(MusicStorage {
        tracks: u32::try_from(read.tracks.len()).unwrap_or(u32::MAX),
        playlists: read
            .playlists
            .into_iter()
            .map(|playlist| PlaylistInfo {
                id: playlist.id.and_then(|value| i64::try_from(value).ok()),
                name: playlist.name.unwrap_or_else(|| "Playlist".to_owned()),
                tracks: u32::try_from(playlist.frame_count.unwrap_or_default()).unwrap_or(u32::MAX),
            })
            .collect(),
        // The `25/04` tag `02` value is already megabytes.
        available_space_mb: i64::try_from(read.capabilities.available_space.unwrap_or_default())
            .unwrap_or_default(),
    })
}

/// The Music screen's data: capabilities, tracks and playlists.
///
/// `synced` distinguishes "the music area was never read" from "the watch stores nothing", because
/// the Fit 4 legitimately reports zero tracks. `read_at` is the area document's write time (the
/// last successful read), never the time of this query; empty means the filesystem did not report
/// one. `incomplete` means the codec stopped at its page cap, so `tracks` is a prefix.
///
/// # Errors
///
/// A cache read or parse failure.
pub fn music_library(cache: &AreaCache) -> CommandResult<MusicLibrary> {
    let Some(value) = cached(cache, "music")? else {
        return Ok(MusicLibrary {
            tracks: Vec::new(),
            playlists: Vec::new(),
            formats: Vec::new(),
            max_tracks: None,
            available_space_mb: None,
            frame_count: 0,
            synced: false,
            read_at: String::new(),
            incomplete: false,
        });
    };
    let read_at = cache
        .modified("music")
        .map(time::local_iso_millis)
        .unwrap_or_default();
    let read: MusicRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "music".to_owned(),
        detail: error.to_string(),
    })?;
    let MusicRead {
        capabilities,
        frame_count,
        tracks,
        playlists,
        pages_truncated,
    } = read;
    Ok(MusicLibrary {
        tracks: tracks
            .into_iter()
            .map(|track| MusicTrackInfo {
                index: track.index.and_then(|value| i64::try_from(value).ok()),
                title: track.title.unwrap_or_default(),
                artist: track.artist.unwrap_or_default(),
                file: track.file.unwrap_or_default(),
            })
            .collect(),
        playlists: playlists
            .into_iter()
            .map(|playlist| PlaylistInfo {
                id: playlist.id.and_then(|value| i64::try_from(value).ok()),
                name: playlist.name.unwrap_or_else(|| "Playlist".to_owned()),
                tracks: u32::try_from(playlist.frame_count.unwrap_or_default()).unwrap_or(u32::MAX),
            })
            .collect(),
        formats: capabilities.formats.unwrap_or_default(),
        max_tracks: capabilities
            .max_music_count
            .and_then(|value| i64::try_from(value).ok()),
        available_space_mb: capabilities
            .available_space
            .and_then(|value| i64::try_from(value).ok()),
        frame_count: i64::try_from(frame_count).unwrap_or(i64::MAX),
        synced: true,
        read_at,
        incomplete: pages_truncated,
    })
}

fn contacts(cache: &AreaCache) -> CommandResult<ContactsInfo> {
    let Some(value) = cached(cache, "contacts")? else {
        return Ok(ContactsInfo {
            supported: false,
            capacity: None,
        });
    };
    let read: ContactCapacity =
        serde_json::from_value(value).map_err(|error| CommandError::Cache {
            area: "contacts".to_owned(),
            detail: error.to_string(),
        })?;
    Ok(ContactsInfo {
        supported: true,
        capacity: read
            .max_contacts
            .and_then(|value| i64::try_from(value).ok()),
    })
}

pub(crate) fn alarms(cache: &AreaCache) -> CommandResult<Vec<AlarmInfo>> {
    let Some(value) = cached(cache, "alarms")? else {
        return Ok(Vec::new());
    };
    let read: AlarmsRead = serde_json::from_value(value).map_err(|error| CommandError::Cache {
        area: "alarms".to_owned(),
        detail: error.to_string(),
    })?;
    Ok(alarm_infos(&read))
}

/// Maps a decoded alarm document to the rows the Settings screen shows.
#[must_use]
pub(crate) fn alarm_infos(read: &AlarmsRead) -> Vec<AlarmInfo> {
    read.event_alarms
        .as_deref()
        .unwrap_or_default()
        .iter()
        .cloned()
        .filter_map(alarm_row)
        .collect()
}

fn alarm_row(alarm: EventAlarm) -> Option<AlarmInfo> {
    Some(AlarmInfo {
        index: u32::try_from(alarm.index?).unwrap_or_default(),
        enabled: alarm.enabled.unwrap_or(false),
        hour: u32::try_from(alarm.hour?).ok()?,
        minute: u32::try_from(alarm.minute?).ok()?,
        repeat_days: repeat_days(alarm.repeat.unwrap_or_default()),
        name: alarm.name.unwrap_or_default(),
    })
}

/// Alarm repeat mask: bit 0 is Monday, per `docs/data/other.md` and
/// `huabridge_proto::codec::alarms::repeat_day_numbers`.
fn repeat_days(mask: u64) -> Vec<u32> {
    huabridge_proto::codec::alarms::repeat_day_numbers(mask)
        .into_iter()
        .map(u32::from)
        .collect()
}

/// The repeat days in the Settings row and next-alarm copy.
fn repeat_label(days: &[u32]) -> String {
    match days {
        [] => "once".to_owned(),
        [1, 2, 3, 4, 5] => "weekdays".to_owned(),
        [6, 7] => "weekends".to_owned(),
        [1, 2, 3, 4, 5, 6, 7] => "every day".to_owned(),
        _ => {
            const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
            days.iter()
                .filter_map(|day| {
                    usize::try_from(*day)
                        .ok()
                        .and_then(|day| day.checked_sub(1))
                        .and_then(|day| NAMES.get(day))
                })
                .copied()
                .collect::<Vec<_>>()
                .join(", ")
        }
    }
}

fn settings_groups(
    product: &Value,
    watchfaces: &[WatchfaceInfo],
    apps: &[WatchAppInfo],
    contacts: &ContactsInfo,
    alarms: &[AlarmInfo],
    expanded: &BTreeMap<String, bool>,
) -> Vec<WatchSettingGroup> {
    let device = |label: &str, value: String| WatchSettingRow {
        label: label.to_owned(),
        value,
        hint: None,
    };
    vec![
        WatchSettingGroup {
            id: "connection".to_owned(),
            title: "Connection".to_owned(),
            description: "Read from the watch; this screen does not change these values."
                .to_owned(),
            rows: vec![
                device(
                    "Product model",
                    text(product, "productModel").unwrap_or_else(|| "Not reported".to_owned()),
                ),
                device(
                    "Firmware",
                    text(product, "softwareVersion").unwrap_or_else(|| "Not reported".to_owned()),
                ),
                device(
                    "Hardware",
                    text(product, "hardwareVersion").unwrap_or_else(|| "Not reported".to_owned()),
                ),
                device("Alarms", format!("{} stored", alarms.len())),
            ],
        },
        WatchSettingGroup {
            id: "alarms".to_owned(),
            title: "Alarms".to_owned(),
            description:
                "Event alarms read from the watch. The repeat mask is shown as the days it sets."
                    .to_owned(),
            rows: if alarms.is_empty() {
                vec![device("Event alarms", "None stored".to_owned())]
            } else {
                alarms
                    .iter()
                    .map(|alarm| WatchSettingRow {
                        label: if alarm.name.is_empty() {
                            format!("Alarm {}", alarm.index + 1)
                        } else {
                            alarm.name.clone()
                        },
                        value: format!(
                            "{}, {:02}:{:02}, {}",
                            if alarm.enabled { "On" } else { "Off" },
                            alarm.hour,
                            alarm.minute,
                            repeat_label(&alarm.repeat_days)
                        ),
                        hint: None,
                    })
                    .collect()
            },
        },
        WatchSettingGroup {
            id: "display".to_owned(),
            title: "Display".to_owned(),
            description: "Watchfaces and screen parameters.".to_owned(),
            rows: vec![
                device("Installed watchfaces", format!("{}", watchfaces.len())),
                device("Current face", "Not reported by this read".to_owned()),
            ],
        },
        WatchSettingGroup {
            id: "sleep".to_owned(),
            title: "Sleep and sensors".to_owned(),
            description: "What the watch reports; thresholds cannot be read.".to_owned(),
            rows: vec![
                device("Sleep stages", "On".to_owned()),
                device(
                    "Blood oxygen",
                    if expanded.get("spo2").copied().unwrap_or(true) {
                        "Spot readings only".to_owned()
                    } else {
                        "Not advertised".to_owned()
                    },
                ),
                device("Skin temperature", flag_row(expanded, "temperature")),
            ],
        },
        WatchSettingGroup {
            id: "apps".to_owned(),
            title: "Apps and contacts".to_owned(),
            description: "On-watch storage, not the phone's library. Music has its own screen."
                .to_owned(),
            rows: vec![
                device("Apps", format!("{} installed", apps.len())),
                device(
                    "Contacts",
                    if contacts.supported {
                        format!(
                            "{} contacts",
                            contacts.capacity.map_or_else(
                                || "capacity unknown".to_owned(),
                                |value| value.to_string()
                            )
                        )
                    } else {
                        "Not supported by this watch".to_owned()
                    },
                ),
            ],
        },
    ]
}

fn flag_row(expanded: &BTreeMap<String, bool>, key: &str) -> String {
    if expanded.get(key).copied().unwrap_or(false) {
        "Advertised".to_owned()
    } else {
        "Not advertised".to_owned()
    }
}

/* ------------------------------------------------------------ capabilities */

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CapabilitiesDoc {
    #[serde(default)]
    services: Vec<ServiceDoc>,
    #[serde(default)]
    expanded_capabilities: BTreeMap<String, bool>,
    #[serde(default)]
    areas: BTreeMap<String, AreaAvailabilityDoc>,
}

#[derive(Debug, Deserialize)]
struct ServiceDoc {
    id: String,
    name: String,
    #[serde(default)]
    commands: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct AreaAvailabilityDoc {
    supported: bool,
    reason: String,
}

fn expanded_map(value: &Value) -> BTreeMap<String, bool> {
    value
        .get("expandedCapabilities")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(key, value)| Some((key.clone(), value.as_bool()?)))
                .collect()
        })
        .unwrap_or_default()
}

/// The capability screen's rows, services and documented bits.
///
/// # Errors
///
/// [`CommandError::NotRead`] before the first capability read, or a cache error.
pub fn capability_report(cache: &AreaCache) -> CommandResult<CapabilityReport> {
    let value = require_cached(cache, "capabilities")?;
    let doc: CapabilitiesDoc =
        serde_json::from_value(value).map_err(|error| CommandError::Cache {
            area: "capabilities".to_owned(),
            detail: error.to_string(),
        })?;
    let mut rows = Vec::new();
    for (area, availability) in &doc.areas {
        rows.push(CapabilityRow {
            id: area.clone(),
            label: time::area_label(area).to_owned(),
            gate: availability.reason.clone(),
            status: if availability.supported {
                CapabilityStatus::Supported
            } else {
                CapabilityStatus::NotSupported
            },
            note: if availability.supported {
                "The watch advertises the gate this area needs.".to_owned()
            } else {
                "The watch does not advertise this area's gate.".to_owned()
            },
        });
    }
    for (name, label, bit) in [
        ("ecg", "ECG", 106u16),
        ("temperature", "Skin temperature", 29),
        ("hrv", "Heart-rate variability", 235),
        ("emotion", "Emotion", 206),
        ("sleepApnea", "Sleep apnea", 107),
        ("arrhythmia", "Arrhythmia", 113),
        ("dualSocket", "Dual RFCOMM channel", 56),
        // The two bits that gate the files area's sleep reads. They used to live in the Device
        // screen's separate "Expanded capabilities" panel; the rows are the same facts.
        ("dictSleepSync", "Dictionary sleep sync", 143),
        ("bedTime", "Bed-time support", 199),
    ] {
        let set = doc
            .expanded_capabilities
            .get(name)
            .copied()
            .unwrap_or(false);
        rows.push(CapabilityRow {
            id: format!("expanded-{name}"),
            label: label.to_owned(),
            gate: format!("expanded bit {bit}"),
            status: if set {
                CapabilityStatus::NotVerified
            } else {
                CapabilityStatus::NotSupported
            },
            note: if set {
                "Advertised, but no read of this feature has returned data.".to_owned()
            } else {
                "The watch leaves this bit clear.".to_owned()
            },
        });
    }
    rows.sort_by(|left, right| left.id.cmp(&right.id));
    let services = doc
        .services
        .into_iter()
        .map(|service| ServiceInfo {
            id: service.id,
            name: service.name,
            commands: u32::try_from(service.commands.len()).unwrap_or(u32::MAX),
        })
        .collect();
    let expanded_bits = [
        ("sleep apnea", 107u16),
        ("dictionary sleep sync", 143),
        ("bed-time support", 199),
        ("emotion", 206),
        ("HRV", 235),
        ("skin temperature", 29),
        ("ECG", 106),
        ("dual RFCOMM channel", 56),
    ]
    .into_iter()
    .map(|(name, bit)| ExpandedBit {
        bit,
        name: name.to_owned(),
        set: expanded_bit_set(&doc.expanded_capabilities, bit),
    })
    .collect();
    Ok(CapabilityReport {
        rows,
        services,
        expanded_bits,
        read_at: time::now_iso(),
    })
}

fn expanded_bit_set(expanded: &BTreeMap<String, bool>, bit: u16) -> bool {
    let key = match bit {
        29 => "temperature",
        56 => "dualSocket",
        106 => "ecg",
        107 => "sleepApnea",
        143 => "dictSleepSync",
        199 => "bedTime",
        206 => "emotion",
        235 => "hrv",
        _ => return false,
    };
    expanded.get(key).copied().unwrap_or(false)
}

/* -------------------------------------------------------------------- misc */

/// The stored sync history, newest first.
#[must_use]
pub fn sync_log(cache: &AreaCache, limit: usize) -> Vec<SyncRun> {
    let mut runs = cache.sync_log();
    if limit > 0 {
        runs.truncate(limit);
    }
    runs
}

/// The last finished run of every area, in `Area::ALL` order.
///
/// Comes from the store's `sync_runs` table rather than the per-device log, so an area that was
/// read long before the last twenty runs still reports its outcome. The sleep and workouts empty
/// states use it to say whether the area was ever synced.
///
/// # Errors
///
/// A store error.
pub fn area_sync_status(database: &Database, device: &str) -> CommandResult<Vec<AreaSyncStatus>> {
    let mut rows = Vec::with_capacity(Area::ALL.len());
    for area in Area::ALL {
        let last = database.last_sync(device, area)?;
        // A later failed run must not erase the evidence that an earlier one read the area.
        let last_ok = database.last_ok_sync(device, area)?;
        let message = last.as_ref().and_then(|run| run.message.clone());
        rows.push(AreaSyncStatus {
            area: area.name().to_owned(),
            label: time::area_label(area.name()).to_owned(),
            finished_at: last
                .as_ref()
                .and_then(|run| run.finished_at)
                .map(time::local_iso),
            outcome: last.as_ref().map(|run| run.outcome.as_str().to_owned()),
            records: last.as_ref().and_then(|run| run.record_count),
            // The stop and the capability gate both store `skipped`; only the message tells them
            // apart, and it is the fetcher's own constant, not user prose.
            not_read: message.as_deref() == Some(huabridge_session::fetch::UNREACHABLE_AREA_SKIP),
            message,
            last_ok_at: last_ok
                .as_ref()
                .and_then(|run| run.finished_at)
                .map(time::local_iso),
        });
    }
    Ok(rows)
}

/// The durable read status of the sleep and stress sources, in screen order.
///
/// A source with no row is `notSynced` and keeps null timestamps; the three rows are always
/// returned, so the screens do not have to invent a missing state. Status never changes what a
/// sync may skip: that is `source_coverage`, read by `sync::incremental_plan`.
///
/// # Errors
///
/// A store error.
pub fn source_statuses(database: &Database, device: &str) -> CommandResult<Vec<SourceStatus>> {
    const SOURCES: [(&str, &str); 3] = [
        (SOURCE_SLEEP_BASIC, "Basic sleep"),
        (SOURCE_FILES_SLEEP, "Detailed sleep"),
        (SOURCE_STRESS, "Stress"),
    ];
    let mut rows = Vec::with_capacity(SOURCES.len());
    for (source, label) in SOURCES {
        let stored = database.source_status(device, source)?;
        let state = stored
            .as_ref()
            .map_or(SourceState::NotSynced, |status| match status.state {
                StoreSourceState::Ok => SourceState::Ok,
                StoreSourceState::Empty => SourceState::Empty,
                StoreSourceState::Stale => SourceState::Stale,
                StoreSourceState::Unsupported => SourceState::Unsupported,
                StoreSourceState::Unrecognized => SourceState::Unrecognized,
                StoreSourceState::Failed => SourceState::Failed,
                StoreSourceState::NotSynced => SourceState::NotSynced,
            });
        rows.push(SourceStatus {
            source: source.to_owned(),
            label: label.to_owned(),
            state,
            detail: stored.as_ref().and_then(|status| status.detail.clone()),
            origin: stored.as_ref().and_then(|status| status.origin.clone()),
            window_since: stored
                .as_ref()
                .and_then(|status| status.window_since)
                .map(time::local_iso),
            window_until: stored
                .as_ref()
                .and_then(|status| status.window_until)
                .map(time::local_iso),
            attempted_at: stored
                .as_ref()
                .map(|status| time::local_iso(status.attempted_at)),
            last_success_at: stored
                .as_ref()
                .and_then(|status| status.last_success_at)
                .map(time::local_iso),
            last_success_origin: stored
                .as_ref()
                .and_then(|status| status.last_success_origin.clone()),
            last_success_window_since: stored
                .as_ref()
                .and_then(|status| status.last_success_window_since)
                .map(time::local_iso),
            last_success_window_until: stored
                .as_ref()
                .and_then(|status| status.last_success_window_until)
                .map(time::local_iso),
        });
    }
    Ok(rows)
}

/// Where a display name came from.
///
/// The shell only ever renders [`DisplayName::text`]; the source exists so callers can tell a real
/// name from a cosmetic fallback. A cosmetic label must never be written back as the watch's name,
/// and it must never drive a capability or transport decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameSource {
    /// No watch is selected.
    None,
    /// A selected watch with no usable name and no recognized model.
    Generic,
    /// The registry label of a recognized model.
    RegistryModel,
    /// The last name resolved for this same watch.
    LastKnown,
    /// A name the Bluetooth layer reported for this watch.
    Bluetooth,
}

impl NameSource {
    /// True when this name is a real identity worth keeping for the next run.
    #[must_use]
    pub fn persistable(self) -> bool {
        matches!(self, Self::Bluetooth | Self::LastKnown)
    }
}

/// A display name plus the evidence it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayName {
    /// The safe string the shell may show. Never an address, raw or masked.
    pub text: String,
    /// Which source the text came from.
    pub source: NameSource,
}

impl DisplayName {
    /// True when this name may be stored as the watch's last known name.
    #[must_use]
    pub fn persistable(&self) -> bool {
        self.source.persistable()
    }
}

/// The safe name the shell shows for one watch.
///
/// Precedence, highest first:
///
/// 1. a usable Bluetooth name the helper's paired-device list reports for this address;
/// 2. the last known name stored for this same address;
/// 3. the registry label of a recognized model (advertised name, registry display name/id, or a
///    documented hardware model alias such as the Fit 4's `SYA-B19`);
/// 4. `Huawei watch`.
///
/// With no selected address the result is `No watch`. Raw and masked Bluetooth addresses, empty
/// strings, `No watch` and `Huawei watch` are placeholders, never names. A stored product model
/// (`SYA-B19`) is not a name either, but it can resolve to a recognized model label.
#[must_use]
pub fn resolve_device_name(
    paired: Option<&str>,
    stored: Option<&str>,
    model: Option<&str>,
    address: &str,
) -> DisplayName {
    if address.trim().is_empty() {
        return DisplayName {
            text: "No watch".to_owned(),
            source: NameSource::None,
        };
    }
    let model = model.map(str::trim).filter(|model| !model.is_empty());
    let is_model = |name: &str| model.is_some_and(|model| model.eq_ignore_ascii_case(name.trim()));
    if let Some(name) = paired
        .map(str::trim)
        .filter(|name| is_usable_device_name(name) && !is_model(name))
    {
        return DisplayName {
            text: name.to_owned(),
            source: NameSource::Bluetooth,
        };
    }
    if let Some(name) = stored
        .map(str::trim)
        .filter(|name| is_usable_device_name(name) && !is_model(name))
    {
        return DisplayName {
            text: name.to_owned(),
            source: NameSource::LastKnown,
        };
    }
    if let Some(label) = model.and_then(model_label) {
        return DisplayName {
            text: label,
            source: NameSource::RegistryModel,
        };
    }
    DisplayName {
        text: "Huawei watch".to_owned(),
        source: NameSource::Generic,
    }
}

/// [`resolve_device_name`]'s text, for callers that render but never persist an identity.
#[must_use]
pub fn device_name(
    paired: Option<&str>,
    stored: Option<&str>,
    model: Option<&str>,
    address: &str,
) -> String {
    resolve_device_name(paired, stored, model, address).text
}

/// A value that can stand in for a watch name.
///
/// Rejects empty strings, the two placeholder sentences the shell itself writes, and any raw or
/// masked Bluetooth address (`AA:BB:CC:DD:EE:FF`, `AA:BB:CC:xx:xx:xx`). Older builds stored the
/// masked address as a name, so records have to be filtered rather than trusted.
#[must_use]
pub fn is_usable_device_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty()
        && !trimmed.eq_ignore_ascii_case("No watch")
        && !trimmed.eq_ignore_ascii_case("Huawei watch")
        && !is_address_like(trimmed)
}

/// True when a string is the shell's neutral fallback or a registry display label rather than a
/// learned name.
///
/// The registry label is a useful cosmetic fallback when nothing better exists, but it must not
/// replace a name the sidebar already learned for the same watch.
#[must_use]
pub fn is_cosmetic_label(name: &str) -> bool {
    let trimmed = name.trim();
    trimmed.eq_ignore_ascii_case("Huawei watch")
        || Registry::global()
            .entries()
            .iter()
            .any(|entry| entry.profile.display_name.eq_ignore_ascii_case(trimmed))
}

/// True when a string is a raw or masked Bluetooth address rather than a name.
///
/// Accepts the colon and hyphen forms with six two-character groups, each a hex pair or a mask
/// (`xx`, `**`), plus the unseparated twelve-digit form.
#[must_use]
pub fn is_address_like(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.len() == 12
        && trimmed
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        return true;
    }
    [':', '-'].iter().any(|separator| {
        let mut groups = trimmed.split(*separator);
        let count = groups.clone().count();
        count == 6
            && groups.all(|group| {
                group.len() == 2
                    && group.chars().all(|character| {
                        character.is_ascii_hexdigit() || matches!(character, 'x' | 'X' | '*')
                    })
            })
    })
}

/// The registry profile for a stored model string.
///
/// The model inputs the store and the pairing flow hold are not always advertised names:
///
/// - a pair records the profile's display name (`HUAWEI WATCH FIT 4`);
/// - the device document records the hardware product model (`SYA-B19`);
/// - the registry id itself is a valid stored value (`watch-fit-4`).
///
/// All three map back to the registry row without treating the value as a Bluetooth name. This is
/// the one model-resolution table used by both [`model_label`] (display) and
/// `AppState::profile_for` (protocol behaviour), so a name can never show one model while the
/// session runs another.
#[must_use]
pub fn profile_for_model(model: &str) -> Option<huabridge_devices::DeviceProfile> {
    let registry = Registry::global();
    if let Some(profile) = registry.lookup(model) {
        return Some(profile.clone());
    }
    let model = model.trim();
    if let Some(entry) = registry.entries().iter().find(|entry| {
        entry.profile.id.eq_ignore_ascii_case(model)
            || entry.profile.display_name.eq_ignore_ascii_case(model)
    }) {
        return Some(entry.profile.clone());
    }
    // Only documented hardware aliases belong here. `SYA-B19` is the Fit 4's product model in
    // `persist.rs`; it is the one real-watch product code this build has seen.
    const PRODUCT_MODEL_ALIASES: &[(&str, &str)] =
        &[("SYA-B19", "watch-fit-4"), ("Seiya-B19F", "watch-fit-4")];
    PRODUCT_MODEL_ALIASES
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(model))
        .and_then(|(_, id)| {
            registry
                .entries()
                .iter()
                .find(|entry| entry.profile.id == *id)
        })
        .map(|entry| entry.profile.clone())
}

/// The registry label for a recognized model string.
fn model_label(model: &str) -> Option<String> {
    profile_for_model(model).map(|profile| profile.display_name)
}

/// The watch name a live session shows: the registry label, or the advertised name.
#[must_use]
pub fn model_name(device_name: &str) -> String {
    model_label(device_name).unwrap_or_else(|| "Unknown".to_owned())
}

/// The advertised name to pass to the model registry, kept apart from the cosmetic display name.
///
/// Only an address, `No watch`, `Huawei watch` and an empty string are rejected. A genuine
/// Bluetooth name is evidence even when it is identical to a registry label, so callers pass it
/// through; whether it selects a wire profile is decided by the registry's original matching rules.
#[must_use]
pub fn profile_input_name(advertised: Option<&str>, stored: Option<&str>) -> Option<String> {
    [advertised, stored]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|name| is_usable_device_name(name))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use huabridge_proto::codec::sleep::{SleepPeriod, SleepRecord};
    use huabridge_session::fetch::{AreaOutcome, FetchReport};
    use huabridge_store::records::{
        DeviceRecord, DurableBatch, DurableWorkoutDetail, StressInterval, SyncOutcome,
        TruSleepNight, TruSleepStage,
    };
    use huabridge_store::schema::Database;
    use serde_json::json;

    use super::*;
    use crate::persist::{ensure_durable_documents, persist_report};

    const DEVICE: &str = "AA:BB:CC:DD:EE:FF";

    fn period(start: i64, minutes: u16, type_code: i64) -> SleepPeriod {
        SleepPeriod {
            type_name: huabridge_proto::codec::sleep::sleep_type_name(type_code).to_owned(),
            type_code,
            is_sleep: Some(huabridge_proto::codec::sleep::is_sleep(type_code)),
            start,
            start_iso: String::new(),
            minutes,
            end: start + i64::from(minutes) * 60,
            end_iso: String::new(),
        }
    }

    #[test]
    fn the_paired_bluetooth_name_wins_over_the_stored_record_and_the_address() {
        assert_eq!(
            device_name(
                Some("HUAWEI WATCH FIT 4-EXAMPLE"),
                Some("SYA-B19"),
                Some("SYA-B19"),
                DEVICE
            ),
            "HUAWEI WATCH FIT 4-EXAMPLE"
        );
        assert_eq!(
            device_name(None, Some("My Fit 4"), Some("SYA-B19"), DEVICE),
            "My Fit 4"
        );
        assert_eq!(
            device_name(
                Some("HUAWEI WATCH FIT 4-EXAMPLE"),
                Some("My Fit 4"),
                Some("SYA-B19"),
                DEVICE
            ),
            "HUAWEI WATCH FIT 4-EXAMPLE",
            "the live Bluetooth name is fresher than the last stored one"
        );
    }

    #[test]
    fn a_product_model_resolves_to_its_registry_label_instead_of_an_address() {
        // The device document's `deviceName` is the product model; it must not become the name.
        assert_eq!(
            device_name(None, Some("SYA-B19"), Some("SYA-B19"), DEVICE),
            "HUAWEI WATCH FIT 4"
        );
        assert_eq!(
            device_name(None, None, Some("SYA-B19"), DEVICE),
            "HUAWEI WATCH FIT 4"
        );
        // The registry's own display name and id are safe model labels too.
        assert_eq!(
            device_name(None, None, Some("HUAWEI WATCH FIT 4"), DEVICE),
            "HUAWEI WATCH FIT 4"
        );
        assert_eq!(
            device_name(None, None, Some("huawei-watch-fit-3"), DEVICE),
            "Huawei Watch Fit 3"
        );
        assert_eq!(model_name("SYA-B19"), "HUAWEI WATCH FIT 4");
        assert_eq!(
            model_name("HUAWEI WATCH FIT 4-EXAMPLE"),
            "HUAWEI WATCH FIT 4"
        );
        assert_eq!(model_name("AA:BB:CC:xx:xx:xx"), "Unknown");
    }

    #[test]
    fn the_model_profile_table_is_the_one_the_label_uses() {
        // Every identity `model_label` accepts resolves to the same registry row.
        for model in [
            "SYA-B19",
            "HUAWEI WATCH FIT 4",
            "watch-fit-4",
            "HUAWEI WATCH FIT 4-EXAMPLE",
        ] {
            let profile = profile_for_model(model).expect(model);
            assert_eq!(profile.id, "watch-fit-4", "{model}");
            assert_eq!(Some(profile.display_name), model_label(model), "{model}");
        }
        // A known non-Fit 4 row keeps its own id and stays unverified.
        let magicwatch = profile_for_model("honor magicwatch 2-C0FF").expect("registry name");
        assert_eq!(magicwatch.id, "honor-magic-watch-2");
        assert!(!magicwatch.verified());
        assert_eq!(
            profile_for_model("honor-magic-watch-2").map(|profile| profile.id),
            Some("honor-magic-watch-2".to_owned())
        );
        // An unknown value claims nothing.
        assert!(profile_for_model("SIM-XYZZY-9").is_none());
        assert_eq!(model_name("SIM-XYZZY-9"), "Unknown");
    }

    #[test]
    fn raw_and_masked_addresses_are_never_names() {
        assert!(is_address_like("AA:BB:CC:DD:EE:FF"));
        assert!(is_address_like("AA:BB:CC:xx:xx:xx"));
        assert!(is_address_like("AA-BB-CC-DD-EE-FF"));
        assert!(is_address_like("AABBCCDDEEFF"));
        assert!(!is_address_like("HUAWEI WATCH FIT 4-EXAMPLE"));
        assert!(!is_address_like("My Fit 4"));

        assert!(!is_usable_device_name("AA:BB:CC:DD:EE:FF"));
        assert!(!is_usable_device_name("AA:BB:CC:xx:xx:xx"));
        assert!(!is_usable_device_name("No watch"));
        assert!(!is_usable_device_name("Huawei watch"));
        assert!(!is_usable_device_name(""));
        assert!(is_usable_device_name("HUAWEI WATCH FIT 4-EXAMPLE"));

        // Both legacy address-like names fall through to the recognized model label.
        assert_eq!(
            device_name(None, Some("AA:BB:CC:DD:EE:FF"), Some("SYA-B19"), DEVICE),
            "HUAWEI WATCH FIT 4"
        );
        assert_eq!(
            device_name(None, Some("AA:BB:CC:xx:xx:xx"), Some("SYA-B19"), DEVICE),
            "HUAWEI WATCH FIT 4"
        );
        assert_eq!(
            device_name(Some("FF:FF:FF:xx:xx:xx"), None, Some("SYA-B19"), DEVICE),
            "HUAWEI WATCH FIT 4"
        );
    }

    #[test]
    fn an_unknown_watch_falls_back_to_a_neutral_name_not_an_address() {
        assert_eq!(
            device_name(None, Some("No watch"), None, DEVICE),
            "Huawei watch"
        );
        assert_eq!(device_name(Some(""), None, None, DEVICE), "Huawei watch");
        assert_eq!(
            device_name(None, Some("AA:BB:CC:xx:xx:xx"), None, DEVICE),
            "Huawei watch"
        );
        assert_eq!(
            device_name(None, None, Some("SYA-UNKNOWN"), DEVICE),
            "Huawei watch"
        );
    }

    #[test]
    fn no_selected_watch_is_the_only_no_watch_answer() {
        assert_eq!(device_name(None, None, None, ""), "No watch");
        assert_eq!(device_name(None, None, None, "   "), "No watch");
        assert_eq!(
            device_name(None, None, Some("SYA-B19"), ""),
            "No watch",
            "a model cannot invent a selection"
        );
    }

    #[test]
    fn profile_input_keeps_a_genuine_name_even_when_it_matches_a_label() {
        assert_eq!(
            profile_input_name(Some("HUAWEI WATCH FIT 3-EXAMPLE"), None).as_deref(),
            Some("HUAWEI WATCH FIT 3-EXAMPLE")
        );
        assert_eq!(
            profile_input_name(Some("AA:BB:CC:xx:xx:xx"), Some("Saved Fit 4")).as_deref(),
            Some("Saved Fit 4")
        );
        // A Bluetooth name that happens to equal a registry label is still evidence; the registry's
        // original matching rules decide whether it names a wire profile.
        assert_eq!(
            profile_input_name(Some("Huawei Watch Fit 3"), None).as_deref(),
            Some("Huawei Watch Fit 3")
        );
        assert_eq!(
            profile_input_name(Some("HUAWEI WATCH FIT 4"), None).as_deref(),
            Some("HUAWEI WATCH FIT 4")
        );
        assert_eq!(profile_input_name(Some("Huawei watch"), None), None);
        assert_eq!(profile_input_name(None, Some("No watch")), None);
        assert_eq!(profile_input_name(Some(""), None), None);
    }

    #[test]
    fn only_real_names_are_persistable() {
        assert_eq!(
            resolve_device_name(Some("HUAWEI WATCH FIT 4-EXAMPLE"), None, None, DEVICE).source,
            NameSource::Bluetooth
        );
        assert_eq!(
            resolve_device_name(None, Some("My Fit 4"), None, DEVICE).source,
            NameSource::LastKnown
        );
        assert_eq!(
            resolve_device_name(None, None, Some("SYA-B19"), DEVICE).source,
            NameSource::RegistryModel
        );
        assert_eq!(
            resolve_device_name(None, None, None, DEVICE).source,
            NameSource::Generic
        );
        assert_eq!(
            resolve_device_name(None, None, None, "").source,
            NameSource::None
        );
        assert!(
            resolve_device_name(Some("HUAWEI WATCH FIT 4-X"), None, None, DEVICE).persistable()
        );
        assert!(!resolve_device_name(None, None, Some("SYA-B19"), DEVICE).persistable());
        assert!(!resolve_device_name(None, Some("AA:BB:CC:xx:xx:xx"), None, DEVICE).persistable());
    }

    /// A store whose only sleep rows are the Fit 4's short daytime watch states.
    fn database_with_daytime_states() -> (tempfile::TempDir, Database) {
        let directory = tempfile::tempdir().expect("temp dir");
        let database =
            Database::open(directory.path().join("store.sqlite3")).expect("open database");
        database
            .upsert_device(&DeviceRecord::new(DEVICE))
            .expect("device");
        let day_start = chrono::NaiveDate::parse_from_str("2026-11-21", "%Y-%m-%d")
            .expect("day")
            .and_hms_opt(0, 0, 0)
            .expect("midnight")
            .and_utc()
            .timestamp();
        let records = vec![SleepRecord {
            index: 0,
            periods: vec![
                period(day_start + 12 * 3_600, 8, 1),
                period(day_start + 15 * 3_600, 5, 3),
            ],
        }];
        database.upsert_sleep(DEVICE, &records).expect("sleep");
        (directory, database)
    }

    fn write_dictionary_night(cache: &AreaCache, night_date: &str) -> i64 {
        let start = chrono::NaiveDate::parse_from_str(night_date, "%Y-%m-%d")
            .expect("night")
            .and_hms_opt(23, 0, 0)
            .expect("bedtime")
            .and_utc()
            .timestamp();
        let end = start + 7 * 3_600;
        let files = json!({
            "sleep": {
                "sleeps": [{
                    "start": start,
                    "end": end,
                    "summary": { "sleepScore": 80, "sleepEfficiency": 90 },
                    "stages": [
                        { "start": start, "minutes": 120, "status": 1 },
                        { "start": start + 120 * 60, "minutes": 60, "status": 2 },
                        { "start": start + 180 * 60, "minutes": 90, "status": 3 },
                        { "start": start + 270 * 60, "minutes": 30, "status": 4 },
                        { "start": start + 300 * 60, "minutes": 20, "status": 5 }
                    ]
                }]
            }
        });
        cache.write("files", &files).expect("files cache");
        start
    }

    #[test]
    fn a_dictionary_night_is_the_latest_sleep_when_basic_records_are_daytime_states() {
        let (directory, database) = database_with_daytime_states();
        let cache = AreaCache::new(directory.path(), DEVICE);
        let today = time::local_date(time::now_utc().timestamp());
        let night_date = time::shift_day(&today, -120).expect("date");
        write_dictionary_night(&cache, &night_date);

        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(
            nights.len(),
            1,
            "the daytime states are not nights: {nights:?}"
        );
        assert_eq!(nights[0].date, night_date);
        assert_eq!(nights[0].source, "dictionary");
        let labels: Vec<&str> = nights[0]
            .stages
            .iter()
            .map(|stage| stage.label.as_str())
            .collect();
        assert_eq!(labels, vec!["Light", "REM", "Deep", "Awake", "Nap"]);

        // Today's panel falls back to that night and keeps its date, months old or not.
        let summary = day_summary(&database, &cache, DEVICE, &today).expect("day");
        let sleep = summary.sleep.expect("the latest real night");
        assert_eq!(sleep.date, night_date);
        assert_eq!(sleep.score, Some(80));
    }

    #[test]
    fn a_successful_area_run_is_reported_per_area() {
        let (_directory, database) = database_with_daytime_states();
        let run = database
            .start_sync(DEVICE, Area::Files, 1_700_000_000)
            .expect("start");
        database
            .finish_sync(run, SyncOutcome::Ok, Some(3), None, 1_700_000_100)
            .expect("finish");

        let status = area_sync_status(&database, DEVICE).expect("status");
        let files = status
            .iter()
            .find(|row| row.area == "files")
            .expect("files row");
        assert_eq!(files.outcome.as_deref(), Some("ok"));
        assert_eq!(files.records, Some(3));
        assert!(!files.not_read);
        assert_eq!(
            files.last_ok_at, files.finished_at,
            "a successful run is the last read too"
        );
        let workouts = status
            .iter()
            .find(|row| row.area == "workouts")
            .expect("workouts row");
        assert_eq!(workouts.outcome, None, "the area never finished a run");
        assert_eq!(workouts.last_ok_at, None);
    }

    #[test]
    fn source_status_rows_are_three_and_a_missing_row_is_not_synced() {
        let (_directory, database) = database_with_daytime_states();
        let rows = source_statuses(&database, DEVICE).expect("statuses");
        assert_eq!(
            rows.iter()
                .map(|row| row.source.as_str())
                .collect::<Vec<_>>(),
            vec!["sleep-basic", "files-sleep", "stress"]
        );
        assert!(rows.iter().all(|row| row.state == SourceState::NotSynced
            && row.attempted_at.is_none()
            && row.last_success_at.is_none()));

        database
            .record_source_status(
                DEVICE,
                SOURCE_FILES_SLEEP,
                &huabridge_store::records::SourceStatusUpdate {
                    state: StoreSourceState::Unrecognized,
                    detail: Some("only version 3 is parsed".to_owned()),
                    origin: None,
                    window_since: Some(1_700_000_000),
                    window_until: Some(1_700_100_000),
                    attempted_at: 1_700_200_000,
                },
            )
            .expect("status");
        let rows = source_statuses(&database, DEVICE).expect("statuses");
        let sleep = rows
            .iter()
            .find(|row| row.source == "files-sleep")
            .expect("sleep row");
        assert_eq!(sleep.state, SourceState::Unrecognized);
        assert_eq!(sleep.detail.as_deref(), Some("only version 3 is parsed"));
        assert!(sleep.attempted_at.is_some());
        assert!(sleep.last_success_at.is_none());
        assert_eq!(
            rows.iter()
                .find(|row| row.source == "stress")
                .map(|row| row.state),
            Some(SourceState::NotSynced)
        );

        database
            .record_source_status(
                DEVICE,
                SOURCE_FILES_SLEEP,
                &huabridge_store::records::SourceStatusUpdate {
                    state: StoreSourceState::Stale,
                    detail: Some("only older records".to_owned()),
                    origin: Some("TruSleep dictionary".to_owned()),
                    window_since: Some(1_700_000_000),
                    window_until: Some(1_700_100_000),
                    attempted_at: 1_700_200_100,
                },
            )
            .expect("stale status");
        let rows = source_statuses(&database, DEVICE).expect("statuses");
        assert_eq!(
            rows.iter()
                .find(|row| row.source == "files-sleep")
                .map(|row| row.state),
            Some(SourceState::Stale)
        );
    }

    #[test]
    fn a_later_failed_run_keeps_the_last_successful_read_of_an_area() {
        let (_directory, database) = database_with_daytime_states();
        let ok = database
            .start_sync(DEVICE, Area::Files, 1_700_000_000)
            .expect("start");
        database
            .finish_sync(ok, SyncOutcome::Ok, Some(3), None, 1_700_000_100)
            .expect("finish ok");
        let failed = database
            .start_sync(DEVICE, Area::Files, 1_700_001_000)
            .expect("start again");
        database
            .finish_sync(
                failed,
                SyncOutcome::Error,
                Some(0),
                Some("transport timed out"),
                1_700_001_100,
            )
            .expect("finish error");

        let status = area_sync_status(&database, DEVICE).expect("status");
        let files = status
            .iter()
            .find(|row| row.area == "files")
            .expect("files row");
        // The newest attempt is the failure, and the earlier read is still on record.
        assert_eq!(files.outcome.as_deref(), Some("error"));
        assert_eq!(files.message.as_deref(), Some("transport timed out"));
        assert_eq!(
            files.last_ok_at.as_deref(),
            Some(time::local_iso(1_700_000_100).as_str()),
            "the earlier successful read is not hidden by the failed run"
        );

        // A stopped run records the area as skipped without attempting it, which is not the
        // capability gate: `not_read` lets the screens say "not read" instead of "unsupported".
        let stopped = database
            .start_sync(DEVICE, Area::Files, 1_700_002_000)
            .expect("start stopped");
        database
            .finish_sync(
                stopped,
                SyncOutcome::Skipped,
                Some(0),
                Some(huabridge_session::fetch::UNREACHABLE_AREA_SKIP),
                1_700_002_100,
            )
            .expect("finish skipped");
        let status = area_sync_status(&database, DEVICE).expect("status");
        let files = status
            .iter()
            .find(|row| row.area == "files")
            .expect("files row");
        assert_eq!(files.outcome.as_deref(), Some("skipped"));
        assert!(files.not_read);
        assert_eq!(
            files.message.as_deref(),
            Some(huabridge_session::fetch::UNREACHABLE_AREA_SKIP)
        );
    }

    use huabridge_proto::codec::activity::{DailyTotals, Kcal, StepRecord, StepSample};

    /// One stored day: date, heart rate, resting heart rate, SpO₂ (each `None` when absent).
    type StoredDay = (&'static str, Option<u8>, Option<u8>, Option<u8>);

    fn store_with(days: &[StoredDay]) -> (tempfile::TempDir, Database, AreaCache) {
        let directory = tempfile::tempdir().expect("temp dir");
        let database =
            Database::open(directory.path().join("store.sqlite3")).expect("open database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        for (day, heart_rate, resting, spo2) in days {
            let (start, _) = time::day_bounds(day).expect("day bounds");
            database
                .upsert_activity(
                    DEVICE,
                    &[StepRecord {
                        index: 0,
                        base_timestamp: start,
                        samples: vec![StepSample {
                            t: start,
                            steps: Some(10),
                            hr: *heart_rate,
                            rhr: *resting,
                            spo2: *spo2,
                            ..StepSample::default()
                        }],
                    }],
                )
                .expect("store activity");
        }
        (directory, database, cache)
    }

    fn empty_store() -> (tempfile::TempDir, Database, AreaCache) {
        let directory = tempfile::tempdir().expect("temp dir");
        let database =
            Database::open(directory.path().join("store.sqlite3")).expect("open database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        (directory, database, cache)
    }

    /// Stores one workout's samples; the summary's start is informational for the fill.
    fn store_workout(database: &Database, number: i64, start: i64, samples: Vec<RawWorkoutSample>) {
        database
            .upsert_device(&DeviceRecord::new(DEVICE))
            .expect("device");
        database
            .import_durable_batch(
                DEVICE,
                &DurableBatch {
                    workouts: vec![DurableWorkoutDetail {
                        workout_number: number,
                        summary: Some(RawWorkoutSummary {
                            number: Some(number),
                            start: Some(start),
                            ..RawWorkoutSummary::default()
                        }),
                        samples,
                        ..DurableWorkoutDetail::default()
                    }],
                    ..DurableBatch::default()
                },
                1_700_000_000,
                None,
            )
            .expect("store workout");
    }

    #[test]
    fn a_recorded_zero_is_not_missing_activity() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-20";
        let (start, _) = time::day_bounds(day).expect("day bounds");
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: start,
                    samples: vec![StepSample {
                        t: start,
                        steps: Some(0),
                        kcal: Some(Kcal::from_millicalories(0)),
                        metres: Some(0),
                        ..StepSample::default()
                    }],
                }],
            )
            .expect("store zero activity");

        let summary = day_summary(&database, &cache, DEVICE, day).expect("zero day");
        assert_eq!(summary.steps, 0);
        assert!(summary.steps_recorded, "a zero step row is a measurement");
        assert!(summary.kcal_recorded);
        assert!(summary.distance_recorded);

        let metrics = daily_metrics(&database, &cache, DEVICE, day, day).expect("zero metrics");
        assert_eq!(metrics[0].steps, 0);
        assert!(metrics[0].steps_recorded);
        assert!(metrics[0].kcal_recorded);
        assert!(metrics[0].distance_recorded);
    }

    #[test]
    fn a_missing_day_has_no_recorded_activity() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-21";
        let summary = day_summary(&database, &cache, DEVICE, day).expect("empty day");
        assert_eq!(summary.steps, 0);
        assert!(!summary.steps_recorded);
        assert!(!summary.kcal_recorded);
        assert!(!summary.distance_recorded);

        let metrics = daily_metrics(&database, &cache, DEVICE, day, day).expect("empty metrics");
        assert!(!metrics[0].steps_recorded);
        assert!(!metrics[0].kcal_recorded);
        assert!(!metrics[0].distance_recorded);
    }

    #[test]
    fn a_metric_is_recorded_from_its_own_rows_only() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-22";
        let (start, _) = time::day_bounds(day).expect("day bounds");
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: start,
                    samples: vec![StepSample {
                        t: start,
                        steps: Some(7),
                        ..StepSample::default()
                    }],
                }],
            )
            .expect("store partial activity");

        let summary = day_summary(&database, &cache, DEVICE, day).expect("partial day");
        assert_eq!(summary.steps, 7);
        assert!(summary.steps_recorded);
        assert!(
            !summary.kcal_recorded,
            "steps must not imply that kilocalories were recorded"
        );
        assert!(!summary.distance_recorded);
    }

    #[test]
    fn a_daily_totals_row_records_all_three_sums() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-23";
        database
            .upsert_daily_totals(
                DEVICE,
                day,
                &DailyTotals {
                    steps: 1_234,
                    calories: 210,
                    distance_meters: 3_100,
                },
            )
            .expect("store totals");

        let summary = day_summary(&database, &cache, DEVICE, day).expect("totals day");
        assert_eq!(summary.steps, 1_234);
        assert_eq!(summary.kcal, 210);
        assert_eq!(summary.distance_meters, 3_100);
        assert!(summary.steps_recorded);
        assert!(summary.kcal_recorded);
        assert!(summary.distance_recorded);

        let metrics = daily_metrics(&database, &cache, DEVICE, day, day).expect("totals metrics");
        assert_eq!(metrics[0].steps, 1_234);
        assert_eq!(metrics[0].kcal, 210);
        assert_eq!(metrics[0].distance_meters, 3_100);
        assert!(metrics[0].steps_recorded);
        assert!(metrics[0].kcal_recorded);
        assert!(metrics[0].distance_recorded);
    }

    #[test]
    fn a_day_without_heart_rate_has_no_mean() {
        let (_directory, database, cache) = store_with(&[
            ("2026-11-20", Some(60), None, None),
            ("2026-11-21", None, None, None),
            ("2026-11-22", Some(80), None, None),
        ]);
        let metrics = daily_metrics(&database, &cache, DEVICE, "2026-11-20", "2026-11-22")
            .expect("daily metrics");
        assert_eq!(metrics.len(), 3);
        assert_eq!(metrics[0].heart_rate_avg, Some(60.0));
        assert_eq!(metrics[1].heart_rate_avg, None, "never a fabricated zero");
        assert_eq!(metrics[2].heart_rate_avg, Some(80.0));

        // The multi-day mean divides by the two days with a reading, not by three.
        let present: Vec<f64> = metrics
            .iter()
            .filter_map(|metric| metric.heart_rate_avg)
            .collect();
        assert_eq!(present.len(), 2);
        assert_eq!(
            present.iter().sum::<f64>() / present.len() as f64,
            70.0,
            "an empty day must not reach the denominator"
        );
    }

    #[test]
    fn resting_heart_rate_is_the_watch_value_or_absent() {
        let (_directory, database, cache) = store_with(&[
            ("2026-11-20", Some(60), Some(58), None),
            // The watch's `0` sentinel is stored as NULL, so this day has no resting value.
            ("2026-11-21", Some(70), Some(0), None),
        ]);
        let metrics =
            daily_metrics(&database, &cache, DEVICE, "2026-11-20", "2026-11-21").expect("metrics");
        assert_eq!(metrics[0].resting_heart_rate, Some(58.0));
        assert_eq!(metrics[1].resting_heart_rate, None);
    }

    #[test]
    fn a_day_without_spo2_has_no_mean() {
        let (_directory, database, cache) = store_with(&[
            ("2026-11-20", Some(60), None, Some(97)),
            ("2026-11-21", Some(70), None, None),
            ("2026-11-22", Some(80), None, Some(95)),
        ]);
        let metrics = daily_metrics(&database, &cache, DEVICE, "2026-11-20", "2026-11-22")
            .expect("daily metrics");
        assert_eq!(metrics[0].spo2_avg, Some(97.0));
        assert_eq!(metrics[1].spo2_avg, None, "never a fabricated zero");
        assert_eq!(metrics[2].spo2_avg, Some(95.0));

        // The multi-day mean divides by the two days with a reading, not by three.
        let present: Vec<f64> = metrics
            .iter()
            .filter_map(|metric| metric.spo2_avg)
            .collect();
        assert_eq!(present.len(), 2);
        assert_eq!(present.iter().sum::<f64>() / present.len() as f64, 96.0);

        let empty = day_summary(&database, &cache, DEVICE, "2026-11-21").expect("empty day");
        assert_eq!(empty.spo2.avg, None);
        assert_eq!(empty.spo2.min, None);
        assert_eq!(empty.spo2.latest, None);

        let measured = day_summary(&database, &cache, DEVICE, "2026-11-20").expect("measured day");
        assert_eq!(measured.spo2.avg, Some(97));
        assert_eq!(measured.spo2.min, Some(97));
        assert_eq!(measured.spo2.latest, Some(97));
    }

    fn store_stress(database: &Database, device: &str, start: i64, end: i64, score: i64) {
        database
            .import_durable_batch(
                device,
                &DurableBatch {
                    stress: vec![StressInterval {
                        start,
                        end,
                        score,
                        level: None,
                        algorithm: None,
                        type_code: None,
                        payload: None,
                    }],
                    ..DurableBatch::default()
                },
                1_700_000_000,
                None,
            )
            .expect("store stress");
    }

    #[test]
    fn day_detail_keeps_gaps_and_missing_measures_apart() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-20";
        let (start, _) = time::day_bounds(day).expect("day bounds");
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: start,
                    samples: vec![
                        // Steps only: the other measures stay absent for this minute.
                        StepSample {
                            t: start,
                            steps: Some(10),
                            kcal: Some(Kcal::from_millicalories(1_000)),
                            metres: Some(7),
                            ..StepSample::default()
                        },
                        // Three minutes later, only a heart rate and a resting value exist.
                        StepSample {
                            t: start + 3 * 60,
                            hr: Some(70),
                            rhr: Some(56),
                            ..StepSample::default()
                        },
                    ],
                }],
            )
            .expect("store activity");

        let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
        assert_eq!(detail.minutes.len(), 2, "minutes 1 and 2 stay gaps");
        let first = &detail.minutes[0];
        assert_eq!(first.ts, time::local_iso(start));
        assert_eq!(first.steps, Some(10));
        assert_eq!(first.kcal, Some(1));
        assert_eq!(first.distance_meters, Some(7));
        assert_eq!(first.heart_rate, None, "a missing measure is null, never 0");
        assert_eq!(first.spo2, None);
        assert_eq!(first.resting_heart_rate, None);

        let second = &detail.minutes[1];
        assert_eq!(second.ts, time::local_iso(start + 3 * 60));
        assert_eq!(
            second.steps, None,
            "another column's row is not a step reading"
        );
        assert_eq!(second.heart_rate, Some(70));
        assert_eq!(second.resting_heart_rate, Some(56));
        assert_eq!(second.spo2, None);
        assert_eq!(detail.stress, Vec::new());
        assert!(detail.workouts.is_empty());
    }

    #[test]
    fn day_detail_clips_cross_midnight_stress_and_names_its_band() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-21";
        let (start, end) = time::day_bounds(day).expect("day bounds");
        store_stress(&database, DEVICE, start - 1_800, start + 1_800, 70);
        store_stress(&database, DEVICE, start + 3_600, start + 5_400, 25);

        let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
        assert_eq!(detail.stress.len(), 2);
        assert_eq!(detail.stress[0].start_ts, time::local_iso(start));
        assert_eq!(detail.stress[0].end_ts, time::local_iso(start + 1_800));
        assert_eq!(detail.stress[0].score, 70);
        assert_eq!(detail.stress[0].level, StressLevel::High);
        assert!(
            detail.stress[0].clipped,
            "the interval began before midnight"
        );
        assert_eq!(detail.stress[1].start_ts, time::local_iso(start + 3_600));
        assert_eq!(detail.stress[1].end_ts, time::local_iso(start + 5_400));
        assert_eq!(detail.stress[1].level, StressLevel::Low);
        assert!(!detail.stress[1].clipped);
        assert!(
            detail
                .stress
                .iter()
                .all(|entry| entry.end_ts <= time::local_iso(end))
        );

        // The other side of midnight is clipped too, and an interval wholly after the day is not
        // part of it.
        store_stress(&database, DEVICE, end - 1_800, end + 1_800, 45);
        store_stress(&database, DEVICE, end, end + 3_600, 90);
        let again = day_detail(&database, &cache, DEVICE, day).expect("detail again");
        let crossing = again
            .stress
            .iter()
            .find(|entry| entry.end_ts == time::local_iso(end))
            .expect("the interval crossing the end boundary");
        assert_eq!(crossing.start_ts, time::local_iso(end - 1_800));
        assert!(crossing.clipped);
        assert_eq!(crossing.level, StressLevel::Normal);
        assert_eq!(again.stress.len(), 3, "the next day's interval stays out");
    }

    #[test]
    fn day_detail_workout_samples_fill_by_minute_without_touching_daily_rows() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-20";
        let (start, end) = time::day_bounds(day).expect("day bounds");
        // The stored daily minute is the one the fill must never replace.
        database
            .upsert_activity(
                DEVICE,
                &[StepRecord {
                    index: 0,
                    base_timestamp: start + 5 * 60,
                    samples: vec![StepSample {
                        t: start + 5 * 60,
                        steps: Some(4),
                        kcal: Some(Kcal::from_millicalories(1_000)),
                        hr: Some(70),
                        ..StepSample::default()
                    }],
                }],
            )
            .expect("store activity");

        let minute = start + 5 * 60;
        store_workout(
            &database,
            7,
            minute,
            vec![
                // Two valid heart rates and one zero in the same minute: the zero is ignored.
                RawWorkoutSample {
                    t: minute + 10,
                    heart_rate: Some(120),
                    step_rate: Some(30),
                    calories: Some(2),
                    ..RawWorkoutSample::default()
                },
                RawWorkoutSample {
                    t: minute + 20,
                    heart_rate: Some(140),
                    step_rate: Some(40),
                    calories: Some(3),
                    ..RawWorkoutSample::default()
                },
                RawWorkoutSample {
                    t: minute + 30,
                    heart_rate: Some(0),
                    ..RawWorkoutSample::default()
                },
                // A later minute carries only a heart rate and a calorie count.
                RawWorkoutSample {
                    t: start + 7 * 60 + 15,
                    heart_rate: Some(100),
                    calories: Some(1),
                    ..RawWorkoutSample::default()
                },
                // Outside the day on either side, so clipped away.
                RawWorkoutSample {
                    t: start - 10,
                    heart_rate: Some(99),
                    ..RawWorkoutSample::default()
                },
                RawWorkoutSample {
                    t: end,
                    heart_rate: Some(98),
                    ..RawWorkoutSample::default()
                },
            ],
        );

        let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
        assert_eq!(detail.workout_minutes.len(), 2);
        let first = &detail.workout_minutes[0];
        assert_eq!(first.ts, time::local_iso(minute));
        assert_eq!(first.heart_rate, Some(130), "mean of 120 and 140");
        assert_eq!(first.steps, Some(35), "mean step rate, steps per minute");
        assert_eq!(first.kcal, Some(5), "sum of the samples' kcal increments");
        let second = &detail.workout_minutes[1];
        assert_eq!(second.ts, time::local_iso(start + 7 * 60));
        assert_eq!(second.heart_rate, Some(100));
        assert_eq!(second.steps, None, "no step rate in this minute");
        assert_eq!(second.kcal, Some(1));

        // The fill is additive: the stored daily row keeps its own values untouched.
        assert_eq!(detail.minutes.len(), 1);
        assert_eq!(detail.minutes[0].heart_rate, Some(70));
        assert_eq!(detail.minutes[0].steps, Some(4));
        assert_eq!(detail.minutes[0].kcal, Some(1));
        assert!(
            detail
                .workout_minutes
                .iter()
                .all(|row| row.ts >= time::local_iso(start) && row.ts < time::local_iso(end))
        );
    }

    #[test]
    fn day_detail_workout_without_samples_contributes_no_fill_minutes() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-20";
        let (start, _) = time::day_bounds(day).expect("day bounds");
        store_workout(&database, 8, start + 10 * 60, Vec::new());

        let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
        assert_eq!(
            detail.workouts.len(),
            1,
            "the summary still names the workout"
        );
        assert!(detail.workout_minutes.is_empty());
    }

    #[test]
    fn day_detail_isolates_the_watch_it_reads() {
        let (_directory, database, cache) = empty_store();
        let day = "2026-11-22";
        let (start, _) = time::day_bounds(day).expect("day bounds");
        let other = "FF:FF:FF:00:11:22";
        database
            .upsert_activity(
                other,
                &[StepRecord {
                    index: 0,
                    base_timestamp: start,
                    samples: vec![StepSample {
                        t: start,
                        steps: Some(99),
                        hr: Some(88),
                        ..StepSample::default()
                    }],
                }],
            )
            .expect("other activity");
        store_stress(&database, other, start + 60, start + 120, 75);

        let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
        assert!(detail.minutes.is_empty(), "another watch's minutes");
        assert!(detail.stress.is_empty(), "another watch's stress");
        assert!(detail.workouts.is_empty());
        assert!(detail.sleep.is_none());
    }

    #[test]
    fn day_detail_of_an_empty_day_has_no_invented_marks() {
        let (_directory, database, cache) = empty_store();
        let detail = day_detail(&database, &cache, DEVICE, "2026-11-24").expect("detail");
        assert_eq!(detail.date, "2026-11-24");
        assert!(detail.minutes.is_empty());
        assert!(detail.stress.is_empty());
        assert!(detail.workouts.is_empty());
        assert!(detail.sleep.is_none());
    }

    #[test]
    fn day_detail_uses_local_midnight_bounds_on_a_dst_day() {
        let (_directory, database, cache) = empty_store();
        for day in ["2026-03-29", "2026-10-25"] {
            let (start, end) = time::day_bounds(day).expect("day bounds");
            let hours = (end - start) / 3_600;
            assert!(
                hours == 23 || hours == 24 || hours == 25,
                "{day} must be a local calendar day, got {hours} h"
            );
            // First and last minute of the day are inside it whatever its length.
            let first = StepSample {
                t: start,
                steps: Some(1),
                ..StepSample::default()
            };
            let last = StepSample {
                t: end - 60,
                steps: Some(2),
                ..StepSample::default()
            };
            database
                .upsert_activity(
                    DEVICE,
                    &[StepRecord {
                        index: 0,
                        base_timestamp: start,
                        samples: vec![first, last],
                    }],
                )
                .expect("store activity");

            let detail = day_detail(&database, &cache, DEVICE, day).expect("detail");
            assert_eq!(
                detail.minutes.first().expect("first").ts,
                time::local_iso(start)
            );
            assert_eq!(
                detail.minutes.last().expect("last").ts,
                time::local_iso(end - 60)
            );
            assert_eq!(
                time::local_date(start),
                day,
                "the day starts at local midnight"
            );
            assert_eq!(
                time::local_date(end - 1),
                day,
                "the day ends at the next local midnight"
            );
        }
    }

    /// Writes a music document and gives it a known modification time.
    fn write_music_snapshot(cache: &AreaCache, read: &MusicRead, modified: SystemTime) {
        cache.write("music", read).expect("music cache");
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(cache.document_path("music"))
            .expect("open music document");
        file.set_modified(modified).expect("set mtime");
    }

    fn music_snapshot() -> MusicRead {
        use huabridge_proto::codec::music::{MusicCapabilities, Playlist, Track};
        MusicRead {
            capabilities: MusicCapabilities {
                available_space: Some(4_198),
                format_bits: Some(vec![0x0f]),
                formats: Some(vec!["mp3".to_owned(), "wav".to_owned()]),
                max_music_count: Some(100),
                current_music_count: Some(1),
            },
            frame_count: 1,
            tracks: vec![Track {
                index: Some(0),
                title: Some("Glass Harbour".to_owned()),
                artist: Some("Neon Ferry".to_owned()),
                file: Some("glass_harbour.mp3".to_owned()),
            }],
            playlists: vec![Playlist {
                id: Some(1),
                name: Some("Morning".to_owned()),
                frame_count: Some(2),
            }],
            pages_truncated: false,
        }
    }

    #[test]
    fn a_music_snapshot_keeps_its_playlist_tracks_and_real_read_time() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let modified = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        write_music_snapshot(&cache, &music_snapshot(), modified);

        let library = music_library(&cache).expect("library");
        assert!(library.synced);
        assert_eq!(library.tracks.len(), 1);
        assert_eq!(library.tracks[0].title, "Glass Harbour");
        assert_eq!(library.tracks[0].file, "glass_harbour.mp3");
        assert_eq!(library.playlists.len(), 1);
        assert_eq!(library.playlists[0].id, Some(1));
        assert_eq!(library.playlists[0].name, "Morning");
        assert_eq!(library.playlists[0].tracks, 2);
        assert_eq!(library.formats, vec!["mp3", "wav"]);
        assert_eq!(library.max_tracks, Some(100));
        assert_eq!(library.available_space_mb, Some(4_198));
        assert_eq!(library.frame_count, 1);
        assert!(!library.incomplete);
        // The snapshot's own write time, not the time this query ran.
        assert_eq!(library.read_at, time::local_iso_millis(1_700_000_000_000));
        assert!(library.read_at.contains(".000"), "{}", library.read_at);
        assert_ne!(library.read_at, time::now_iso());
    }

    #[test]
    fn a_missing_music_document_is_not_an_empty_watch() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let library = music_library(&cache).expect("library");
        assert!(!library.synced);
        assert!(library.tracks.is_empty());
        assert!(library.playlists.is_empty());
        assert_eq!(library.read_at, "", "no snapshot, no read time");
        assert!(!library.incomplete);
    }

    #[test]
    fn a_capped_music_read_is_reported_as_incomplete() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let mut read = music_snapshot();
        read.pages_truncated = true;
        write_music_snapshot(&cache, &read, SystemTime::UNIX_EPOCH);

        let library = music_library(&cache).expect("library");
        assert!(library.synced);
        assert!(library.incomplete, "a prefix must not look authoritative");
    }

    const OTHER_DEVICE: &str = "FF:FF:FF:00:00:01";
    const DURABLE_START: i64 = 1_700_000_000;

    fn durable_workout_document(number: i64, extras: bool) -> Value {
        let start = DURABLE_START;
        let mut workout = json!({
            "number": number,
            "summary": {
                "number": number,
                "start": start,
                "startISO": time::local_iso(start),
                "end": start + 1_500,
                "endISO": time::local_iso(start + 1_500),
                "calories": 300,
                "distanceMeters": 5_000,
                "durationSeconds": 1_500,
                "activityType": 1,
                "typeName": "running",
                "maxHeartRate": 180,
                "vo2MaxMlKgMin": 45.0
            },
            "hasTrajectoryFile": true,
            "data": if extras {
                json!([{
                    "dataNumber": 0,
                    "baseTimestamp": start,
                    "intervalSeconds": 10,
                    "sampleCount": 2,
                    "samples": [
                        { "t": start, "heartRate": 120 },
                        { "t": start + 10, "heartRate": 130 }
                    ]
                }])
            } else {
                Value::Null
            }
        });
        if extras {
            workout["pace"] = json!([{
                "distance": 1_000,
                "unit": "km",
                "paceSeconds": 300,
                "pointIndex": 0,
                "correction": 1
            }]);
            workout["spo2"] = json!([{ "interval": 60, "value": 97 }]);
            workout["sections"] = json!([
                { "number": 1, "time": 300, "distance": 1_000, "heartRate": 140 },
                { "number": 2, "time": 320, "distance": 1_000, "heartRate": 150 }
            ]);
        } else {
            workout["pace"] = json!([]);
            workout["spo2"] = json!([]);
            workout["sections"] = json!([]);
        }
        json!({ "workouts": [workout] })
    }

    fn durable_files_document(score: i64, stress_score: i64) -> Value {
        let start = DURABLE_START;
        let sleeps = if score >= 0 {
            json!([{
                "start": start,
                "startISO": time::local_iso(start),
                "end": start + 8 * 3_600,
                "endISO": time::local_iso(start + 8 * 3_600),
                "summary": {
                    "sleepScore": score,
                    "sleepEfficiency": 90,
                    "deepPart": 90,
                    "lightPart": 240
                },
                "stages": [
                    { "start": start, "minutes": 120, "status": 1 },
                    { "start": start + 7_200, "minutes": 60, "status": 3 }
                ]
            }])
        } else {
            json!([])
        };
        let entries = if stress_score >= 0 {
            json!([{
                "start": start,
                "end": start + 600,
                "score": stress_score,
                "level": 2,
                "algorithm": 1,
                "type": 3
            }])
        } else {
            json!([])
        };
        json!({
            "sleep": { "sleeps": sleeps },
            "stress": { "entries": entries }
        })
    }

    fn durable_report(workouts: Value, files: Value) -> FetchReport {
        let window = huabridge_session::fetch::FetchWindow::new(
            chrono::Utc::now() - chrono::Duration::days(30),
            chrono::Utc::now(),
            2_000,
        )
        .expect("window");
        let mut report = FetchReport::new(&window);
        report
            .results
            .insert(Area::Workouts.name().to_owned(), AreaOutcome::Ok(workouts));
        report
            .results
            .insert(Area::Files.name().to_owned(), AreaOutcome::Ok(files));
        report
    }

    #[test]
    fn durable_views_survive_a_reopen_and_removed_cache_documents() {
        let directory = tempfile::tempdir().expect("temp dir");
        let path = directory.path().join("store.sqlite3");
        let database = Database::open(&path).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let report = durable_report(
            durable_workout_document(7, true),
            durable_files_document(80, 42),
        );
        persist_report(&database, &cache, DEVICE, 1_700_000_100, &report).expect("persist");

        let day = time::local_date(DURABLE_START);
        let before = day_summary(&database, &cache, DEVICE, &day).expect("day before");
        assert_eq!(before.stress.map(|stress| stress.avg), Some(42));
        let before_nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(before_nights.len(), 1);
        assert_eq!(before_nights[0].score, Some(80));
        let before_detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
        assert_eq!(before_detail.sections.len(), 2);
        assert!(before_detail.summary.has_route);

        drop(database);
        // The cache writes are not durable rows: deleting them must not change the views.
        std::fs::remove_file(cache.document_path("workouts")).expect("remove workouts cache");
        std::fs::remove_file(cache.document_path("files")).expect("remove files cache");
        let reopened = Database::open(&path).expect("reopen");
        let cache = AreaCache::new(directory.path(), DEVICE);

        let day_after = day_summary(&reopened, &cache, DEVICE, &day).expect("day after");
        assert_eq!(day_after.stress.map(|stress| stress.avg), Some(42));
        let nights = sleep_nights(&reopened, &cache, DEVICE, 30).expect("nights after");
        assert_eq!(nights.len(), 1);
        assert_eq!(nights[0].score, Some(80));
        assert_eq!(nights[0].stages.len(), 2);
        let detail = workout_detail(&reopened, &cache, DEVICE, "7").expect("detail after");
        assert_eq!(detail.summary.number, 7);
        assert_eq!(detail.samples.len(), 2, "samples survive the cache loss");
        assert_eq!(detail.sections.len(), 2);
        assert!(
            detail.summary.has_route,
            "the announced trajectory survives"
        );
        assert_eq!(
            detail.vo2_max_baseline,
            Some(45.0),
            "baselines come from the stored summaries"
        );
        assert_eq!(
            detail, before_detail,
            "the view is identical before and after losing the snapshot"
        );
        let stored = reopened
            .workout_detail(DEVICE, 7)
            .expect("stored detail")
            .expect("workout");
        assert_eq!(stored.pace.len(), 1);
        assert_eq!(stored.spo2.len(), 1);
        assert_eq!(stored.has_trajectory_file, Some(true));
        let workouts = workouts_durable(&reopened, &cache, DEVICE).expect("list");
        assert_eq!(workouts.len(), 1);
        assert_eq!(workouts[0].number, 7);
        assert_eq!(workouts[0].avg_heart_rate, Some(125));
        assert!(workouts[0].has_route);
    }

    #[test]
    fn narrow_and_out_of_order_reads_keep_the_newer_useful_detail() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);

        persist_report(
            &database,
            &cache,
            DEVICE,
            1_700_000_100,
            &durable_report(
                durable_workout_document(7, true),
                durable_files_document(80, 42),
            ),
        )
        .expect("full report");

        // A later, narrower read carries the summary but no extras and an empty dictionary.
        persist_report(
            &database,
            &cache,
            DEVICE,
            1_700_000_200,
            &durable_report(
                durable_workout_document(7, false),
                durable_files_document(-1, -1),
            ),
        )
        .expect("narrow report");
        let detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
        assert_eq!(detail.samples.len(), 2, "a narrower read keeps the samples");
        assert_eq!(
            detail.sections.len(),
            2,
            "empty sections never erase detail"
        );
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(nights[0].score, Some(80));
        let day = time::local_date(DURABLE_START);
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("day")
                .stress
                .map(|stress| stress.avg),
            Some(42),
            "an empty stress list keeps the intervals"
        );

        // A revised read is newer and wins.
        persist_report(
            &database,
            &cache,
            DEVICE,
            1_700_000_300,
            &durable_report(
                durable_workout_document(7, false),
                durable_files_document(90, 55),
            ),
        )
        .expect("revised report");
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(nights[0].score, Some(90));
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("day")
                .stress
                .map(|stress| stress.avg),
            Some(55)
        );

        // An out-of-order cache document cannot replace the newer rows.
        persist_report(
            &database,
            &cache,
            DEVICE,
            1_700_000_050,
            &durable_report(
                durable_workout_document(7, false),
                durable_files_document(10, 5),
            ),
        )
        .expect("older report");
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(nights[0].score, Some(90));
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("day")
                .stress
                .map(|stress| stress.avg),
            Some(55)
        );
        assert_eq!(
            workout_detail(&database, &cache, DEVICE, "7")
                .expect("detail")
                .sections
                .len(),
            2
        );
    }

    #[test]
    fn durable_rows_are_strictly_per_watch() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let first = AreaCache::new(directory.path(), DEVICE);
        let second = AreaCache::new(directory.path(), OTHER_DEVICE);
        persist_report(
            &database,
            &first,
            DEVICE,
            1_700_000_100,
            &durable_report(
                durable_workout_document(7, true),
                durable_files_document(80, 42),
            ),
        )
        .expect("first watch");
        persist_report(
            &database,
            &second,
            OTHER_DEVICE,
            1_700_000_100,
            &durable_report(
                durable_workout_document(8, true),
                durable_files_document(70, 20),
            ),
        )
        .expect("second watch");

        let first_nights = sleep_nights(&database, &first, DEVICE, 30).expect("first nights");
        let second_nights =
            sleep_nights(&database, &second, OTHER_DEVICE, 30).expect("second nights");
        assert_eq!(first_nights[0].score, Some(80));
        assert_eq!(second_nights[0].score, Some(70));
        assert!(
            workout_detail(&database, &second, OTHER_DEVICE, "7")
                .expect("missing")
                .summary
                .number
                == 0,
            "the first watch's workout is not borrowed"
        );
        let first_list = workouts_durable(&database, &first, DEVICE).expect("first list");
        let second_list = workouts_durable(&database, &second, OTHER_DEVICE).expect("second list");
        assert_eq!(first_list[0].number, 7);
        assert_eq!(second_list[0].number, 8);
    }

    #[test]
    fn an_offline_upgrade_migrates_the_cache_without_deleting_it() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let workouts = durable_workout_document(7, true);
        let files = durable_files_document(80, 42);
        cache.write("workouts", &workouts).expect("workouts cache");
        cache.write("files", &files).expect("files cache");

        let list = workouts_durable(&database, &cache, DEVICE).expect("migrated list");
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].number, 7);
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("migrated nights");
        assert_eq!(nights[0].score, Some(80));
        let day = time::local_date(DURABLE_START);
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("migrated day")
                .stress
                .map(|stress| stress.avg),
            Some(42)
        );
        assert_eq!(
            cache.read("workouts").expect("original workouts"),
            Some(workouts),
            "migration keeps the original cache document"
        );
        assert_eq!(cache.read("files").expect("original files"), Some(files));

        // Number of rows before and after a second query: migration is idempotent.
        let count = |table: &str| -> i64 {
            database
                .connection()
                .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
                    row.get(0)
                })
                .expect("count")
        };
        let before = (
            count("workout_sections"),
            count("truesleep_nights"),
            count("stress_intervals"),
        );
        let _ = sleep_nights(&database, &cache, DEVICE, 30).expect("nights again");
        let _ = workouts_durable(&database, &cache, DEVICE).expect("list again");
        assert_eq!(
            before,
            (
                count("workout_sections"),
                count("truesleep_nights"),
                count("stress_intervals"),
            )
        );

        // A malformed legacy document is skipped; the stored rows stay readable.
        cache
            .write("workouts", &json!({ "workouts": "not a list" }))
            .expect("malformed cache");
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("survives malformed");
        assert_eq!(nights[0].score, Some(80));
        let list = workouts_durable(&database, &cache, DEVICE).expect("survives malformed");
        assert_eq!(list.len(), 1);
        let detail = workout_detail(&database, &cache, DEVICE, "7").expect("survives malformed");
        assert_eq!(detail.sections.len(), 2);
    }

    /// Gives an area document a deterministic write time.
    fn set_document_modified(cache: &AreaCache, area: &str, seconds: i64) {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(cache.document_path(area))
            .expect("open document");
        file.set_modified(
            SystemTime::UNIX_EPOCH
                + Duration::from_secs(u64::try_from(seconds).expect("positive time")),
        )
        .expect("set mtime");
    }

    fn activity_report() -> FetchReport {
        let window = huabridge_session::fetch::FetchWindow::new(
            chrono::Utc::now() - chrono::Duration::days(1),
            chrono::Utc::now(),
            2_000,
        )
        .expect("window");
        let mut report = FetchReport::new(&window);
        report.results.insert(
            Area::Activity.name().to_owned(),
            AreaOutcome::Ok(json!({ "records": [] })),
        );
        report
    }

    /// Stores a newer night and stress interval than a deliberately stale cache document.
    fn store_revised_durable(database: &Database, captured_at: i64) {
        database
            .import_durable_batch(
                DEVICE,
                &DurableBatch {
                    truesleep: vec![TruSleepNight {
                        start: DURABLE_START,
                        end: DURABLE_START + 8 * 3_600,
                        summary: json!({ "sleepScore": 90, "sleepEfficiency": 95 }),
                        stages: vec![TruSleepStage {
                            start: DURABLE_START,
                            minutes: 120,
                            status: 1,
                        }],
                    }],
                    stress: vec![StressInterval {
                        start: DURABLE_START,
                        end: DURABLE_START + 600,
                        score: 55,
                        level: Some(3),
                        algorithm: Some(1),
                        type_code: Some(3),
                        payload: None,
                    }],
                    ..DurableBatch::default()
                },
                captured_at,
                None,
            )
            .expect("newer durable rows");
    }

    #[test]
    fn a_first_narrow_sync_imports_legacy_before_replacing_the_cache() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        cache
            .write("workouts", &durable_workout_document(7, true))
            .expect("legacy workouts");
        cache
            .write("files", &durable_files_document(80, 42))
            .expect("legacy files");

        // The first action after an upgrade is a narrow sync, before any history view ran.
        let narrow_workouts = durable_workout_document(7, false);
        persist_report(
            &database,
            &cache,
            DEVICE,
            1_700_001_000,
            &durable_report(narrow_workouts.clone(), durable_files_document(-1, -1)),
        )
        .expect("narrow sync");
        assert_eq!(
            cache.read("workouts").expect("cache"),
            Some(narrow_workouts),
            "the sync did replace the snapshot"
        );

        let detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
        assert_eq!(
            detail.samples.len(),
            2,
            "legacy samples were recovered first"
        );
        assert_eq!(
            detail.sections.len(),
            2,
            "legacy sections were recovered first"
        );
        let stored = database
            .workout_detail(DEVICE, 7)
            .expect("stored")
            .expect("workout");
        assert_eq!(stored.pace.len(), 1);
        assert_eq!(stored.spo2.len(), 1);
        assert_eq!(stored.has_trajectory_file, Some(true));
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(nights[0].score, Some(80));
        let day = time::local_date(DURABLE_START);
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("day")
                .stress
                .map(|stress| stress.avg),
            Some(42)
        );
    }

    #[test]
    fn a_stale_files_document_cannot_borrow_a_newer_workouts_mtime() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        store_revised_durable(&database, 1_700_002_000);

        cache
            .write("files", &durable_files_document(80, 42))
            .expect("stale files");
        cache
            .write("workouts", &durable_workout_document(7, true))
            .expect("newer workouts");
        set_document_modified(&cache, "files", 1_700_000_000);
        set_document_modified(&cache, "workouts", 1_700_003_000);

        ensure_durable_documents(&database, &cache, DEVICE).expect("import");
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(
            nights[0].score,
            Some(90),
            "the stale files document kept its own older time"
        );
        let day = time::local_date(DURABLE_START);
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("day")
                .stress
                .map(|stress| stress.avg),
            Some(55)
        );
    }

    #[test]
    fn an_unrelated_sync_does_not_recapture_a_stale_files_document() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        store_revised_durable(&database, 1_700_002_000);

        let stale = durable_files_document(80, 42);
        cache.write("files", &stale).expect("stale files");
        cache
            .write("workouts", &durable_workout_document(7, true))
            .expect("workouts");
        set_document_modified(&cache, "files", 1_700_000_000);
        set_document_modified(&cache, "workouts", 1_700_000_000);

        // Only the activity area is part of this run. Its later finish time must not re-date the
        // untouched files snapshot.
        persist_report(&database, &cache, DEVICE, 1_700_004_000, &activity_report())
            .expect("unrelated sync");
        assert_eq!(
            cache.read("files").expect("files cache"),
            Some(stale),
            "the untouched snapshot is not rewritten"
        );
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("nights");
        assert_eq!(nights[0].score, Some(90));
        let day = time::local_date(DURABLE_START);
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("day")
                .stress
                .map(|stress| stress.avg),
            Some(55)
        );
    }

    #[test]
    fn watchface_flags_come_from_tag_05_not_expanded_type() {
        let directory = tempfile::tempdir().expect("temp dir");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let document = json!({
            "faces": [
                {
                    "fileName": "face_a",
                    "version": "2.4.11",
                    "type": 1u64 | 2 | 8 | 32,
                    "expandedType": 0u64
                },
                {
                    "fileName": "face_b",
                    "version": "2.3.6",
                    "type": 2u64,
                    "expandedType": 5u64
                },
                {
                    "fileName": "face_c",
                    "version": "2.3.7",
                    "type": 4u64,
                    "expandedType": 0u64
                }
            ],
            "names": {
                "face_a": "Active face",
                "face_b": "Factory face",
                "face_c": "Other face"
            }
        });
        cache.write("watchfaces", &document).expect("watchfaces");

        let faces = watchfaces(&cache).expect("mapped faces");
        assert_eq!(faces.len(), 3);

        let active = &faces[0];
        assert_eq!(active.name, "Active face");
        assert_eq!(active.version, "2.4.11");
        assert!(active.active && active.current);
        assert!(active.factory && active.editable && active.photo);
        assert!(!active.video && !active.trial && !active.kaleidoscope);
        assert_eq!(active.kind, WatchfaceKind::Photo);

        let factory = &faces[1];
        assert_eq!(factory.file_name, "face_b");
        assert!(factory.factory);
        assert!(!factory.active && !factory.editable && !factory.photo);
        assert_eq!(factory.kind, WatchfaceKind::Factory);
        assert_eq!(
            factory.version, "2.3.6",
            "tag 07 = 5 is expandedType, not the trial family bit"
        );

        let other = &faces[2];
        assert_eq!(other.kind, WatchfaceKind::Other);
        assert!(!other.factory && !other.editable && !other.photo);
    }

    #[test]
    fn a_malformed_workouts_document_does_not_block_the_files_migration() {
        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        let malformed = json!({ "workouts": "not a list" });
        cache
            .write("files", &durable_files_document(80, 42))
            .expect("files");
        cache
            .write("workouts", &malformed)
            .expect("malformed workouts");
        set_document_modified(&cache, "workouts", 1_700_006_000);

        persist_report(&database, &cache, DEVICE, 1_700_004_000, &activity_report())
            .expect("sync survives a malformed legacy document");
        assert_eq!(
            cache.read("workouts").expect("workouts cache"),
            Some(malformed),
            "the unreadable document is left for a later retry"
        );
        let nights = sleep_nights(&database, &cache, DEVICE, 30).expect("migrated nights");
        assert_eq!(nights[0].score, Some(80));
        let day = time::local_date(DURABLE_START);
        assert_eq!(
            day_summary(&database, &cache, DEVICE, &day)
                .expect("day")
                .stress
                .map(|stress| stress.avg),
            Some(42)
        );
        assert!(
            workouts_durable(&database, &cache, DEVICE)
                .expect("list survives malformed workouts")
                .is_empty()
        );
    }

    #[test]
    fn export_availability_keeps_a_recorded_zero_and_flags_a_missing_measurement() {
        use huabridge_store::records::DeviceRecord;

        let directory = tempfile::tempdir().expect("temp dir");
        let database = Database::open(directory.path().join("store.sqlite3")).expect("database");
        let cache = AreaCache::new(directory.path(), DEVICE);
        database
            .upsert_device(&DeviceRecord::new(DEVICE))
            .expect("device");
        database
            .upsert_workout(
                DEVICE,
                &RawWorkoutSummary {
                    number: Some(7),
                    start: Some(1_763_684_200),
                    duration_seconds: Some(120),
                    distance_meters: Some(0),
                    calories: Some(80),
                    ..RawWorkoutSummary::default()
                },
            )
            .expect("workout");
        let detail = workout_detail(&database, &cache, DEVICE, "7").expect("detail");
        assert!(detail.export.tcx);
        assert_eq!(detail.export.tcx_reason, None);

        database
            .upsert_workout(
                DEVICE,
                &RawWorkoutSummary {
                    number: Some(8),
                    start: Some(1_763_684_200),
                    duration_seconds: Some(120),
                    calories: Some(80),
                    ..RawWorkoutSummary::default()
                },
            )
            .expect("workout without distance");
        let missing = workout_detail(&database, &cache, DEVICE, "8").expect("detail");
        assert!(!missing.export.tcx);
        assert_eq!(
            missing.export.tcx_reason.as_deref(),
            Some("the workout has no recorded distance")
        );
    }

    #[test]
    fn a_summary_elevation_gain_reaches_the_workout_row() {
        let recorded = summary_from(
            &RawWorkoutSummary {
                number: Some(7),
                start: Some(1_700_000_000),
                elevation_gain_meters: Some(123.4),
                ..RawWorkoutSummary::default()
            },
            &[],
            false,
        );
        assert_eq!(recorded.elevation_gain_meters, Some(123.4));

        let missing = summary_from(&RawWorkoutSummary::default(), &[], false);
        assert_eq!(missing.elevation_gain_meters, None);
    }
}
