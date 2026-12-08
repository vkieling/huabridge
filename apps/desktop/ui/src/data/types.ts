/**
 * View models for the desktop screens.
 *
 * These types are shaped for the screens, not for the Rust structs: the Tauri-backed data source
 * maps `huabridge-session` / `huabridge-store` output onto them. Every number is in display
 * units already (kcal, metres, seconds, bpm, percent) and every timestamp is an ISO 8601 string.
 */

/** Calendar day, `YYYY-MM-DD`, in the watch's local time. */
export type IsoDate = string;

/** Absolute instant, ISO 8601 with offset. */
export type IsoInstant = string;

/** An area the session can read. Matches the CLI's `fetch` areas. */
export type AreaId =
  | "device"
  | "activity"
  | "sleep"
  | "workouts"
  | "alarms"
  | "watchfaces"
  | "apps"
  | "music"
  | "files"
  | "p2p";

export type RangeKey = "week" | "month" | "year";

/* ------------------------------------------------------------------- about */

/** The desktop bundle's identity and licence, from Tauri's package info. */
export interface AboutInfo {
  name: string;
  tagline: string;
  version: string;
  /** SPDX expression, `AGPL-3.0-or-later`. */
  license: string;
  sourceUrl: string;
  /** Build target the bundle runs on: `macos`, `linux` or `windows`. */
  platform: string;
  /** Whether live music and watch-face writes are enabled for this build. */
  liveWatchWrites: boolean;
  /** The one sentence a disabled live write control shows while writes are off. */
  liveWriteBlockedReason: string | null;
}

/** Metrics the trends screen can plot. */
export type MetricId =
  | "steps"
  | "calories"
  | "distance"
  | "heartRate"
  | "restingHeartRate"
  | "stress"
  | "spo2"
  | "sleepScore";

/* ------------------------------------------------------------------ device */

export interface DeviceSummary {
  id: string;
  name: string;
  model: string;
  firmware: string;
  /** Already masked for display, e.g. `FF:FF:FF:xx:xx:xx`. */
  addressMasked: string;
  /** This computer's saved pairing, including an explicit rejection by the watch. */
  pairing: PairingStatus;
  /** The saved credential belongs to a different account than the configured one. */
  accountMismatch?: boolean;
  lastSeen: IsoInstant | null;
}

export type ConnectionPhase =
  | "disconnected"
  | "discovering"
  | "connecting"
  | "authenticating"
  | "connected"
  | "failed";

/**
 * How far this computer's own pairing with the watch has got.
 *
 * macOS can list a watch as Bluetooth-paired while this app has no verified Huawei credential; that
 * is `unpaired` here. Only a completed bind is `paired`. `nearby` is a watch the nearby search found
 * that this computer has not paired at all, so its first pairing attempt bonds it.
 */
export type PairingStatus = "unpaired" | "pending" | "paired" | "attention" | "nearby";

/** Outcome of the last finished sync, from the stored history. */
export type LastSyncOutcome = "ok" | "partial" | "failed" | "cancelled" | "storeFailed";

/** The last finished sync. A finished sync closes the RFCOMM link on purpose. */
export interface LastSyncStatus {
  /** Finish of that run. */
  finishedAt: IsoInstant;
  outcome: LastSyncOutcome;
  failedAreas: number;
  /** Areas that were read in that run. */
  readAreas: number;
  /** Areas the run requested. */
  totalAreas: number;
  /** At least one area's link never opened in this run. */
  unreachable?: boolean;
}

/** Verification tier of the connected model. */
export type DeviceSupport = "verified" | "experimental" | "unverified";

/** Product line whose members share protocol behaviour. */
export type DeviceFamily = "other" | "harmonyFit";

/** The expected watchface screen a profile documents; the live value comes from `27/01`. */
export interface DeviceScreen {
  width: number;
  height: number;
  /** `height*width` code from the documented table, when it has one. */
  hwHdCode: string | null;
}

/** Resolved model facts. `null` values are honest gaps, not Fit 4 defaults. */
export interface DeviceModel {
  id: string;
  displayName: string;
  /** True only when real hardware confirmed this model's profile. */
  verified: boolean;
  /**
   * Verification tier. Optional so snapshots written before the tier existed stay readable; use
   * `modelSupport()` rather than reading it directly.
   */
  support?: DeviceSupport | null;
  /** Product line, when one is known. Optional for older snapshots. */
  family?: DeviceFamily | null;
  /** The model id whose quirks this row borrows; null means its own observations. */
  quirksInheritedFrom?: string | null;
  transactionsEncrypted: boolean;
  /** Measured music transfer rate, when the model has one. */
  uploadRateBytesPerSecond: number | null;
  /** Documented per-connection limit, when the model has one. */
  connectionTimeLimitSeconds: number | null;
  watchfaceScreen: DeviceScreen | null;
}

export interface ConnectionSnapshot {
  phase: ConnectionPhase;
  deviceId: string | null;
  deviceName: string;
  since: IsoInstant;
  detail: string;
  batteryPercent: number | null;
  charging: boolean;
  /** Locally saved pairing state; not the macOS Bluetooth pairing. */
  pairing: PairingStatus;
  /** Last finished sync, kept even while the link is closed. */
  lastSync: LastSyncStatus | null;
  /**
   * Resolved model facts, or null before a watch was chosen. Optional so older stored snapshots
   * and test fixtures stay valid; a missing value is treated as "no model claim", never as a
   * Fit 4.
   */
  model?: DeviceModel | null;
}

