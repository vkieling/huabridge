//! GPX and CSV export. Lane G.
//!
//! The Swift CLI wrote JSON samples (`macos/Sources/HuaweiFitCLI/SampleStore.swift`,
//! `docs/data/samples.md`); this module adds the two interchange formats the desktop app offers.
//! GPX 1.1 follows the schema at `http://www.topografix.com/GPX/1/1`; CSV is one file per metric
//! so a spreadsheet can chart it without parsing JSON.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use huabridge_proto::codec::workout::WorkoutSummary;
use huabridge_proto::parsers::gps::GpsPoint;
use thiserror::Error;

use crate::records::{Bucket, Metric, MetricPoint, RecordError};
use crate::schema::Database;

/// Errors from GPX and CSV export.
///
/// There is no Swift counterpart; the Swift CLI only wrote the pretty-printed JSON samples.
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
    workout_gpx(&detail.summary, &detail.gps)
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
