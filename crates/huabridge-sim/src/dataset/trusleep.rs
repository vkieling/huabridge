//! TruSleep dictionary content for the stale `sequence_data` file.

/// Dictionary id of the TruSleep `sequence_data` file (`docs/data/sleep.md`).
pub const TRU_SLEEP_DICT_ID: u32 = 700_013;
/// File type of the TruSleep `sequence_data` file (`docs/data/files.md`).
pub const TRU_SLEEP_FILE_TYPE: u16 = 0x16;

/// Number of stale TruSleep records in the synthetic file.
pub const TRU_SLEEP_RECORD_COUNT: usize = 37;

/// How many days before `now` the stale TruSleep records start.
pub(super) const TRU_SLEEP_AGE_DAYS: u32 = 200;

/// Stale TruSleep dictionary content (`sequence_data`, dictionary 700013).
#[derive(Debug, Clone, PartialEq)]
pub struct TruSleepTruth {
    /// Dictionary id carried by `2C/01` tag `0C` and `2C/04` tag `04`.
    pub dict_id: u32,
    /// File type (`0x16`).
    pub file_type: u16,
    /// Records, oldest first. The observed watch only had records from months earlier.
    pub records: Vec<TruSleepRecordTruth>,
}

/// One TruSleep night.
#[derive(Debug, Clone, PartialEq)]
pub struct TruSleepRecordTruth {
    /// Record start (`start` in the container format).
    pub start: u32,
    /// Record end (`end` in the container format).
    pub end: u32,
    /// Summary dictionary values.
    pub summary: Vec<TruSleepSummaryValue>,
    /// Stage records; duration and raw stage code.
    pub stages: Vec<TruSleepStageTruth>,
}

/// One dictionary value in a TruSleep summary.
#[derive(Debug, Clone, PartialEq)]
pub struct TruSleepSummaryValue {
    /// Dictionary id (for example 700013245 `sleepScore`).
    pub dict_id: u32,
    /// Typed value; the responder maps the variant to the summary value type.
    pub value: TruSleepValue,
}

/// Value types `HuaweiTrueSleepSequenceDataParser` decodes.
#[derive(Debug, Clone, PartialEq)]
pub enum TruSleepValue {
    /// Type 1/2/4: integer.
    Int(i32),
    /// Type 3: long.
    Long(i64),
    /// Type 5: string.
    String(String),
    /// Type 6: double bits.
    Double(f64),
}

/// One TruSleep stage record (little-endian 8-byte wire record).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TruSleepStageTruth {
    /// Duration in seconds.
    pub duration_seconds: u32,
    /// Raw dictionary stage; 1 light, 2 REM, 3 deep, 4 awake, 5 nap (`docs/data/sleep.md`).
    pub status: u8,
}