/**
 * What the one startup check found for the remembered watch.
 *
 * Separate from `ConnectionPhase`: a successful check closes the link, so the honest word is
 * `ready`, never `connected`.
 */
export type StartupPhase =
  | "off"
  | "ready"
  | "checking"
  | "unreachable"
  | "credentialMissing"
  | "credentialRejected"
  | "failed";

export interface StartupStatus {
  /** A live watch completed a pairing or authenticated read and is remembered. */
  knownWatch: boolean;
  /** Whether the user's setting asks for the one check when the app opens. */
  checkOnOpen: boolean;
  /**
   * Whether this launch may run the automatic check. False for an offline history restore, a
   * missing/rejected credential, demo mode or an explicit off setting.
   */
  automaticCheck: boolean;
  phase: StartupPhase;
  /** One sentence; never an address, credential or health value. */
  detail: string;
  /** When the remembered watch last accepted this computer's credential. */
  checkedAt: IsoInstant | null;
}

/** Where the reads come from: the real watch or the in-process simulator. */
export interface DemoStatus {
  enabled: boolean;
  /** Sentence the Settings panel shows, e.g. `Live watch`. */
  label: string;
  /** Directory holding the simulator's throwaway store; empty when live. */
  directory: string;
  /** Simulator model the workspace serves (`watch-fit-4`, `fit3`, `fit4pro`, `fit5`, `fit5pro` or `magicwatch2`). */
  model?: string;
}

/** One simulator model the demo picker offers. */
export interface DemoModelOption {
  /** Value `setDemoMode` accepts (`watch-fit-4`, `fit3`, …). */
  value: string;
  /** Short label the picker shows (`Fit 4`, `MagicWatch 2`). */
  label: string;
}

/** Where the configured Huawei account id came from. */
export type AccountSource = "app" | "environment" | "dotenv" | "none";

/**
 * The configured Huawei account, already masked.
 *
 * The raw id never reaches the UI. `pairingsAffected` counts saved watches whose credential
 * fingerprint belongs to a different id; it is a count, not a secret.
 */
export interface AccountStatus {
  configured: boolean;
  /** Last-four mask, e.g. `•••••••••0123`; null when none is configured. */
  masked: string | null;
  source: AccountSource;
  pairingsAffected: number;
}

/* --------------------------------------------------------------------- day */

export interface HourlySample {
  /** Local hour of day, 0–23. Hours after the snapshot have `steps: null`. */
  hour: number;
  steps: number | null;
  kcal: number | null;
  distanceMeters: number | null;
  heartRate: number | null;
  stress: number | null;
  spo2: number | null;
}

export interface DaySummary {
  date: IsoDate;
  steps: number;
  stepsGoal: number;
  kcal: number;
  distanceMeters: number;
  /**
   * Per-metric presence. Each flag comes from that metric's own non-null `activity_minutes` rows
   * or a `daily_totals` row; a recorded zero keeps its flag and another metric's rows never set it.
   */
  stepsRecorded: boolean;
  kcalRecorded: boolean;
  distanceRecorded: boolean;
  activeMinutes: number;
  /** Null when the day has no heart-rate sample; the card prints — rather than 0 bpm. */
  heartRate: {
    min: number | null;
    avg: number | null;
    resting: number | null;
    max: number | null;
  };
  /** Null when the watch's stress file was not parsed; never a fabricated zero. */
  stress: { avg: number; max: number; level: "low" | "normal" | "high" } | null;
  /** Null when the day has no SpO₂ sample; the card prints — rather than 0 %. */
  spo2: { avg: number | null; min: number | null; latest: number | null };
  sleep: SleepNightSummary | null;
  batteryPercent: number | null;
  lastSyncAt: IsoInstant | null;
  /** Calendar day the samples belong to, in the watch's local time. */
  hourly: HourlySample[];
}

/* --------------------------------------------------------------- day detail */

/** One stored minute, with each measure optional so a gap never becomes a zero. */
export interface DayDetailMinute {
  /** Minute start, ISO 8601 with the local offset. */
  ts: IsoInstant;
  steps: number | null;
  kcal: number | null;
  distanceMeters: number | null;
  heartRate: number | null;
  spo2: number | null;
  restingHeartRate: number | null;
}

/** One stress interval clipped to the local day. */
export interface DayDetailStress {
  startTs: IsoInstant;
  endTs: IsoInstant;
  score: number;
  /** Band derived from the score with the same thresholds the day card uses. */
  level: "low" | "normal" | "high";
  /** True when the stored interval began before midnight or ended after it. */
  clipped: boolean;
}

/** One workout touching the day, clipped to local midnight bounds. */
export interface DayDetailWorkout {
  id: string;
  kind: WorkoutKind;
  kindLabel: string;
  startTs: IsoInstant;
  endTs: IsoInstant;
  durationSeconds: number;
  distanceMeters: number;
  kcal: number;
}

/** One minute of a stored workout's samples, for the Day details gap fill. */
export interface DayDetailWorkoutMinute {
  /** Minute start, ISO 8601 with the local offset. */
  ts: IsoInstant;
  /** Mean heart rate, ignoring zero samples. */
  heartRate: number | null;
  /** Mean step rate in steps per minute. */
  steps: number | null;
  /** Sum of the minute's per-sample kilocalories. */
  kcal: number | null;
}

