//! Workout summaries, samples, pace, SpO2 and sections (`17`).
//!
//! Port of `HuaweiWorkoutReader` (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`);
//! spec: `service/devices/huawei/HuaweiWorkoutSyncManager.java`,
//! `service/devices/huawei/HuaweiWorkoutGbParser.java` and `devices/huawei/packets/Workout.java`.
//!
//! The functions here are pure request builders and response parsers. `HuaweiWorkoutReader.read`
//! sequences them (`17/15` → `17/07` → per workout `17/08`, `17/0A`, `17/0C`, `17/14`, `17/16`);
//! that loop belongs to Session-2.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::error::ProtoError;
use crate::tlv::{Tlv, TlvField};

/// Service id of the workout area.
pub const SERVICE: u8 = 0x17;

/// Command id of the new-step capability query.
pub const COMMAND_CAPABILITY: u8 = 0x15;
/// Command id of the workout count/list request.
pub const COMMAND_COUNT: u8 = 0x07;
/// Command id of a workout totals request.
pub const COMMAND_TOTALS: u8 = 0x08;
/// Command id of a workout sample-series request.
pub const COMMAND_SAMPLES: u8 = 0x0a;
/// Command id of a pace request.
pub const COMMAND_PACE: u8 = 0x0c;
/// Command id of an SpO2 request.
pub const COMMAND_SPO2: u8 = 0x14;
/// Command id of a sections (laps/intervals) request.
pub const COMMAND_SECTIONS: u8 = 0x16;

/// `0x7f = 100000` means "success" in every Huawei data reply.
pub const RESULT_OK: u32 = 100_000;

/// The watch's "window too wide / nothing in this window" result for `17/07`.
///
/// `docs/data/fit4-observed.md` quirk 3: the Fit 4 returns it for a very wide window. The Swift
/// reader treats it as an empty result and splits the window; this module keeps it typed so
/// Session-2 can make the same decision (Gadgetbridge `HuaweiWorkoutSyncManager` retries the swim
/// segment page on the same code).
pub const WINDOW_TOO_WIDE: u32 = 0x0001_e079;

/// The tag carrying the nested response container.
const CONTAINER_TAG: u8 = 0x81;

/// Error produced while building workout requests or parsing workout replies.
///
/// Port of `HuaweiDataError` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`) for the
/// workout subset.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum WorkoutError {
    /// The reply was not valid TLV.
    #[error(transparent)]
    Protocol(#[from] ProtoError),
    /// The reply is TLV but does not have the shape `HuaweiWorkoutReader` expects.
    #[error("malformed Huawei workout data: {0}")]
    Malformed(String),
    /// The watch rejected the request through tag `7f` with a code other than success.
    #[error("the watch rejected {request} (0x{code:08x})")]
    Watch {
        /// Request label used by the Swift reader, for example `17/08`.
        request: &'static str,
        /// Raw `7f` value.
        code: u32,
    },
}

/// A count reply for `17/07`.
///
/// `HuaweiWorkoutReader.count` returns `0` for [`WINDOW_TOO_WIDE`] and lets the caller split the
/// window on any thrown error; this typed result keeps the distinction instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CountReply {
    /// The watch answered `7f = 0x0001e079`; split the window.
    WindowTooWide,
    /// The count in tag `02` (absent or malformed means `0`, like Swift).
    Count(u16),
}

/// A `17/07` list reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NumberListReply {
    /// The watch answered `7f = 0x0001e079`; split the window.
    WindowTooWide,
    /// One entry per `85` container.
    Workouts(Vec<WorkoutNumbers>),
}

/// Counts the watch reports per workout in the `17/07` list (`85` entries).
///
/// Port of `HuaweiWorkoutReader.WorkoutNumbers`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkoutNumbers {
    /// Tag `06`: workout number, the key for every other `17` request.
    pub number: i64,
    /// Tag `07`: number of `17/0A` sample pages.
    pub data_count: i64,
    /// Tag `08`: number of `17/0C` pace pages.
    pub pace_count: i64,
    /// Tag `09`: number of segments.
    pub segments_count: i64,
    /// Tag `0c`: number of `17/14` SpO2 pages.
    #[serde(rename = "spO2Count")]
    pub sp_o2_count: i64,
    /// Tag `0d`: number of `17/16` sections pages.
    pub sections_count: i64,
    /// Tag `0e`: `1` means a GPS and/or PDR track file exists.
    pub has_trajectories: bool,
    /// Tag `0f`: `1` marks a dive workout.
    pub diving: bool,
}

/// A `17/08` workout summary. Every field is optional because the watch omits unused tags.
///
/// Port of `HuaweiWorkoutReader.parseTotals`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutGbParser.updateSummary` and `packets/Workout.java` (`WorkoutSummary`).
/// Keys match the Swift dictionary, including `startISO`, `endISO` and `maxMET`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkoutSummary {
    /// Tag `02`: workout number.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i64>,
    /// Tag `03`: status.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<i64>,
    /// Tag `04`: start, epoch seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    /// Tag `04` as an ISO-8601 UTC string.
    #[serde(rename = "startISO", skip_serializing_if = "Option::is_none")]
    pub start_iso: Option<String>,
    /// Tag `05`: end, epoch seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<i64>,
    /// Tag `05` as an ISO-8601 UTC string.
    #[serde(rename = "endISO", skip_serializing_if = "Option::is_none")]
    pub end_iso: Option<String>,
    /// Tag `06`: calories, kcal.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calories: Option<i64>,
    /// Tag `07`: distance, metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_meters: Option<i64>,
    /// Tag `08`: steps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub steps: Option<i64>,
    /// Tag `09`: total time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_time: Option<i64>,
    /// Tag `12`: duration, seconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<i64>,
    /// Tag `0b`: elevation gain, tenths of a metre divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation_gain_meters: Option<f64>,
    /// Tag `1b`: elevation loss, tenths of a metre divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elevation_loss_meters: Option<f64>,
    /// Tag `1c`: maximum altitude, tenths of a metre divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_altitude_meters: Option<f64>,
    /// Tag `1d`: minimum altitude, tenths of a metre divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_altitude_meters: Option<f64>,
    /// Tag `0c`, byte 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_heart_rate: Option<i64>,
    /// Tag `0c`, byte 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_heart_rate: Option<i64>,
    /// Tag `0d`: workout load.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workout_load: Option<i64>,
    /// Tag `0e`: aerobic training effect, divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub training_effect_aerobic: Option<f64>,
    /// Tag `20`: anaerobic training effect, divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub training_effect_anaerobic: Option<f64>,
    /// Tag `10`: maximum MET, kept raw so it is visible next to the derived VO2max.
    #[serde(rename = "maxMET", skip_serializing_if = "Option::is_none")]
    pub max_met: Option<i64>,
    /// Tag `10`: `maxMET * 3.5 / 65536` ml/kg/min. A Fit 4 trace converts a recorded long run to a
    /// plausible adult value (`docs/data/fit4-observed.md`); Gadgetbridge truncates it to an
    /// integer, the Swift reader does not, and neither does this port.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vo2_max_ml_kg_min: Option<f64>,
    /// Tag `11`: recovery time, minutes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_time_minutes: Option<i64>,
    /// Tag `14`: activity type code.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub activity_type: Option<i64>,
    /// Tag `14` as a name from [`activity_type_name`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_name: Option<String>,
    /// Tag `15`: swim type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swim_type: Option<i64>,
    /// Tag `16`: strokes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strokes: Option<i64>,
    /// Tag `17`: average stroke rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_stroke_rate: Option<i64>,
    /// Tag `18`: pool length, centimetres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_length_cm: Option<i64>,
    /// Tag `19`: laps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub laps: Option<i64>,
    /// Tag `1a`: average SWOLF.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_swolf: Option<i64>,
    /// Tag `5b`: jump-rope longest streak.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump_rope_longest_streak: Option<i64>,
    /// Tag `5c`: jump-rope trips.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub jump_rope_tripped: Option<i64>,
    /// Tag `63`: training points.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub training_points: Option<i64>,
    /// Tag `66`: recovery heart rates, one byte per minute.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recovery_heart_rates: Option<Vec<u16>>,
    /// `e7 { 68 key, 69 string }`: additional summary values keyed by dictionary id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extra: Option<BTreeMap<String, String>>,
}

