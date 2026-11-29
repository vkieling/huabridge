//! GPX, TCX and CSV export.
//!
//! The CLI writes JSON samples; this module adds the interchange formats the desktop app offers.
//! GPX 1.1 follows the schema at `http://www.topografix.com/GPX/1/1`; TCX 2.0 follows
//! `http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2`; CSV is one row per day or one
//! file per metric so a spreadsheet can chart it without parsing JSON.
//!
//! The writers emit a field only when the watch recorded it. Garmin's TCX 2.0 schema makes
//! `TotalTimeSeconds`, `DistanceMeters`, `Calories`, `Intensity` and `TriggerMethod` mandatory in
//! every lap, and gives its numeric fields no null lexical value. A workout without a recorded
//! distance or calorie count therefore cannot become a truthful TCX lap; [`tcx_preflight`] reports
//! that before a file is written instead of filling a fake zero. Heart rate, altitude, cadence and
//! the GPS position stay absent when unknown.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use huabridge_proto::codec::workout::{Section, WorkoutSample, WorkoutSummary};
use huabridge_proto::parsers::gps::GpsPoint;
use thiserror::Error;

use crate::records::{Bucket, Metric, MetricPoint, RecordError};
use crate::schema::Database;

/// Errors from GPX, TCX and CSV export.
///
/// The CLI only writes the pretty-printed JSON samples.
#[derive(Debug, Error)]
pub enum ExportError {
    /// A timestamp cannot be written as ISO 8601 / GPX time.
    #[error("timestamp {0} is outside the representable range")]
    InvalidTimestamp(i64),
    /// A coordinate is not finite or outside the GPX range.
    #[error("invalid coordinate: {0}")]
    InvalidCoordinate(String),
    /// The requested workout is not stored.
    #[error("workout {0} is not in the store")]
    WorkoutNotFound(i64),
    /// There is no GPS point to put in a GPX track.
    #[error("workout {0} has no usable GPS track")]
    NoGps(i64),
    /// A workout cannot be represented as a truthful, schema-valid TCX activity.
    #[error("workout {number} cannot be written as TCX: {issue}")]
    TcxUnavailable {
        /// Workout number.
        number: i64,
        /// The missing or unusable measurement.
        issue: TcxIssue,
    },
    /// A store read failed.
    #[error("store failure: {0}")]
    Store(String),
    /// The destination file could not be written.
    #[error("export path {} could not be written: {source}", path.display())]
    Io {
        /// Path that failed.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: io::Error,
    },
}

/// Why a workout cannot become a schema-valid TCX activity without inventing a measurement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TcxIssue {
    /// No summary start, track timestamp or sample timestamp gives the activity an `Id`.
    MissingStart,
    /// No summary duration, end time or track span gives the lap a positive time.
    MissingDuration,
    /// The watch did not record a distance; TCX has no null value for `DistanceMeters`.
    MissingDistance,
    /// The watch did not record calories; TCX has no null value for `Calories`.
    MissingCalories,
    /// A recorded distance is negative and cannot be a truthful `DistanceMeters`.
    InvalidDistance,
    /// A recorded calorie count is outside the schema's `unsignedShort` range.
    InvalidCalories,
    /// A GPS point cannot be a valid TCX position.
    InvalidPosition,
}

impl TcxIssue {
    /// A short sentence for the desktop dialog.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            TcxIssue::MissingStart => "the workout has no start time TCX can use",
            TcxIssue::MissingDuration => "the workout has no positive duration",
            TcxIssue::MissingDistance => "the workout has no recorded distance",
            TcxIssue::MissingCalories => "the workout has no recorded calorie count",
            TcxIssue::InvalidDistance => "the recorded distance is not a valid TCX distance",
            TcxIssue::InvalidCalories => "the recorded calorie count is outside TCX's range",
            TcxIssue::InvalidPosition => "the stored route has a point TCX cannot place",
        }
    }
}

impl fmt::Display for TcxIssue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.reason())
    }
}

impl From<RecordError> for ExportError {
    fn from(error: RecordError) -> Self {
        ExportError::Store(error.to_string())
    }
}

