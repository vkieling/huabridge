//! Specta-typed DTOs for the Tauri commands and events.
//!
//! `huabridge-store` deliberately has no `specta` derives (a layering choice), so the desktop
//! crate owns its own transfer types. Every struct here is shaped like the matching view model in
//! `apps/desktop/ui/src/data/types.ts`; `src/data/tauri.ts` maps the few payloads that are not yet
//! final view models (daily metrics, workout detail) onto the screens' types.
//!
//! Sources for the field sets: `apps/desktop/ui/src/data/types.ts` and the JSON keys in
//! `crates/huabridge-session/src/areas/*` and `crates/huabridge-store/src/records.rs`.

use serde::{Deserialize, Serialize};
use specta::Type;

/* ---------------------------------------------------------------------- link */

/// Link phase the shell and the device screen show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ConnectionPhase {
    /// No link.
    Disconnected,
    /// Looking for the watch.
    Discovering,
    /// Opening the RFCOMM channel.
    Connecting,
    /// Authenticating and discovering capabilities.
    Authenticating,
    /// A session is open.
    Connected,
    /// The last attempt failed.
    Failed,
}

/// How far this Mac's saved pairing with the chosen watch has got.
///
/// This is deliberately not the macOS Bluetooth pairing: a watch can be paired in Bluetooth and
/// still refuse a Huawei session. Only a `persistent-auth-credential` recorded after the peer
/// proofs verify counts as [`PairingStatus::Paired`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PairingStatus {
    /// No credential record for this watch. It may still be Bluetooth-paired in macOS.
    Unpaired,
    /// A bind started and left a pending token, but the peer proof never completed.
    Pending,
    /// A verified credential is stored for this watch.
    Paired,
    /// The watch explicitly rejected the stored credential. Pairing is the only repair.
    Attention,
    /// A nearby search found this watch, and macOS has not paired it with this computer.
    ///
    /// It has no saved pairing to settle on, so it goes through the ordinary pair flow; that flow
    /// bonds the watch before it opens the link.
    Nearby,
}

/// What the one startup check found for the remembered watch.
///
/// This is separate from [`ConnectionPhase`] on purpose: after a successful startup check the link
/// is closed, so the honest state is `ready`, never `connected`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum StartupPhase {
    /// No watch is remembered, the app is in demo mode, or the startup check is off.
    Off,
    /// The remembered identity and its cached screens are available.
    Ready,
    /// The one read-only authenticated check is in progress.
    Checking,
    /// The watch did not answer the Bluetooth connection.
    Unreachable,
    /// The remembered watch has no complete saved credential.
    CredentialMissing,
    /// The watch rejected the saved credential; pairing is the only repair.
    CredentialRejected,
    /// Another session, account or helper failure stopped the check.
    Failed,
}

/// The startup restore setting and the result of this session's check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct StartupStatus {
    /// A live watch completed a pairing or authenticated read and is remembered.
    pub known_watch: bool,
    /// Whether the user's setting asks for the one check when the app opens.
    pub check_on_open: bool,
    /// Whether this launch may actually run the automatic check.
    ///
    /// It is false for an offline history restore, a missing/rejected credential, demo mode and a
    /// check the user turned off. It never replaces [`Self::check_on_open`], so the setting stays
    /// visible and preserved while an inferred watch is restored offline only.
    pub automatic_check: bool,
    /// What is known now.
    pub phase: StartupPhase,
    /// One sentence for the shell and the App settings panel. No address, credential or health data.
    pub detail: String,
    /// When the remembered watch last accepted this Mac's credential, ISO 8601.
    pub checked_at: Option<String>,
}

/// Note a cancelled run stores, so the persisted history and the derived status cannot drift.
pub const CANCELLED_SYNC_NOTE: &str = "The sync was cancelled between areas.";

/// Why a cancelled run leaves areas it never started unread.
pub const CANCELLED_AREA_SKIP: &str = "Not read: the sync was cancelled.";

/// The in-progress area's message when the run is stopped underneath it.
pub const CANCELLED_READING_AREA: &str = "Cancelled while this area was being read.";

/// The note a run stores when the watch never accepted a connection.
///
/// It names the working hypothesis as a possibility, never as a fact: Huawei Health on the phone
/// competing for the watch's single Bluetooth link is the likely cause of `transport timed out` on
/// every area after the phone reconnected (`docs/debugging.md`), not a proven one.
pub const UNREACHABLE_SYNC_NOTE: &str = "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then sync again.";

/// Outcome of the last finished sync, from the stored sync history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LastSyncOutcome {
    /// Every requested area answered.
    Ok,
    /// Some areas answered and at least one did not.
    Partial,
    /// No area answered, which is usually a session or transport failure.
    Failed,
    /// The user stopped the run between areas; the areas read before that stay stored.
    Cancelled,
    /// Every area answered but the store rejected the run.
    StoreFailed,
}

/// The last finished sync's timestamp and outcome.
///
/// A finished sync closes the RFCOMM link on purpose, so this is the only sync evidence an idle
/// shell keeps: the phase is `disconnected` and this record still says when the watch last answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct LastSyncStatus {
    /// Finish of that run, ISO 8601.
    pub finished_at: String,
    /// Whole-run outcome.
    pub outcome: LastSyncOutcome,
    /// Areas that failed in that run.
    pub failed_areas: u32,
    /// Areas that were read in that run.
    pub read_areas: u32,
    /// Areas the run requested.
    pub total_areas: u32,
    /// At least one area's link never opened in this run.
    ///
    /// Typed rather than parsed from [`SyncRun::note`], so the shell can show the Huawei-Health
    /// hint without matching prose. A single dead open that the run rode out still counts: it is
    /// the same intermittent link. Old cached runs default to `false`.
    #[serde(default)]
    pub unreachable: bool,
}

/// Verification tier of a connected model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DeviceSupport {
    /// Real hardware confirmed the profile end to end.
    Verified,
    /// Shipped as experimental and modelled on a verified family member.
    Experimental,
    /// No source states the model's behaviour; watch writes stay blocked.
    Unverified,
}

impl From<huabridge_devices::Support> for DeviceSupport {
    fn from(support: huabridge_devices::Support) -> Self {
        match support {
            huabridge_devices::Support::Verified => DeviceSupport::Verified,
            huabridge_devices::Support::Experimental => DeviceSupport::Experimental,
            huabridge_devices::Support::Unverified => DeviceSupport::Unverified,
        }
    }
}

/// Product line whose members are expected to share protocol behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum DeviceFamily {
    /// No shared-behaviour family is claimed.
    Other,
    /// The HarmonyOS Watch Fit line.
    HarmonyFit,
}

impl From<huabridge_devices::ModelFamily> for DeviceFamily {
    fn from(family: huabridge_devices::ModelFamily) -> Self {
        match family {
            huabridge_devices::ModelFamily::Other => DeviceFamily::Other,
            huabridge_devices::ModelFamily::HarmonyFit => DeviceFamily::HarmonyFit,
        }
    }
}