/// One decoded `17/0A` sample. Only fields present in the bitmap are emitted.
///
/// Port of `HuaweiWorkoutReader.decodeWorkoutSamples`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); the width and name tables follow
/// `HuaweiWorkoutGbParser` and `docs/data/workouts.md`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WorkoutSample {
    /// Base timestamp plus `interval * index`.
    pub t: i64,
    /// Outer bit 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heart_rate: Option<i64>,
    /// Outer bit 1, divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_meters_per_second: Option<f64>,
    /// Outer bit 2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_rate: Option<i64>,
    /// Outer bit 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swolf: Option<i64>,
    /// Outer bit 4.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stroke_rate: Option<i64>,
    /// Outer bit 5, divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub altitude_meters: Option<f64>,
    /// Outer bit 7.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calories: Option<i64>,
    /// Outer bit 8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frequency: Option<i64>,
    /// Outer bit 9.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cycling_power: Option<i64>,
    /// Inner bit 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<i64>,
    /// Inner bit 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_length: Option<i64>,
    /// Inner bit 2.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground_contact_time: Option<i64>,
    /// Inner bit 3.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impact: Option<i64>,
    /// Inner bit 4.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swing_angle: Option<i64>,
    /// Inner bit 5.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fore_foot_landing: Option<i64>,
    /// Inner bit 6.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mid_foot_landing: Option<i64>,
    /// Inner bit 7.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub back_foot_landing: Option<i64>,
    /// Inner bit 8.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eversion_angle: Option<i64>,
    /// Inner bit 9.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hang_time: Option<i64>,
    /// Inner bit 10.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub impact_hang_rate: Option<i64>,
    /// Inner bit 11.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ride_cadence: Option<i64>,
    /// Inner bit 12, divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ap: Option<f64>,
    /// Inner bit 13, divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vo: Option<f64>,
    /// Inner bit 14, divided by one hundred.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gtb: Option<f64>,
    /// Inner bit 15, divided by ten.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vr: Option<f64>,
    /// Inner bit 16.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<i64>,
    /// Inner bit 17.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp: Option<i64>,
    /// Inner bit 18.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spo2: Option<i64>,
    /// Inner bit 19.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cns: Option<i64>,
}

/// One `17/0A` page of samples.
///
/// Port of the dictionary returned by `HuaweiWorkoutReader.data`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SamplePage {
    /// Response tag `03`, or the requested page number when the watch omits it.
    pub data_number: i64,
    /// Header bytes 4..8: base timestamp.
    pub base_timestamp: i64,
    /// Header byte 8: seconds between samples.
    pub interval_seconds: i64,
    /// Header bytes 9..11: number of samples the watch announced.
    pub sample_count: i64,
    /// Decoded samples; stops at the first truncated one, as Swift does.
    pub samples: Vec<WorkoutSample>,
}

/// One `17/0C` pace block (`83` entry).
///
/// Port of `HuaweiWorkoutReader.pace`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PaceBlock {
    /// Tag `04`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<i64>,
    /// Tag `05`: `mile` when the watch says `1`, otherwise `km`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Tag `06`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace_seconds: Option<i64>,
    /// Tag `07`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point_index: Option<i64>,
    /// Tag `09`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub correction: Option<i64>,
}

/// One `17/14` SpO2 block (`84` entry).
///
/// Port of `HuaweiWorkoutReader.spo2`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Spo2Block {
    /// Tag `05`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval: Option<i64>,
    /// Tag `06`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<i64>,
}

/// One `17/16` section (lap, interval or dive segment).
///
/// Port of the `mapping` table in `HuaweiWorkoutReader.sections`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Section {
    /// Tag `05`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<i64>,
    /// Tag `06`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<i64>,
    /// Tag `07`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance: Option<i64>,
    /// Tag `08`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pace: Option<i64>,
    /// Tag `09`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub heart_rate: Option<i64>,
    /// Tag `0a`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cadence: Option<i64>,
    /// Tag `0b`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step_length: Option<i64>,
    /// Tag `0c`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_rise: Option<i64>,
    /// Tag `0d`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_descend: Option<i64>,
    /// Tag `0e`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground_contact_time: Option<i64>,
    /// Tag `0f`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground_impact: Option<i64>,
    /// Tag `10`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub swing_angle: Option<i64>,
    /// Tag `11`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eversion: Option<i64>,
    /// Tag `22`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub avg_cadence: Option<i64>,
    /// Tag `23`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interval_type: Option<i64>,
    /// Tag `28`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dive_max_depth: Option<i64>,
    /// Tag `29`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub underwater_time: Option<i64>,
    /// Tag `2a`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub break_time: Option<i64>,
}

