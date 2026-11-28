//! Synthetic Fit 4 dataset. S2a.
//!
//! [`SimDataset::generate`] builds a deterministic 30-day history for the virtual watch and keeps
//! the ground truth next to the wire layouts, so responder tests (and lane K) can compare parsed
//! output against the values the simulator meant to send.
//!
//! Sources:
//!
//! - counts, ranges and quirks: `docs/data/fit4-observed.md`;
//! - byte layouts: `docs/data/{activity,sleep,workouts}.md`;
//! - reader behaviour: `macos/Sources/HuaweiWatchData/HuaweiActivityReader.swift` and
//!   `HuaweiWorkoutReader.swift`;
//! - capability table: `devices/huawei/packets/DeviceConfig.java` (`knownSupportedServices`,
//!   `commandsPerService`), duplicated here because the simulator must not use `huabridge_proto::codec`.
//!
//! Lane S2b encodes the `sequence_data` file and the GPS/PDR tracks from the truth stored here.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{DateTime, Utc};
use rand::{RngExt, SeedableRng};
use rand_chacha::ChaCha20Rng;

/// Days of per-minute activity and workout history the dataset covers.
pub const ACTIVITY_DAYS: u32 = 30;

/// Minutes covered by one `07/0B` record.
///
/// 34 minutes gives 43 records per day (the last one holds the 12-minute remainder), close to the
/// 303 records the development Fit 4 returned for 7 days (`docs/data/fit4-observed.md`) and well
/// below the default `--max-records 2000`.
pub const ACTIVITY_RECORD_MINUTES: usize = 34;

/// Minutes per day, used to date generated records.
const MINUTES_PER_DAY: u32 = 24 * 60;

/// Seconds per day.
const SECONDS_PER_DAY: u32 = 24 * 60 * 60;

/// Expanded-capability bits the observed Fit 4 sets (`docs/data/fit4-observed.md`).
///
/// Bits 29 (skin temperature) and 106 (ECG) are deliberately absent; the other documented bits are
/// present exactly as observed.
pub const EXPANDED_CAPABILITIES: [u16; 8] = [107, 113, 143, 168, 199, 206, 235, 255];

/// Services the observed Fit 4 advertises, `0x01` included (`docs/data/fit4-observed.md`).
pub const OBSERVED_SERVICES: [u8; 27] = [
    0x01, 0x02, 0x04, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0f, 0x14, 0x16, 0x17, 0x18, 0x19, 0x1a,
    0x1b, 0x20, 0x25, 0x27, 0x2a, 0x2b, 0x2e, 0x30, 0x32, 0x34, 0x35,
];

/// The 43 service ids `01/02` asks about, in Gadgetbridge's fixed order.
///
/// Port of `DeviceConfig.SupportedServices.knownSupportedServices`
/// (`devices/huawei/packets/DeviceConfig.java`); the same list as
/// `HuaweiCapabilityTable.knownServices` in the Swift reference. `0x01` is implicit.
pub const KNOWN_SERVICES: [u8; 43] = [
    0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x10, 0x11,
    0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x1b, 0x1d, 0x20, 0x22, 0x23, 0x24, 0x25,
    0x26, 0x27, 0x2a, 0x2b, 0x2d, 0x2e, 0x30, 0x32, 0x33, 0x34, 0x35,
];

/// Fake device identity. Every value is obviously synthetic; no real serial or name appears here.
pub const SIM_PRODUCT_MODEL: &str = "Watch Fit 4 SIM";
/// Fake hardware revision.
pub const SIM_HARDWARE_VERSION: &str = "SIM-HW-FIT4";
/// Fake firmware version.
pub const SIM_FIRMWARE_VERSION: &str = "SIM-1.0.0.1";
/// Fake serial number (`SIM` prefix plus ten digits).
pub const SIM_SERIAL_NUMBER: &str = "SIM0000000001";
/// Fake device name.
pub const SIM_DEVICE_NAME: &str = "SIM Fit 4";
/// Package name the observed watch reports (`docs/data/device.md`).
pub const SIM_PACKAGE_NAME: &str = "com.huawei.health";
/// Region code the observed watch reports.
pub const SIM_REGION_CODE: u16 = 1;
/// OTA signature length the observed watch reports.
pub const SIM_OTA_SIGNATURE_LENGTH: u16 = 512;
/// Battery percentage the observed watch reported (`docs/data/fit4-observed.md`).
pub const SIM_BATTERY_PERCENT: u8 = 93;

/// Fake Bluetooth name of the virtual Honor MagicWatch 2.
///
/// Matches Gadgetbridge's `HO_MAGICWATCH2_NAME` prefix (`honor magicwatch 2-`, case-insensitive)
/// with an obviously fake suffix.
pub const MAGICWATCH2_DEVICE_NAME: &str = "HONOR MagicWatch 2-XX11";
/// Fake `01/07` name of the virtual Honor MagicWatch 2.
pub const MAGICWATCH2_SIM_DEVICE_NAME: &str = "SIM MagicWatch 2";
/// Fake MagicWatch 2 product model.
pub const MAGICWATCH2_PRODUCT_MODEL: &str = "MagicWatch 2 SIM";
/// Fake MagicWatch 2 hardware revision.
pub const MAGICWATCH2_HARDWARE_VERSION: &str = "SIM-HW-MW2";
/// Fake MagicWatch 2 firmware version.
pub const MAGICWATCH2_FIRMWARE_VERSION: &str = "SIM-9.0.0.2";
/// Fake MagicWatch 2 serial number (`SIM` prefix plus ten digits).
pub const MAGICWATCH2_SERIAL_NUMBER: &str = "SIM0000000002";
/// Battery percentage the virtual MagicWatch 2 reports.
pub const MAGICWATCH2_BATTERY_PERCENT: u8 = 71;