/// The model facts the shell and the music planner use.
///
/// Built from the resolved [`huabridge_devices::DeviceProfile`]; `None` fields are honest gaps, not
/// Fit 4 defaults. The shell uses `support` to explain the write policy and the brand scope to
/// name the connected model instead of assuming a Fit 4.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeviceModel {
    /// Registry id, or `unverified` for an unknown model.
    pub id: String,
    /// Marketing name, or the advertised name for an unknown model.
    pub display_name: String,
    /// True only when real hardware confirmed this model's profile.
    pub verified: bool,
    /// Verification tier; absent in snapshots written before the tier existed.
    #[serde(default)]
    #[specta(optional)]
    pub support: Option<DeviceSupport>,
    /// Product line, when one is known; absent in older snapshots.
    #[serde(default)]
    #[specta(optional)]
    pub family: Option<DeviceFamily>,
    /// The registry id whose quirks this row borrows; `None` means its own observations.
    #[serde(default)]
    #[specta(optional)]
    pub quirks_inherited_from: Option<String>,
    /// Whether post-authentication payloads use the transaction envelope.
    pub transactions_encrypted: bool,
    /// Measured music transfer rate, when the model has one.
    pub upload_rate_bytes_per_second: Option<u32>,
    /// Documented per-connection limit, when the model has one.
    pub connection_time_limit_seconds: Option<u32>,
    /// Expected watchface screen, when a source documents it; the live value is `27/01`.
    pub watchface_screen: Option<DeviceScreen>,
}

/// The expected watchface screen a profile documents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeviceScreen {
    /// Screen width in pixels.
    pub width: u16,
    /// Screen height in pixels.
    pub height: u16,
    /// The `HWHD` code for `height*width`, when the documented table has one.
    pub hw_hd_code: Option<String>,
}

impl From<&huabridge_devices::DeviceProfile> for DeviceModel {
    fn from(profile: &huabridge_devices::DeviceProfile) -> Self {
        Self {
            id: profile.id.clone(),
            display_name: profile.display_name.clone(),
            verified: profile.verified(),
            support: Some(profile.support.into()),
            family: Some(profile.family.into()),
            quirks_inherited_from: profile.quirks_source.inherited_from().map(str::to_owned),
            transactions_encrypted: profile.transactions_encrypted,
            upload_rate_bytes_per_second: profile.upload_rate_hint,
            connection_time_limit_seconds: profile
                .connection_time_limit
                .map(|limit| u32::try_from(limit.as_secs()).unwrap_or(u32::MAX)),
            watchface_screen: profile.watchface_screen.map(|screen| DeviceScreen {
                width: screen.width,
                height: screen.height,
                hw_hd_code: screen.hw_hd_code().map(str::to_owned),
            }),
        }
    }
}

/// One snapshot of the link. Also the `connection-change` event payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "connection-change")]
pub struct ConnectionSnapshot {
    /// Current phase.
    pub phase: ConnectionPhase,
    /// Device address, or `None` before a watch was chosen. Masked only when displayed.
    pub device_id: Option<String>,
    /// Human name shown by the shell.
    pub device_name: String,
    /// When the current phase started, ISO 8601.
    pub since: String,
    /// Short explanation for the top bar tooltip.
    pub detail: String,
    /// Last known battery percentage.
    pub battery_percent: Option<u32>,
    /// Whether the watch reported charging.
    pub charging: bool,
    /// Locally saved pairing state; not the macOS Bluetooth pairing.
    pub pairing: PairingStatus,
    /// Last finished sync, when the store has one. A closed link does not erase it.
    pub last_sync: Option<LastSyncStatus>,
    /// Resolved model facts, or `None` before a watch was chosen.
    pub model: Option<DeviceModel>,
}

/// One watch the system knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeviceSummary {
    /// Bluetooth address; the screens never print it unmasked.
    pub id: String,
    /// Advertised name.
    pub name: String,
    /// Registry display name, or `Unknown` for a model that is not in the table.
    pub model: String,
    /// Firmware from the last device read, when known.
    pub firmware: String,
    /// Already masked for display (`AA:BB:CC:xx:xx:xx`).
    pub address_masked: String,
    /// This Mac's saved pairing with the watch, including an explicit rejection.
    ///
    /// macOS lists Bluetooth-paired watches only; `paired` here additionally means a completed
    /// Huawei bind. `attention` means the watch rejected that binding, so the credential is still
    /// on disk but no longer accepted.
    pub pairing: PairingStatus,
    /// The saved credential belongs to a different Huawei account than the configured one.
    ///
    /// `pairing` is `attention` in that case; this flag lets Connect explain it as a different
    /// account instead of a watch rejection.
    pub account_mismatch: bool,
    /// Last successful command, ISO 8601.
    pub last_seen: Option<String>,
}

/* ----------------------------------------------------------------------- day */

/// One local hour of the day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HourlySample {
    /// Local hour, 0–23.
    pub hour: u32,
    /// Steps in the hour; `None` after the snapshot time.
    #[specta(type = Option<specta_typescript::Number>)]
    pub steps: Option<i64>,
    /// Kilocalories in the hour.
    #[specta(type = Option<specta_typescript::Number>)]
    pub kcal: Option<i64>,
    /// Metres in the hour.
    #[specta(type = Option<specta_typescript::Number>)]
    pub distance_meters: Option<i64>,
    /// Average heart rate in the hour.
    #[specta(type = Option<specta_typescript::Number>)]
    pub heart_rate: Option<i64>,
    /// Average stress in the hour.
    #[specta(type = Option<specta_typescript::Number>)]
    pub stress: Option<i64>,
    /// Average blood oxygen in the hour.
    #[specta(type = Option<specta_typescript::Number>)]
    pub spo2: Option<i64>,
}

/// Heart-rate range for the day.
///
/// Every field is `None` when the day has no heart-rate sample; the screens print `—` instead of a
/// fabricated 0. Resting comes from the watch's own resting value only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayHeartRate {
    /// Lowest sample.
    #[specta(type = Option<specta_typescript::Number>)]
    pub min: Option<i64>,
    /// Mean sample.
    #[specta(type = Option<specta_typescript::Number>)]
    pub avg: Option<i64>,
    /// Mean resting value, or `None` when the watch recorded none.
    #[specta(type = Option<specta_typescript::Number>)]
    pub resting: Option<i64>,
    /// Highest sample.
    #[specta(type = Option<specta_typescript::Number>)]
    pub max: Option<i64>,
}

/// Stress band the screens colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum StressLevel {
    /// Under 30.
    Low,
    /// 30–59.
    Normal,
    /// 60 and above.
    High,
}

/// Stress range for the day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayStress {
    /// Mean score.
    #[specta(type = specta_typescript::Number)]
    pub avg: i64,
    /// Highest score.
    #[specta(type = specta_typescript::Number)]
    pub max: i64,
    /// Stress band.
    pub level: StressLevel,
}

/// Blood-oxygen range for the day.
///
/// Every field is `None` when the day has no SpO₂ sample; the card prints `—` instead of 0 %.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DaySpo2 {
    /// Mean saturation.
    #[specta(type = Option<specta_typescript::Number>)]
    pub avg: Option<i64>,
    /// Lowest saturation.
    #[specta(type = Option<specta_typescript::Number>)]
    pub min: Option<i64>,
    /// Most recent saturation.
    #[specta(type = Option<specta_typescript::Number>)]
    pub latest: Option<i64>,
}