/** One local calendar day at minute resolution for the Day details screen. */
export interface DayDetail {
  date: IsoDate;
  minutes: DayDetailMinute[];
  stress: DayDetailStress[];
  /** The night that ended on this morning, or the one starting this date when only that exists. */
  sleep: SleepNight | null;
  workouts: DayDetailWorkout[];
  /**
   * Per-minute workout samples for heart rate, steps and calories. Separate from `minutes`: the
   * screen draws them only where the day's own minute is a gap.
   */
  workoutMinutes: DayDetailWorkoutMinute[];
}

/* ------------------------------------------------------------------- sleep */

/** A named or raw sleep stage code. Only 6 (light) and 7 (deep) are named. */
export interface SleepStageRun {
  start: IsoInstant;
  end: IsoInstant;
  /** Raw wire value. */
  code: number;
  /** `code 4`, or a name when the code is documented. */
  label: string;
}

export interface SleepNightSummary {
  date: IsoDate;
  score: number | null;
  efficiency: number | null;
  asleepMinutes: number;
  bedTime: IsoInstant;
  wakeTime: IsoInstant;
}

export interface SleepNight extends SleepNightSummary {
  source: "dictionary" | "basic";
  stageSource: "truSleep" | "basic";
  awakeMinutes: number;
  latencyMinutes: number;
  restingHr: { min: number; avg: number; max: number } | null;
  spo2: { min: number; avg: number } | null;
  breathRate: number | null;
  hrv: number | null;
  stages: SleepStageRun[];
  /** Honest limits of this night's read, shown under the hypnogram. */
  notes: string[];
}

/* ----------------------------------------------------------------- exports */

/** Workout interchange format. GPX needs a GPS track; TCX also handles an indoor session. */
export type ExportFormat = "gpx" | "tcx";

/** One file written to HuaBridge's private exports folder. */
export interface ExportFile {
  path: string;
  fileName: string;
  byteCount: number;
}

/* ---------------------------------------------------------------- workouts */

export type WorkoutKind =
  | "running"
  | "trailRun"
  | "indoorRun"
  | "walking"
  | "hiking"
  | "cycling"
  | "indoorCycle"
  | "poolSwim"
  | "openWaterSwim"
  | "strengthTraining"
  | "yoga"
  | "hiit"
  | "rowingMachine"
  | "elliptical"
  | "unknown";

export interface WorkoutSummary {
  id: string;
  number: number;
  kind: WorkoutKind;
  kindLabel: string;
  start: IsoInstant;
  durationSeconds: number;
  distanceMeters: number;
  /** Summary elevation gain from `17/08`; null when the watch did not report one. */
  elevationGainMeters: number | null;
  kcal: number;
  avgHeartRate: number | null;
  maxHeartRate: number | null;
  minHeartRate: number | null;
  /** Seconds per kilometre for distance sports, else null. */
  paceSecondsPerKm: number | null;
  /** Derived from `maxMET` (maxMET × 3.5 ÷ 65536). */
  vo2Max: number | null;
  maxMet: number | null;
  load: number | null;
  aerobicTe: number | null;
  anaerobicTe: number | null;
  hasRoute: boolean;
  /**
   * The zone method the watch recorded for this workout. Optional until the generated bindings
   * carry it; a missing or null value means the workout did not report one.
   */
  hrZoneMethod?: HrZoneMethod | null;
  /** The watch's own posture value from the summary extras; null when it did not report one. */
  postureType?: number | null;
}

export interface WorkoutSample {
  /** Seconds from the workout start. */
  t: number;
  heartRate: number | null;
  speedMps: number | null;
  altitudeMeters: number | null;
  cadence: number | null;
}

export interface GeoPoint {
  lat: number;
  lon: number;
  /** Seconds from the workout start. */
  t: number;
}

/** A heart-rate zone method: percent of maximum, reserve, or lactate threshold. */
export type HrZoneMethod = "mhr" | "hrr" | "lthr";

/** The method preference; `recorded` uses the workout's own method and falls back to `mhr`. */
export type HrZoneMethodChoice = "recorded" | HrZoneMethod;

/** Where the effective method came from. */
export type HrZoneMethodSource = "workout" | "settings" | "fallback";

/** Where the maximum heart rate used for the zone bounds came from. */
export type HrMaxSource = "observed" | "age" | "manual";

/** Where the resting heart rate used for the zone bounds came from. */
export type RestingHrSource = "auto" | "manual";

/** Five lower-bound percentages, one for each zone, in zone order. */
export type HrZoneThresholds = [number, number, number, number, number];

export interface HrZone {
  zone: 1 | 2 | 3 | 4 | 5;
  label: string;
  minBpm: number;
  maxBpm: number;
  seconds: number;
}

export interface WorkoutSplit {
  /** 1-based kilometre index. */
  index: number;
  distanceMeters: number;
  seconds: number;
  /**
   * Time from the workout start when this split ends, in seconds. Same origin as `GeoPoint.t`
   * and `WorkoutSample.t`, so a split can be placed on the route; a kilometre boundary between
   * two samples is fractional.
   */
  endSeconds: number;
  paceSecondsPerKm: number;
  elevationGainMeters: number;
  avgHeartRate: number | null;
}

export interface WorkoutSection {
  index: number;
  label: string;
  seconds: number;
  distanceMeters: number | null;
  avgHeartRate: number | null;
}

