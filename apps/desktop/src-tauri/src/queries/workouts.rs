//! Workout documents, list rows, details and export availability.

use huabridge_proto::codec::workout::HrZoneMethod;

use super::*;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WorkoutsDoc {
    workouts: Vec<WorkoutDoc>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct WorkoutDoc {
    pub(super) number: i64,
    summary: Option<RawWorkoutSummary>,
    #[serde(default)]
    has_trajectory_file: bool,
    #[serde(default)]
    data: Option<Vec<huabridge_proto::codec::workout::SamplePage>>,
    #[serde(default)]
    sections: Option<Vec<huabridge_proto::codec::workout::Section>>,
}

pub(super) fn workout_docs(cache: &AreaCache) -> CommandResult<Vec<WorkoutDoc>> {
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

pub(super) fn samples_of(
    workout: &WorkoutDoc,
) -> Vec<huabridge_proto::codec::workout::WorkoutSample> {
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

/// Maps the watch's raw method code to the three the screens name.
///
/// A code outside those three stays visible in the stored summary and the CLI, but the desktop row
/// has no label for it, so it shows no method rather than inventing one.
fn hr_zone_method(method: Option<HrZoneMethod>) -> Option<WorkoutHrZoneMethod> {
    match method? {
        HrZoneMethod::Mhr => Some(WorkoutHrZoneMethod::Mhr),
        HrZoneMethod::Hrr => Some(WorkoutHrZoneMethod::Hrr),
        HrZoneMethod::Lthr => Some(WorkoutHrZoneMethod::Lthr),
        HrZoneMethod::Unknown(_) => None,
    }
}

pub(super) fn summary_from(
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
        hr_zone_method: hr_zone_method(summary.hr_zone_method),
        posture_type: summary.posture_type,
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
    let (vo2_baseline, hr_baseline) = baselines(&summaries, &summary_raw);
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

/// How far before the viewed workout its heart-rate window opens.
const HR_MAX_WINDOW_SECONDS: i64 = 30 * 24 * 60 * 60;

/// The robust maximum heart rate over the 30 days ending at the viewed workout's start.
///
/// The second-highest max heart rate in that window ignores a single sensor spike; when only one
/// workout in the window has a max heart rate, that value is the baseline. Workouts after the
/// viewed one and workouts older than the window do not move its zones.
fn hr_max_baseline(summaries: &[RawWorkoutSummary], viewed_start: i64) -> Option<i64> {
    let window_start = viewed_start - HR_MAX_WINDOW_SECONDS;
    let mut values: Vec<i64> = summaries
        .iter()
        .filter(|raw| {
            raw.start
                .is_some_and(|start| (window_start..=viewed_start).contains(&start))
        })
        .filter_map(|raw| raw.max_heart_rate)
        .collect();
    values.sort_unstable_by(|left, right| right.cmp(left));
    values.get(1).or_else(|| values.first()).copied()
}

pub(super) fn baselines(
    summaries: &[RawWorkoutSummary],
    summary: &RawWorkoutSummary,
) -> (Option<f64>, Option<i64>) {
    let kind = kind_of(summary);
    let mut same_kind: Vec<f64> = summaries
        .iter()
        .filter(|raw| kind_of(raw) == kind)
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
    let hr = summary
        .start
        .and_then(|start| hr_max_baseline(summaries, start));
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
            hr_zone_method: None,
            posture_type: None,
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
