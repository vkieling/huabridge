//! Basic sleep records and periods (`07/0C`, `07/0D`).

/// Basic sleep records (`07/0D`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SleepTruth {
    /// Records in chronological order.
    pub records: Vec<SleepRecordTruth>,
    /// Earliest period start.
    pub since: u32,
    /// Latest period end.
    pub until: u32,
}

/// One `07/0D` record: the watch's grouping of contiguous sleep periods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SleepRecordTruth {
    /// Wire index (`07/0D` request tag `02`).
    pub index: u16,
    /// Periods inside the record.
    pub periods: Vec<SleepPeriodTruth>,
}

impl SleepRecordTruth {
    /// First second the record covers.
    #[must_use]
    pub fn start(&self) -> u32 {
        self.periods.first().map_or(0, |period| period.start)
    }

    /// One second past the last period.
    #[must_use]
    pub fn end(&self) -> u32 {
        self.periods.last().map_or(0, SleepPeriodTruth::end)
    }
}

/// One sleep period (`07/0D` tag `83`).
///
/// Night-time periods carry `0x06` (light) and `0x07` (deep), the only codes named as sleep; a
/// few daytime periods carry 1/2/3 so the consumer's filter is exercised. Only the raw code is
/// carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SleepPeriodTruth {
    /// Raw stage code (`0x04`).
    pub type_code: u8,
    /// Start second (`0x05`, first four bytes).
    pub start: u32,
    /// Duration in minutes (`0x05`, last two bytes).
    pub minutes: u16,
}

impl SleepPeriodTruth {
    /// One second past the period.
    #[must_use]
    pub fn end(&self) -> u32 {
        self.start + u32::from(self.minutes) * 60
    }
}

/// True when `[since, until)` overlaps `[start, end)`.
#[must_use]
pub fn overlaps(start: u32, end: u32, since: u32, until: u32) -> bool {
    start < until && end > since
}