/// Headline numbers for one day.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DaySummary {
    /// Local calendar day.
    pub date: String,
    /// Steps.
    #[specta(type = specta_typescript::Number)]
    pub steps: i64,
    /// The fixed 10 000-step goal the screens show.
    #[specta(type = specta_typescript::Number)]
    pub steps_goal: i64,
    /// Kilocalories.
    #[specta(type = specta_typescript::Number)]
    pub kcal: i64,
    /// Metres.
    #[specta(type = specta_typescript::Number)]
    pub distance_meters: i64,
    /// Steps were recorded for this day (a zero is a measurement, not a gap).
    pub steps_recorded: bool,
    /// Kilocalories were recorded for this day.
    pub kcal_recorded: bool,
    /// Distance was recorded for this day.
    pub distance_recorded: bool,
    /// Minutes with at least one activity sample.
    #[specta(type = specta_typescript::Number)]
    pub active_minutes: i64,
    /// Heart-rate range.
    pub heart_rate: DayHeartRate,
    /// Stress range, or `None` when the watch's stress file was not parsed.
    pub stress: Option<DayStress>,
    /// Blood-oxygen range.
    pub spo2: DaySpo2,
    /// The night that starts on this date, when one was stored.
    pub sleep: Option<SleepNightSummary>,
    /// Battery from the last device read.
    pub battery_percent: Option<u32>,
    /// Last finished sync, ISO 8601.
    pub last_sync_at: Option<String>,
    /// One entry per local hour.
    pub hourly: Vec<HourlySample>,
}

/// One stored minute of the day, with each measure kept apart.
///
/// Every field is `None` when `activity_minutes` has no value for that minute; a recorded zero
/// stays `Some(0)` because it is a measurement, not a gap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayDetailMinute {
    /// Minute start, ISO 8601 with the local offset.
    pub ts: String,
    /// Steps in the minute.
    #[specta(type = Option<specta_typescript::Number>)]
    pub steps: Option<i64>,
    /// Kilocalories in the minute.
    #[specta(type = Option<specta_typescript::Number>)]
    pub kcal: Option<i64>,
    /// Metres in the minute.
    #[specta(type = Option<specta_typescript::Number>)]
    pub distance_meters: Option<i64>,
    /// Heart rate for the minute.
    #[specta(type = Option<specta_typescript::Number>)]
    pub heart_rate: Option<i64>,
    /// Blood oxygen for the minute.
    #[specta(type = Option<specta_typescript::Number>)]
    pub spo2: Option<i64>,
    /// The watch's resting heart rate for the minute.
    #[specta(type = Option<specta_typescript::Number>)]
    pub resting_heart_rate: Option<i64>,
}

/// One stress interval on the day, clipped to local midnight bounds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayDetailStress {
    /// Clipped start, ISO 8601 with the local offset.
    pub start_ts: String,
    /// Clipped end, ISO 8601 with the local offset.
    pub end_ts: String,
    /// Stress score the interval carried.
    #[specta(type = specta_typescript::Number)]
    pub score: i64,
    /// Band derived from the score with the same thresholds the day card uses.
    pub level: StressLevel,
    /// True when the stored interval began before midnight or ended after it.
    pub clipped: bool,
}

/// One workout touching the day, clipped to local midnight bounds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayDetailWorkout {
    /// Stable id: the workout number as a string.
    pub id: String,
    /// Activity kind.
    pub kind: WorkoutKind,
    /// Display label.
    pub kind_label: String,
    /// Clipped start, ISO 8601 with the local offset.
    pub start_ts: String,
    /// Clipped end, ISO 8601 with the local offset.
    pub end_ts: String,
    /// The session's full duration in seconds.
    #[specta(type = specta_typescript::Number)]
    pub duration_seconds: i64,
    /// Distance in metres.
    #[specta(type = specta_typescript::Number)]
    pub distance_meters: i64,
    /// Kilocalories.
    #[specta(type = specta_typescript::Number)]
    pub kcal: i64,
}

/// One minute of a stored workout's samples, for the Day details gap fill.
///
/// The values are aggregated from `17/0A` samples inside the minute: heart rate is the mean of the
/// valid readings, steps is the mean step rate (steps per minute) and kcal is the sum of the
/// samples' per-sample calorie counts, the reading `HuaweiWorkoutGbParser` sums into the workout's
/// total. Only the measures this minute's samples carried are present. The fill never replaces a
/// stored daily minute; the screen draws these values only where its own minute is a gap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayDetailWorkoutMinute {
    /// Minute start, ISO 8601 with the local offset.
    pub ts: String,
    /// Mean heart rate, ignoring zero and out-of-range samples.
    #[specta(type = Option<specta_typescript::Number>)]
    pub heart_rate: Option<i64>,
    /// Mean step rate in steps per minute.
    #[specta(type = Option<specta_typescript::Number>)]
    pub steps: Option<i64>,
    /// Sum of the minute's per-sample kilocalories.
    #[specta(type = Option<specta_typescript::Number>)]
    pub kcal: Option<i64>,
}

/// One local calendar day at minute resolution for the Day details screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayDetail {
    /// Local calendar day.
    pub date: String,
    /// Stored minutes, oldest first, with per-measure gaps preserved.
    pub minutes: Vec<DayDetailMinute>,
    /// Stress intervals intersecting the day, clipped to its bounds.
    pub stress: Vec<DayDetailStress>,
    /// The night that ended on this morning, or the one starting this date when only that exists.
    pub sleep: Option<SleepNight>,
    /// Workouts that overlap the day, clipped to its bounds.
    pub workouts: Vec<DayDetailWorkout>,
    /// Per-minute workout samples for heart rate, steps and calories, clipped to the day.
    ///
    /// Kept separate from `minutes` so a stored daily reading always wins the screen's fill.
    pub workout_minutes: Vec<DayDetailWorkoutMinute>,
}

/// One row of the trends window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DayMetric {
    /// Local calendar day.
    pub date: String,
    /// Steps.
    #[specta(type = specta_typescript::Number)]
    pub steps: i64,
    /// Kilocalories.
    #[specta(type = specta_typescript::Number)]
    pub kcal: i64,
    /// Metres.
    #[specta(type = specta_typescript::Number)]
    pub distance_meters: i64,
    /// Steps were recorded for this day (a zero is a measurement, not a gap).
    pub steps_recorded: bool,
    /// Kilocalories were recorded for this day.
    pub kcal_recorded: bool,
    /// Distance was recorded for this day.
    pub distance_recorded: bool,
    /// Mean heart rate, or `None` when the day has no heart-rate sample.
    #[specta(type = Option<specta_typescript::Number>)]
    pub heart_rate_avg: Option<f64>,
    /// Mean resting heart rate, or `None` when the watch recorded none that day.
    #[specta(type = Option<specta_typescript::Number>)]
    pub resting_heart_rate: Option<f64>,
    /// Mean stress score, or `None` when the watch's stress file was not parsed.
    #[specta(type = Option<specta_typescript::Number>)]
    pub stress_avg: Option<f64>,
    /// Mean blood oxygen, or `None` when the day has no SpO₂ sample.
    #[specta(type = Option<specta_typescript::Number>)]
    pub spo2_avg: Option<f64>,
    /// Night score, when a dictionary night covered this date.
    #[specta(type = Option<specta_typescript::Number>)]
    pub sleep_score: Option<i64>,
}