export interface WorkoutExportAvailability {
  /** Every stored point is usable as a GPX track point. */
  gpx: boolean;
  /** Every mandatory TCX measurement is recorded and representable. */
  tcx: boolean;
  /** The first missing or unusable TCX measurement, when `tcx` is false. */
  tcxReason: string | null;
}

export interface WorkoutDetail extends WorkoutSummary {
  splits: WorkoutSplit[];
  zones: HrZone[];
  samples: WorkoutSample[];
  route: GeoPoint[];
  sections: WorkoutSection[];
  elevation: { gainMeters: number; lossMeters: number; minMeters: number; maxMeters: number } | null;
  /** Median VO₂max of the same kind of session over the window, drawn beside this workout's value. */
  vo2MaxBaseline: number | null;
  /**
   * The second-highest workout maximum in the 30 days up to this workout, so one spike cannot
   * raise the zones; the zones' observed maximum.
   */
  hrMaxBaseline: number | null;
  /** The method the zones were calculated with, after resolving the preference. */
  hrZoneMethod: HrZoneMethod;
  /** Whether that method came from the workout, the setting, or the recorded->MHR fallback. */
  hrZoneMethodSource: HrZoneMethodSource;
  /** The method the workout itself recorded, when it reported one. */
  recordedHrZoneMethod: HrZoneMethod | null;
  /** Where the max and resting references actually used came from. */
  hrMaxSource: HrMaxSource;
  restingHrSource: RestingHrSource;
  /** The bpm values the zone bounds were computed from. */
  hrMaxReference: number;
  /** Bpm the posture took off an age-based maximum; 0 when the reference needed no correction. */
  hrMaxCorrection: number;
  restingHrReference: number;
  /** Which local formats can represent this workout without inventing a value. */
  export: WorkoutExportAvailability;
  notes: string[];
}

/* ------------------------------------------------------------------ trends */

export interface MetricPoint {
  date: IsoDate;
  value: number | null;
  /** Label for a bucket other than one day, e.g. `Nov`. */
  bucketLabel?: string;
}

export interface MetricSeries {
  metric: MetricId;
  label: string;
  unit: string;
  range: RangeKey;
  bucket: "day" | "month";
  points: MetricPoint[];
  /** Mean of the non-null points, except sums where `aggregate` is `sum`. */
  average: number | null;
  aggregate: "sum" | "mean";
  total: number | null;
  best: { date: IsoDate; value: number } | null;
  /** The 30-day mean drawn as a reference line, when the view is a year. */
  baseline: number | null;
  goal: number | null;
}

export interface SleepConsistency {
  nights: { date: IsoDate; bedMinutes: number; wakeMinutes: number; asleepMinutes: number }[];
  medianBedMinutes: number;
  medianWakeMinutes: number;
  /** Nights whose bedtime was within 30 minutes of the median. */
  withinHalfHour: number;
  windowNights: number;
}

/* ------------------------------------------------------------------ device */

export interface WatchfaceInfo {
  name: string;
  fileName: string;
  /** Legacy alias of `active`, kept for the Settings screen. */
  current: boolean;
  /** Tag 05 bit 0: the face the watch shows. */
  active: boolean;
  /** Tag 04: the face version string. */
  version: string;
  /** Tag 05 bit 1. */
  factory: boolean;
  /** Tag 05 bit 3. */
  editable: boolean;
  /** Tag 05 bit 5. */
  photo: boolean;
  /** Tag 05 bit 4. */
  video: boolean;
  /** Tag 05 bit 6. */
  trial: boolean;
  /** Tag 05 bit 7. */
  kaleidoscope: boolean;
  kind: "factory" | "editable" | "photo" | "video" | "trial" | "other";
}

/** The two `27/03` operations the Watchfaces screen may send. */
export type WatchfaceOperation = "activate" | "delete";

/** One confirmed watchface activate/delete. */
export interface WatchfaceManageRequest {
  fileName: string;
  operation: WatchfaceOperation;
  /** True only after the confirmation dialog; the simulator accepts it either way. */
  confirmed: boolean;
  /** True only after the experimental-model warning; ignored for a verified model. */
  experimentalConfirmed: boolean;
}

/** What one watchface change observed, including the re-read list. */
export interface WatchfaceManageResult {
  operation: WatchfaceOperation;
  fileName: string;
  acknowledged: boolean;
  /** The active face after the re-read, when the watch flagged one. */
  activeAfter?: string | null;
  faces: WatchfaceInfo[];
  elapsedMs: number;
}

export interface WatchAppInfo {
  name: string;
  version: string;
  sizeKb: number;
}

/** One track stored on the watch. */
export interface MusicTrackInfo {
  /**
   * Index the watch assigned the track, and the music id a delete sends (the `25/05` tag `04`
   * value goes back in `25/08` tag `04`). A track without one cannot be selected for deletion.
   */
  index: number | null;
  title: string;
  artist: string;
  /** File name on the watch. */
  file: string;
}

/** One playlist stored on the watch. */
export interface MusicPlaylistInfo {
  /** `25/06` tag `03`, the id a delete sends. Absent when the watch sent none. */
  id: number | null;
  name: string;
  /** Number of tracks in it. */
  tracks: number;
}