/// Fake Bluetooth name of the virtual Watch Fit 3.
///
/// Matches Gadgetbridge's `HuaweiConstants.HUAWEI_WATCH_FIT_3_NAME` prefix
/// (`huawei watch fit 3-`, case-insensitive) with an obviously fake suffix.
pub const FIT3_DEVICE_NAME: &str = "HUAWEI WATCH FIT 3-XX31";
/// Fake `01/07` name of the virtual Watch Fit 3.
pub const FIT3_SIM_DEVICE_NAME: &str = "SIM Fit 3";
/// Fake Watch Fit 3 product model.
pub const FIT3_PRODUCT_MODEL: &str = "Watch Fit 3 SIM";
/// Fake Watch Fit 3 hardware revision.
pub const FIT3_HARDWARE_VERSION: &str = "SIM-HW-FIT3";
/// Fake Watch Fit 3 firmware version.
pub const FIT3_FIRMWARE_VERSION: &str = "SIM-1.0.0.3";
/// Fake Watch Fit 3 serial number (`SIM` prefix plus ten digits).
pub const FIT3_SERIAL_NUMBER: &str = "SIM0000000003";
/// Battery percentage the virtual Watch Fit 3 reports.
pub const FIT3_BATTERY_PERCENT: u8 = 88;

/// Fake Bluetooth name of the virtual Watch Fit 4 Pro.
///
/// Matches Gadgetbridge's `HuaweiConstants.HUAWEI_WATCH_FIT_4_PRO_NAME` prefix
/// (`huawei watch fit 4 pro-`, case-insensitive) with an obviously fake suffix.
pub const FIT4PRO_DEVICE_NAME: &str = "HUAWEI WATCH FIT 4 Pro-XX41";
/// Fake `01/07` name of the virtual Watch Fit 4 Pro.
pub const FIT4PRO_SIM_DEVICE_NAME: &str = "SIM Fit 4 Pro";
/// Fake Watch Fit 4 Pro product model.
pub const FIT4PRO_PRODUCT_MODEL: &str = "Watch Fit 4 Pro SIM";
/// Fake Watch Fit 4 Pro hardware revision.
pub const FIT4PRO_HARDWARE_VERSION: &str = "SIM-HW-FIT4P";
/// Fake Watch Fit 4 Pro firmware version.
pub const FIT4PRO_FIRMWARE_VERSION: &str = "SIM-1.0.0.4";
/// Fake Watch Fit 4 Pro serial number (`SIM` prefix plus ten digits).
pub const FIT4PRO_SERIAL_NUMBER: &str = "SIM0000000004";
/// Battery percentage the virtual Watch Fit 4 Pro reports.
pub const FIT4PRO_BATTERY_PERCENT: u8 = 90;

/// Fake Bluetooth name of the virtual Watch Fit 5.
///
/// Matches Gadgetbridge's `HuaweiConstants.HUAWEI_WATCH_FIT_5_NAME` prefix
/// (`huawei watch fit 5-`, case-insensitive) with an obviously fake suffix.
pub const FIT5_DEVICE_NAME: &str = "HUAWEI WATCH FIT 5-XX51";
/// Fake `01/07` name of the virtual Watch Fit 5.
pub const FIT5_SIM_DEVICE_NAME: &str = "SIM Fit 5";
/// Fake Watch Fit 5 product model.
pub const FIT5_PRODUCT_MODEL: &str = "Watch Fit 5 SIM";
/// Fake Watch Fit 5 hardware revision.
pub const FIT5_HARDWARE_VERSION: &str = "SIM-HW-FIT5";
/// Fake Watch Fit 5 firmware version.
pub const FIT5_FIRMWARE_VERSION: &str = "SIM-1.0.0.5";
/// Fake Watch Fit 5 serial number (`SIM` prefix plus ten digits).
pub const FIT5_SERIAL_NUMBER: &str = "SIM0000000005";
/// Battery percentage the virtual Watch Fit 5 reports.
pub const FIT5_BATTERY_PERCENT: u8 = 86;

/// Fake Bluetooth name of the virtual Watch Fit 5 Pro.
///
/// Matches Gadgetbridge's `HuaweiConstants.HUAWEI_WATCH_FIT_5_PRO_NAME` prefix
/// (`huawei watch fit 5 pro-`, case-insensitive) with an obviously fake suffix.
pub const FIT5PRO_DEVICE_NAME: &str = "HUAWEI WATCH FIT 5 Pro-XX52";
/// Fake `01/07` name of the virtual Watch Fit 5 Pro.
pub const FIT5PRO_SIM_DEVICE_NAME: &str = "SIM Fit 5 Pro";
/// Fake Watch Fit 5 Pro product model.
pub const FIT5PRO_PRODUCT_MODEL: &str = "Watch Fit 5 Pro SIM";
/// Fake Watch Fit 5 Pro hardware revision.
pub const FIT5PRO_HARDWARE_VERSION: &str = "SIM-HW-FIT5P";
/// Fake Watch Fit 5 Pro firmware version.
pub const FIT5PRO_FIRMWARE_VERSION: &str = "SIM-1.0.0.6";
/// Fake Watch Fit 5 Pro serial number (`SIM` prefix plus ten digits).
pub const FIT5PRO_SERIAL_NUMBER: &str = "SIM0000000006";
/// Battery percentage the virtual Watch Fit 5 Pro reports.
pub const FIT5PRO_BATTERY_PERCENT: u8 = 84;

/// `maxMET` of the 21.3 km run: `969101 × 3.5 ÷ 65536 = 51.76 ml/kg/min` (`docs/data/fit4-observed.md`).
pub const LONG_RUN_MAX_MET: u32 = 969_101;

/// Dictionary id of the TruSleep `sequence_data` file (`docs/data/sleep.md`).
pub const TRU_SLEEP_DICT_ID: u32 = 700_013;
/// File type of the TruSleep `sequence_data` file (`docs/data/files.md`).
pub const TRU_SLEEP_FILE_TYPE: u16 = 0x16;

/// Number of stale TruSleep records the development watch held (`docs/data/fit4-observed.md`).
pub const TRU_SLEEP_RECORD_COUNT: usize = 43;

/// How many days before `now` the stale TruSleep records start.
const TRU_SLEEP_AGE_DAYS: u32 = 200;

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
    /// TruSleep dictionary records for the stale `sequence_data` file (lane S2b encodes them).
    pub tru_sleep: TruSleepTruth,
    /// Workout summaries and per-workout series (`17/07`, `17/08`, `17/0A`, `17/0C`, `17/14`, `17/16`).
    pub workouts: WorkoutsTruth,
}

