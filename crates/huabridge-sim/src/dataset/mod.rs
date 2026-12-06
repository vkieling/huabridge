//! Synthetic Fit 4 dataset. S2a.
//!
//! [`SimDataset::generate`] builds a deterministic 30-day history for the virtual watch and keeps
//! the ground truth next to the wire layouts, so responder tests can compare parsed output
//! against the values the simulator meant to send.
//!
//! Sources:
//!
//! - counts, ranges and quirks: `docs/data/fit4-observed.md`;
//! - byte layouts: `docs/data/{activity,sleep,workouts}.md`;
//! - capability table: duplicated from the documented service and command tables because the
//!   simulator must not use `huabridge_proto::codec`.
//!
//! The file generator encodes the `sequence_data` file and the GPS/PDR tracks from the truth
//! stored here.

use chrono::{DateTime, Utc};

mod activity;
mod builder;
mod device;
mod sleep;
mod trusleep;
mod workout_gen;
mod workouts;

pub use self::activity::*;
pub use self::device::*;
pub use self::sleep::*;
pub use self::trusleep::*;
pub use self::workouts::*;

/// Minutes per day, used to date generated records.
const MINUTES_PER_DAY: u32 = 24 * 60;

/// Seconds per day.
const SECONDS_PER_DAY: u32 = 24 * 60 * 60;

/// The synthetic watch's whole ground truth.
///
/// `Debug` prints every field; nothing here is secret (device identity is fake, and health values
/// are synthetic by construction).
#[derive(Debug, Clone, PartialEq)]
pub struct SimDataset {
    /// Seed the dataset was generated from.
    pub seed: u64,
    /// Wall clock the dataset was dated against.
    pub generated_at: DateTime<Utc>,
    /// Product information and battery truth.
    pub device: DeviceTruth,
    /// Capability map truth (`01/02`, `01/03`, `01/37`).
    pub capabilities: CapabilitiesTruth,
    /// Per-minute activity records and daily totals (`07/03`, `07/0A`, `07/0B`).
    pub activity: ActivityTruth,
    /// Basic sleep records and periods (`07/0C`, `07/0D`).
    pub sleep: SleepTruth,
    /// TruSleep dictionary records for the stale `sequence_data` file.
    pub tru_sleep: TruSleepTruth,
    /// Workout summaries and per-workout series (`17/07`, `17/08`, `17/0A`, `17/0C`, `17/14`, `17/16`).
    pub workouts: WorkoutsTruth,
}

impl SimDataset {
    /// Trims the generated history to the last `days` days.
    ///
    /// The simulator generates the Fit 4's 30-day history once; a second model with a smaller
    /// dataset keeps the same value ranges and wire shapes but reports a shorter window. Indices
    /// are reassigned because `07/0B`, `07/0D` and `17/07` address records by their position.
    pub fn trim_history(&mut self, days: u32) {
        let now = epoch(self.generated_at.timestamp());
        let cutoff = now.saturating_sub(days.saturating_mul(SECONDS_PER_DAY));

        self.activity.records.retain(|record| record.end() > cutoff);
        for (position, record) in self.activity.records.iter_mut().enumerate() {
            record.index = index_of(position);
        }
        let day_start = now.saturating_sub(SECONDS_PER_DAY);
        let mut totals = ActivityTotalsTruth::default();
        let mut millicalories = 0_u64;
        for sample in self
            .activity
            .records
            .iter()
            .flat_map(|record| record.samples.iter())
            .filter(|sample| sample.timestamp >= day_start)
        {
            totals.steps = totals.steps.saturating_add(u32::from(sample.steps));
            totals.distance_meters = totals
                .distance_meters
                .saturating_add(u32::from(sample.distance_meters));
            millicalories = millicalories.saturating_add(u64::from(sample.calories_millicalories));
        }
        totals.calories = u16::try_from(millicalories / 1_000).unwrap_or(u16::MAX);
        self.activity.totals = totals;

        self.sleep.records.retain(|record| record.end() > cutoff);
        for (position, record) in self.sleep.records.iter_mut().enumerate() {
            record.index = index_of(position);
        }
        self.sleep.since = self
            .sleep
            .records
            .first()
            .map_or(0, SleepRecordTruth::start);
        self.sleep.until = self.sleep.records.last().map_or(0, SleepRecordTruth::end);

        self.workouts
            .workouts
            .retain(|workout| workout.end > cutoff);
        for (position, workout) in self.workouts.workouts.iter_mut().enumerate() {
            workout.number = u16::try_from(position + 1).unwrap_or(u16::MAX);
        }
    }

    /// Looks a workout up by the number the watch reports.
    #[must_use]
    pub fn workout(&self, number: u16) -> Option<&WorkoutTruth> {
        self.workouts
            .workouts
            .iter()
            .find(|workout| workout.number == number)
    }
}

/// Clamps an epoch second into the wire's unsigned 32-bit range instead of panicking.
fn epoch(seconds: i64) -> u32 {
    match u32::try_from(seconds) {
        Ok(value) => value,
        Err(_) if seconds < 0 => 0,
        Err(_) => u32::MAX,
    }
}

/// Wire indexes are `u16`; a dataset this size cannot overflow, but a cast must not trap.
fn index_of(index: usize) -> u16 {
    u16::try_from(index).unwrap_or(u16::MAX)
}