/** Everything the Music screen prints. */
export interface MusicLibrary {
  tracks: MusicTrackInfo[];
  playlists: MusicPlaylistInfo[];
  /** Audio formats the watch accepts, named from the capability bitmap. */
  formats: string[];
  /** Maximum number of tracks the watch accepts. */
  maxTracks: number | null;
  /** Free space in megabytes, when reported. The `25/04` tag `02` value is already in MB. */
  availableSpaceMb: number | null;
  /** Number of track pages the watch announced. */
  frameCount: number;
  /** False means the music area was never read, not that the watch is empty. */
  synced: boolean;
  readAt: IsoInstant;
  /**
   * True when the watch announced more track pages than the reader's cap allows, so `tracks` is a
   * prefix. Optional until the generated bindings are regenerated.
   */
  incomplete?: boolean;
}

export interface AlarmInfo {
  index: number;
  enabled: boolean;
  hour: number;
  minute: number;
  /** Weekday numbers, 1 = Monday. Empty means once. */
  repeatDays: number[];
  name: string;
}

/** The editable part of one event alarm. The name is not editable. */
export interface AlarmSettings {
  enabled: boolean;
  hour: number;
  minute: number;
  /** Weekday numbers, 1 = Monday … 7 = Sunday. Empty means once. */
  repeatDays: number[];
}

/** One confirmed alarm update, with the watch's readback list. */
export interface AlarmManageResult {
  alarm: AlarmInfo;
  alarms: AlarmInfo[];
  elapsedMs: number;
}

/** The screen's confirmation payload for one alarm update. */
export interface AlarmUpdateRequest {
  index: number;
  /** The state shown when the dialog opened. A different fresh state is a stale edit. */
  expected: AlarmSettings;
  updated: AlarmSettings;
  /** Required for a real watch; the simulator does not need it. */
  confirmed: boolean;
}

export interface WatchSettingRow {
  label: string;
  value: string;
  hint?: string;
}

export interface WatchSettingGroup {
  id: string;
  title: string;
  description: string;
  rows: WatchSettingRow[];
}

export interface DeviceInfo {
  deviceId: string;
  productModel: string;
  firmware: string;
  hardware: string;
  packageName: string;
  region: string;
  serialMasked: string;
  batteryPercent: number | null;
  charging: boolean;
  serviceCount: number;
  watchfaces: WatchfaceInfo[];
  apps: WatchAppInfo[];
  music: { tracks: number; playlists: MusicPlaylistInfo[]; availableSpaceMb: number };
  contacts: { supported: boolean; capacity: number | null };
  alarms: AlarmInfo[];
  smartAlarmSupported: boolean;
  wearStatus: string;
  settings: WatchSettingGroup[];
  readAt: IsoInstant;
}

export type CapabilityStatus = "supported" | "not-supported" | "not-verified";

export interface CapabilityRow {
  id: string;
  label: string;
  gate: string;
  status: CapabilityStatus;
  note: string;
}

export interface ServiceInfo {
  id: string;
  name: string;
  commands: number;
}

export interface CapabilityReport {
  rows: CapabilityRow[];
  services: ServiceInfo[];
  expandedBits: { bit: number; name: string; set: boolean }[];
  readAt: IsoInstant;
}

/** Progress of one music upload. */
export interface MusicUploadProgress {
  /**
   * `downloading` is the provider's publisher download before the Bluetooth upload; the watch
   * stages are `announced`, `identified`, `transferring`, `metadata` and `complete`.
   */
  stage: "downloading" | "announced" | "identified" | "transferring" | "metadata" | "complete";
  sent: number;
  total: number;
  /** Milliseconds since the phase started; the screen derives the KB/s rate from this. */
  elapsedMs: number;
  /** Connection this event belongs to, 1-based. */
  connection: number;
  /** Most connections this upload may open. */
  maxConnections: number;
  /** 0–1. */
  fraction: number;
}

/** What the file picker sends to the upload command. */
export interface MusicUploadRequest {
  fileName: string;
  data: Uint8Array;
  title: string;
  artist: string;
  /** True only after the confirmation dialog. */
  confirmed: boolean;
  /** True only after the experimental-model warning; ignored for a verified model. */
  experimentalConfirmed: boolean;
}

/** What one finished music upload did. */
export interface MusicUploadResult {
  fileName: string;
  title: string;
  artist: string;
  fileId: number;
  songIndex: number | null;
  /** True when the watch asked for the title and artist and the host answered. */
  metadataSent: boolean;
  /** The name the watch asked about in `25/09`; the Fit 4 uses its own UUID name. */
  watchFileName: string | null;
  bytesSent: number;
}

/* ---------------------------------------------------------------- providers */

/** The only provider this build connects to. Spotify and YouTube stay placeholders. */
export type ProviderId = "pocket-casts";

/** Account state and consent of one provider. A token is never part of this shape. */
export interface ProviderStatus {
  provider: string;
  label: string;
  available: boolean;
  /** True on the simulator: the lists are synthetic and no request is made. */
  demo: boolean;
  consentAccepted: boolean;
  signedIn: boolean;
  displayName: string | null;
  note: string | null;
}

/**
 * One episode or podcast from a provider.
 *
 * Structurally the wire shape of `ProviderItem` in `lib/music-sources.ts`; the null fields are how
 * the Rust `Option` arrives. Screens convert them to `undefined` for `checkTrackFit`.
 */
