//! Workout summaries and per-workout series (`17/07` through `17/16`).

/// `maxMET` of the synthetic long run: `819200 × 3.5 ÷ 65536 = 43.75 ml/kg/min`.
pub const LONG_RUN_MAX_MET: u32 = 819_200;

/// Workout history (`17/07` list, `17/08` summary and the per-workout series).
#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutsTruth {
    /// Whether `17/15` advertises `newSteps` (bit `0x02`).
    pub supports_new_steps: bool,
    /// Workouts in chronological order, numbered from 1.
    pub workouts: Vec<WorkoutTruth>,
}

/// One workout and its ground truth.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkoutTruth {
    /// Watch number (`17/07` tag `06`, `17/08` tag `02`).
    pub number: u16,
    /// Activity type (`17/08` tag `14`).
    pub activity_type: u8,
    /// Status (`17/08` tag `03`).
    pub status: u8,
    /// Start second (`17/08` tag `04`).
    pub start: u32,
    /// End second (`17/08` tag `05`).
    pub end: u32,
    /// Calories in kcal (`17/08` tag `06`).
    pub calories: u32,
    /// Distance in metres (`17/08` tag `07`).
    pub distance_meters: u32,
    /// Steps (`17/08` tag `08`).
    pub steps: u32,
    /// Total time (`17/08` tag `09`).
    pub total_time: u32,
    /// Duration in seconds (`17/08` tag `12`).
    pub duration_seconds: u32,
    /// Elevation gain in tenths of a metre (`17/08` tag `0B`, signed).
    pub elevation_gain_tenths: i32,
    /// Elevation loss in tenths of a metre (`17/08` tag `1B`, signed).
    pub elevation_loss_tenths: i32,
    /// Maximum altitude in tenths of a metre (`17/08` tag `1C`, signed).
    pub max_altitude_tenths: i32,
    /// Minimum altitude in tenths of a metre (`17/08` tag `1D`, signed).
    pub min_altitude_tenths: i32,
    /// Minimum heart rate (`17/08` tag `0C`, first byte).
    pub min_heart_rate: u8,
    /// Maximum heart rate (`17/08` tag `0C`, second byte).
    pub max_heart_rate: u8,
    /// Workout load (`17/08` tag `0D`).
    pub workout_load: u16,
    /// Aerobic training effect in tenths (`17/08` tag `0E`).
    pub aerobic_effect_tenths: u16,
    /// Anaerobic training effect in tenths (`17/08` tag `20`).
    pub anaerobic_effect_tenths: u8,
    /// `maxMET` (`17/08` tag `10`); VO₂max is `maxMET × 3.5 ÷ 65536`.
    pub max_met: u32,
    /// Recovery time in minutes (`17/08` tag `11`).
    pub recovery_time_minutes: u16,
    /// Heart-rate zone method (`17/08` tag `24`); `0` MHR, `1` HRR, `3` LTHR.
    pub hr_zone_type: u8,
    /// Sample pages (`17/0A` data numbers, in order).
    pub data_pages: Vec<WorkoutDataPageTruth>,
    /// Pace pages (`17/0C` pace numbers, in order).
    pub pace_pages: Vec<Vec<PaceBlockTruth>>,
    /// SpO₂ pages (`17/14` numbers, in order).
    pub spo2_pages: Vec<Vec<Spo2PointTruth>>,
    /// Section pages (`17/16` numbers, in order).
    pub sections_pages: Vec<Vec<WorkoutSectionTruth>>,
    /// GPS track; the responder writes `<number>_gps.bin`. Empty when the watch has no file.
    pub gps_track: Vec<GeoPointTruth>,
    /// PDR track; the responder writes `<number>_pdr.bin`. Empty when the watch has no file.
    pub pdr_track: Vec<PdrPointTruth>,
    /// The observed Fit 4 answered `2C/01` for one old PDR file without a file id; this flag makes
    /// the responder play that quirk (`docs/data/fit4-observed.md`, quirk 7).
    pub pdr_file_missing: bool,
}

