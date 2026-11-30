//! Workout and daily-trend file exports.

use super::*;

/// Saves one stored workout as GPX or TCX in HuaBridge's private exports folder.
///
/// The command builds the path itself; the caller names a workout and a format, never a folder.
/// GPX refuses a workout without GPS points. TCX also handles an indoor workout, with time,
/// laps and heart rate where the watch recorded them.
///
/// # Errors
///
/// [`CommandError::Export`] for an unknown workout, an unusable route or timestamp, or a file that
/// cannot be written, and [`CommandError::Store`] for a store failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn export_workout(
    state: State<'_, Arc<AppState>>,
    id: String,
    format: ExportFormat,
) -> CommandResult<ExportFile> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    let number = id
        .parse::<i64>()
        .map_err(|_| CommandError::Export("That workout id is not a number.".to_owned()))?;
    state.with_database(|database| {
        crate::persist::ensure_durable_documents(database, &cache, &address)?;
        let detail = database.workout_detail(&address, number)?.ok_or_else(|| {
            CommandError::Export("That workout is no longer in the local store.".to_owned())
        })?;
        let contents = match format {
            ExportFormat::Gpx => workout_gpx_from_store(database, &address, number),
            ExportFormat::Tcx => workout_tcx_from_store(database, &address, number),
        }
        .map_err(export_error)?;
        let file_name = workout_export_name(&detail.summary, number, format);
        let path = export_directory(database).join(&file_name);
        huabridge_store::export::write_file(&path, &contents).map_err(export_error)?;
        Ok(ExportFile {
            path: path.to_string_lossy().into_owned(),
            file_name,
            byte_count: u64::try_from(contents.len()).unwrap_or(u64::MAX),
        })
    })
}

/// Saves the selected Trends date range as a daily CSV in HuaBridge's private exports folder.
///
/// The rows come from the same `daily_metrics` query the Trends screen reads, for the inclusive
/// `from`/`to` days the caller names. Missing measurements stay empty cells; the header carries
/// every unit.
///
/// # Errors
///
/// [`CommandError::BadDate`] for a malformed date, [`CommandError::Export`] when the file cannot
/// be written, and [`CommandError::Store`] for a store failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn export_daily_metrics(
    state: State<'_, Arc<AppState>>,
    from: String,
    to: String,
) -> CommandResult<ExportFile> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| {
        let days = crate::queries::daily_metrics(database, &cache, &address, &from, &to)?;
        let contents = daily_metric_csv(&daily_export_rows(days));
        let file_name = daily_export_name(&from, &to);
        let path = export_directory(database).join(&file_name);
        huabridge_store::export::write_file(&path, &contents).map_err(export_error)?;
        Ok(ExportFile {
            path: path.to_string_lossy().into_owned(),
            file_name,
            byte_count: u64::try_from(contents.len()).unwrap_or(u64::MAX),
        })
    })
}

/// Reveals HuaBridge's private exports folder in the system file manager.
///
/// The command takes no path: the folder is always the one the export commands write.
///
/// # Errors
///
/// [`CommandError::Export`] when the folder cannot be created or opened.
#[tauri::command]
#[specta::specta]
pub(crate) fn reveal_exports(state: State<'_, Arc<AppState>>) -> CommandResult<()> {
    state.with_database(|database| {
        let directory = export_directory(database);
        std::fs::create_dir_all(&directory).map_err(|_| {
            CommandError::Export("The exports folder could not be created.".to_owned())
        })?;
        reveal_folder(&directory)
    })
}

/// The exports folder under the store's private data directory.
pub(crate) fn export_directory(database: &huabridge_store::schema::Database) -> std::path::PathBuf {
    database.data_dir().join("exports")
}

/// `<date>-<kind>-<number>.<extension>`, built only from stored values.
pub(crate) fn workout_export_name(
    workout: &huabridge_proto::codec::workout::WorkoutSummary,
    number: i64,
    format: ExportFormat,
) -> String {
    let date = workout
        .start
        .map_or_else(|| "unknown-date".to_owned(), crate::time::local_date);
    let kind = workout
        .type_name
        .as_deref()
        .map(export_slug)
        .filter(|slug| !slug.is_empty())
        .unwrap_or_else(|| "workout".to_owned());
    let extension = match format {
        ExportFormat::Gpx => "gpx",
        ExportFormat::Tcx => "tcx",
    };
    format!("{date}-{kind}-{number}.{extension}")
}

/// `huabridge-daily-<from>-to-<to>.csv`, with the parsed dates as its only inputs.
pub(crate) fn daily_export_name(from: &str, to: &str) -> String {
    format!("huabridge-daily-{from}-to-{to}.csv")
}

/// Turns the Trends rows into CSV rows without turning a missing measure into a zero.
pub(crate) fn daily_export_rows(days: Vec<DayMetric>) -> Vec<DailyMetricRow> {
    days.into_iter()
        .map(|day| DailyMetricRow {
            date: day.date,
            steps: day.steps_recorded.then_some(day.steps),
            calories: day.kcal_recorded.then_some(day.kcal),
            distance_meters: day.distance_recorded.then_some(day.distance_meters),
            heart_rate_average: day.heart_rate_avg,
            resting_heart_rate: day.resting_heart_rate,
            stress_average: day.stress_avg,
            spo2_average: day.spo2_avg,
            sleep_score: day.sleep_score,
        })
        .collect()
}

/// Keeps a stored label from becoming a path or an empty file stem.
pub(crate) fn export_slug(text: &str) -> String {
    let mut slug = String::new();
    for character in text.chars() {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if matches!(character, '-' | '_') {
            slug.push(character);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

/// A message that does not repeat coordinates, timestamps or a filesystem path.
pub(crate) fn export_error(error: ExportError) -> CommandError {
    match error {
        ExportError::WorkoutNotFound(_) => {
            CommandError::Export("That workout is no longer in the local store.".to_owned())
        }
        ExportError::NoGps(_) => CommandError::Export(
            "This workout has no usable GPS track, so GPX was not written.".to_owned(),
        ),
        ExportError::TcxUnavailable { issue, .. } => {
            CommandError::Export(format!("TCX was not written because {}.", issue.reason()))
        }
        ExportError::InvalidCoordinate(_) => CommandError::Export(
            "The stored route has a point the file format cannot place.".to_owned(),
        ),
        ExportError::InvalidTimestamp(_) => CommandError::Export(
            "The stored workout has a time the file format cannot represent.".to_owned(),
        ),
        ExportError::Io { .. } => CommandError::Export(
            "The file could not be written to HuaBridge's exports folder.".to_owned(),
        ),
        ExportError::Store(message) => CommandError::Store(message),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn reveal_folder(path: &std::path::Path) -> CommandResult<()> {
    let status = std::process::Command::new("/usr/bin/open")
        .arg(path)
        .status()
        .map_err(|_| CommandError::Export("The exports folder could not be opened.".to_owned()))?;
    if status.success() {
        Ok(())
    } else {
        Err(CommandError::Export(
            "The exports folder could not be opened.".to_owned(),
        ))
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn reveal_folder(_path: &std::path::Path) -> CommandResult<()> {
    Err(CommandError::Export(
        "Opening the exports folder is only wired on macOS in this build.".to_owned(),
    ))
}

/* ------------------------------------------------------------------- watch */