export interface ProviderItem {
  id: string;
  title: string;
  /** Show title for an episode, author for a podcast. */
  artist: string;
  /** Publisher enclosure URL (empty for a podcast row). No token, never displayed. */
  url: string;
  durationSeconds: number | null;
  sizeBytes: number | null;
  format: string | null;
  publishedAt: string | null;
  /** Public cover art on the Pocket Casts image host, when the listing named a valid UUID. */
  imageUrl: string | null;
  /** Podcast UUID the episode belongs to; the archive command needs it. */
  podcastId: string | null;
}

/** One manual or smart playlist from Pocket Casts. */
export interface ProviderPlaylist {
  id: string;
  title: string;
  kind: "manual" | "smart";
  /** Known count for a manual playlist; null where a smart filter must be evaluated. */
  episodeCount: number | null;
  /** A smart playlist has a phone-local download rule this app ignores. */
  ignoredRules: boolean;
}

/** One episode the archive command addresses. */
export interface ProviderArchiveItem {
  id: string;
  podcastId: string;
}

/** Publisher-download progress, before the watch connection opens. */
export interface ProviderDownloadProgress {
  provider: string;
  episodeId: string;
  received: number;
  total: number | null;
  fraction: number;
}

/** What the Pocket Casts panel sends to the provider upload command. */
export interface ProviderUploadRequest {
  provider: ProviderId;
  episodeId: string;
  /** Publisher enclosure URL from the listing. */
  url: string;
  title: string;
  artist: string;
  expectedSizeBytes: number | null;
  expectedFormat: string | null;
  /** True only after the confirmation dialog. */
  confirmed: boolean;
  /** True only after the experimental-model warning; ignored for a verified model. */
  experimentalConfirmed: boolean;
}

/** What the On watch screen sends to a delete. */
export interface MusicDeleteRequest {
  /** Music ids from the cached track list's `index`. */
  trackIds: number[];
  /** Playlist ids from the cached playlist list's `id`. */
  playlistIds: number[];
  /** True only after the confirmation dialog; the simulator accepts it either way. */
  confirmed: boolean;
  /** True only after the experimental-model warning; ignored for a verified model. */
  experimentalConfirmed: boolean;
}

/** What one successful music delete acknowledged. */
export interface MusicDeleteResult {
  trackIds: number[];
  playlistIds: number[];
  elapsedMs: number;
}

/* ------------------------------------------------------------------ youtube */

/**
 * Which front end a playlist came from, or (for a library row) which source produced it. One entry
 * covers YouTube and YouTube Music; a Spotify row records that its audio came from a matched
 * YouTube video but its metadata came from Spotify.
 */
export type YoutubeSource = "youtube" | "youtubeMusic" | "spotify";

/** One local executable the YouTube source depends on. */
export interface YoutubeToolInfo {
  found: boolean;
  /** Absolute path on this computer; shown so a wrong Homebrew prefix is obvious. Never a secret. */
  path: string | null;
  /** Version string the tool printed, when it could be read. */
  version: string | null;
  /** What is wrong and what to do, when the tool is missing or its version failed. */
  problem: string | null;
}

/** Tool discovery and the one-time notice flag. Never a URL, cookie or token. */
export interface YoutubeToolStatus {
  ytDlp: YoutubeToolInfo;
  ffmpeg: YoutubeToolInfo;
  noticeAccepted: boolean;
}

/** One row of a resolved public playlist. */
export interface YoutubePlaylistItem {
  /** YouTube video id; also the library id and the file stem. */
  videoId: string;
  title: string;
  /** Channel, uploader or artist; the watch stores this as the artist. */
  artist: string;
  durationSeconds: number | null;
  /** Size at the fixed 128 kbps MP3 bitrate: 16,000 bytes per second. */
  estimatedBytes: number | null;
  inLibrary: boolean;
  available: boolean;
  /** A small thumbnail on a YouTube image host, when the listing reported one. */
  imageUrl: string | null;
}

/** A public playlist read with `yt-dlp --flat-playlist -J`. */
export interface YoutubePlaylist {
  playlistId: string;
  title: string;
  uploader: string | null;
  source: YoutubeSource;
  items: YoutubePlaylistItem[];
  unavailableCount: number;
}

/** One MP3 in the app-local library. */
export interface LibraryTrack {
  /** YouTube video id; also the file stem. */
  id: string;
  title: string;
  artist: string;
  durationSeconds: number | null;
  sizeBytes: number;
  /** Lower-case extension; always `mp3` on the live path. */
  format: string;
  source: YoutubeSource;
  playlistTitle: string | null;
  /** Local ISO 8601 instant. */
  downloadedAt: IsoInstant;
  /** The last known match in the watch's music library. */
  onWatch: boolean;
  /** Name the watch stored the file under, when it reported one. */
  watchFile: string | null;
}

/** Everything the app has downloaded from YouTube. */
export interface LibrarySummary {
  tracks: LibraryTrack[];
  totalBytes: number;
}

/** Stage of one YouTube download. */
export type YoutubeDownloadStage = "downloading" | "converting" | "done" | "failed";

/**
 * Progress of one video in a download batch (`youtubeDownloadProgress` event).
 *
 * It carries the video id, a stage, an optional fraction and byte count, and a short message;
 * never the URL, the title or a file path.
 */
export interface YoutubeDownloadProgress {
  videoId: string;
  stage: YoutubeDownloadStage;
  fraction: number | null;
  bytes: number | null;
  message: string | null;
}