/// Renders a workout with GPS as GPX 1.1.
///
/// One `<trkseg>` holds every point in watch order; the Fit 4's pause byte is not a GPX concept,
/// so it is left out. Altitude is emitted only when the parser found it (`docs/data/files.md`).
/// The metadata and track time is the workout start, and the track name is `<type> <number>`.
///
/// # Errors
///
/// [`ExportError::InvalidTimestamp`] for a start or point time outside the representable range,
/// and [`ExportError::InvalidCoordinate`] for a non-finite or out-of-range latitude/longitude or
/// altitude.
pub fn workout_gpx(workout: &WorkoutSummary, points: &[GpsPoint]) -> Result<String, ExportError> {
    let name = track_name(workout);
    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(concat!(
        "<gpx version=\"1.1\" creator=\"huabridge-fit\"",
        " xmlns=\"http://www.topografix.com/GPX/1/1\"",
        " xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"",
        " xsi:schemaLocation=\"http://www.topografix.com/GPX/1/1 ",
        "http://www.topografix.com/GPX/1/1/gpx.xsd\">\n"
    ));
    xml.push_str("  <metadata>\n");
    xml.push_str(&format!("    <name>{}</name>\n", xml_escape(&name)));
    if let Some(start) = workout.start {
        xml.push_str(&format!("    <time>{}</time>\n", gpx_time(start)?));
    }
    xml.push_str("  </metadata>\n");
    xml.push_str("  <trk>\n");
    xml.push_str(&format!("    <name>{}</name>\n", xml_escape(&name)));
    if let Some(type_name) = workout.type_name.as_deref() {
        xml.push_str(&format!("    <type>{}</type>\n", xml_escape(type_name)));
    }
    xml.push_str("    <trkseg>\n");
    for point in points {
        validate_coordinate("latitude", point.latitude, 90.0)?;
        validate_coordinate("longitude", point.longitude, 180.0)?;
        xml.push_str(&format!(
            "      <trkpt lat=\"{:.7}\" lon=\"{:.7}\">\n",
            point.latitude, point.longitude
        ));
        if let Some(altitude) = point.altitude {
            if !altitude.is_finite() {
                return Err(ExportError::InvalidCoordinate(format!(
                    "altitude {altitude}"
                )));
            }
            xml.push_str(&format!("        <ele>{altitude:.1}</ele>\n"));
        }
        xml.push_str(&format!("        <time>{}</time>\n", gpx_time(point.t)?));
        xml.push_str("      </trkpt>\n");
    }
    xml.push_str("    </trkseg>\n");
    xml.push_str("  </trk>\n");
    xml.push_str("</gpx>\n");
    Ok(xml)
}

/// True when every stored point can be written as a GPX track point.
///
/// GPX has no null position, so one unusable latitude, longitude or altitude makes the whole
/// track unavailable rather than silently dropping or inventing that point.
#[must_use]
pub fn gpx_available(points: &[GpsPoint]) -> bool {
    !points.is_empty()
        && points.iter().all(|point| {
            point.latitude.is_finite()
                && point.latitude.abs() <= 90.0
                && point.longitude.is_finite()
                && point.longitude.abs() <= 180.0
                && point.altitude.is_none_or(f64::is_finite)
        })
}

/// Exports one stored workout's GPS track as GPX.
///
/// # Errors
///
/// [`ExportError::WorkoutNotFound`] when the workout is absent, plus everything
/// [`workout_gpx`] and the store report.
pub fn workout_gpx_from_store(
    database: &Database,
    device_address: &str,
    workout_number: i64,
) -> Result<String, ExportError> {
    let detail = database
        .workout_detail(device_address, workout_number)?
        .ok_or(ExportError::WorkoutNotFound(workout_number))?;
    if detail.gps.is_empty() {
        return Err(ExportError::NoGps(workout_number));
    }
    workout_gpx(&detail.summary, &detail.gps)
}

/// The fields every TCX lap needs and the track points a writer can place.
///
/// The fields stay private: a caller only asks [`tcx_preflight`] whether the workout can be
/// written, and [`workout_tcx`] consumes the same result.
pub struct TcxPreflight<'a> {
    start: i64,
    duration: i64,
    distance: i64,
    calories: i64,
    points: Vec<TcxPoint<'a>>,
}

/// Checks whether a workout can become a schema-valid TCX activity without inventing a value.
///
/// Garmin's schema requires a start (`Activity/Id` and `Lap/@StartTime`), a positive
/// `TotalTimeSeconds`, `DistanceMeters`, `Calories`, `Intensity` and `TriggerMethod`. The watch
/// records the first four only when it has them; a missing distance or calorie count is a gap, not
/// a zero, so it makes TCX unavailable.
///
/// # Errors
///
/// [`TcxIssue`] naming the first missing or unusable mandatory measurement.
pub fn tcx_preflight<'a>(
    workout: &WorkoutSummary,
    samples: &'a [WorkoutSample],
    sections: &[Section],
    gps: &'a [GpsPoint],
) -> Result<TcxPreflight<'a>, TcxIssue> {
    let start = tcx_start(workout, samples, gps).ok_or(TcxIssue::MissingStart)?;
    let duration =
        tcx_duration(workout, samples, gps, sections, start).ok_or(TcxIssue::MissingDuration)?;
    let distance = workout.distance_meters.ok_or(TcxIssue::MissingDistance)?;
    if distance < 0 {
        return Err(TcxIssue::InvalidDistance);
    }
    let calories = workout.calories.ok_or(TcxIssue::MissingCalories)?;
    if !(0..=i64::from(u16::MAX)).contains(&calories) {
        return Err(TcxIssue::InvalidCalories);
    }
    let points = tcx_points(samples, gps).map_err(|_| TcxIssue::InvalidPosition)?;
    Ok(TcxPreflight {
        start,
        duration,
        distance,
        calories,
        points,
    })
}