impl SimDataset {
    /// Builds the deterministic dataset for `seed`, dated relative to `now`.
    ///
    /// Port of the dataset described in `docs/data/fit4-observed.md`; the values sit inside the
    /// observed ranges rather than being copies of the development watch's real records.
    pub fn generate(seed: u64, now: DateTime<Utc>) -> Self {
        let mut builder = Builder {
            rng: ChaCha20Rng::seed_from_u64(seed),
            now_epoch: epoch(now.timestamp()),
        };
        builder.now_epoch -= builder.now_epoch % 60;

        let device = DeviceTruth {
            product_model: SIM_PRODUCT_MODEL.to_owned(),
            hardware_version: SIM_HARDWARE_VERSION.to_owned(),
            firmware_version: SIM_FIRMWARE_VERSION.to_owned(),
            serial_number: SIM_SERIAL_NUMBER.to_owned(),
            device_name: SIM_DEVICE_NAME.to_owned(),
            package_name: SIM_PACKAGE_NAME.to_owned(),
            region_code: SIM_REGION_CODE,
            ota_signature_length: SIM_OTA_SIGNATURE_LENGTH,
            battery_level: SIM_BATTERY_PERCENT,
            component_levels: vec![SIM_BATTERY_PERCENT, 100],
            component_status: vec![0, 0],
        };
        let capabilities = CapabilitiesTruth::observed();
        let activity = builder.activity();
        let sleep = builder.sleep();
        let tru_sleep = builder.tru_sleep();
        let workouts = builder.workouts();

        Self {
            seed,
            generated_at: now,
            device,
            capabilities,
            activity,
            sleep,
            tru_sleep,
            workouts,
        }
    }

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

/// Product information and battery the device-area responder reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceTruth {
    /// Model string (`01/07` tag `0A`).
    pub product_model: String,
    /// Hardware revision (`01/07` tag `03`).
    pub hardware_version: String,
    /// Firmware version (`01/07` tag `07`).
    pub firmware_version: String,
    /// Serial number (`01/07` tag `09`); fake on purpose.
    pub serial_number: String,
    /// Bluetooth name (`01/07` tag `11`); fake on purpose.
    pub device_name: String,
    /// Companion package name (`01/07` tag `0F`).
    pub package_name: String,
    /// Region code (`01/07` tag `14`).
    pub region_code: u16,
    /// OTA signature length (`01/07` tag `27`).
    pub ota_signature_length: u16,
    /// Battery percentage (`01/08` tag `01`).
    pub battery_level: u8,
    /// Per-component levels (`01/08` tag `02`).
    pub component_levels: Vec<u8>,
    /// Per-component status; 1 means charging (`01/08` tag `03`).
    pub component_status: Vec<u8>,
}

/// Capability map the `01/02`, `01/03` and `01/37` responder reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilitiesTruth {
    /// Advertised services, `0x01` included.
    pub services: BTreeSet<u8>,
    /// Advertised commands per service.
    pub commands: BTreeMap<u8, BTreeSet<u8>>,
    /// Expanded-capability bit numbers (see [`EXPANDED_CAPABILITIES`]).
    pub expanded: BTreeSet<u16>,
}

impl CapabilitiesTruth {
    /// The observed Fit 4 map: 27 services, every known command for them except the account
    /// service (`0x1a` supports only account judgment `05` and switch `06`), and the eight
    /// expanded bits from [`EXPANDED_CAPABILITIES`].
    #[must_use]
    pub fn observed() -> Self {
        let services: BTreeSet<u8> = OBSERVED_SERVICES.into_iter().collect();
        let mut commands = BTreeMap::new();
        for &service in &services {
            let supported: &[u8] = match service {
                // `supported-commands-response-01-and-1a` advertises only these two, which is
                // what makes same-account pairing work and diff-account optimisation unavailable.
                0x1a => &[0x05, 0x06],
                other => known_commands(other).unwrap_or(&[]),
            };
            if !supported.is_empty() {
                commands.insert(service, supported.iter().copied().collect());
            }
        }
        Self {
            services,
            commands,
            expanded: EXPANDED_CAPABILITIES.into_iter().collect(),
        }
    }

    /// True when `01/02` advertises `service`.
    #[must_use]
    pub fn supports_service(&self, service: u8) -> bool {
        service == 0x01 || self.services.contains(&service)
    }

    /// True when `01/03` advertises `command` for `service`; command `0x01` is implicit in
    /// `supports_service`, exactly as `HuaweiCapabilities.supports(_:in:)` in the Swift reference.
    #[must_use]
    pub fn supports_command(&self, service: u8, command: u8) -> bool {
        if command == 0x01 {
            return self.supports_service(service);
        }
        self.commands
            .get(&service)
            .is_some_and(|commands| commands.contains(&command))
    }
}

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
/// Night-time periods carry `0x06` (light) and `0x07` (deep), the only codes Gadgetbridge names as
/// sleep; a few daytime periods carry 1/2/3 so the consumer's filter is exercised. Only the raw
/// code is carried.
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

/// Stale TruSleep dictionary content (`sequence_data`, dictionary 700013), encoded by lane S2b.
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
    /// Typed value; lane S2b maps the variant to the summary value type.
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
    /// Sample pages (`17/0A` data numbers, in order).
    pub data_pages: Vec<WorkoutDataPageTruth>,
    /// Pace pages (`17/0C` pace numbers, in order).
    pub pace_pages: Vec<Vec<PaceBlockTruth>>,
    /// SpO₂ pages (`17/14` numbers, in order).
    pub spo2_pages: Vec<Vec<Spo2PointTruth>>,
    /// Section pages (`17/16` numbers, in order).
    pub sections_pages: Vec<Vec<WorkoutSectionTruth>>,
    /// GPS track; lane S2b writes `<number>_gps.bin`. Empty when the watch has no file.
    pub gps_track: Vec<GeoPointTruth>,
    /// PDR track; lane S2b writes `<number>_pdr.bin`. Empty when the watch has no file.
    pub pdr_track: Vec<PdrPointTruth>,
    /// The observed Fit 4 answered `2C/01` for one old PDR file without a file id; lane S2b uses
    /// this flag to play that quirk (`docs/data/fit4-observed.md`, quirk 7).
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