/** Display metadata for a download batch; never the playlist URL. */
export interface YoutubePlaylistContext {
  playlistId: string;
  title: string;
  source: YoutubeSource;
}

/** What the YouTube panel sends to start a download batch. */
export interface YoutubeDownloadRequest {
  videoIds: string[];
  playlist: YoutubePlaylistContext | null;
}

/** What happened to one requested video. */
export interface YoutubeDownloadItem {
  videoId: string;
  ok: boolean;
  track: LibraryTrack | null;
  error: string | null;
}

/** The result of one download batch. */
export interface YoutubeDownloadResult {
  items: YoutubeDownloadItem[];
  cancelled: boolean;
}

/* ------------------------------------------------------------------ spotify */

/** Which kind of public Spotify page the pasted link names. */
export type SpotifyLinkKind = "playlist" | "album" | "track";

/** Tool discovery and the one-time Spotify notice flag. Never a Spotify account or token. */
export interface SpotifyToolStatus {
  /** The user's own spotDL; it resolves matches and never downloads audio. */
  spotdl: YoutubeToolInfo;
  /** The existing yt-dlp runner's executable. */
  ytDlp: YoutubeToolInfo;
  /** The existing ffmpeg. */
  ffmpeg: YoutubeToolInfo;
  noticeAccepted: boolean;
}

/** The YouTube video spotDL matched to one Spotify song. */
export interface SpotifyMatch {
  /** Matched YouTube video id; validated again before it becomes a path or an argument. */
  videoId: string;
  /** YouTube's own title, when the metadata read answered. */
  title: string | null;
  /** YouTube's duration, when the metadata read answered. */
  durationSeconds: number | null;
}

/** One resolved Spotify song and the warnings the panel shows. */
export interface SpotifyTrack {
  spotifyId: string;
  title: string;
  artists: string[];
  durationSeconds: number | null;
  album: string | null;
  match: SpotifyMatch | null;
  /** The durations differ by more than about 10 seconds or 10 percent. */
  durationMismatch: boolean;
  inLibrary: boolean;
  /** Spotify cover art on a Spotify image host, when spotDL reported one. */
  imageUrl: string | null;
}

/** A resolved Spotify playlist, album or single track. */
export interface SpotifyResolveResult {
  kind: SpotifyLinkKind;
  spotifyId: string;
  title: string | null;
  items: SpotifyTrack[];
  unmatchedCount: number;
}

/** Phase of one Spotify read (`spotifyResolveProgress` event). */
export type SpotifyResolveStage = "starting" | "readingList" | "matching" | "done";

/**
 * Progress of one Spotify read.
 *
 * Carries the phase and two integer counts only; never a song name, artist, URL, Spotify id or
 * local path. A `null` count means the parser could not read it, and the panel stays indeterminate.
 */
export interface SpotifyResolveProgress {
  stage: SpotifyResolveStage;
  completed: number | null;
  total: number | null;
}

/** One checked row the Spotify panel asks to download. */
export interface SpotifyDownloadTrack {
  spotifyId: string;
  videoId: string;
  title: string;
  artist: string;
  durationSeconds: number | null;
}

/** Display context for a Spotify download batch; never the pasted link. */
export interface SpotifyCollectionContext {
  kind: SpotifyLinkKind;
  spotifyId: string;
  title: string | null;
}

/** What the Spotify panel sends to start a download batch. */
export interface SpotifyDownloadRequest {
  items: SpotifyDownloadTrack[];
  collection: SpotifyCollectionContext | null;
}

/** What happened to one requested Spotify row. */
export interface SpotifyDownloadItem {
  spotifyId: string;
  videoId: string;
  ok: boolean;
  track: LibraryTrack | null;
  error: string | null;
}

/** The result of one Spotify download batch. */
export interface SpotifyDownloadResult {
  items: SpotifyDownloadItem[];
  cancelled: boolean;
}

/* -------------------------------------------------------------- apple music */

/** Which kind of public Apple Music page the pasted link names. */
export type AppleMusicLinkKind = "playlist" | "album";

/** How sure the app is that a YouTube search result is the requested track. */
export type AppleMusicConfidence = "high" | "low";

/** The YouTube result chosen for one Apple Music track. */
export interface AppleMusicMatch {
  /** Matched YouTube video id; validated again before it becomes a path or an argument. */
  videoId: string;
  /** The candidate's YouTube title. */
  title: string;
  /** The candidate's channel or uploader. */
  channel: string;
  /** The candidate's duration, when the search reported one. */
  durationSeconds: number | null;
  /** High or low, from the normalised title/artist/duration score. */
  confidence: AppleMusicConfidence;
}

/** One track read from the public Apple Music page. */
export interface AppleMusicTrack {
  /** Catalog song id when the page named one, otherwise a stable row id. */
  appleMusicId: string;
  title: string;
  artist: string;
  durationSeconds: number | null;
  match: AppleMusicMatch | null;
  /** The Apple Music and YouTube durations differ by more than ten seconds. */
  durationMismatch: boolean;
  inLibrary: boolean;
}

/** A resolved Apple Music playlist or album. */
export interface AppleMusicResolveResult {
  kind: AppleMusicLinkKind;
  appleMusicId: string;
  title: string | null;
  items: AppleMusicTrack[];
  unmatchedCount: number;
  /** Apple Music reported more tracks than its public page exposed. */
  truncated: boolean;
  reportedTotal: number | null;
}