/// Renders one workout as TCX 2.0.
///
/// The activity has one lap with the workout's own recorded totals. The watch's sections are not
/// turned into laps: TCX requires a calorie count per lap, and the watch records calories only for
/// the whole session, so splitting them would invent a per-section number. The lap's track is built
/// from the GPS points and `17/0A` samples; heart rate, altitude, cadence and position are emitted
/// only when recorded. `Intensity` and `TriggerMethod` are the schema's neutral values.
///
/// # Errors
///
/// [`ExportError::TcxUnavailable`] when a mandatory measurement is missing or unusable,
/// [`ExportError::InvalidTimestamp`] for a time outside the representable range, and
/// [`ExportError::InvalidCoordinate`] for a GPS point a TCX consumer cannot place.
pub fn workout_tcx(
    workout: &WorkoutSummary,
    samples: &[WorkoutSample],
    sections: &[Section],
    gps: &[GpsPoint],
) -> Result<String, ExportError> {
    let number = workout.number.unwrap_or_default();
    let preflight = tcx_preflight(workout, samples, sections, gps)
        .map_err(|issue| ExportError::TcxUnavailable { number, issue })?;

    let mut xml = String::new();
    xml.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    xml.push_str(concat!(
        "<TrainingCenterDatabase",
        " xmlns=\"http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2\"",
        " xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"",
        " xsi:schemaLocation=\"http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2 ",
        "http://www.garmin.com/xmlschemas/TrainingCenterDatabasev2.xsd\">\n"
    ));
    xml.push_str("  <Activities>\n");
    xml.push_str(&format!(
        "    <Activity Sport=\"{}\">\n",
        tcx_sport(workout)
    ));
    xml.push_str(&format!("      <Id>{}</Id>\n", gpx_time(preflight.start)?));
    xml.push_str(&format!(
        "      <Lap StartTime=\"{}\">\n",
        gpx_time(preflight.start)?
    ));
    xml.push_str(&format!(
        "        <TotalTimeSeconds>{}</TotalTimeSeconds>\n",
        preflight.duration
    ));
    xml.push_str(&format!(
        "        <DistanceMeters>{}</DistanceMeters>\n",
        preflight.distance
    ));
    xml.push_str(&format!(
        "        <Calories>{}</Calories>\n",
        preflight.calories
    ));
    let end = preflight.start.saturating_add(preflight.duration);
    if let Some(average) = average_heart_rate(samples, preflight.start, end) {
        xml.push_str("        <AverageHeartRateBpm>\n");
        xml.push_str(&format!("          <Value>{average}</Value>\n"));
        xml.push_str("        </AverageHeartRateBpm>\n");
    }
    if let Some(maximum) = max_heart_rate(samples, preflight.start, end).or(workout
        .max_heart_rate
        .filter(|value| (1..=255).contains(value)))
    {
        xml.push_str("        <MaximumHeartRateBpm>\n");
        xml.push_str(&format!("          <Value>{maximum}</Value>\n"));
        xml.push_str("        </MaximumHeartRateBpm>\n");
    }
    xml.push_str("        <Intensity>Active</Intensity>\n");
    xml.push_str("        <TriggerMethod>Manual</TriggerMethod>\n");
    if !preflight.points.is_empty() {
        xml.push_str("        <Track>\n");
        for point in &preflight.points {
            write_tcx_point(&mut xml, point)?;
        }
        xml.push_str("        </Track>\n");
    }
    xml.push_str("      </Lap>\n");
    xml.push_str("    </Activity>\n");
    xml.push_str("  </Activities>\n");
    xml.push_str("</TrainingCenterDatabase>\n");
    Ok(xml)
}

/// Exports one stored workout's summary, samples, sections and GPS track as TCX.
///
/// # Errors
///
/// [`ExportError::WorkoutNotFound`] when the workout is absent, plus everything
/// [`workout_tcx`] and the store report.
pub fn workout_tcx_from_store(
    database: &Database,
    device_address: &str,
    workout_number: i64,
) -> Result<String, ExportError> {
    let detail = database
        .workout_detail(device_address, workout_number)?
        .ok_or(ExportError::WorkoutNotFound(workout_number))?;
    workout_tcx(
        &detail.summary,
        &detail.samples,
        &detail.sections,
        &detail.gps,
    )
}

/// One day of the Trends daily CSV.
///
/// A `None` value is a field the watch or parser did not record; the writer leaves that cell
/// empty. The `recorded` flags separate a recorded zero from a gap because the screen's
/// `DayMetric` does the same.
#[derive(Debug, Clone, PartialEq)]
pub struct DailyMetricRow {
    /// Local calendar day, `YYYY-MM-DD`.
    pub date: String,
    /// Steps, when the day has a steps measurement.
    pub steps: Option<i64>,
    /// Kilocalories, when the day has a calorie measurement.
    pub calories: Option<i64>,
    /// Metres, when the day has a distance measurement.
    pub distance_meters: Option<i64>,
    /// Mean heart rate.
    pub heart_rate_average: Option<f64>,
    /// Mean resting heart rate.
    pub resting_heart_rate: Option<f64>,
    /// Mean stress score.
    pub stress_average: Option<f64>,
    /// Mean blood oxygen saturation.
    pub spo2_average: Option<f64>,
    /// Night score.
    pub sleep_score: Option<i64>,
}