/// A `17/16` reply: sections, the "no more" answer, or a page Swift skips.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionsReply {
    /// The watch answered `7f = 0x0001e079` (Gadgetbridge documents it as "no more sections").
    /// The Swift reader skips the page instead of treating it as an error.
    NoMore,
    /// The watch answered some other non-success `7f` code. The Swift reader skips that page too
    /// and keeps requesting the remaining sections, so this is not an error.
    Skipped,
    /// Decoded sections; may be empty when the page carried no recognised field.
    Sections(Vec<Section>),
}

/// Activity type names reported by `17/08` tag `14`.
///
/// Port of `HuaweiWorkoutReader.activityTypes`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); names match
/// `docs/data/workouts.md` and `HuaweiWorkoutGbParser` (`HuaweiUtil` type table).
const ACTIVITY_TYPES: &[(u8, &str)] = &[
    (1, "running"),
    (2, "walking"),
    (3, "cycling"),
    (4, "mountainHike"),
    (5, "indoorRun"),
    (6, "poolSwim"),
    (7, "indoorCycle"),
    (8, "openWaterSwim"),
    (11, "trailRun"),
    (13, "indoorWalk"),
    (14, "hiking"),
    (21, "jumpRope"),
    (22, "freeDiving"),
    (23, "apneaTraining"),
    (24, "apneaTest"),
    (25, "scubaDiving"),
    (128, "pingPong"),
    (129, "badminton"),
    (130, "tennis"),
    (131, "soccer"),
    (132, "basketball"),
    (133, "volleyball"),
    (134, "elliptical"),
    (135, "rowingMachine"),
    (136, "stepper"),
    (137, "yoga"),
    (138, "pilates"),
    (139, "aerobics"),
    (140, "strengthTraining"),
    (141, "spinning"),
    (142, "airWalker"),
    (143, "hiit"),
    (145, "crossfit"),
    (146, "functionalTraining"),
    (147, "physicalTraining"),
    (148, "taekwondo"),
    (149, "boxing"),
    (150, "freeSparring"),
    (151, "karate"),
    (152, "fencing"),
    (153, "bellyDance"),
    (154, "jazzDance"),
    (155, "latinDance"),
    (156, "ballet"),
    (157, "coreTraining"),
    (158, "bodyCombat"),
    (159, "kendo"),
    (160, "horizontalBar"),
    (161, "parallelBars"),
    (162, "streetDance"),
    (163, "rollerSkating"),
    (164, "martialArts"),
    (165, "plazaDancing"),
    (166, "taiChi"),
    (167, "dance"),
    (168, "hulaHoop"),
    (169, "frisbee"),
    (170, "darts"),
    (171, "archery"),
    (172, "horseRiding"),
    (173, "laserTag"),
    (174, "kiteFlying"),
    (175, "tugOfWar"),
    (176, "swing"),
    (177, "stairClimbing"),
    (178, "obstacleRace"),
    (179, "billiardPool"),
    (180, "bowling"),
    (181, "shuttlecock"),
    (182, "handball"),
    (183, "baseball"),
    (184, "softball"),
    (185, "cricket"),
    (186, "rugby"),
    (187, "beachSoccer"),
    (188, "beachVolleyball"),
    (189, "gateball"),
];

/// Outer sample bitmap widths; `-1` marks the inner block (bit 6).
///
/// Port of `HuaweiWorkoutReader.outerWidths`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
const OUTER_WIDTHS: [i32; 10] = [1, 2, 1, 2, 2, 4, -1, 2, 2, 2];

/// Inner sample bitmap widths, indexed by inner bit.
///
/// Port of `HuaweiWorkoutReader.innerWidths`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). Only bits 0–19 are named; bits
/// 20–22 have widths but no name, and the Swift reader never decodes them.
const INNER_WIDTHS: [usize; 23] = [
    2, 2, 2, 1, 2, 1, 1, 1, 1, 2, 2, 1, 2, 2, 2, 2, 1, 1, 1, 2, 2, 1, 2,
];

/// Number of inner bits the Swift `innerNames` table decodes.
const INNER_NAMED_BITS: usize = 20;

/// Largest number of pages the Swift reader requests for pace/SpO2/sections.
const MAX_PAGES: usize = 500;

/// Builds the `17/15` capability request.
///
/// Port of `HuaweiWorkoutReader.supportsNewSteps`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutSyncManager` capability query.
pub fn supports_new_steps_request() -> Vec<u8> {
    Tlv::encode_empty_tags(&[0x01])
}

/// Parses the `17/15` reply: bit `0x02` of tag `01` means new steps.
///
/// Port of `HuaweiWorkoutReader.supportsNewSteps`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
pub fn parse_supports_new_steps(payload: &[u8]) -> Result<bool, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "17/15")?;
    Ok(tlv
        .first(0x01)
        .and_then(read_int)
        .is_some_and(|flags| flags & 0x02 == 0x02))
}

/// Builds the `17/07` count/list request for an epoch-second window.
///
/// Port of `HuaweiWorkoutReader.count` and `numberList`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutSyncManager`/`Workout.CountRequest`.
pub fn count_request(start: u32, end: u32) -> Vec<u8> {
    container(
        CONTAINER_TAG,
        &[
            TlvField::new(0x03, start.to_be_bytes().to_vec()),
            TlvField::new(0x04, end.to_be_bytes().to_vec()),
        ],
    )
}

/// The `17/07` list request is byte-identical to the count request.
///
/// Port of `HuaweiWorkoutReader.numberList`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
pub fn number_list_request(start: u32, end: u32) -> Vec<u8> {
    count_request(start, end)
}

/// Parses a `17/07` count reply.
///
/// Port of `HuaweiWorkoutReader.count` (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
/// The Swift reader returns `0` for [`WINDOW_TOO_WIDE`]; this returns [`CountReply::WindowTooWide`]
/// so Session-2 can split the window the same way it does on a thrown error.
pub fn parse_count(payload: &[u8]) -> Result<CountReply, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    if watch_code(&tlv) == Some(WINDOW_TOO_WIDE) {
        return Ok(CountReply::WindowTooWide);
    }
    check_error(&tlv, "17/07")?;
    let Some(container) = nested(&tlv, CONTAINER_TAG)?.into_iter().next() else {
        return Ok(CountReply::Count(0));
    };
    let count = container.first(0x02).and_then(read_int).unwrap_or(0);
    Ok(CountReply::Count(u16::try_from(count).unwrap_or(u16::MAX)))
}