/// One GPS point. Lane S2b encodes absolute coordinates as `<number>_gps.bin` deltas.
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

/// True when `[since, until)` overlaps `[start, end)`.
#[must_use]
pub fn overlaps(start: u32, end: u32, since: u32, until: u32) -> bool {
    start < until && end > since
}

/// Commands Gadgetbridge asks about for a service, from `DeviceConfig.SupportedCommands`.
///
/// Port of `commandsPerService` (`devices/huawei/packets/DeviceConfig.java`); duplicated here
/// because the simulator is an independent implementation of the watch side.
#[must_use]
pub fn known_commands(service: u8) -> Option<&'static [u8]> {
    Some(match service {
        0x01 => &[
            0x04, 0x07, 0x08, 0x09, 0x0a, 0x0d, 0x0e, 0x10, 0x11, 0x12, 0x13, 0x14, 0x1b, 0x1a,
            0x1d, 0x21, 0x22, 0x23, 0x24, 0x29, 0x2a, 0x2b, 0x32, 0x2e, 0x31, 0x30, 0x35, 0x36,
            0x37, 0x2f,
        ],
        0x02 => &[0x01, 0x04, 0x05, 0x06, 0x07, 0x08],
        0x03 => &[0x01, 0x03, 0x04],
        0x04..=0x06 => &[0x01],
        0x07 => &[
            0x01, 0x03, 0x05, 0x07, 0x08, 0x09, 0x0a, 0x0e, 0x10, 0x13, 0x16, 0x15, 0x17, 0x18,
            0x1b, 0x1c, 0x1d, 0x1e, 0x21, 0x22, 0x23, 0x24, 0x25, 0x28, 0x29, 0x06, 0x1f,
        ],
        0x08 => &[0x01, 0x02, 0x03],
        0x09 => &[0x01, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f],
        0x0a => &[0x01, 0x09, 0x0a],
        0x0b => &[0x01, 0x03],
        0x0c | 0x0d => &[0x01],
        0x0f => &[0x01, 0x03, 0x05, 0x06, 0x07, 0x08, 0x0a, 0x0b, 0x0c],
        0x10..=0x15 => &[0x01],
        0x16 => &[0x01, 0x03, 0x07],
        0x17 => &[0x01, 0x04, 0x06, 0x07, 0x0b, 0x0c, 0x10, 0x12, 0x15, 0x17],
        0x18 => &[0x01, 0x02, 0x04, 0x05, 0x06, 0x09],
        0x19 => &[0x01, 0x04],
        0x1a => &[0x01, 0x03, 0x07, 0x05, 0x06],
        0x1b => &[0x01, 0x0f, 0x19, 0x1a],
        0x1d => &[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a],
        0x20 => &[0x01, 0x02, 0x03, 0x04, 0x09, 0x0a],
        0x22 => &[0x01],
        0x23 => &[0x02, 0x0b],
        0x24 => &[
            0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c,
        ],
        0x25 => &[0x02, 0x04, 0x0e],
        0x26 => &[0x02, 0x03],
        0x27 => &[0x01, 0x0e],
        0x2a => &[0x01, 0x06],
        0x2b => &[0x12],
        0x2d => &[0x01],
        0x2e => &[0x01, 0x02, 0x03],
        0x30 => &[0x01],
        0x32 => &[0x01],
        0x33 => &[0x01, 0x02],
        0x34 => &[0x01],
        0x35 => &[0x03, 0x04],
        _ => return None,
    })
}

/// Activity kind used while generating a workout.
struct WorkoutKind {
    code: u8,
    speed_cm_s: u32,
    steps_per_metre_hundredths: u32,
    cardio: bool,
}

/// The mix of activity types in the synthetic 30 days. Numbers repeat so the mix looks plausible.
const WORKOUT_KINDS: [WorkoutKind; 12] = [
    WorkoutKind {
        code: 1,
        speed_cm_s: 280,
        steps_per_metre_hundredths: 125,
        cardio: true,
    },
    WorkoutKind {
        code: 2,
        speed_cm_s: 140,
        steps_per_metre_hundredths: 145,
        cardio: true,
    },
    WorkoutKind {
        code: 3,
        speed_cm_s: 650,
        steps_per_metre_hundredths: 0,
        cardio: true,
    },
    WorkoutKind {
        code: 1,
        speed_cm_s: 300,
        steps_per_metre_hundredths: 125,
        cardio: true,
    },
    WorkoutKind {
        code: 14,
        speed_cm_s: 110,
        steps_per_metre_hundredths: 150,
        cardio: true,
    },
    WorkoutKind {
        code: 5,
        speed_cm_s: 290,
        steps_per_metre_hundredths: 125,
        cardio: true,
    },
    WorkoutKind {
        code: 132,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 137,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 140,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 11,
        speed_cm_s: 220,
        steps_per_metre_hundredths: 135,
        cardio: true,
    },
    WorkoutKind {
        code: 134,
        speed_cm_s: 0,
        steps_per_metre_hundredths: 0,
        cardio: false,
    },
    WorkoutKind {
        code: 135,
        speed_cm_s: 300,
        steps_per_metre_hundredths: 0,
        cardio: true,
    },
];

/// Generation state.
struct Builder {
    rng: ChaCha20Rng,
    now_epoch: u32,
}

impl Builder {
    /// Inclusive random integer.
    fn between(&mut self, low: u32, high: u32) -> u32 {
        debug_assert!(low <= high);
        if low >= high {
            return low;
        }
        self.rng.random_range(low..=high)
    }

    /// Midnight (UTC) of the day `now` falls in.
    fn today_start(&self) -> u32 {
        self.now_epoch - self.now_epoch % SECONDS_PER_DAY
    }