/* --------------------------------------------------------------------- sleep */

/// One sleep-stage run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SleepStageRun {
    /// Start, ISO 8601 with the local offset.
    pub start: String,
    /// End, ISO 8601 with the local offset.
    pub end: String,
    /// Raw wire code.
    #[specta(type = specta_typescript::Number)]
    pub code: i64,
    /// `Light`, `Deep` or `Stage <code>`.
    pub label: String,
}

/// The headline of one night, embedded in [`DaySummary`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SleepNightSummary {
    /// Night date.
    pub date: String,
    /// Score, when the dictionary carried one.
    #[specta(type = Option<specta_typescript::Number>)]
    pub score: Option<i64>,
    /// Efficiency percentage, when the dictionary carried one.
    #[specta(type = Option<specta_typescript::Number>)]
    pub efficiency: Option<i64>,
    /// Asleep minutes.
    #[specta(type = specta_typescript::Number)]
    pub asleep_minutes: i64,
    /// Bedtime, ISO 8601.
    pub bed_time: String,
    /// Wake time, ISO 8601.
    pub wake_time: String,
}

/// One complete night.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SleepNight {
    /// Night date.
    pub date: String,
    /// Score.
    #[specta(type = Option<specta_typescript::Number>)]
    pub score: Option<i64>,
    /// Efficiency percentage.
    #[specta(type = Option<specta_typescript::Number>)]
    pub efficiency: Option<i64>,
    /// Asleep minutes.
    #[specta(type = specta_typescript::Number)]
    pub asleep_minutes: i64,
    /// Bedtime, ISO 8601.
    pub bed_time: String,
    /// Wake time, ISO 8601.
    pub wake_time: String,
    /// `dictionary` or `basic`.
    pub source: String,
    /// `truSleep` or `basic`.
    pub stage_source: String,
    /// Awake minutes between bedtime and wake time.
    #[specta(type = specta_typescript::Number)]
    pub awake_minutes: i64,
    /// Minutes between bedtime and the first stage.
    #[specta(type = specta_typescript::Number)]
    pub latency_minutes: i64,
    /// Heart-rate range while asleep.
    pub resting_hr: Option<HrRange>,
    /// Blood oxygen while asleep.
    pub spo2: Option<Spo2Range>,
    /// Breaths per minute, when the dictionary carried one.
    pub breath_rate: Option<f64>,
    /// HRV in milliseconds, when the dictionary carried one.
    pub hrv: Option<f64>,
    /// Stage runs in start order.
    pub stages: Vec<SleepStageRun>,
    /// Honest limits of the read.
    pub notes: Vec<String>,
}

/// A min/avg/max heart-rate range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct HrRange {
    /// Lowest reading.
    #[specta(type = specta_typescript::Number)]
    pub min: i64,
    /// Mean reading.
    #[specta(type = specta_typescript::Number)]
    pub avg: i64,
    /// Highest reading.
    #[specta(type = specta_typescript::Number)]
    pub max: i64,
}

/// A min/avg blood-oxygen range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct Spo2Range {
    /// Lowest reading.
    #[specta(type = specta_typescript::Number)]
    pub min: i64,
    /// Mean reading.
    #[specta(type = specta_typescript::Number)]
    pub avg: i64,
}

/* ------------------------------------------------------------------ exports */

/// The file format a workout export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ExportFormat {
    /// GPX 1.1, for a workout with a usable GPS track.
    Gpx,
    /// TCX 2.0, for a GPS or indoor workout.
    Tcx,
}

/// One file the export commands wrote.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExportFile {
    /// Absolute path in HuaBridge's private exports folder.
    pub path: String,
    /// Base name the save dialog and the success message show.
    pub file_name: String,
    /// File size in bytes.
    #[specta(type = specta_typescript::Number)]
    pub byte_count: u64,
}

/// Whether one workout can be exported without inventing a measurement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutExportAvailability {
    /// At least one stored point and every point usable as a GPX track point.
    pub gpx: bool,
    /// Every mandatory TCX measurement is recorded and representable.
    pub tcx: bool,
    /// The first missing or unusable TCX measurement, when `tcx` is false.
    #[specta(optional)]
    pub tcx_reason: Option<String>,
}

/* ------------------------------------------------------------------ workouts */

/// The activity kind the screens colour and filter by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorkoutKind {
    /// Running.
    Running,
    /// Trail running.
    TrailRun,
    /// Indoor running.
    IndoorRun,
    /// Walking.
    Walking,
    /// Hiking.
    Hiking,
    /// Cycling.
    Cycling,
    /// Indoor cycling.
    IndoorCycle,
    /// Pool swimming.
    PoolSwim,
    /// Open-water swimming.
    OpenWaterSwim,
    /// Strength training.
    StrengthTraining,
    /// Yoga.
    Yoga,
    /// High-intensity interval training.
    Hiit,
    /// Rowing machine.
    RowingMachine,
    /// Elliptical trainer.
    Elliptical,
    /// A code the screens do not name.
    Unknown,
}

/// Heart-rate zone method the watch used for the workout (`17/08` tag `24`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WorkoutHrZoneMethod {
    /// Maximum heart rate.
    Mhr,
    /// Heart-rate reserve.
    Hrr,
    /// Lactate threshold heart rate.
    Lthr,
}

/// One workout row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutSummary {
    /// Stable id: the workout number as a string.
    pub id: String,
    /// Workout number from `17/07`.
    #[specta(type = specta_typescript::Number)]
    pub number: i64,
    /// Activity kind.
    pub kind: WorkoutKind,
    /// Display label.
    pub kind_label: String,
    /// Start, ISO 8601.
    pub start: String,
    /// Duration in seconds.
    #[specta(type = specta_typescript::Number)]
    pub duration_seconds: i64,
    /// Distance in metres.
    #[specta(type = specta_typescript::Number)]
    pub distance_meters: i64,
    /// Elevation gain from tag `0b`, when the summary carried it.
    pub elevation_gain_meters: Option<f64>,
    /// Kilocalories.
    #[specta(type = specta_typescript::Number)]
    pub kcal: i64,
    /// Average heart rate from the samples.
    #[specta(type = Option<specta_typescript::Number>)]
    pub avg_heart_rate: Option<i64>,
    /// Highest heart rate the summary reported.
    #[specta(type = Option<specta_typescript::Number>)]
    pub max_heart_rate: Option<i64>,
    /// Lowest heart rate the summary reported.
    #[specta(type = Option<specta_typescript::Number>)]
    pub min_heart_rate: Option<i64>,
    /// Seconds per kilometre for distance sports.
    #[specta(type = Option<specta_typescript::Number>)]
    pub pace_seconds_per_km: Option<i64>,
    /// `maxMET × 3.5 ÷ 65536`.
    pub vo2_max: Option<f64>,
    /// Raw maximum MET.
    #[specta(type = Option<specta_typescript::Number>)]
    pub max_met: Option<i64>,
    /// Workout load.
    #[specta(type = Option<specta_typescript::Number>)]
    pub load: Option<i64>,
    /// Aerobic training effect.
    pub aerobic_te: Option<f64>,
    /// Anaerobic training effect.
    pub anaerobic_te: Option<f64>,
    /// Heart-rate zone calculation method, when the summary reported one.
    pub hr_zone_method: Option<WorkoutHrZoneMethod>,
    /// Posture type from `e7` key `300010037`, when the summary reported one.
    #[specta(type = Option<specta_typescript::Number>)]
    pub posture_type: Option<u8>,
    /// Whether a GPS or PDR track was stored.
    pub has_route: bool,
}