/// Parses a `17/07` list reply into one entry per workout.
///
/// Port of `HuaweiWorkoutReader.numberList`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
pub fn parse_number_list(payload: &[u8]) -> Result<NumberListReply, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    if watch_code(&tlv) == Some(WINDOW_TOO_WIDE) {
        return Ok(NumberListReply::WindowTooWide);
    }
    check_error(&tlv, "17/07")?;
    let Some(container) = nested(&tlv, CONTAINER_TAG)?.into_iter().next() else {
        return Ok(NumberListReply::Workouts(Vec::new()));
    };
    let mut numbers = Vec::new();
    for item in nested(&container, 0x85)? {
        let Some(number) = item.first(0x06).and_then(read_int) else {
            continue;
        };
        numbers.push(WorkoutNumbers {
            number,
            data_count: item.first(0x07).and_then(read_int).unwrap_or(0),
            pace_count: item.first(0x08).and_then(read_int).unwrap_or(0),
            segments_count: item.first(0x09).and_then(read_int).unwrap_or(0),
            sp_o2_count: item.first(0x0c).and_then(read_int).unwrap_or(0),
            sections_count: item.first(0x0d).and_then(read_int).unwrap_or(0),
            has_trajectories: item.first(0x0e).and_then(read_int).unwrap_or(0) == 1,
            diving: item.first(0x0f).and_then(read_int).unwrap_or(0) == 1,
        });
    }
    Ok(NumberListReply::Workouts(numbers))
}

/// Builds a `17/08` totals request for one workout number.
///
/// Port of `HuaweiWorkoutReader.totals`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `packets/Workout.java` (`WorkoutSummaryRequest`).
pub fn totals_request(number: u16) -> Vec<u8> {
    container(
        CONTAINER_TAG,
        &[TlvField::new(0x02, number.to_be_bytes().to_vec())],
    )
}

/// Parses a `17/08` reply into a [`WorkoutSummary`].
///
/// Port of `HuaweiWorkoutReader.totals`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
pub fn parse_totals(payload: &[u8]) -> Result<WorkoutSummary, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "17/08")?;
    let Some(container) = nested(&tlv, CONTAINER_TAG)?.into_iter().next() else {
        return Err(WorkoutError::Malformed(
            "17/08 response has no 0x81 container".to_owned(),
        ));
    };
    Ok(parse_totals_container(&container))
}

/// Decodes the `17/08` summary container (also used by the offline fixtures).
///
/// Port of `HuaweiWorkoutReader.parseTotals`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutGbParser` summary tags and `packets/Workout.java`. VO2max is
/// `maxMET * 3.5 / 65536`, exactly as Swift (Gadgetbridge truncates to an integer).
pub fn parse_totals_container(container: &Tlv) -> WorkoutSummary {
    let mut summary = WorkoutSummary::default();
    let int = |tag: u8| container.first(tag).and_then(read_int);

    if let Some(value) = int(0x02) {
        summary.number = Some(value);
    }
    if let Some(value) = int(0x03) {
        summary.status = Some(value);
    }
    if let Some(value) = int(0x04) {
        summary.start = Some(value);
        summary.start_iso = Some(iso(value));
    }
    if let Some(value) = int(0x05) {
        summary.end = Some(value);
        summary.end_iso = Some(iso(value));
    }
    if let Some(value) = int(0x06) {
        summary.calories = Some(value);
    }
    if let Some(value) = int(0x07) {
        summary.distance_meters = Some(value);
    }
    if let Some(value) = int(0x08) {
        summary.steps = Some(value);
    }
    if let Some(value) = int(0x09) {
        summary.total_time = Some(value);
    }
    if let Some(value) = int(0x12) {
        summary.duration_seconds = Some(value);
    }
    if let Some(value) = int(0x0b) {
        summary.elevation_gain_meters = Some(value as f64 / 10.0);
    }
    if let Some(value) = int(0x1b) {
        summary.elevation_loss_meters = Some(value as f64 / 10.0);
    }
    if let Some(value) = int(0x1c) {
        summary.max_altitude_meters = Some(value as f64 / 10.0);
    }
    if let Some(value) = int(0x1d) {
        summary.min_altitude_meters = Some(value as f64 / 10.0);
    }
    if let Some(value) = container.first(0x0c)
        && value.len() >= 2
    {
        summary.min_heart_rate = Some(i64::from(value[0]));
        summary.max_heart_rate = Some(i64::from(value[1]));
    }
    if let Some(value) = int(0x0d) {
        summary.workout_load = Some(value);
    }
    if let Some(value) = int(0x0e) {
        summary.training_effect_aerobic = Some(value as f64 / 10.0);
    }
    if let Some(value) = int(0x20) {
        summary.training_effect_anaerobic = Some(value as f64 / 10.0);
    }
    if let Some(value) = int(0x10) {
        summary.max_met = Some(value);
        summary.vo2_max_ml_kg_min = Some(value as f64 * 3.5 / 65_536.0);
    }
    if let Some(value) = int(0x11) {
        summary.recovery_time_minutes = Some(value);
    }
    if let Some(value) = int(0x14) {
        summary.activity_type = Some(value);
        summary.type_name = Some(activity_type_name(value));
    }
    if let Some(value) = int(0x15) {
        summary.swim_type = Some(value);
    }
    if let Some(value) = int(0x16) {
        summary.strokes = Some(value);
    }
    if let Some(value) = int(0x17) {
        summary.avg_stroke_rate = Some(value);
    }
    if let Some(value) = int(0x18) {
        summary.pool_length_cm = Some(value);
    }
    if let Some(value) = int(0x19) {
        summary.laps = Some(value);
    }
    if let Some(value) = int(0x1a) {
        summary.avg_swolf = Some(value);
    }
    if let Some(value) = int(0x5b) {
        summary.jump_rope_longest_streak = Some(value);
    }
    if let Some(value) = int(0x5c) {
        summary.jump_rope_tripped = Some(value);
    }
    if let Some(value) = int(0x63) {
        summary.training_points = Some(value);
    }
    if let Some(value) = container.first(0x66) {
        summary.recovery_heart_rates = Some(value.iter().map(|&byte| u16::from(byte)).collect());
    }

    let mut extra = BTreeMap::new();
    for item in nested(container, 0xe7).unwrap_or_default() {
        let key = item.first(0x68).and_then(read_int);
        let value = item
            .first(0x69)
            .and_then(|raw| std::str::from_utf8(raw).ok());
        if let (Some(key), Some(value)) = (key, value) {
            extra.insert(key.to_string(), value.to_owned());
        }
    }
    if !extra.is_empty() {
        summary.extra = Some(extra);
    }
    summary
}