    fn activity(&mut self) -> ActivityTruth {
        let end = self.now_epoch;
        let start = end - ACTIVITY_DAYS * SECONDS_PER_DAY;
        let mut records: Vec<ActivityRecordTruth> = Vec::new();
        let mut pending: Vec<ActivitySampleTruth> = Vec::new();
        let mut base = start;

        for minute in 0..ACTIVITY_DAYS * MINUTES_PER_DAY {
            let timestamp = start + minute * 60;
            if pending.is_empty() {
                base = timestamp;
            }
            pending.push(self.activity_sample(timestamp));
            if pending.len() == ACTIVITY_RECORD_MINUTES {
                records.push(ActivityRecordTruth {
                    index: index_of(records.len()),
                    base_timestamp: base,
                    samples: std::mem::take(&mut pending),
                });
            }
        }
        if !pending.is_empty() {
            records.push(ActivityRecordTruth {
                index: index_of(records.len()),
                base_timestamp: base,
                samples: pending,
            });
        }

        let day_start = end - SECONDS_PER_DAY;
        let mut totals = ActivityTotalsTruth::default();
        let mut millicalories = 0_u64;
        for sample in records
            .iter()
            .flat_map(|record| record.samples.iter())
            .filter(|sample| sample.timestamp >= day_start)
        {
            totals.steps += u32::from(sample.steps);
            totals.distance_meters += u32::from(sample.distance_meters);
            millicalories += u64::from(sample.calories_millicalories);
        }
        totals.calories = u16::try_from(millicalories / 1_000).unwrap_or(u16::MAX);

        ActivityTruth { records, totals }
    }

    fn activity_sample(&mut self, timestamp: u32) -> ActivitySampleTruth {
        let hour = (timestamp % SECONDS_PER_DAY) / 3_600;
        let minute_of_day = (timestamp % SECONDS_PER_DAY) / 60;
        let sleeping = !(6..23).contains(&hour);
        // A 20-minute hard interval every evening exercises the top of the observed HR range.
        let hard_interval = (18 * 60..18 * 60 + 20).contains(&minute_of_day);

        let (steps, heart_rate, base_calories) = if sleeping {
            (0, 45 + self.between(0, 10), 950_u32)
        } else if hard_interval {
            let heart_rate = if minute_of_day == 18 * 60 {
                // One documented peak per day so the generator provably covers the top of the
                // observed range (`docs/data/fit4-observed.md`).
                174
            } else {
                150 + self.between(0, 23)
            };
            (60 + self.between(0, 80), heart_rate, 9_000)
        } else {
            let daytime = (8..20).contains(&hour);
            let steps = if daytime {
                self.between(0, 70)
            } else {
                self.between(0, 20)
            };
            (steps, 64 + self.between(0, 34), 1_300 + steps * 25)
        };

        let calories_millicalories = if minute_of_day == 18 * 60 {
            // The observed 13 680 millicalories for a 12 km/h minute.
            13_680
        } else {
            (base_calories + steps * 55 + self.between(0, 300)).min(13_680)
        };
        let distance_meters = u16::try_from(steps * 7 / 10).unwrap_or(u16::MAX);

        ActivitySampleTruth {
            timestamp,
            steps: u16::try_from(steps).unwrap_or(u16::MAX),
            calories_millicalories: u16::try_from(calories_millicalories).unwrap_or(u16::MAX),
            distance_meters,
            heart_rate: u8::try_from(heart_rate.min(174)).unwrap_or(174),
            spo2: u8::try_from(94 + self.between(0, 5)).unwrap_or(99),
            resting_heart_rate: u8::try_from(52 + self.between(0, 8)).unwrap_or(60),
        }
    }

    fn sleep(&mut self) -> SleepTruth {
        let first_night = self.today_start() - ACTIVITY_DAYS * SECONDS_PER_DAY;
        let mut records = Vec::new();
        let mut cursor;

        for night in 0..ACTIVITY_DAYS {
            let day_start = first_night + night * SECONDS_PER_DAY;
            // Bedtime between 22:00 the previous evening and 23:30.
            cursor = day_start - 2 * 3_600 + self.between(0, 90) * 60;
            let records_tonight = if night % 5 == 0 { 4 } else { 3 };
            for record in 0..records_tonight {
                let periods_tonight = 2 + self.between(0, 1);
                let mut periods = Vec::new();
                for period in 0..periods_tonight {
                    // The `night % 6` branch keeps the generator's random sequence unchanged while
                    // still guaranteeing a light period at the start of some nights.
                    let type_code = if record == 0 && period == 0 && night % 6 == 0 {
                        6
                    } else {
                        self.sleep_stage()
                    };
                    let minutes = u16::try_from(self.between(15, 75)).unwrap_or(60);
                    periods.push(SleepPeriodTruth {
                        type_code,
                        start: cursor,
                        minutes,
                    });
                    cursor += u32::from(minutes) * 60;
                }
                records.push(SleepRecordTruth {
                    index: index_of(records.len()),
                    periods,
                });
            }
            // Daytime watch states a Fit 4 also reports through `07/0D`: short spans with codes
            // 1/2/3 that Gadgetbridge normalises to `ActivityKind.UNKNOWN`
            // (`devices/huawei/HuaweiSampleProvider.java`, `normalizeType`). They are the noise the
            // sleep filter must drop (`docs/data/fit4-observed.md` quirk 5).
            let noise = [(12, 30, 1, 8), (15, 10, 3, 5), (18, 40, 2, 3)]
                .into_iter()
                .map(|(hour, minute, type_code, minutes)| SleepPeriodTruth {
                    type_code,
                    start: day_start + hour * 3_600 + minute * 60,
                    minutes,
                })
                .collect();
            records.push(SleepRecordTruth {
                index: index_of(records.len()),
                periods: noise,
            });
        }

        let since = records.first().map_or(0, SleepRecordTruth::start);
        let until = records.last().map_or(0, SleepRecordTruth::end);
        SleepTruth {
            records,
            since,
            until,
        }
    }

    /// Night-time stage codes: light (`0x06`) dominates, with some deep (`0x07`).
    ///
    /// Gadgetbridge names only these two codes as sleep (`HuaweiSampleProvider.RawTypes`); keeping
    /// the generator's single random draw leaves the rest of the synthetic history unchanged.
    fn sleep_stage(&mut self) -> u8 {
        if self.rng.random_range(0..100_u32) < 80 {
            0x06
        } else {
            0x07
        }
    }