/// Renders the Trends daily rows as one CSV file.
///
/// The header names carry the units so the file needs no separate schema. Missing measurements are
/// empty cells, never zeroes. The file ends with a newline.
#[must_use]
pub fn daily_metric_csv(rows: &[DailyMetricRow]) -> String {
    let mut csv = String::from(
        "date,steps,caloriesKcal,distanceMeters,heartRateBpm,restingHeartRateBpm,stressAvg,spo2Percent,sleepScore\n",
    );
    for row in rows {
        csv.push_str(&csv_field(&row.date));
        csv.push(',');
        push_optional(&mut csv, row.steps.map(|value| value.to_string()));
        csv.push(',');
        push_optional(&mut csv, row.calories.map(|value| value.to_string()));
        csv.push(',');
        push_optional(&mut csv, row.distance_meters.map(|value| value.to_string()));
        csv.push(',');
        push_optional(&mut csv, row.heart_rate_average.map(format_number));
        csv.push(',');
        push_optional(&mut csv, row.resting_heart_rate.map(format_number));
        csv.push(',');
        push_optional(&mut csv, row.stress_average.map(format_number));
        csv.push(',');
        push_optional(&mut csv, row.spo2_average.map(format_number));
        csv.push(',');
        push_optional(&mut csv, row.sleep_score.map(|value| value.to_string()));
        csv.push('\n');
    }
    csv
}

/// Renders a metric series as CSV with an `isoTime` column and one value column.
///
/// Integers are printed without a decimal point; averages keep up to three decimals with
/// trailing zeros trimmed. The file ends with a newline.
#[must_use]
pub fn metric_csv(metric: Metric, points: &[MetricPoint]) -> String {
    let mut csv = String::from("isoTime,");
    csv.push_str(metric.name());
    csv.push('\n');
    for point in points {
        csv.push_str(&point.start_iso);
        csv.push(',');
        csv.push_str(&format_number(point.value));
        csv.push('\n');
    }
    csv
}

/// Exports a metric range straight from the store.
///
/// # Errors
///
/// [`ExportError::Store`] when the query fails.
pub fn metric_csv_from_store(
    database: &Database,
    device_address: &str,
    metric: Metric,
    from: i64,
    to: i64,
    bucket: Bucket,
) -> Result<String, ExportError> {
    let points = database.metric_range(device_address, metric, from, to, bucket)?;
    Ok(metric_csv(metric, &points))
}

/// Writes export contents, creating the parent directory.
///
/// The file is created with mode 0600 on Unix because it contains personal health data.
///
/// # Errors
///
/// [`ExportError::Io`] when the directory or file cannot be written.
pub fn write_file(path: impl AsRef<Path>, contents: &str) -> Result<(), ExportError> {
    let path = path.as_ref();
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent).map_err(|source| ExportError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    fs::write(path, contents).map_err(|source| ExportError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// One merged TCX trackpoint: a GPS position, a sample, or both at the same second.
struct TcxPoint<'a> {
    t: i64,
    gps: Option<&'a GpsPoint>,
    sample: Option<&'a WorkoutSample>,
}

/// The workout start, from the summary or, failing that, the first track or sample timestamp.
fn tcx_start(workout: &WorkoutSummary, samples: &[WorkoutSample], gps: &[GpsPoint]) -> Option<i64> {
    workout.start.or_else(|| {
        samples
            .iter()
            .map(|sample| sample.t)
            .chain(gps.iter().map(|point| point.t))
            .min()
    })
}

/// A positive duration from the summary, the end timestamp, the track or the section times.
fn tcx_duration(
    workout: &WorkoutSummary,
    samples: &[WorkoutSample],
    gps: &[GpsPoint],
    sections: &[Section],
    start: i64,
) -> Option<i64> {
    workout
        .duration_seconds
        .filter(|seconds| *seconds > 0)
        .or_else(|| {
            workout
                .end
                .filter(|end| *end > start)
                .map(|end| end - start)
        })
        .or_else(|| {
            samples
                .iter()
                .map(|sample| sample.t)
                .chain(gps.iter().map(|point| point.t))
                .filter(|t| *t > start)
                .max()
                .map(|last| last - start)
        })
        .or_else(|| {
            let seconds: i64 = sections
                .iter()
                .filter_map(|section| section.time)
                .filter(|seconds| *seconds > 0)
                .sum();
            (seconds > 0).then_some(seconds)
        })
}

/// A weighted mean of the positive heart-rate samples in `[from, to)`.
fn average_heart_rate(samples: &[WorkoutSample], from: i64, to: i64) -> Option<i64> {
    let mut total = 0i64;
    let mut count = 0i64;
    for sample in samples {
        if sample.t < from || sample.t >= to {
            continue;
        }
        if let Some(heart_rate) = sample.heart_rate.filter(|value| (1..=255).contains(value)) {
            total = total.saturating_add(heart_rate);
            count += 1;
        }
    }
    (count > 0).then(|| (total + count / 2) / count)
}

/// The highest positive heart-rate sample in `[from, to)`.
fn max_heart_rate(samples: &[WorkoutSample], from: i64, to: i64) -> Option<i64> {
    samples
        .iter()
        .filter(|sample| sample.t >= from && sample.t < to)
        .filter_map(|sample| sample.heart_rate)
        .filter(|value| (1..=255).contains(value))
        .max()
}

/// Merges position and sample series by timestamp without filling either one in.
fn tcx_points<'a>(
    samples: &'a [WorkoutSample],
    gps: &'a [GpsPoint],
) -> Result<Vec<TcxPoint<'a>>, ExportError> {
    let mut by_time: std::collections::BTreeMap<i64, TcxPoint<'a>> =
        std::collections::BTreeMap::new();
    for point in gps {
        by_time.entry(point.t).or_insert(TcxPoint {
            t: point.t,
            gps: Some(point),
            sample: None,
        });
    }
    for sample in samples {
        by_time
            .entry(sample.t)
            .and_modify(|point| point.sample = Some(sample))
            .or_insert(TcxPoint {
                t: sample.t,
                gps: None,
                sample: Some(sample),
            });
    }
    let points: Vec<TcxPoint<'a>> = by_time.into_values().collect();
    for point in &points {
        if let Some(gps) = point.gps {
            validate_coordinate("latitude", gps.latitude, 90.0)?;
            // TCX's DegreesLongitude_t is -180 <= value < 180, unlike GPX's inclusive range.
            if !gps.longitude.is_finite() || !(-180.0..180.0).contains(&gps.longitude) {
                return Err(ExportError::InvalidCoordinate(format!(
                    "longitude {}",
                    gps.longitude
                )));
            }
            if let Some(altitude) = gps.altitude
                && !altitude.is_finite()
            {
                return Err(ExportError::InvalidCoordinate(format!(
                    "altitude {altitude}"
                )));
            }
        }
    }
    Ok(points)
}