/// One sample in the workout series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutSample {
    /// Seconds from the workout start.
    #[specta(type = specta_typescript::Number)]
    pub t: i64,
    /// Heart rate.
    #[specta(type = Option<specta_typescript::Number>)]
    pub heart_rate: Option<i64>,
    /// Speed in metres per second.
    pub speed_mps: Option<f64>,
    /// Altitude in metres.
    pub altitude_meters: Option<f64>,
    /// Step or stroke rate.
    #[specta(type = Option<specta_typescript::Number>)]
    pub cadence: Option<i64>,
}

/// One point of the route.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct GeoPoint {
    /// Latitude.
    #[specta(type = specta_typescript::Number)]
    pub lat: f64,
    /// Longitude.
    #[specta(type = specta_typescript::Number)]
    pub lon: f64,
    /// Seconds from the workout start.
    #[specta(type = specta_typescript::Number)]
    pub t: i64,
}

/// One lap, interval or dive segment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutSection {
    /// 1-based index.
    pub index: u32,
    /// Display label.
    pub label: String,
    /// Seconds.
    #[specta(type = specta_typescript::Number)]
    pub seconds: i64,
    /// Distance in metres, when the section carried one.
    #[specta(type = Option<specta_typescript::Number>)]
    pub distance_meters: Option<i64>,
    /// Average heart rate, when the section carried one.
    #[specta(type = Option<specta_typescript::Number>)]
    pub avg_heart_rate: Option<i64>,
}

/// Elevation numbers from the summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutElevation {
    /// Total ascent.
    #[specta(type = specta_typescript::Number)]
    pub gain_meters: f64,
    /// Total descent.
    #[specta(type = specta_typescript::Number)]
    pub loss_meters: f64,
    /// Lowest altitude.
    #[specta(type = specta_typescript::Number)]
    pub min_meters: f64,
    /// Highest altitude.
    #[specta(type = specta_typescript::Number)]
    pub max_meters: f64,
}

/// The raw detail the frontend turns into `WorkoutDetail` (splits and zones are derived in
/// `derive.ts`, so the two front ends agree on their arithmetic).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WorkoutDetailPayload {
    /// Summary fields.
    pub summary: WorkoutSummary,
    /// Sample series.
    pub samples: Vec<WorkoutSample>,
    /// GPS route.
    pub route: Vec<GeoPoint>,
    /// Sections.
    pub sections: Vec<WorkoutSection>,
    /// Elevation, when the summary carried it.
    pub elevation: Option<WorkoutElevation>,
    /// Median VO₂max of the same kind over the window.
    pub vo2_max_baseline: Option<f64>,
    /// Robust max heart rate over the 30 days ending at this workout's start: the second-highest
    /// max heart rate among the workouts in that window, the only value when there is just one, or
    /// none when the window holds no workout.
    #[specta(type = Option<specta_typescript::Number>)]
    pub hr_max_baseline: Option<i64>,
    /// Which local export formats can truthfully represent this workout.
    pub export: WorkoutExportAvailability,
    /// Honest limits of the read.
    pub notes: Vec<String>,
}

/* -------------------------------------------------------------------- device */

/// Watchface family the screens print.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WatchfaceKind {
    /// Shipped with the watch (tag `05` bit 1).
    Factory,
    /// Editable face (tag `05` bit 3).
    Editable,
    /// Photo face (tag `05` bit 5).
    Photo,
    /// Video face (tag `05` bit 4).
    Video,
    /// Trial face (tag `05` bit 6).
    Trial,
    /// A face whose type byte has none of the named family bits (only bit 2, unnamed).
    Other,
}

/// One installed watchface.
///
/// The flags come from tag `05` of the `27/02` reply (`docs/data/watchfaces.md`). Tag `07`
/// (`expandedType`) is a separate field and is not a family flag; earlier desktop builds read it
/// as one, which labelled most store faces as factory faces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchfaceInfo {
    /// Display name, or the file name when the watch named it nothing.
    pub name: String,
    /// File name on the watch.
    pub file_name: String,
    /// Legacy alias of [`Self::active`], kept for the existing Settings screen.
    pub current: bool,
    /// Tag `05` bit 0: this is the face the watch shows.
    pub active: bool,
    /// Tag `04`: the face version string.
    pub version: String,
    /// Tag `05` bit 1.
    pub factory: bool,
    /// Tag `05` bit 3.
    pub editable: bool,
    /// Tag `05` bit 5.
    pub photo: bool,
    /// Tag `05` bit 4.
    pub video: bool,
    /// Tag `05` bit 6.
    pub trial: bool,
    /// Tag `05` bit 7.
    pub kaleidoscope: bool,
    /// The strongest named family flag, in [`WatchfaceKind`] order.
    pub kind: WatchfaceKind,
}

/// The two `27/03` operations the Watchfaces screen may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum WatchfaceOperation {
    /// Make the face the watch shows.
    Activate,
    /// Remove the face from the watch.
    Delete,
}

/// What one confirmed watchface activate/delete observed.
///
/// The backend re-reads `27/02`/`27/06` on the same connection after the operation and writes the
/// new list to the watchfaces cache, so `faces` is the list the screen shows without another
/// connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchfaceManageResult {
    /// Operation that was sent.
    pub operation: WatchfaceOperation,
    /// The watch's file name for the face.
    pub file_name: String,
    /// True when the watch answered the operation.
    pub acknowledged: bool,
    /// The active face's file name after the re-read, when the watch flagged one.
    #[specta(optional)]
    pub active_after: Option<String>,
    /// The installed faces after the re-read.
    pub faces: Vec<WatchfaceInfo>,
    /// Time from the first read to the final re-read.
    #[specta(type = specta_typescript::Number)]
    pub elapsed_ms: u32,
}

/// One installed app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchAppInfo {
    /// Display name.
    pub name: String,
    /// Version string.
    pub version: String,
    /// Installed size in kilobytes.
    #[specta(type = specta_typescript::Number)]
    pub size_kb: i64,
}

/// One alarm.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AlarmInfo {
    /// Slot index.
    pub index: u32,
    /// Enabled flag.
    pub enabled: bool,
    /// Hour, 0–23.
    pub hour: u32,
    /// Minute, 0–59.
    pub minute: u32,
    /// Weekday numbers, 1 = Monday.
    pub repeat_days: Vec<u32>,
    /// Display name.
    pub name: String,
}

