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

mod day;
mod device;
mod names;
mod sleep;
mod workouts;

#[cfg(test)]
mod tests;

pub use day::{daily_metrics, day_detail, day_summary};
pub(crate) use device::{alarms, watchface_infos, watchfaces};
pub use device::{
    area_sync_status, capability_report, device_info, music_library, source_statuses, sync_log,
};
pub use names::{
    DisplayName, NameSource, device_name, is_address_like, is_cosmetic_label,
    is_usable_device_name, model_name, profile_for_model, profile_input_name, resolve_device_name,
};
pub use sleep::{sleep_night, sleep_nights};
pub use workouts::{workout_detail, workouts, workouts_durable};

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