/// Writes one TCX trackpoint with only the data the watch recorded.
fn write_tcx_point(xml: &mut String, point: &TcxPoint<'_>) -> Result<(), ExportError> {
    xml.push_str("          <Trackpoint>\n");
    xml.push_str(&format!(
        "            <Time>{}</Time>\n",
        gpx_time(point.t)?
    ));
    if let Some(gps) = point.gps {
        xml.push_str("            <Position>\n");
        xml.push_str(&format!(
            "              <LatitudeDegrees>{:.7}</LatitudeDegrees>\n",
            gps.latitude
        ));
        xml.push_str(&format!(
            "              <LongitudeDegrees>{:.7}</LongitudeDegrees>\n",
            gps.longitude
        ));
        xml.push_str("            </Position>\n");
    }
    if let Some(altitude) = point
        .gps
        .and_then(|gps| gps.altitude)
        .or_else(|| point.sample.and_then(|sample| sample.altitude_meters))
        .filter(|altitude| altitude.is_finite())
    {
        xml.push_str(&format!(
            "            <AltitudeMeters>{altitude:.1}</AltitudeMeters>\n"
        ));
    }
    if let Some(heart_rate) = point
        .sample
        .and_then(|sample| sample.heart_rate)
        .filter(|value| (1..=255).contains(value))
    {
        xml.push_str("            <HeartRateBpm>\n");
        xml.push_str(&format!("              <Value>{heart_rate}</Value>\n"));
        xml.push_str("            </HeartRateBpm>\n");
    }
    if let Some(cadence) = point
        .sample
        .and_then(|sample| sample.cadence.or(sample.step_rate))
        .filter(|value| (0..=254).contains(value))
    {
        xml.push_str(&format!("            <Cadence>{cadence}</Cadence>\n"));
    }
    xml.push_str("          </Trackpoint>\n");
    Ok(())
}

/// The TCX sport for a workout; every other watch activity stays `Other`.
fn tcx_sport(workout: &WorkoutSummary) -> &'static str {
    match workout.activity_type {
        Some(1 | 5 | 11) => "Running",
        Some(3 | 7 | 141) => "Biking",
        _ => match workout.type_name.as_deref() {
            Some("running" | "indoorRun" | "trailRun") => "Running",
            Some("cycling" | "indoorCycle" | "spinning") => "Biking",
            _ => "Other",
        },
    }
}

/// Appends one CSV field, quoting the separators and quotes a spreadsheet would misread.
fn push_optional(csv: &mut String, value: Option<String>) {
    if let Some(value) = value {
        csv.push_str(&csv_field(&value));
    }
}

/// Escapes one CSV field; plain numbers and dates stay unquoted.
fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// `<type> <number>` or the best available part of it.
fn track_name(workout: &WorkoutSummary) -> String {
    match (workout.type_name.as_deref(), workout.number) {
        (Some(type_name), Some(number)) => format!("{type_name} {number}"),
        (Some(type_name), None) => type_name.to_owned(),
        (None, Some(number)) => format!("workout {number}"),
        (None, None) => "workout".to_owned(),
    }
}