    fn tru_sleep(&mut self) -> TruSleepTruth {
        let start = self
            .now_epoch
            .saturating_sub(TRU_SLEEP_AGE_DAYS * SECONDS_PER_DAY);
        let mut records = Vec::new();

        for index in 0..TRU_SLEEP_RECORD_COUNT {
            let mut stage_records = Vec::new();
            let stage_count = self.between(6, 9);
            let record_start = start
                + u32::try_from(index).unwrap_or(0) * SECONDS_PER_DAY
                + self.between(0, 3_600);
            let mut end = record_start;
            let record_index = u32::try_from(index).unwrap_or(0);
            for position in 0..stage_count {
                let duration_seconds = self.between(600, 3_600);
                // Statuses cycle 1..5 so every night carries the observed TruSleep status 5.
                let status = u8::try_from((record_index + position) % 5 + 1).unwrap_or(5);
                stage_records.push(TruSleepStageTruth {
                    duration_seconds,
                    status,
                });
                end += duration_seconds;
            }
            let deep_periods = stage_records
                .iter()
                .filter(|stage| stage.status == 2)
                .count();
            let deep_minutes = u32::try_from(deep_periods).unwrap_or(0).saturating_mul(20);
            let summary = vec![
                int_value(700_013_686, record_start),          // fallAsleepTime
                int_value(700_013_298, record_start - 600),    // bedTime
                int_value(700_013_973, end),                   // risingTime
                int_value(700_013_156, end - 300),             // wakeupTime
                int_value(700_013_786, 1),                     // validData
                int_value(700_013_679, deep_minutes),          // deepPart (minutes)
                int_value(700_013_245, self.between(70, 95)),  // sleepScore
                int_value(700_013_232, self.between(80, 97)),  // sleepEfficiency
                int_value(700_013_713, self.between(5, 25)),   // sleepLatency
                int_value(700_013_436, self.between(46, 56)),  // minHeartRate
                int_value(700_013_502, self.between(70, 95)),  // maxHeartRate
                int_value(700_013_340, self.between(93, 96)),  // minOxygenSaturation
                int_value(700_013_026, self.between(97, 100)), // maxOxygenSaturation
                int_value(700_013_635, self.between(0, 5)),    // wakeCount
                int_value(700_013_670, self.between(4, 20)),   // turnOverCount
                int_value(700_013_821, self.between(0, 20)),   // prepareSleepTime
                int_value(700_013_925, self.between(1, 5)),    // wakeUpFeeling
                int_value(700_013_697, 1),                     // sleepVersion
                int_value(700_013_759, self.between(0, 3)),    // rdi
            ];
            records.push(TruSleepRecordTruth {
                start: record_start,
                end,
                summary,
                stages: stage_records,
            });
        }

        TruSleepTruth {
            dict_id: TRU_SLEEP_DICT_ID,
            file_type: TRU_SLEEP_FILE_TYPE,
            records,
        }
    }

    fn workouts(&mut self) -> WorkoutsTruth {
        let window_start = self.today_start() - ACTIVITY_DAYS * SECONDS_PER_DAY;
        let mut workouts = Vec::new();

        for index in 0..43_u32 {
            let day = index * ACTIVITY_DAYS / 43;
            let day_start = window_start + day * SECONDS_PER_DAY;
            let start = day_start + self.between(6, 19) * 3_600 + self.between(0, 59) * 60;
            let kind_index = usize::try_from(index).unwrap_or(0) % WORKOUT_KINDS.len();
            let kind = &WORKOUT_KINDS[kind_index];
            let long_run = index == 6;
            workouts.push(if long_run {
                self.long_run(start)
            } else {
                self.workout(start, kind, index == 4)
            });
        }

        workouts.sort_by_key(|workout: &WorkoutTruth| workout.start);
        for (position, workout) in workouts.iter_mut().enumerate() {
            workout.number = u16::try_from(position + 1).unwrap_or(u16::MAX);
        }

        WorkoutsTruth {
            supports_new_steps: true,
            workouts,
        }
    }

    fn workout(&mut self, start: u32, kind: &WorkoutKind, pdr_file_missing: bool) -> WorkoutTruth {
        let duration_minutes = self.between(20, 100);
        let duration_seconds = duration_minutes * 60;
        let distance_meters = kind.speed_cm_s * duration_seconds / 100;
        let steps = if kind.steps_per_metre_hundredths > 0 {
            distance_meters * kind.steps_per_metre_hundredths / 100
        } else if kind.code == 137 {
            0
        } else {
            duration_minutes * self.between(20, 80)
        };
        let calories = duration_minutes * self.between(5, 11);
        let min_heart_rate = u8::try_from(self.between(60, 95)).unwrap_or(70);
        let max_heart_rate = u8::try_from(self.between(120, 186)).unwrap_or(160);
        let max_met = if kind.cardio {
            self.between(500_000, 1_050_000)
        } else {
            self.between(180_000, 420_000)
        };
        let hilly = matches!(kind.code, 11 | 14);
        let gain_meters = if hilly {
            self.between(80, 400)
        } else {
            self.between(0, 40)
        };
        let loss_meters = gain_meters * 6 / 10;
        let base_altitude_meters = self.between(30, 300);
        let workout_load = u16::try_from(self.between(20, 160)).unwrap_or(80);
        let aerobic_effect_tenths = u16::try_from(self.between(15, 45)).unwrap_or(30);
        let anaerobic_effect_tenths = u8::try_from(self.between(0, 25)).unwrap_or(10);
        let recovery_time_minutes = u16::try_from(self.between(10, 60)).unwrap_or(30);

        self.finish_workout(WorkoutParts {
            activity_type: kind.code,
            start,
            duration_seconds,
            distance_meters,
            steps,
            calories,
            min_heart_rate,
            max_heart_rate,
            workout_load,
            aerobic_effect_tenths,
            anaerobic_effect_tenths,
            max_met,
            recovery_time_minutes,
            elevation_gain_tenths: i32::try_from(gain_meters * 10).unwrap_or(0),
            elevation_loss_tenths: i32::try_from(loss_meters * 10).unwrap_or(0),
            base_altitude_tenths: i32::try_from(base_altitude_meters * 10).unwrap_or(0),
            pace_splits: kind.cardio && distance_meters >= 1_000,
            spo2: kind.cardio,
            sections: distance_meters >= 5_000,
            gps: kind.speed_cm_s > 0,
            pdr_file_missing,
        })
    }

