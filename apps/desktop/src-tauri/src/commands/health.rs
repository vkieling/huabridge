//! Day, sleep and workout reads for the Today, Sleep and Workouts screens.

use super::*;

/// One day's headline numbers.
///
/// # Errors
///
/// [`CommandError`] for a malformed date or a store/cache failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn day_summary(
    state: State<'_, Arc<AppState>>,
    date: String,
) -> CommandResult<DaySummary> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| crate::queries::day_summary(database, &cache, &address, &date))
}

/// One day at minute resolution for the Day details screen.
///
/// # Errors
///
/// [`CommandError`] for a malformed date or a store/cache failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn day_detail(
    state: State<'_, Arc<AppState>>,
    date: String,
) -> CommandResult<DayDetail> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| crate::queries::day_detail(database, &cache, &address, &date))
}

/// One value per day for the trends window.
///
/// # Errors
///
/// [`CommandError`] for a malformed date or a store/cache failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn daily_metrics(
    state: State<'_, Arc<AppState>>,
    from: String,
    to: String,
) -> CommandResult<Vec<DayMetric>> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| {
        crate::queries::daily_metrics(database, &cache, &address, &from, &to)
    })
}

/// The last nights, newest first.
///
/// # Errors
///
/// [`CommandError`] for a store/cache failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn sleep_nights(
    state: State<'_, Arc<AppState>>,
    limit: u32,
) -> CommandResult<Vec<SleepNight>> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    state.with_database(|database| crate::queries::sleep_nights(database, &cache, &address, limit))
}

/// One night.
///
/// # Errors
///
/// [`CommandError::SleepNightNotFound`] when the watch has no record for that date.
#[tauri::command]
#[specta::specta]
pub(crate) fn sleep_night(
    state: State<'_, Arc<AppState>>,
    date: String,
) -> CommandResult<SleepNight> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| crate::queries::sleep_night(database, &cache, &address, &date))
}

/// The workouts in the store, newest first.
///
/// # Errors
///
/// [`CommandError`] for a cache or store failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn workouts(state: State<'_, Arc<AppState>>) -> CommandResult<Vec<WorkoutSummary>> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| crate::queries::workouts_durable(database, &cache, &address))
}

/// One workout's summary, samples, route and derived baselines.
///
/// # Errors
///
/// [`CommandError`] for a cache or store failure.
#[tauri::command]
#[specta::specta]
pub(crate) fn workout(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> CommandResult<WorkoutDetailPayload> {
    let (address, _) = state.current_device();
    let cache = state.cache(&address)?;
    state.with_database(|database| crate::queries::workout_detail(database, &cache, &address, &id))
}