/// The editable part of one event alarm.
///
/// Weekday numbers are 1 = Monday … 7 = Sunday, matching [`AlarmInfo::repeat_days`]; an empty list
/// means once. The name is not editable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AlarmSettings {
    /// Enabled flag.
    pub enabled: bool,
    /// Hour, 0–23.
    pub hour: u32,
    /// Minute, 0–59.
    pub minute: u32,
    /// Weekday numbers, 1 = Monday … 7 = Sunday. Empty means once.
    pub repeat_days: Vec<u32>,
}

/// The result of one confirmed alarm update.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AlarmManageResult {
    /// The changed alarm after the readback.
    pub alarm: AlarmInfo,
    /// Every event alarm after the readback, in watch order.
    pub alarms: Vec<AlarmInfo>,
    /// Time from the fresh read to the readback, in milliseconds.
    pub elapsed_ms: u32,
}

/// One read-only setting row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchSettingRow {
    /// Row label.
    pub label: String,
    /// Value text.
    pub value: String,
    /// Optional hint.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(optional)]
    pub hint: Option<String>,
}

/// A group of read-only settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct WatchSettingGroup {
    /// Stable id.
    pub id: String,
    /// Group title.
    pub title: String,
    /// What the group shows.
    pub description: String,
    /// Rows.
    pub rows: Vec<WatchSettingRow>,
}

/// Music storage on the watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MusicStorage {
    /// Number of stored tracks.
    pub tracks: u32,
    /// Playlists and their track counts.
    pub playlists: Vec<PlaylistInfo>,
    /// Free space in megabytes, the `25/04` tag `02` unit.
    #[specta(type = specta_typescript::Number)]
    pub available_space_mb: i64,
}

/// One playlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PlaylistInfo {
    /// Playlist id from `25/06` tag `03`, the value `25/08` operation `1` deletes.
    ///
    /// Absent when the watch sent no id; such a playlist cannot be deleted.
    #[specta(type = Option<specta_typescript::Number>)]
    pub id: Option<i64>,
    /// Playlist name.
    pub name: String,
    /// Track count.
    pub tracks: u32,
}

/// One track stored on the watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MusicTrackInfo {
    /// Index the watch assigned the track.
    ///
    /// This is also the music id a delete sends: the `25/05` tag `04` value goes back in `25/08`
    /// tag `04`. A track without one cannot be deleted.
    #[specta(type = Option<specta_typescript::Number>)]
    pub index: Option<i64>,
    /// Title.
    pub title: String,
    /// Artist.
    pub artist: String,
    /// File name on the watch.
    pub file: String,
}

/// Everything the Music screen prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MusicLibrary {
    /// Stored tracks.
    pub tracks: Vec<MusicTrackInfo>,
    /// Playlists and their track counts.
    pub playlists: Vec<PlaylistInfo>,
    /// Audio formats the watch accepts, named from the capability bitmap.
    pub formats: Vec<String>,
    /// Maximum number of tracks the watch accepts.
    #[specta(type = Option<specta_typescript::Number>)]
    pub max_tracks: Option<i64>,
    /// Free space in megabytes, when reported. The `25/04` tag `02` value is already in MB.
    #[specta(type = Option<specta_typescript::Number>)]
    pub available_space_mb: Option<i64>,
    /// Number of track pages the watch announced.
    #[specta(type = specta_typescript::Number)]
    pub frame_count: i64,
    /// Whether the music area has been read. False means "not synced", not "empty".
    pub synced: bool,
    /// When the music area was last read successfully, as the cache document's write time.
    ///
    /// Empty when the cache predates this field or the filesystem did not report a time; a screen
    /// must then say the time is unknown rather than show "just now".
    pub read_at: String,
    /// True when the watch announced more pages than the reader's cap allowed, so `tracks` is a
    /// prefix of the stored library rather than the whole list.
    pub incomplete: bool,
}

/// Progress of one provider download, emitted before the watch upload starts.
///
/// The UI shows this in the transfer queue's running row, then switches to
/// [`MusicUploadProgress`] once the watch connection opens. Neither the publisher URL nor the
/// episode title is part of this event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDownloadProgress {
    /// Provider id, e.g. `pocket-casts`.
    pub provider: String,
    /// Episode id the download belongs to, so a stale event can be ignored.
    pub episode_id: String,
    /// Bytes written so far.
    #[specta(type = specta_typescript::Number)]
    pub received: u32,
    /// `Content-Length` when the publisher sent one.
    #[specta(type = Option<specta_typescript::Number>)]
    pub total: Option<u32>,
    /// `received / total`, or 0 when the total is unknown.
    pub fraction: f64,
}

/// Progress of one music upload, emitted as it advances.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
pub struct MusicUploadProgress {
    /// Short stage name: `announced`, `identified`, `transferring`, `metadata` or `complete`.
    pub stage: String,
    /// Bytes the watch has accepted.
    #[specta(type = specta_typescript::Number)]
    pub sent: u32,
    /// File size in bytes.
    #[specta(type = specta_typescript::Number)]
    pub total: u32,
    /// Milliseconds since the upload started; the screen derives the rate from this.
    #[specta(type = specta_typescript::Number)]
    pub elapsed_ms: u32,
    /// Connection this event belongs to, 1-based.
    #[specta(type = specta_typescript::Number)]
    pub connection: u32,
    /// Most connections this upload may open.
    #[specta(type = specta_typescript::Number)]
    pub max_connections: u32,
    /// `sent / total`, between 0 and 1.
    pub fraction: f64,
}

/// What one finished music upload did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MusicUploadResult {
    /// File name announced to the watch.
    pub file_name: String,
    /// Title stored by the watch.
    pub title: String,
    /// Artist stored by the watch.
    pub artist: String,
    /// File id the watch assigned.
    #[specta(type = specta_typescript::Number)]
    pub file_id: u32,
    /// Song index the watch assigned, when it asked for metadata.
    #[specta(type = Option<specta_typescript::Number>)]
    pub song_index: Option<u32>,
    /// True when the watch asked for the title and artist and the host answered.
    pub metadata_sent: bool,
    /// File name in the watch's `25/09` request, when it asked; the Fit 4 uses its own UUID name.
    pub watch_file_name: Option<String>,
    /// Bytes sent.
    #[specta(type = specta_typescript::Number)]
    pub bytes_sent: u32,
}

/// What one successful music delete did.
///
/// The screen uses the acknowledged ids to remove exactly those rows from its cached list; the
/// watch is not re-read on a second connection (`docs/desktop-music.md`, "On watch
/// management").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct MusicDeleteResult {
    /// Music ids the watch acknowledged (from `25/05` tag `04`).
    #[specta(type = Vec<specta_typescript::Number>)]
    pub track_ids: Vec<i64>,
    /// Playlist ids the watch acknowledged (from `25/06` tag `03`).
    #[specta(type = Vec<specta_typescript::Number>)]
    pub playlist_ids: Vec<i64>,
    /// Time from the first request to the last reply.
    #[specta(type = specta_typescript::Number)]
    pub elapsed_ms: u32,
}