    /// The observed 21.3 km run: `maxMET = 969101`, i.e. VO₂max 51.76 ml/kg/min.
    fn long_run(&mut self, start: u32) -> WorkoutTruth {
        let duration_seconds = 128 * 60;
        let distance_meters = 21_300;
        self.finish_workout(WorkoutParts {
            activity_type: 1,
            start,
            duration_seconds,
            distance_meters,
            steps: distance_meters * 125 / 100,
            calories: 128 * 11,
            min_heart_rate: 88,
            max_heart_rate: 174,
            workout_load: 142,
            aerobic_effect_tenths: 41,
            anaerobic_effect_tenths: 18,
            max_met: LONG_RUN_MAX_MET,
            recovery_time_minutes: 48,
            elevation_gain_tenths: 1_250,
            elevation_loss_tenths: 1_240,
            base_altitude_tenths: 420,
            pace_splits: true,
            spo2: true,
            sections: true,
            gps: true,
            pdr_file_missing: false,
        })
    }

    fn finish_workout(&mut self, parts: WorkoutParts) -> WorkoutTruth {
        let WorkoutParts {
            activity_type,
            start,
            duration_seconds,
            distance_meters,
            steps,
            calories,
            min_heart_rate,
            max_heart_rate,
            workout_load,
            aerobic_effect_tenths,
            anaerobic_effect_tenths,
            max_met,
            recovery_time_minutes,
            elevation_gain_tenths,
            elevation_loss_tenths,
            base_altitude_tenths,
            pace_splits,
            spo2,
            sections,
            gps,
            pdr_file_missing,
        } = parts;

        let end = start + duration_seconds;
        let average_speed_tenths = distance_meters
            .saturating_mul(10)
            .checked_div(duration_seconds.max(1))
            .and_then(|tenths| u16::try_from(tenths).ok())
            .unwrap_or(0);
        let data_pages = self.data_pages(DataPageSpec {
            start,
            duration_seconds,
            average_speed_tenths,
            min_heart_rate,
            max_heart_rate,
            base_altitude_tenths,
            elevation_gain_tenths,
        });
        let pace_pages = if pace_splits && distance_meters >= 1_000 {
            vec![self.pace_blocks(distance_meters, average_speed_tenths)]
        } else {
            Vec::new()
        };
        let spo2_pages = if spo2 {
            let mut points = Vec::new();
            for point in 0..4 {
                points.push(Spo2PointTruth {
                    interval: u16::try_from(300 + point * 300).unwrap_or(600),
                    value: u8::try_from(94 + self.between(0, 5)).unwrap_or(97),
                });
            }
            vec![points]
        } else {
            Vec::new()
        };
        let sections_pages = if sections {
            vec![self.section_blocks(
                distance_meters,
                average_speed_tenths,
                min_heart_rate,
                max_heart_rate,
            )]
        } else {
            Vec::new()
        };

        let gps_track = if gps {
            self.gps_track(start, data_pages.len(), max_met == LONG_RUN_MAX_MET)
        } else {
            Vec::new()
        };
        // One old workout keeps GPS but loses PDR, matching the observed quirk.
        let pdr_track = if gps && !pdr_file_missing {
            self.pdr_track(start, gps_track.len())
        } else {
            Vec::new()
        };

        WorkoutTruth {
            number: 0,
            activity_type,
            status: 1,
            start,
            end,
            calories,
            distance_meters,
            steps,
            total_time: duration_seconds,
            duration_seconds,
            elevation_gain_tenths,
            elevation_loss_tenths,
            max_altitude_tenths: base_altitude_tenths + elevation_gain_tenths,
            min_altitude_tenths: base_altitude_tenths,
            min_heart_rate,
            max_heart_rate,
            workout_load,
            aerobic_effect_tenths,
            anaerobic_effect_tenths,
            max_met,
            recovery_time_minutes,
            data_pages,
            pace_pages,
            spo2_pages,
            sections_pages,
            gps_track,
            pdr_track,
            pdr_file_missing,
        }
    }

    /// Pages of 30 one-minute samples. `dataLength` in the 14-byte header is a byte, so a page of
    /// 30 samples at 7 bytes each (heart rate + speed + altitude) fits.
    fn data_pages(&mut self, spec: DataPageSpec) -> Vec<WorkoutDataPageTruth> {
        let DataPageSpec {
            start,
            duration_seconds,
            average_speed_tenths,
            min_heart_rate,
            max_heart_rate,
            base_altitude_tenths,
            elevation_gain_tenths,
        } = spec;
        let total_samples = (duration_seconds / 60).max(1);
        let pages = total_samples.div_ceil(30);
        let mut result = Vec::new();
        let mut produced = 0_u32;
        for _ in 0..pages {
            let count = (total_samples - produced).min(30);
            let base_timestamp = start + produced * 60;
            let mut samples = Vec::new();
            for sample_index in 0..count {
                let fraction = if total_samples > 1 {
                    (produced + sample_index) as f64 / f64::from(total_samples - 1)
                } else {
                    0.0
                };
                let heart_rate = f64::from(min_heart_rate)
                    + f64::from(max_heart_rate - min_heart_rate) * (0.35 + 0.65 * fraction);
                let altitude =
                    f64::from(base_altitude_tenths) + f64::from(elevation_gain_tenths) * fraction;
                let speed_jitter = self.between(0, 6);
                samples.push(WorkoutSampleTruth {
                    timestamp: base_timestamp + sample_index * 60,
                    heart_rate: u8::try_from(heart_rate.round() as u32).unwrap_or(max_heart_rate),
                    speed_tenths_mps: average_speed_tenths
                        .saturating_sub(3)
                        .saturating_add(u16::try_from(speed_jitter).unwrap_or(0)),
                    altitude_tenths_m: u32::try_from(altitude.round() as i64).unwrap_or(0),
                });
            }
            produced += count;
            result.push(WorkoutDataPageTruth {
                base_timestamp,
                interval_seconds: 60,
                samples,
            });
        }
        result
    }