/** Phase of one Apple Music read (`appleMusicResolveProgress` event). */
export type AppleMusicResolveStage = "starting" | "readingList" | "matching" | "done";

/**
 * Progress of one Apple Music read.
 *
 * Carries the phase and two integer counts only; never a track name, artist, URL or local path.
 */
export interface AppleMusicResolveProgress {
  stage: AppleMusicResolveStage;
  completed: number | null;
  total: number | null;
}

/** One checked row the Apple Music panel asks to download. */
export interface AppleMusicDownloadTrack {
  appleMusicId: string;
  videoId: string;
  title: string;
  artist: string;
  durationSeconds: number | null;
}

/** Display context for an Apple Music download batch; never the pasted link. */
export interface AppleMusicCollectionContext {
  kind: AppleMusicLinkKind;
  appleMusicId: string;
  title: string | null;
}

/** What the Apple Music panel sends to start a download batch. */
export interface AppleMusicDownloadRequest {
  items: AppleMusicDownloadTrack[];
  collection: AppleMusicCollectionContext | null;
}

/** What happened to one requested Apple Music row. */
export interface AppleMusicDownloadItem {
  appleMusicId: string;
  videoId: string;
  ok: boolean;
  track: LibraryTrack | null;
  error: string | null;
}

/** The result of one Apple Music download batch. */
export interface AppleMusicDownloadResult {
  items: AppleMusicDownloadItem[];
  cancelled: boolean;
}


/* -------------------------------------------------------------------- sync */

export type AreaState = "pending" | "running" | "done" | "failed" | "skipped";

export interface AreaProgress {
  area: AreaId;
  label: string;
  state: AreaState;
  records: number | null;
  message: string | null;
}

export interface SyncProgress {
  id: string;
  startedAt: IsoInstant;
  stage: string;
  areas: AreaProgress[];
  /** 0–1, recomputed from the areas, never typed in separately. */
  fraction: number;
}

export interface SyncRequest {
  deviceId: string;
  areas: AreaId[];
  sinceDays: number;
  fullResync: boolean;
}

export interface SyncRun {
  id: string;
  startedAt: IsoInstant;
  finishedAt: IsoInstant;
  ok: boolean;
  trigger: "manual" | "connect" | "scheduled";
  deviceName: string;
  areas: AreaProgress[];
  records: number;
  durationMs: number;
  note: string | null;
  /** At least one area's link never opened in this run. */
  unreachable?: boolean;
}

/**
 * The last finished run of one area, from the store.
 *
 * Unlike `SyncRun`, which only covers the newest runs, this survives any number of syncs: the sleep
 * and workouts screens use it to tell "never synced" from "synced, but empty".
 */
export interface AreaSyncStatus {
  area: AreaId;
  label: string;
  finishedAt: IsoInstant | null;
  outcome: "ok" | "skipped" | "error" | null;
  records: number | null;
  message: string | null;
  /** True when the last run skipped the area without attempting it (dead link, cancelled run). */
  notRead?: boolean;
  /** Finish of the last run that read the area (`ok`), or null when it never was read. */
  lastOkAt: IsoInstant | null;
}

/* ---------------------------------------------------------- data sources */

/**
 * What the latest read of one data source produced.
 *
 * `empty` is a successful answer with no records for the window; it is not a zero and does not say
 * anything about records outside the window.
 */
export type SourceState =
  | "ok"
  | "empty"
  | "stale"
  | "unsupported"
  | "unrecognized"
  | "failed"
  | "notSynced";

/**
 * One durable data-source status.
 *
 * `source` names the stream (`sleep-basic`, `files-sleep`, `stress`); the latest attempt and the
 * last successful read are separate so a failed attempt does not hide an earlier read.
 */
export interface SourceStatus {
  source: string;
  label: string;
  state: SourceState;
  detail: string | null;
  origin: string | null;
  windowSince: IsoInstant | null;
  windowUntil: IsoInstant | null;
  attemptedAt: IsoInstant | null;
  lastSuccessAt: IsoInstant | null;
  lastSuccessOrigin: string | null;
  lastSuccessWindowSince: IsoInstant | null;
  lastSuccessWindowUntil: IsoInstant | null;
}

/* ------------------------------------------------------------------- trace */

export type TraceDirection = "out" | "in" | "event";

export interface TraceEvent {
  seq: number;
  at: IsoInstant;
  direction: TraceDirection;
  area: string;
  service: string | null;
  command: string | null;
  /** A short, non-secret description such as `17/08 request` or `auth step`. */
  label: string;
  /** Bytes on the wire, or null for local events. */
  length: number | null;
  /** TLV tags only. */
  tags: string[];
  /** JSON key names only. */
  keys: string[];
}

/* -------------------------------------------------------------------- pair */

export type PairStage =
  | "idle"
  | "discovering"
  | "selecting"
  | "connecting"
  | "authenticating"
  | "capabilities"
  | "done"
  | "failed";

export interface PairProgress {
  stage: PairStage;
  /** 0–1. */
  fraction: number;
  title: string;
  detail: string;
}

export interface PairOutcome {
  ok: boolean;
  deviceName: string | null;
  message: string | null;
}

/* ------------------------------------------------------------------ source */

/*
 * The `DataSource` interface itself lives in `source.ts`, next to the selection helper, so a screen
 * importing the contract never pulls in an implementation.
 */