/// Contact capacity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ContactsInfo {
    /// Whether `03/02` answered.
    pub supported: bool,
    /// Maximum number of contacts.
    #[specta(type = Option<specta_typescript::Number>)]
    pub capacity: Option<i64>,
}

/// Everything the device screen and watch-settings screen print.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    /// Bluetooth address (the screens mask it before printing).
    pub device_id: String,
    /// Product model.
    pub product_model: String,
    /// Firmware.
    pub firmware: String,
    /// Hardware revision.
    pub hardware: String,
    /// Package name.
    pub package_name: String,
    /// Region name.
    pub region: String,
    /// Masked serial.
    pub serial_masked: String,
    /// Battery percentage.
    pub battery_percent: Option<u32>,
    /// Charging flag.
    pub charging: bool,
    /// Advertised services.
    pub service_count: u32,
    /// Installed watchfaces.
    pub watchfaces: Vec<WatchfaceInfo>,
    /// Installed apps.
    pub apps: Vec<WatchAppInfo>,
    /// Music storage.
    pub music: MusicStorage,
    /// Contacts.
    pub contacts: ContactsInfo,
    /// Alarms.
    pub alarms: Vec<AlarmInfo>,
    /// Smart-alarm support.
    pub smart_alarm_supported: bool,
    /// Wear status text.
    pub wear_status: String,
    /// Read-only settings.
    pub settings: Vec<WatchSettingGroup>,
    /// When the device area was read.
    pub read_at: String,
}

/// Capability status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "kebab-case")]
pub enum CapabilityStatus {
    /// Advertised and read.
    Supported,
    /// Advertised but not verified by a read.
    NotVerified,
    /// Not advertised.
    NotSupported,
}

/// One capability row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityRow {
    /// Stable id.
    pub id: String,
    /// Label.
    pub label: String,
    /// Gate the watch advertises.
    pub gate: String,
    /// Status.
    pub status: CapabilityStatus,
    /// What it means.
    pub note: String,
}

/// One advertised service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ServiceInfo {
    /// Service id, `0xNN`.
    pub id: String,
    /// Name from the capability table.
    pub name: String,
    /// Number of advertised commands.
    pub commands: u32,
}

/// One expanded-capability bit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ExpandedBit {
    /// Bit number.
    pub bit: u16,
    /// Display name.
    pub name: String,
    /// Whether the watch set it.
    pub set: bool,
}

/// The capability screen's report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CapabilityReport {
    /// Area and feature rows.
    pub rows: Vec<CapabilityRow>,
    /// Advertised services.
    pub services: Vec<ServiceInfo>,
    /// Documented expanded bits.
    pub expanded_bits: Vec<ExpandedBit>,
    /// When the capability map was captured.
    pub read_at: String,
}

/* ---------------------------------------------------------------------- sync */

/// State of one area in a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum AreaState {
    /// Waiting.
    Pending,
    /// Reading.
    Running,
    /// Read.
    Done,
    /// Failed.
    Failed,
    /// Capability gate absent.
    Skipped,
}

/// One area's progress.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AreaProgress {
    /// Area name from `types.ts`.
    pub area: String,
    /// Display label.
    pub label: String,
    /// State.
    pub state: AreaState,
    /// Records stored.
    #[specta(type = Option<specta_typescript::Number>)]
    pub records: Option<i64>,
    /// Error or skip reason.
    pub message: Option<String>,
}

/// Live sync progress. Also the `sync-progress` event payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "sync-progress")]
pub struct SyncProgress {
    /// Run id.
    pub id: String,
    /// Start, ISO 8601.
    pub started_at: String,
    /// Current stage line.
    pub stage: String,
    /// Per-area state.
    pub areas: Vec<AreaProgress>,
    /// 0–1, recomputed from `areas`.
    #[specta(type = specta_typescript::Number)]
    pub fraction: f64,
}

/// What the sync dialog asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncRequest {
    /// Device address.
    pub device_id: String,
    /// Requested area names.
    pub areas: Vec<String>,
    /// Window length in days.
    pub since_days: u32,
    /// Read the full window even when durable history allows a narrower start.
    ///
    /// The Sync menu's recovery action sets this: it ignores the per-area incremental starts and
    /// the stored workout-detail/trajectory markers, so every requested area is read from
    /// `since_days` again. Defaults to `false`, which keeps an older front end's request valid.
    #[serde(default)]
    pub full_resync: bool,
}

/// What started a sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "lowercase")]
pub enum SyncTrigger {
    /// The Sync button or a screen's empty state.
    Manual,
    /// The startup seed or a connect action.
    Connect,
    /// A future scheduled run.
    Scheduled,
}

/// One finished run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncRun {
    /// Run id.
    pub id: String,
    /// Start, ISO 8601.
    pub started_at: String,
    /// Finish, ISO 8601.
    pub finished_at: String,
    /// False when any area failed; never true for a cancelled run.
    pub ok: bool,
    /// What started the run.
    pub trigger: SyncTrigger,
    /// Device name.
    pub device_name: String,
    /// Per-area results.
    pub areas: Vec<AreaProgress>,
    /// Stored records.
    #[specta(type = specta_typescript::Number)]
    pub records: i64,
    /// Wall-clock duration in milliseconds.
    #[specta(type = specta_typescript::Number)]
    pub duration_ms: i64,
    /// Optional note.
    pub note: Option<String>,
    /// At least one area's link never opened in this run.
    ///
    /// `fetch`'s typed [`huabridge_session::fetch::FetchReport::unreachable_areas`] translated once,
    /// in `sync.rs`; the shell never matches the note's prose. Old cached runs default to `false`.
    #[serde(default)]
    pub unreachable: bool,
}

/// The last finished run of one area, from the store.
///
/// The sleep and workouts screens use it to tell "never synced" from "synced, but empty": the
/// per-run log only keeps the newest runs, while `sync_runs` holds every area's last outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AreaSyncStatus {
    /// Area name from `types.ts`.
    pub area: String,
    /// Display label.
    pub label: String,
    /// Finish of the last run, ISO 8601; `None` when the area never finished a run.
    pub finished_at: Option<String>,
    /// `ok`, `skipped` or `error`; `None` before the first run.
    pub outcome: Option<String>,
    /// Records the last run stored.
    #[specta(type = Option<specta_typescript::Number>)]
    pub records: Option<i64>,
    /// Error or skip reason of the last run.
    pub message: Option<String>,
    /// True when the last run skipped this area without attempting it.
    ///
    /// A dead link or a cancelled run leaves later areas `skipped` with
    /// [`huabridge_session::fetch::UNREACHABLE_AREA_SKIP`]; that is not the capability gate, so the
    /// screens must not say "the watch does not support this area".
    #[serde(default)]
    pub not_read: bool,
    /// Finish of the last run that read the area (`ok`), ISO 8601.
    ///
    /// `finished_at` is the newest attempt, successful or not. A later failed run must not make
    /// the screens forget that data from an earlier successful read exists, so this field answers
    /// "has this area ever been read?" separately.
    pub last_ok_at: Option<String>,
}