    fn pace_blocks(
        &mut self,
        distance_meters: u32,
        average_speed_tenths: u16,
    ) -> Vec<PaceBlockTruth> {
        let splits = (distance_meters / 1_000).clamp(1, 10);
        let pace_seconds = if average_speed_tenths == 0 {
            0
        } else {
            u16::try_from(10_000 / u32::from(average_speed_tenths)).unwrap_or(0)
        };
        (0..splits)
            .map(|split| PaceBlockTruth {
                distance: 1,
                unit: 0,
                pace_seconds: pace_seconds
                    .saturating_add(u16::try_from(self.between(0, 20)).unwrap_or(0)),
                point_index: u16::try_from(split * 300).unwrap_or(0),
                correction: 0,
            })
            .collect()
    }

    fn section_blocks(
        &mut self,
        distance_meters: u32,
        average_speed_tenths: u16,
        min_heart_rate: u8,
        max_heart_rate: u8,
    ) -> Vec<WorkoutSectionTruth> {
        let splits = (distance_meters / 1_000).clamp(1, 6);
        let pace_seconds = if average_speed_tenths == 0 {
            0
        } else {
            u16::try_from(10_000 / u32::from(average_speed_tenths)).unwrap_or(0)
        };
        (0..splits)
            .map(|split| {
                let heart_rate = f64::from(min_heart_rate)
                    + f64::from(max_heart_rate - min_heart_rate) * (f64::from(split) + 1.0)
                        / f64::from(splits);
                WorkoutSectionTruth {
                    number: u8::try_from(split + 1).unwrap_or(1),
                    time_seconds: (split + 1) * u32::from(pace_seconds),
                    distance_meters: (split + 1) * 1_000,
                    pace_seconds: pace_seconds
                        .saturating_add(u16::try_from(self.between(0, 30)).unwrap_or(0)),
                    heart_rate: u8::try_from(heart_rate.round() as u32).unwrap_or(max_heart_rate),
                    cadence: u8::try_from(self.between(160, 186)).unwrap_or(170),
                    step_length: u16::try_from(self.between(1_000, 1_300)).unwrap_or(1_150),
                    total_rise: u16::try_from(self.between(0, 40)).unwrap_or(10),
                    total_descend: u16::try_from(self.between(0, 30)).unwrap_or(10),
                    ground_contact_time: u16::try_from(self.between(200, 280)).unwrap_or(240),
                    ground_impact: u8::try_from(self.between(0, 3)).unwrap_or(1),
                    swing_angle: u16::try_from(self.between(40, 80)).unwrap_or(60),
                    eversion: u16::try_from(self.between(0, 12)).unwrap_or(6),
                    average_cadence: u8::try_from(self.between(160, 186)).unwrap_or(172),
                    interval_type: 1,
                }
            })
            .collect()
    }

    fn gps_track(&mut self, start: u32, pages: usize, long_run: bool) -> Vec<GeoPointTruth> {
        // The observed 21.3 km run produced 7 542 GPS points: one point per second over its
        // 128 minutes. Other runs get a few hundred points at 5-second spacing.
        let count = if long_run {
            7_542
        } else {
            (240 + pages * 60 + usize::try_from(self.between(0, 120)).unwrap_or(0)).min(600)
        };
        let interval = if long_run { 1 } else { 5 };
        let mut latitude = 52.5_f64;
        let mut longitude = 13.4_f64;
        let mut points = Vec::with_capacity(count);
        for index in 0..count {
            let latitude_delta = f64::from(self.between(0, 200)) - 100.0;
            let longitude_delta = f64::from(self.between(0, 200)) - 100.0;
            latitude += latitude_delta / 1_000_000.0;
            longitude += longitude_delta / 1_000_000.0;
            let altitude = 40.0 + f64::from(self.between(0, 1_200)) / 10.0;
            points.push(GeoPointTruth {
                timestamp: start + u32::try_from(index).unwrap_or(0) * interval,
                latitude_degrees: latitude,
                longitude_degrees: longitude,
                altitude_meters: Some(altitude),
                paused: index % 100 == 99,
            });
        }
        points
    }

    fn pdr_track(&mut self, start: u32, gps_points: usize) -> Vec<PdrPointTruth> {
        let count = if gps_points > 1_000 {
            gps_points + 7
        } else {
            gps_points.max(120)
        };
        let interval = if gps_points > 1_000 { 1 } else { 5 };
        let mut points = Vec::with_capacity(count);
        for index in 0..count {
            points.push(PdrPointTruth {
                timestamp: start + u32::try_from(index).unwrap_or(0) * interval,
                yaw_degrees: f64::from(self.between(0, 35_999)) / 100.0,
                distance_meters: f64::from(self.between(1, 30)) / 10.0,
                quality: u8::try_from(self.between(1, 3)).unwrap_or(2),
            });
        }
        points
    }
}

/// The scalar inputs of one `17/0A` page series.
struct DataPageSpec {
    start: u32,
    duration_seconds: u32,
    average_speed_tenths: u16,
    min_heart_rate: u8,
    max_heart_rate: u8,
    base_altitude_tenths: i32,
    elevation_gain_tenths: i32,
}

/// The scalar inputs of one workout, kept in a struct to avoid a very long argument list.
struct WorkoutParts {
    activity_type: u8,
    start: u32,
    duration_seconds: u32,
    distance_meters: u32,
    steps: u32,
    calories: u32,
    min_heart_rate: u8,
    max_heart_rate: u8,
    workout_load: u16,
    aerobic_effect_tenths: u16,
    anaerobic_effect_tenths: u8,
    max_met: u32,
    recovery_time_minutes: u16,
    elevation_gain_tenths: i32,
    elevation_loss_tenths: i32,
    base_altitude_tenths: i32,
    pace_splits: bool,
    spo2: bool,
    sections: bool,
    gps: bool,
    pdr_file_missing: bool,
}

fn int_value(dict_id: u32, value: u32) -> TruSleepSummaryValue {
    TruSleepSummaryValue {
        dict_id,
        value: TruSleepValue::Int(i32::try_from(value).unwrap_or(i32::MAX)),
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