/// Builds a `17/0A` sample-page request.
///
/// Port of `HuaweiWorkoutReader.data`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutSyncManager` sample requests. `06 = 1` is sent only when the watch advertised
/// `newSteps`.
pub fn samples_request(number: u16, data_number: u16, new_steps: bool) -> Vec<u8> {
    let mut fields = vec![
        TlvField::new(0x02, number.to_be_bytes().to_vec()),
        TlvField::new(0x03, data_number.to_be_bytes().to_vec()),
    ];
    if new_steps {
        fields.push(TlvField::new(0x06, vec![0x01]));
    }
    fields.push(TlvField::new(0x07, Vec::new()));
    container(CONTAINER_TAG, &fields)
}

/// Parses a `17/0A` reply into a [`SamplePage`].
///
/// Port of `HuaweiWorkoutReader.data`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). `data_number` is the page number
/// that was requested and is used when the reply omits tag `03`.
pub fn parse_sample_page(payload: &[u8], data_number: u16) -> Result<SamplePage, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "17/0A")?;
    let Some(container) = nested(&tlv, CONTAINER_TAG)?.into_iter().next() else {
        return Err(WorkoutError::Malformed(
            "17/0A response has no 0x81 container".to_owned(),
        ));
    };
    let Some(header) = container.first(0x04) else {
        return Err(WorkoutError::Malformed(
            "17/0A header is not 14 bytes".to_owned(),
        ));
    };
    if header.len() != 14 {
        return Err(WorkoutError::Malformed(
            "17/0A header is not 14 bytes".to_owned(),
        ));
    }
    let raw = container.first(0x05).unwrap_or(&[]);
    let inner_length = container.first(0x08).and_then(read_int).unwrap_or(0).max(0);
    let inner_bitmap = container.first(0x09).and_then(read_int).unwrap_or(0).max(0);
    let base = read_int(&header[4..8]).unwrap_or(0);
    let interval = read_int(&header[8..9]).unwrap_or(0);
    let count = read_int(&header[9..11]).unwrap_or(0);
    let bitmap = read_int(&header[12..14]).unwrap_or(0);

    let samples = decode_samples(
        raw,
        usize::try_from(count.max(0)).unwrap_or(0),
        interval,
        base,
        u16::try_from(bitmap).unwrap_or(0),
        u32::try_from(inner_bitmap).unwrap_or(0),
        usize::try_from(inner_length).unwrap_or(0),
    );
    Ok(SamplePage {
        data_number: container
            .first(0x03)
            .and_then(read_int)
            .unwrap_or(i64::from(data_number)),
        base_timestamp: base,
        interval_seconds: interval,
        sample_count: count,
        samples,
    })
}

/// Decodes a `17/0A` raw sample series using the header's outer bitmap.
///
/// Port of `HuaweiWorkoutReader.decodeWorkoutSamples`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). Decoding stops at the first
/// truncated sample and keeps the complete ones before it.
///
/// `interval` is the header interval in seconds, `base` the header timestamp, `bitmap` the
/// 16-bit outer bitmap, `inner_bitmap` tag `09` and `inner_length` tag `08`.
pub fn decode_samples(
    raw: &[u8],
    count: usize,
    interval: i64,
    base: i64,
    bitmap: u16,
    inner_bitmap: u32,
    inner_length: usize,
) -> Vec<WorkoutSample> {
    if count == 0 {
        return Vec::new();
    }
    let mut offset = 0usize;
    let mut samples = Vec::new();
    for index in 0..count {
        let timestamp = base.saturating_add(interval.saturating_mul(index as i64));
        let mut sample = WorkoutSample {
            t: timestamp,
            ..WorkoutSample::default()
        };
        let mut corrupted = false;

        for (bit, width) in OUTER_WIDTHS.iter().copied().enumerate() {
            if u32::from(bitmap) & (1u32 << bit) == 0 {
                continue;
            }
            let size = if bit == 6 {
                inner_length
            } else {
                usize::try_from(width).unwrap_or(0)
            };
            if size > raw.len().saturating_sub(offset) {
                corrupted = true;
                break;
            }
            if bit == 6 {
                if inner_length > 0 {
                    decode_inner(&raw[offset..offset + size], inner_bitmap, &mut sample);
                }
                offset += size;
                continue;
            }
            let Some(value) = read_uint(&raw[offset..offset + size]) else {
                corrupted = true;
                break;
            };
            offset += size;
            let value = i64::try_from(value).unwrap_or(i64::MAX);
            match bit {
                0 => sample.heart_rate = Some(value),
                1 => sample.speed_meters_per_second = Some(value as f64 / 10.0),
                2 => sample.step_rate = Some(value),
                3 => sample.swolf = Some(value),
                4 => sample.stroke_rate = Some(value),
                5 => sample.altitude_meters = Some(value as f64 / 10.0),
                7 => sample.calories = Some(value),
                8 => sample.frequency = Some(value),
                9 => sample.cycling_power = Some(value),
                _ => {}
            }
        }

        if corrupted {
            break;
        }
        samples.push(sample);
    }
    samples
}

/// Decodes the inner bitmap block of one sample into `sample`.
///
/// Port of `HuaweiWorkoutReader.decodeInner`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). `ap`, `vo`, `vr` are divided by
/// ten and `gtb` by one hundred.
fn decode_inner(bytes: &[u8], bitmap: u32, sample: &mut WorkoutSample) {
    let mut offset = 0usize;
    for (bit, &width) in INNER_WIDTHS.iter().enumerate().take(INNER_NAMED_BITS) {
        if bitmap & (1u32 << bit) == 0 {
            continue;
        }
        if width > bytes.len().saturating_sub(offset) {
            return;
        }
        let Some(value) = read_uint(&bytes[offset..offset + width]) else {
            return;
        };
        offset += width;
        let value = i64::try_from(value).unwrap_or(i64::MAX);
        match bit {
            0 => sample.cadence = Some(value),
            1 => sample.step_length = Some(value),
            2 => sample.ground_contact_time = Some(value),
            3 => sample.impact = Some(value),
            4 => sample.swing_angle = Some(value),
            5 => sample.fore_foot_landing = Some(value),
            6 => sample.mid_foot_landing = Some(value),
            7 => sample.back_foot_landing = Some(value),
            8 => sample.eversion_angle = Some(value),
            9 => sample.hang_time = Some(value),
            10 => sample.impact_hang_rate = Some(value),
            11 => sample.ride_cadence = Some(value),
            12 => sample.ap = Some(value as f64 / 10.0),
            13 => sample.vo = Some(value as f64 / 10.0),
            14 => sample.gtb = Some(value as f64 / 100.0),
            15 => sample.vr = Some(value as f64 / 10.0),
            16 => sample.ceiling = Some(value),
            17 => sample.temp = Some(value),
            18 => sample.spo2 = Some(value),
            19 => sample.cns = Some(value),
            _ => {}
        }
    }
}