/// GPX time is ISO 8601 UTC with a `Z` suffix.
fn gpx_time(timestamp: i64) -> Result<String, ExportError> {
    chrono::DateTime::from_timestamp(timestamp, 0)
        .map(|value| value.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .ok_or(ExportError::InvalidTimestamp(timestamp))
}

/// Rejects coordinates a GPX consumer cannot place.
fn validate_coordinate(name: &str, value: f64, limit: f64) -> Result<(), ExportError> {
    if !value.is_finite() || value.abs() > limit {
        return Err(ExportError::InvalidCoordinate(format!("{name} {value}")));
    }
    Ok(())
}

/// Prints a number without needless decimals.
fn format_number(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 1e15 {
        return format!("{value:.0}");
    }
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// Escapes the five XML text/attribute characters.
fn xml_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            other => escaped.push(other),
        }
    }
    escaped
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary() -> WorkoutSummary {
        WorkoutSummary {
            number: Some(7),
            start: Some(1_763_684_200),
            type_name: Some("running".to_owned()),
            ..WorkoutSummary::default()
        }
    }

    fn points() -> Vec<GpsPoint> {
        vec![
            GpsPoint {
                t: 1_763_684_200,
                latitude: 48.123_456_7,
                longitude: 11.123_456_7,
                pause: false,
                altitude: Some(512.5),
            },
            GpsPoint {
                t: 1_763_684_210,
                latitude: 48.123_466_7,
                longitude: 11.123_476_7,
                pause: true,
                altitude: None,
            },
        ]
    }

    #[test]
    fn gpx_has_the_expected_shape_and_times() {
        let xml = workout_gpx(&summary(), &points()).expect("gpx");
        let expected = concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
            "<gpx version=\"1.1\" creator=\"huabridge-fit\"",
            " xmlns=\"http://www.topografix.com/GPX/1/1\"",
            " xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"",
            " xsi:schemaLocation=\"http://www.topografix.com/GPX/1/1 ",
            "http://www.topografix.com/GPX/1/1/gpx.xsd\">\n",
            "  <metadata>\n",
            "    <name>running 7</name>\n",
            "    <time>2025-11-21T00:16:40Z</time>\n",
            "  </metadata>\n",
            "  <trk>\n",
            "    <name>running 7</name>\n",
            "    <type>running</type>\n",
            "    <trkseg>\n",
            "      <trkpt lat=\"48.1234567\" lon=\"11.1234567\">\n",
            "        <ele>512.5</ele>\n",
            "        <time>2025-11-21T00:16:40Z</time>\n",
            "      </trkpt>\n",
            "      <trkpt lat=\"48.1234667\" lon=\"11.1234767\">\n",
            "        <time>2025-11-21T00:16:50Z</time>\n",
            "      </trkpt>\n",
            "    </trkseg>\n",
            "  </trk>\n",
            "</gpx>\n"
        );
        assert_eq!(xml, expected);
        assert_well_formed(&xml).expect("well formed");
    }

    #[test]
    fn gpx_escapes_names_and_omits_missing_fields() {
        let mut workout = summary();
        workout.number = None;
        workout.start = None;
        workout.type_name = Some("run & <go>".to_owned());
        let xml = workout_gpx(&workout, &points()[..1]).expect("gpx");
        assert!(xml.contains("<name>run &amp; &lt;go&gt;</name>"));
        assert!(xml.contains("<type>run &amp; &lt;go&gt;</type>"));
        assert!(!xml.contains("<metadata>\n    <time>"));
        assert_well_formed(&xml).expect("well formed");
    }

    #[test]
    fn gpx_rejects_impossible_coordinates_and_timestamps() {
        let mut bad = points();
        bad[0].latitude = 91.0;
        assert!(matches!(
            workout_gpx(&summary(), &bad),
            Err(ExportError::InvalidCoordinate(_))
        ));
        let mut bad = points();
        bad[0].longitude = f64::NAN;
        assert!(matches!(
            workout_gpx(&summary(), &bad),
            Err(ExportError::InvalidCoordinate(_))
        ));
        let mut bad = points();
        bad[0].t = i64::MAX;
        assert!(matches!(
            workout_gpx(&summary(), &bad),
            Err(ExportError::InvalidTimestamp(_))
        ));
    }

    fn indoor_summary() -> WorkoutSummary {
        WorkoutSummary {
            number: Some(42),
            start: Some(1_763_684_200),
            duration_seconds: Some(120),
            distance_meters: Some(0),
            calories: Some(80),
            max_heart_rate: Some(150),
            type_name: Some("indoorRun".to_owned()),
            activity_type: Some(5),
            ..WorkoutSummary::default()
        }
    }

    fn samples() -> Vec<WorkoutSample> {
        vec![
            WorkoutSample {
                t: 1_763_684_200,
                heart_rate: Some(120),
                cadence: Some(170),
                ..WorkoutSample::default()
            },
            WorkoutSample {
                t: 1_763_684_260,
                heart_rate: Some(130),
                cadence: Some(172),
                ..WorkoutSample::default()
            },
        ]
    }

    #[test]
    fn tcx_with_gps_keeps_position_altitude_and_heart_rate_together() {
        let workout = WorkoutSummary {
            duration_seconds: Some(120),
            distance_meters: Some(5_000),
            calories: Some(300),
            ..summary()
        };
        let mut route = points();
        route[1].t = 1_763_684_210;
        let xml = workout_tcx(&workout, &samples(), &[], &route).expect("tcx");
        assert!(xml.contains("<TrainingCenterDatabase"));
        assert!(xml.contains("<Activity Sport=\"Running\">"));
        assert!(xml.contains("<Id>2025-11-21T00:16:40Z</Id>"));
        assert!(xml.contains("<Lap StartTime=\"2025-11-21T00:16:40Z\">"));
        assert!(xml.contains("<DistanceMeters>5000</DistanceMeters>"));
        assert!(xml.contains("<LatitudeDegrees>48.1234567</LatitudeDegrees>"));
        assert!(xml.contains("<LongitudeDegrees>11.1234567</LongitudeDegrees>"));
        assert!(xml.contains("<AltitudeMeters>512.5</AltitudeMeters>"));
        assert!(xml.contains("<HeartRateBpm>"));
        assert!(xml.contains("<Value>120</Value>"));
        assert_well_formed(&xml).expect("well formed");
    }

    #[test]
    fn tcx_for_an_indoor_workout_writes_a_recorded_zero_distance() {
        let xml = workout_tcx(&indoor_summary(), &samples(), &[], &[]).expect("indoor tcx");
        assert!(xml.contains("<Activity Sport=\"Running\">"));
        assert!(xml.contains("<TotalTimeSeconds>120</TotalTimeSeconds>"));
        assert!(xml.contains("<DistanceMeters>0</DistanceMeters>"));
        assert!(xml.contains("<Calories>80</Calories>"));
        assert!(xml.contains("<Cadence>170</Cadence>"));
        assert!(!xml.contains("<Position>"));
        assert!(!xml.contains("<AltitudeMeters>"));
        assert_well_formed(&xml).expect("well formed");
    }

    #[test]
    fn tcx_sections_do_not_become_laps_without_per_lap_calories() {
        let sections = vec![
            Section {
                number: Some(1),
                time: Some(60),
                distance: Some(1_000),
                heart_rate: Some(140),
                ..Section::default()
            },
            Section {
                number: Some(2),
                time: Some(60),
                distance: Some(1_000),
                ..Section::default()
            },
        ];
        let samples = vec![
            WorkoutSample {
                t: 1_763_684_200,
                heart_rate: Some(120),
                ..WorkoutSample::default()
            },
            WorkoutSample {
                t: 1_763_684_260,
                heart_rate: Some(150),
                ..WorkoutSample::default()
            },
        ];
        let xml = workout_tcx(&indoor_summary(), &samples, &sections, &[]).expect("single lap");
        assert_eq!(xml.matches("<Lap StartTime=").count(), 1);
        assert!(!xml.contains("<Lap StartTime=\"2025-11-21T00:17:40Z\">"));
        assert!(xml.contains("<AverageHeartRateBpm>"));
        assert!(xml.contains("<Value>135</Value>"));
        assert!(xml.contains("<Value>150</Value>"));
        assert_well_formed(&xml).expect("well formed");
    }

    #[test]
    fn tcx_refuses_a_missing_required_measurement_instead_of_writing_zero() {
        let mut no_distance = indoor_summary();
        no_distance.distance_meters = None;
        assert!(matches!(
            workout_tcx(&no_distance, &[], &[], &[]),
            Err(ExportError::TcxUnavailable {
                issue: TcxIssue::MissingDistance,
                ..
            })
        ));

        let mut no_calories = indoor_summary();
        no_calories.calories = None;
        assert!(matches!(
            workout_tcx(&no_calories, &[], &[], &[]),
            Err(ExportError::TcxUnavailable {
                issue: TcxIssue::MissingCalories,
                ..
            })
        ));

        let mut no_start = indoor_summary();
        no_start.start = None;
        assert!(matches!(
            workout_tcx(&no_start, &[], &[], &[]),
            Err(ExportError::TcxUnavailable {
                issue: TcxIssue::MissingStart,
                ..
            })
        ));
        assert_eq!(
            TcxIssue::MissingDistance.reason(),
            "the workout has no recorded distance"
        );
    }

    #[test]
    fn gpx_availability_rejects_one_unusable_point() {
        assert!(gpx_available(&points()));
        assert!(!gpx_available(&[]));
        let mut bad = points();
        bad[1].altitude = Some(f64::NAN);
        assert!(!gpx_available(&bad));
        let mut bad = points();
        bad[1].longitude = 181.0;
        assert!(!gpx_available(&bad));
    }

    #[test]
    fn tcx_rejects_a_position_outside_its_stricter_longitude_range() {
        let mut route = points();
        route[1].longitude = 180.0;
        assert!(matches!(
            workout_tcx(&indoor_summary(), &samples(), &[], &route),
            Err(ExportError::TcxUnavailable {
                issue: TcxIssue::InvalidPosition,
                ..
            })
        ));
    }

    #[test]
    fn tcx_from_the_store_uses_recorded_values_and_gpx_needs_a_track() {
        use crate::records::DeviceRecord;

        let directory = tempfile::tempdir().expect("temp dir");
        let database =
            Database::open(directory.path().join("store.sqlite3")).expect("open database");
        database
            .upsert_device(&DeviceRecord::new("AA:BB:CC:DD:EE:FF"))
            .expect("device");
        let mut workout = summary();
        workout.number = Some(9);
        workout.duration_seconds = Some(60);
        workout.distance_meters = Some(1_200);
        workout.calories = Some(75);
        database
            .upsert_workout("AA:BB:CC:DD:EE:FF", &workout)
            .expect("workout");
        assert!(matches!(
            workout_gpx_from_store(&database, "AA:BB:CC:DD:EE:FF", 9),
            Err(ExportError::NoGps(9))
        ));
        let tcx = workout_tcx_from_store(&database, "AA:BB:CC:DD:EE:FF", 9).expect("stored tcx");
        assert!(tcx.contains("<TotalTimeSeconds>60</TotalTimeSeconds>"));
        assert!(tcx.contains("<DistanceMeters>1200</DistanceMeters>"));
        assert!(tcx.contains("<Calories>75</Calories>"));
        assert_well_formed(&tcx).expect("well formed");
    }

    #[test]
    fn daily_csv_names_units_and_leaves_unrecorded_measurements_empty() {
        let rows = vec![
            DailyMetricRow {
                date: "2025-11-20".to_owned(),
                steps: Some(0),
                calories: Some(120),
                distance_meters: Some(1_500),
                heart_rate_average: Some(72.25),
                resting_heart_rate: None,
                stress_average: None,
                spo2_average: Some(97.0),
                sleep_score: Some(81),
            },
            DailyMetricRow {
                date: "2025-11-21".to_owned(),
                steps: None,
                calories: None,
                distance_meters: None,
                heart_rate_average: None,
                resting_heart_rate: None,
                stress_average: Some(31.5),
                spo2_average: None,
                sleep_score: None,
            },
        ];
        let csv = daily_metric_csv(&rows);
        assert_eq!(
            csv.lines().next().expect("header"),
            "date,steps,caloriesKcal,distanceMeters,heartRateBpm,restingHeartRateBpm,stressAvg,spo2Percent,sleepScore"
        );
        assert!(csv.contains("2025-11-20,0,120,1500,72.25,,,97,81\n"));
        assert!(csv.contains("2025-11-21,,,,,,31.5,,\n"));
        assert!(csv.ends_with('\n'));
        assert_eq!(csv_field("a,b\"c"), "\"a,b\"\"c\"");
        assert_eq!(daily_metric_csv(&[]).lines().count(), 1);
    }

    #[test]
    fn csv_has_one_row_per_point_and_prints_sums_and_averages() {
        let points = vec![
            MetricPoint {
                start: 1_763_684_200,
                start_iso: "2025-11-21T00:16:40Z".to_owned(),
                count: 1,
                value: 400.0,
            },
            MetricPoint {
                start: 1_763_684_260,
                start_iso: "2025-11-21T00:17:40Z".to_owned(),
                count: 3,
                value: 72.333_333,
            },
        ];
        assert_eq!(
            metric_csv(Metric::Steps, &points[..1]),
            "isoTime,steps\n2025-11-21T00:16:40Z,400\n"
        );
        assert_eq!(
            metric_csv(Metric::HeartRate, &points),
            "isoTime,heartRate\n2025-11-21T00:16:40Z,400\n2025-11-21T00:17:40Z,72.333\n"
        );
        assert_eq!(metric_csv(Metric::Spo2, &[]), "isoTime,spo2\n");
    }

    #[test]
    fn exports_read_from_the_store_and_write_private_files() {
        use crate::records::{DeviceRecord, Metric};

        let directory = tempfile::tempdir().expect("temp dir");
        let database =
            Database::open(directory.path().join("store.sqlite3")).expect("open database");
        database
            .upsert_device(&DeviceRecord::new("AA:BB:CC:DD:EE:FF"))
            .expect("device");
        database
            .upsert_workout("AA:BB:CC:DD:EE:FF", &summary())
            .expect("workout");
        database
            .upsert_gps_points("AA:BB:CC:DD:EE:FF", 7, &points())
            .expect("gps");

        let xml = workout_gpx_from_store(&database, "AA:BB:CC:DD:EE:FF", 7).expect("stored gpx");
        assert_eq!(
            Some(xml.as_str()),
            workout_gpx(&summary(), &points()).ok().as_deref()
        );
        assert!(matches!(
            workout_gpx_from_store(&database, "AA:BB:CC:DD:EE:FF", 8),
            Err(ExportError::WorkoutNotFound(8))
        ));

        let csv = metric_csv_from_store(
            &database,
            "AA:BB:CC:DD:EE:FF",
            Metric::Steps,
            0,
            1,
            Bucket::Day,
        )
        .expect("stored csv");
        assert_eq!(csv, "isoTime,steps\n");

        let path = directory.path().join("exports/run.gpx");
        write_file(&path, &xml).expect("write gpx");
        assert_eq!(fs::read_to_string(&path).expect("read gpx"), xml);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(
                fs::metadata(&path).expect("metadata").permissions().mode() & 0o777,
                0o600
            );
        }
    }

    /// Minimal well-formedness check: every start tag has a matching end tag.
    fn assert_well_formed(xml: &str) -> Result<(), String> {
        let mut stack: Vec<String> = Vec::new();
        let mut rest = xml;
        while let Some(open) = rest.find('<') {
            let close = rest[open..]
                .find('>')
                .ok_or_else(|| format!("unterminated tag at {}", &rest[open..]))?;
            let tag = &rest[open + 1..open + close];
            if tag.starts_with('?') {
                rest = &rest[open + close + 1..];
                continue;
            }
            if let Some(name) = tag.strip_prefix('/') {
                let expected = stack.pop().ok_or_else(|| format!("unexpected </{name}>"))?;
                if expected != name {
                    return Err(format!("</{name}> closes <{expected}>"));
                }
            } else if !tag.ends_with('/') && !tag.starts_with('!') {
                let name = tag.split_whitespace().next().unwrap_or_default();
                stack.push(name.to_owned());
            }
            rest = &rest[open + close + 1..];
        }
        if stack.is_empty() {
            Ok(())
        } else {
            Err(format!("unclosed tags {stack:?}"))
        }
    }
}
