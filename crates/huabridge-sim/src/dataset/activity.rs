//! Per-minute activity records and daily totals (`07/03`, `07/0B`).

/// Days of per-minute activity and workout history the dataset covers.
pub const ACTIVITY_DAYS: u32 = 30;

/// Minutes covered by one `07/0B` record.
///
/// 36 minutes gives 40 records per day (the last one holds the 24-minute remainder), a plausible
/// page count that stays well below the default `--max-records 2000`.
pub const ACTIVITY_RECORD_MINUTES: usize = 36;

/// Daily totals for the current day (`07/03`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActivityTotalsTruth {
    /// Steps summed over every `0x83` container.
    pub steps: u32,
    /// Calories, reported unchanged by the reader.
    pub calories: u16,
    /// Distance in metres.
    pub distance_meters: u32,
}

/// Per-minute activity grouped into watch records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityTruth {
    /// Records in chronological order; the index is the wire index.
    pub records: Vec<ActivityRecordTruth>,
    /// Totals for the day the dataset ends on.
    pub totals: ActivityTotalsTruth,
}

/// One `07/0B` record: a base timestamp and up to 34 per-minute samples.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityRecordTruth {
    /// Wire index (`07/0B` request tag `02`).
    pub index: u16,
    /// Base timestamp (`07/0B` response tag `03`).
    pub base_timestamp: u32,
    /// Samples in minute order.
    pub samples: Vec<ActivitySampleTruth>,
}

impl ActivityRecordTruth {
    /// First second the record covers.
    #[must_use]
    pub fn start(&self) -> u32 {
        self.base_timestamp
    }

    /// One second past the last sample.
    #[must_use]
    pub fn end(&self) -> u32 {
        self.samples
            .last()
            .map_or(self.base_timestamp, |sample| sample.timestamp + 60)
    }
}

/// One per-minute activity sample (`07/0B` tag `06`, bitmap 1 + bitmap 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActivitySampleTruth {
    /// Sample time (`base + 60 × offset`).
    pub timestamp: u32,
    /// Steps in the minute (bitmap 1, bit `0x02`).
    pub steps: u16,
    /// Calories in millicalories (bitmap 1, bit `0x04`).
    pub calories_millicalories: u16,
    /// Distance in metres (bitmap 1, bit `0x08`).
    pub distance_meters: u16,
    /// Heart rate (bitmap 1, bit `0x40`).
    pub heart_rate: u8,
    /// SpO₂ percent (bitmap 2, bit `0x01`).
    pub spo2: u8,
    /// Resting heart rate (bitmap 2, bit `0x02`).
    pub resting_heart_rate: u8,
}