/// Builds a `17/0C` pace request.
///
/// Port of `HuaweiWorkoutReader.pace`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutSyncManager` pace requests.
pub fn pace_request(number: u16, pace_number: u16) -> Vec<u8> {
    container(
        CONTAINER_TAG,
        &[
            TlvField::new(0x02, number.to_be_bytes().to_vec()),
            TlvField::new(0x08, pace_number.to_be_bytes().to_vec()),
        ],
    )
}

/// Parses a `17/0C` reply into pace blocks.
///
/// Port of `HuaweiWorkoutReader.pace`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). A missing container yields an
/// empty list, matching the Swift `continue`.
pub fn parse_pace(payload: &[u8]) -> Result<Vec<PaceBlock>, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "17/0C")?;
    let Some(container) = nested(&tlv, CONTAINER_TAG)?.into_iter().next() else {
        return Ok(Vec::new());
    };
    let mut blocks = Vec::new();
    for item in nested(&container, 0x83)? {
        let mut block = PaceBlock::default();
        if let Some(value) = item.first(0x04) {
            block.distance = read_int(value);
        }
        if let Some(value) = item.first(0x05) {
            block.unit = Some(
                (if read_int(value) == Some(1) {
                    "mile"
                } else {
                    "km"
                })
                .to_owned(),
            );
        }
        if let Some(value) = item.first(0x06) {
            block.pace_seconds = read_int(value);
        }
        if let Some(value) = item.first(0x07) {
            block.point_index = read_int(value);
        }
        if let Some(value) = item.first(0x09) {
            block.correction = read_int(value);
        }
        blocks.push(block);
    }
    Ok(blocks)
}

/// The number of pace/SpO2/section pages the Swift reader will request.
///
/// Port of the `min(count, 500)` guards in `HuaweiWorkoutReader`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
pub fn page_limit(count: i64) -> usize {
    usize::try_from(count.clamp(0, MAX_PAGES as i64)).unwrap_or(0)
}

/// Builds a `17/14` SpO2 request (top-level tags, not a container).
///
/// Port of `HuaweiWorkoutReader.spo2`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutSyncManager` SpO2 requests.
pub fn spo2_request(number: u16, index: u16) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x01, number.to_be_bytes().to_vec()),
        TlvField::new(0x02, index.to_be_bytes().to_vec()),
        TlvField::new(0x03, Vec::new()),
    ])
}

/// Parses a `17/14` reply into SpO2 blocks.
///
/// Port of `HuaweiWorkoutReader.spo2`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`).
pub fn parse_spo2(payload: &[u8]) -> Result<Vec<Spo2Block>, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    check_error(&tlv, "17/14")?;
    let mut blocks = Vec::new();
    for container in nested(&tlv, 0x83)? {
        for item in nested(&container, 0x84)? {
            let mut block = Spo2Block::default();
            if let Some(value) = item.first(0x05) {
                block.interval = read_int(value);
            }
            if let Some(value) = item.first(0x06) {
                block.value = read_int(value);
            }
            blocks.push(block);
        }
    }
    Ok(blocks)
}

/// Builds a `17/16` sections request (top-level tags, not a container).
///
/// Port of `HuaweiWorkoutReader.sections`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); spec:
/// `HuaweiWorkoutSyncManager` sections requests.
pub fn sections_request(number: u16, index: u16) -> Vec<u8> {
    Tlv::encode(&[
        TlvField::new(0x01, number.to_be_bytes().to_vec()),
        TlvField::new(0x02, index.to_be_bytes().to_vec()),
        TlvField::new(0x03, Vec::new()),
    ])
}

/// Parses a `17/16` reply into sections.
///
/// Port of `HuaweiWorkoutReader.sections`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`). `7f = 0x0001e079` means "no more
/// sections". Any other non-success `7f` code is skipped by the Swift reader (it `continue`s);
/// both are reported without an error.
pub fn parse_sections(payload: &[u8]) -> Result<SectionsReply, WorkoutError> {
    let tlv = Tlv::parse(payload)?;
    if let Some(code) = watch_code(&tlv)
        && code != RESULT_OK
    {
        return Ok(if code == WINDOW_TOO_WIDE {
            SectionsReply::NoMore
        } else {
            SectionsReply::Skipped
        });
    }
    let mut sections = Vec::new();
    for container in nested(&tlv, 0x83)? {
        for item in nested(&container, 0x84)? {
            let mut section = Section::default();
            for field in item.fields() {
                let Some(value) = read_int(&field.value) else {
                    continue;
                };
                match field.tag {
                    0x05 => section.number = Some(value),
                    0x06 => section.time = Some(value),
                    0x07 => section.distance = Some(value),
                    0x08 => section.pace = Some(value),
                    0x09 => section.heart_rate = Some(value),
                    0x0a => section.cadence = Some(value),
                    0x0b => section.step_length = Some(value),
                    0x0c => section.total_rise = Some(value),
                    0x0d => section.total_descend = Some(value),
                    0x0e => section.ground_contact_time = Some(value),
                    0x0f => section.ground_impact = Some(value),
                    0x10 => section.swing_angle = Some(value),
                    0x11 => section.eversion = Some(value),
                    0x22 => section.avg_cadence = Some(value),
                    0x23 => section.interval_type = Some(value),
                    0x28 => section.dive_max_depth = Some(value),
                    0x29 => section.underwater_time = Some(value),
                    0x2a => section.break_time = Some(value),
                    _ => {}
                }
            }
            if section != Section::default() {
                sections.push(section);
            }
        }
    }
    Ok(SectionsReply::Sections(sections))
}

/// Maps a `17/08` activity type code to its name.
///
/// Port of the lookup in `HuaweiWorkoutReader.parseTotals`
/// (`macos/Sources/HuaweiWatchData/HuaweiWorkoutReader.swift`); unknown codes become
/// `unknown(n)`, exactly like Swift.
pub fn activity_type_name(code: i64) -> String {
    let Ok(code) = u8::try_from(code) else {
        return format!("unknown({code})");
    };
    ACTIVITY_TYPES
        .iter()
        .find_map(|&(candidate, name)| (candidate == code).then_some(name))
        .map_or_else(|| format!("unknown({code})"), str::to_owned)
}

/// Encodes one nested container: `tag { fields }`.
///
/// Port of `HuaweiDataEncoding.container` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn container(tag: u8, fields: &[TlvField]) -> Vec<u8> {
    Tlv::encode(&[TlvField::new(tag, Tlv::encode(fields))])
}