impl WorkoutTruth {
    /// VO₂max in ml/kg/min, derived exactly as `17/08` readers do.
    #[must_use]
    pub fn vo2_max_ml_kg_min(&self) -> f64 {
        f64::from(self.max_met) * 3.5 / 65_536.0
    }

    /// True when the workout count's `0E` flag is set: at least one trajectory file exists.
    #[must_use]
    pub fn has_trajectory(&self) -> bool {
        !self.gps_track.is_empty() || !self.pdr_track.is_empty()
    }
}

/// One `17/0A` sample page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkoutDataPageTruth {
    /// First sample second (header timestamp).
    pub base_timestamp: u32,
    /// Seconds between samples (header interval).
    pub interval_seconds: u8,
    /// Samples in order; the header's `dataCount`.
    pub samples: Vec<WorkoutSampleTruth>,
}

/// One workout sample. The page bitmap carries heart rate, speed and altitude only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkoutSampleTruth {
    /// Sample second (`base + interval × index`).
    pub timestamp: u32,
    /// Heart rate.
    pub heart_rate: u8,
    /// Speed in tenths of a metre per second (`÷10` m/s).
    pub speed_tenths_mps: u16,
    /// Altitude in tenths of a metre (`÷10` m).
    pub altitude_tenths_m: u32,
}

/// One `17/0C` pace block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaceBlockTruth {
    /// Distance (tag `04`), in the unit named by `unit`.
    pub distance: u16,
    /// `0` km, `1` mile (tag `05`).
    pub unit: u8,
    /// Pace in seconds (tag `06`).
    pub pace_seconds: u16,
    /// Point index (tag `07`).
    pub point_index: u16,
    /// Correction (tag `09`).
    pub correction: u16,
}

/// One `17/14` SpO₂ point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spo2PointTruth {
    /// Interval in seconds (tag `05`).
    pub interval: u16,
    /// SpO₂ percent (tag `06`).
    pub value: u8,
}

/// One `17/16` section (lap or interval).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkoutSectionTruth {
    /// Section number (tag `05`).
    pub number: u8,
    /// Elapsed time in seconds (tag `06`).
    pub time_seconds: u32,
    /// Distance in metres (tag `07`).
    pub distance_meters: u32,
    /// Pace in seconds (tag `08`).
    pub pace_seconds: u16,
    /// Heart rate (tag `09`).
    pub heart_rate: u8,
    /// Cadence (tag `0A`).
    pub cadence: u8,
    /// Step length (tag `0B`).
    pub step_length: u16,
    /// Total rise (tag `0C`).
    pub total_rise: u16,
    /// Total descent (tag `0D`).
    pub total_descend: u16,
    /// Ground contact time (tag `0E`).
    pub ground_contact_time: u16,
    /// Ground impact (tag `0F`).
    pub ground_impact: u8,
    /// Swing angle (tag `10`).
    pub swing_angle: u16,
    /// Eversion (tag `11`).
    pub eversion: u16,
    /// Average cadence (tag `22`).
    pub average_cadence: u8,
    /// Interval type (tag `23`).
    pub interval_type: u8,
}

/// One GPS point. The file generator encodes absolute coordinates as `<number>_gps.bin` deltas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GeoPointTruth {
    /// Point second.
    pub timestamp: u32,
    /// Latitude in degrees.
    pub latitude_degrees: f64,
    /// Longitude in degrees.
    pub longitude_degrees: f64,
    /// Altitude in metres; the file's altitude flag is set when any point has one.
    pub altitude_meters: Option<f64>,
    /// Whether the runner paused at this point.
    pub paused: bool,
}

/// One PDR point (`<number>_pdr.bin`, little-endian 8-byte deltas in the encoded file).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PdrPointTruth {
    /// Point second.
    pub timestamp: u32,
    /// Heading in degrees (encoded as hundredths of a degree).
    pub yaw_degrees: f64,
    /// Distance in metres (encoded in tenths of a metre).
    pub distance_meters: f64,
    /// Quality byte.
    pub quality: u8,
}
