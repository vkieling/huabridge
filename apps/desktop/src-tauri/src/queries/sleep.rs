//! Night and sleep-stage queries.

use super::*;

/// Night shift the store uses: a period that starts before noon belongs to the previous day.
const NIGHT_SHIFT_SECONDS: i64 = 12 * 60 * 60;

/* ------------------------------------------------------------------ helpers */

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

pub(super) fn night_for(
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