/// Parses every value of `tag` as a nested TLV.
///
/// Port of `HuaweiDataEncoding.nested` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn nested(tlv: &Tlv, tag: u8) -> Result<Vec<Tlv>, WorkoutError> {
    tlv.all(tag)
        .map(|value| Tlv::parse(value).map_err(WorkoutError::from))
        .collect()
}

/// Reads a big-endian unsigned integer of at most eight bytes.
///
/// Port of `HuaweiDataEncoding.int` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`);
/// empty or oversized values are ignored, as in Swift.
fn read_uint(bytes: &[u8]) -> Option<u64> {
    if bytes.is_empty() || bytes.len() > 8 {
        return None;
    }
    let mut value = 0u64;
    for &byte in bytes {
        value = (value << 8) | u64::from(byte);
    }
    Some(value)
}

/// Reads a big-endian signed integer of at most eight bytes.
///
/// Port of `HuaweiDataEncoding.int` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
/// Values above `i64::MAX` are dropped instead of trapping.
fn read_int(bytes: &[u8]) -> Option<i64> {
    read_uint(bytes).and_then(|value| i64::try_from(value).ok())
}

/// Returns the `7f` result code when present.
///
/// Port of `HuaweiDataEncoding.checkError`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn watch_code(tlv: &Tlv) -> Option<u32> {
    tlv.first(0x7f)
        .and_then(read_uint)
        .and_then(|code| u32::try_from(code).ok())
}

/// Rejects a reply whose `7f` code is present and not [`RESULT_OK`].
///
/// Port of `HuaweiDataEncoding.checkError`
/// (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn check_error(tlv: &Tlv, request: &'static str) -> Result<(), WorkoutError> {
    match watch_code(tlv) {
        Some(code) if code != RESULT_OK => Err(WorkoutError::Watch { request, code }),
        _ => Ok(()),
    }
}