/// What the latest read of one data source produced.
///
/// `Empty` is a successful answer with no records for the window; it is not a zero value and does
/// not say the watch recorded no activity outside that window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SourceState {
    /// Records were parsed and stored.
    Ok,
    /// The watch answered successfully and had no records in the window.
    Empty,
    /// The payload held records, but none of them covered the requested window.
    Stale,
    /// The watch does not advertise this source.
    Unsupported,
    /// The file or document format is not one this app decodes.
    Unrecognized,
    /// The transfer or parse failed, or the read was interrupted.
    Failed,
    /// The source was not attempted in the latest run.
    NotSynced,
}

/// One durable data-source status for the Sleep, stress and Diagnostics screens.
///
/// The source key matches the coverage key (`sleep-basic`, `files-sleep`, `stress`). The latest
/// attempt and the last successful read are separate fields, so a dead link or failed transfer does
/// not erase the earlier proof.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct SourceStatus {
    /// Stable source key (`sleep-basic`, `files-sleep`, `stress`).
    pub source: String,
    /// Display label.
    pub label: String,
    /// Outcome of the latest attempt.
    pub state: SourceState,
    /// Redacted reason or explanation for the latest attempt.
    pub detail: Option<String>,
    /// Payload origin of the latest attempt (`07/0D`, `TruSleep dictionary`, …).
    pub origin: Option<String>,
    /// Start of the window the latest attempt requested, ISO 8601.
    pub window_since: Option<String>,
    /// End of that window, ISO 8601.
    pub window_until: Option<String>,
    /// When the latest attempt finished, ISO 8601.
    pub attempted_at: Option<String>,
    /// When a read last proved the source, ISO 8601.
    pub last_success_at: Option<String>,
    /// Origin of that successful read.
    pub last_success_origin: Option<String>,
    /// Start of the successful read's window, ISO 8601.
    pub last_success_window_since: Option<String>,
    /// End of the successful read's window, ISO 8601.
    pub last_success_window_until: Option<String>,
}

/* --------------------------------------------------------------------- trace */

/// Direction of one trace line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum TraceDirection {
    /// Sent to the watch.
    Out,
    /// Received from the watch.
    In,
    /// Local step with no bytes.
    Event,
}

/// One redacted trace line. Also the `trace-event` event payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "trace-event")]
pub struct TraceEvent {
    /// Monotonic sequence.
    #[specta(type = specta_typescript::Number)]
    pub seq: u64,
    /// Time, ISO 8601.
    pub at: String,
    /// Direction.
    pub direction: TraceDirection,
    /// Area or stage name.
    pub area: String,
    /// Service, `0xNN`, when the line is a frame.
    pub service: Option<String>,
    /// Command, `0xNN`, when the line is a frame.
    pub command: Option<String>,
    /// Short non-secret description.
    pub label: String,
    /// Bytes on the wire, or `None` for local events.
    #[specta(type = Option<specta_typescript::Number>)]
    pub length: Option<i64>,
    /// TLV tags only.
    pub tags: Vec<String>,
    /// JSON key names only.
    pub keys: Vec<String>,
}

/* ---------------------------------------------------------------------- pair */

/// Pairing stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum PairStage {
    /// Nothing started.
    Idle,
    /// Looking for the watch.
    Discovering,
    /// Checking the chosen device.
    Selecting,
    /// Opening the link.
    Connecting,
    /// HiChain authentication.
    Authenticating,
    /// Capability discovery.
    Capabilities,
    /// Credential stored.
    Done,
    /// The flow failed.
    Failed,
}

/// One pairing progress step. Also the `pair-progress` event payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(rename_all = "camelCase")]
#[tauri_specta(event_name = "pair-progress")]
pub struct PairProgress {
    /// Stage.
    pub stage: PairStage,
    /// 0–1.
    #[specta(type = specta_typescript::Number)]
    pub fraction: f64,
    /// Short title.
    pub title: String,
    /// Explanation.
    pub detail: String,
}

/// What pairing produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct PairOutcome {
    /// True when the credential is stored.
    pub ok: bool,
    /// Watch name, when the flow reached it.
    pub device_name: Option<String>,
    /// Failure explanation.
    pub message: Option<String>,
}

/* ---------------------------------------------------------------------- demo */

/// Demo-mode state the frontend can show.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DemoStatus {
    /// Whether the simulator is the data source.
    pub enabled: bool,
    /// Label for the UI (`Simulator · demo data`).
    pub label: String,
    /// Directory holding the throwaway database and credential file.
    pub directory: String,
    /// Simulator model the workspace serves (`watch-fit-4` or `magicwatch2`).
    pub model: String,
}

/// One simulator model the demo picker offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct DemoModelOption {
    /// Value [`DemoStatus::model`] reports and `set_demo_mode` accepts.
    pub value: String,
    /// Short label the picker shows (`Fit 4`, `MagicWatch 2`).
    pub label: String,
}

/// The configured Huawei account, masked for the UI.
///
/// The raw id never leaves the backend: [`Self::masked`] is the last-four form, and
/// [`Self::pairings_affected`] counts saved watches whose credential fingerprint belongs to a
/// different id. It carries no secret, only a count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct AccountStatus {
    /// Whether any source (app setting, environment or `.env`) provided an id.
    pub configured: bool,
    /// Last-four mask, e.g. `•••••••••0123`.
    pub masked: Option<String>,
    /// `"app"`, `"environment"`, `"dotenv"` or `"none"`.
    pub source: String,
    /// Saved watches whose credential belongs to a different id than the current one.
    pub pairings_affected: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_model_dto_carries_the_registry_support_tier_and_quirk_source() {
        let fit4 = DeviceModel::from(&huabridge_devices::DeviceProfile::watch_fit_4());
        assert_eq!(fit4.support, Some(DeviceSupport::Verified));
        assert_eq!(fit4.family, Some(DeviceFamily::HarmonyFit));
        assert_eq!(fit4.quirks_inherited_from, None);
        assert!(fit4.transactions_encrypted);

        let fit3 = huabridge_devices::Registry::global()
            .lookup("HUAWEI WATCH FIT 3-1A2B")
            .map(DeviceModel::from)
            .expect("Fit 3 row");
        // Verified by the owner's decision, but the quirk source still says the Fit 4's
        // observations were borrowed rather than repeated on the Fit 3.
        assert_eq!(fit3.support, Some(DeviceSupport::Verified));
        assert_eq!(fit3.family, Some(DeviceFamily::HarmonyFit));
        assert_eq!(fit3.quirks_inherited_from.as_deref(), Some("watch-fit-4"));
        assert!(fit3.transactions_encrypted);
        assert!(fit3.verified);

        let unknown = DeviceModel::from(&huabridge_devices::DeviceProfile::unverified("Mystery"));
        assert_eq!(unknown.support, Some(DeviceSupport::Unverified));
        assert_eq!(unknown.family, Some(DeviceFamily::Other));
        assert_eq!(unknown.quirks_inherited_from, None);
        assert!(unknown.transactions_encrypted);
    }
}
