//! Day summaries, per-minute detail and metric windows.

use super::device::device_battery;
use super::sleep::night_for;
use super::workouts::{samples_of, workout_docs};
use super::*;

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