/// Formats epoch seconds as the ISO-8601 UTC string `ISO8601DateFormatter` produces.
///
/// Port of `HuaweiDataEncoding.iso` (`macos/Sources/HuaweiWatchData/HuaweiDataEncoding.swift`).
fn iso(seconds: i64) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|time| time.format("%Y-%m-%dT%H:%M:%SZ").to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field(tag: u8, value: impl Into<Vec<u8>>) -> TlvField {
        TlvField::new(tag, value)
    }

    #[test]
    fn count_and_list_requests_match_the_swift_container() {
        // HuaweiWorkoutReader.numberList: 81 { 03 start, 04 end }.
        let expected = Tlv::encode(&[field(
            0x81,
            Tlv::encode(&[
                field(0x03, 1_700_000_000u32.to_be_bytes().to_vec()),
                field(0x04, 1_700_003_600u32.to_be_bytes().to_vec()),
            ]),
        )]);
        assert_eq!(count_request(1_700_000_000, 1_700_003_600), expected);
        assert_eq!(number_list_request(1_700_000_000, 1_700_003_600), expected);
    }

    #[test]
    fn parses_count_and_keeps_window_too_wide_typed() {
        let count_reply = Tlv::encode(&[field(
            0x81,
            Tlv::encode(&[
                field(0x02, vec![0x00, 0x2b]),
                field(0x85, Tlv::encode(&[field(0x06, vec![0x00, 0x2a])])),
            ]),
        )]);
        assert_eq!(parse_count(&count_reply), Ok(CountReply::Count(43)));

        let too_wide = Tlv::encode(&[field(0x7f, vec![0x00, 0x01, 0xe0, 0x79])]);
        assert_eq!(parse_count(&too_wide), Ok(CountReply::WindowTooWide));
        assert_eq!(
            parse_number_list(&too_wide),
            Ok(NumberListReply::WindowTooWide)
        );
    }

    #[test]
    fn parses_the_number_list_fields() {
        let reply = Tlv::encode(&[field(
            0x81,
            Tlv::encode(&[field(
                0x85,
                Tlv::encode(&[
                    field(0x06, vec![0x00, 0x2a]),
                    field(0x07, vec![0x03]),
                    field(0x08, vec![0x01]),
                    field(0x0c, vec![0x02]),
                    field(0x0d, vec![0x04]),
                    field(0x0e, vec![0x01]),
                    field(0x0f, vec![0x01]),
                ]),
            )]),
        )]);
        let Ok(NumberListReply::Workouts(numbers)) = parse_number_list(&reply) else {
            panic!("expected a workout list, got {reply:?}");
        };
        assert_eq!(numbers.len(), 1);
        assert_eq!(
            numbers[0],
            WorkoutNumbers {
                number: 42,
                data_count: 3,
                pace_count: 1,
                segments_count: 0,
                sp_o2_count: 2,
                sections_count: 4,
                has_trajectories: true,
                diving: true,
            }
        );
    }

    #[test]
    fn rejects_a_non_success_watch_code() {
        let reply = Tlv::encode(&[field(0x7f, vec![0x00, 0x01, 0x86, 0xaa])]);
        assert_eq!(
            parse_totals(&reply),
            Err(WorkoutError::Watch {
                request: "17/08",
                code: 100_010,
            })
        );
    }

    #[test]
    fn builds_totals_and_samples_requests() {
        assert_eq!(
            totals_request(7),
            Tlv::encode(&[field(0x81, Tlv::encode(&[field(0x02, vec![0x00, 0x07])]))])
        );
        assert_eq!(
            samples_request(7, 2, true),
            Tlv::encode(&[field(
                0x81,
                Tlv::encode(&[
                    field(0x02, vec![0x00, 0x07]),
                    field(0x03, vec![0x00, 0x02]),
                    field(0x06, vec![0x01]),
                    field(0x07, Vec::new()),
                ]),
            )])
        );
        // Without newSteps the 06 field is absent (HuaweiWorkoutReader.data).
        let without = Tlv::parse(&samples_request(7, 2, false)).expect("valid TLV");
        let inner = Tlv::parse(without.first(0x81).expect("container")).expect("valid TLV");
        assert_eq!(inner.first(0x06), None);
    }

    #[test]
    fn builds_pace_spo2_and_sections_requests() {
        assert_eq!(
            pace_request(9, 3),
            Tlv::encode(&[field(
                0x81,
                Tlv::encode(&[field(0x02, vec![0x00, 0x09]), field(0x08, vec![0x00, 0x03]),])
            )])
        );
        assert_eq!(
            spo2_request(9, 4),
            Tlv::encode(&[
                field(0x01, vec![0x00, 0x09]),
                field(0x02, vec![0x00, 0x04]),
                field(0x03, Vec::new()),
            ])
        );
        assert_eq!(sections_request(9, 5), spo2_request(9, 5));
    }

    #[test]
    fn supports_new_steps_reads_bit_one() {
        assert_eq!(supports_new_steps_request(), vec![0x01, 0x00]);
        let with = Tlv::encode(&[field(0x01, vec![0x03])]);
        let without = Tlv::encode(&[field(0x01, vec![0x01])]);
        assert_eq!(parse_supports_new_steps(&with), Ok(true));
        assert_eq!(parse_supports_new_steps(&without), Ok(false));
        assert_eq!(parse_supports_new_steps(&[]), Ok(false));
    }

    #[test]
    fn vo2max_matches_the_fit4_trace() {
        // docs/data/fit4-observed.md: maxMET 969101 -> 51.76 ml/kg/min.
        let container = Tlv::encode(&[field(0x10, 969_101u32.to_be_bytes().to_vec())]);
        let Ok(container) = Tlv::parse(&container) else {
            panic!("valid container");
        };
        let summary = parse_totals_container(&container);
        assert_eq!(summary.max_met, Some(969_101));
        let vo2 = summary.vo2_max_ml_kg_min.expect("VO2max");
        assert!((vo2 - 51.755_577).abs() < 0.000_001, "{vo2}");
        assert!((vo2 * 100.0).round() / 100.0 == 51.76);
    }

    #[test]
    fn sample_page_uses_the_header_and_requested_number() {
        let header = [
            0x00, 0x07, // workout
            0x00, 0x02, // data number
            0x00, 0x00, 0x03, 0xe8, // base 1000
            0x01, // interval
            0x00, 0x01, // count
            0x00, // data length
            0x00, 0x01, // bitmap: heart rate
        ];
        let reply = Tlv::encode(&[field(
            0x81,
            Tlv::encode(&[field(0x04, header.to_vec()), field(0x05, vec![0x5a])]),
        )]);
        let page = parse_sample_page(&reply, 2).expect("sample page");
        assert_eq!(page.data_number, 2);
        assert_eq!(page.base_timestamp, 1000);
        assert_eq!(page.sample_count, 1);
        assert_eq!(page.interval_seconds, 1);
        assert_eq!(page.samples.len(), 1);
        assert_eq!(page.samples[0].heart_rate, Some(90));
    }

    #[test]
    fn pace_blocks_default_the_unit_to_kilometres() {
        let reply = Tlv::encode(&[field(
            0x81,
            Tlv::encode(&[
                field(
                    0x83,
                    Tlv::encode(&[
                        field(0x04, vec![0x03, 0xe8]),
                        field(0x05, vec![0x00]),
                        field(0x06, vec![0x01, 0x2c]),
                    ]),
                ),
                field(
                    0x83,
                    Tlv::encode(&[
                        field(0x04, vec![0x00, 0x64]),
                        field(0x05, vec![0x01]),
                        field(0x09, vec![0x01]),
                    ]),
                ),
            ]),
        )]);
        let blocks = parse_pace(&reply).expect("pace");
        assert_eq!(
            blocks,
            vec![
                PaceBlock {
                    distance: Some(1000),
                    unit: Some("km".to_owned()),
                    pace_seconds: Some(300),
                    point_index: None,
                    correction: None,
                },
                PaceBlock {
                    distance: Some(100),
                    unit: Some("mile".to_owned()),
                    pace_seconds: None,
                    point_index: None,
                    correction: Some(1),
                },
            ]
        );
    }

    #[test]
    fn spo2_blocks_come_from_the_nested_containers() {
        let reply = Tlv::encode(&[field(
            0x83,
            Tlv::encode(&[field(
                0x84,
                Tlv::encode(&[field(0x05, vec![0x00, 0x3c]), field(0x06, vec![0x61])]),
            )]),
        )]);
        let blocks = parse_spo2(&reply).expect("spo2");
        assert_eq!(
            blocks,
            vec![Spo2Block {
                interval: Some(60),
                value: Some(97),
            }]
        );
    }

    #[test]
    fn sections_map_tags_and_treat_e079_as_no_more() {
        let reply = Tlv::encode(&[field(
            0x83,
            Tlv::encode(&[
                field(
                    0x84,
                    Tlv::encode(&[
                        field(0x05, vec![0x01]),
                        field(0x09, vec![0x5f]),
                        field(0x22, vec![0xb4]),
                        field(0x23, vec![0x02]),
                        field(0x28, vec![0x00, 0x64]),
                        field(0x29, vec![0x00, 0x1e]),
                        field(0x2a, vec![0x00, 0x0a]),
                    ]),
                ),
                // A container with no recognised field is dropped (Swift `!section.isEmpty`).
                field(0x84, Tlv::encode(&[field(0x7b, vec![0x01])])),
            ]),
        )]);
        let Ok(SectionsReply::Sections(sections)) = parse_sections(&reply) else {
            panic!("expected sections");
        };
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].number, Some(1));
        assert_eq!(sections[0].heart_rate, Some(95));
        assert_eq!(sections[0].avg_cadence, Some(180));
        assert_eq!(sections[0].interval_type, Some(2));
        assert_eq!(sections[0].dive_max_depth, Some(100));
        assert_eq!(sections[0].underwater_time, Some(30));
        assert_eq!(sections[0].break_time, Some(10));

        let no_more = Tlv::encode(&[field(0x7f, vec![0x00, 0x01, 0xe0, 0x79])]);
        assert_eq!(parse_sections(&no_more), Ok(SectionsReply::NoMore));

        // Any other non-success code is skipped, not thrown (Swift `continue`s).
        let other = Tlv::encode(&[field(0x7f, vec![0x00, 0x01, 0x86, 0xaa])]);
        assert_eq!(parse_sections(&other), Ok(SectionsReply::Skipped));
    }

    #[test]
    fn activity_names_cover_the_table_and_fall_back() {
        assert_eq!(activity_type_name(1), "running");
        assert_eq!(activity_type_name(189), "gateball");
        assert_eq!(activity_type_name(200), "unknown(200)");
        assert_eq!(activity_type_name(-1), "unknown(-1)");
        assert_eq!(activity_type_name(256), "unknown(256)");
    }

    #[test]
    fn page_limit_caps_at_five_hundred() {
        assert_eq!(page_limit(-1), 0);
        assert_eq!(page_limit(0), 0);
        assert_eq!(page_limit(12), 12);
        assert_eq!(page_limit(9_999), 500);
    }
}
