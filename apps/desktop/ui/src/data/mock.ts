/**
 * Deterministic synthetic data for every screen.
 *
 * Magnitudes follow `docs/data/fit4-observed.md` (7-day activity with plausible steps, HR 45–174,
 * SpO₂ 94–99, 43 workouts in 30 days, TruSleep dictionary stages 1–5, 19 watchfaces, battery in
 * the 90s).
 * Nothing here is a real reading: the account, the watch and the routes are invented.
 *
 * A `?mock=loading|empty|error|slow` query flag (before the hash, or inside it) puts every screen
 * into that state so the empty, loading and error layouts can be inspected.
 */

import { addDays, isoDateOf } from "./format";
import {
  aggregateMetric,
  buildSplits,
  buildZones,
  roundFor,
  stageLabel,
  summarizeConsistency,
  syncFraction,
  type DayMetric,
} from "./derive";
import type {
  AccountStatus,
  AlarmInfo,
  AppleMusicDownloadRequest,
  AppleMusicDownloadResult,
  AppleMusicResolveResult,
  AppleMusicTrack,
  AreaId,
  AreaProgress,
  AreaSyncStatus,
  CapabilityReport,
  ConnectionSnapshot,
  DayDetail,
  DayDetailMinute,
  DayDetailStress,
  DayDetailWorkout,
  DayDetailWorkoutMinute,
  DemoStatus,
  DeviceInfo,
  DeviceSummary,
  GeoPoint,
  HourlySample,
  IsoDate,
  IsoInstant,
  LibrarySummary,
  LibraryTrack,
  MetricId,
  MusicUploadResult,
  MusicLibrary,
  MusicDeleteRequest,
  MusicUploadProgress,
  MusicUploadRequest,
  PairOutcome,
  PairProgress,
  ProviderArchiveItem,
  ProviderDownloadProgress,
  ProviderItem,
  ProviderPlaylist,
  ProviderStatus,
  ProviderUploadRequest,
  RangeKey,
  SleepNight,
  SleepStageRun,
  SpotifyDownloadRequest,
  SpotifyDownloadResult,
  SpotifyResolveResult,
  SpotifyToolStatus,
  SpotifyTrack,
  StartupPhase,
  StartupStatus,
  SyncProgress,
  SyncRequest,
  SyncRun,
  TraceEvent,
  WatchSettingGroup,
  WatchfaceManageRequest,
  WatchfaceManageResult,
  HrZone,
  WorkoutDetail,
  WorkoutKind,
  WorkoutSample,
  WorkoutSummary,
  YoutubeDownloadProgress,
  YoutubeDownloadRequest,
  YoutubeDownloadResult,
  YoutubePlaylist,
  YoutubePlaylistItem,
  YoutubeToolStatus,
} from "./types";
import type { DataSource } from "./source";
import { providerFileName } from "../lib/music-sources";

/** The fixed "now" the whole mock is built around, so screenshots repeat exactly. */
export const MOCK_NOW: IsoInstant = "2026-11-22T16:38:00+01:00";
export const MOCK_TODAY: IsoDate = "2026-11-22";

/* ------------------------------------------------------------------- random */

function mulberry32(seed: number): () => number {
  let state = seed >>> 0;
  return () => {
    state = (state + 0x6d2b79f5) >>> 0;
    let t = state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4_294_967_296;
  };
}

const random = mulberry32(0xf17_4a2);
const between = (min: number, max: number) => min + random() * (max - min);
const clamp = (value: number, min: number, max: number) => Math.min(max, Math.max(min, value));

/* -------------------------------------------------------------------- time */

const pad = (value: number) => String(value).padStart(2, "0");

function isoAt(date: IsoDate, hour: number, minute = 0): IsoInstant {
  const safeHour = ((hour % 24) + 24) % 24;
  return `${date}T${pad(safeHour)}:${pad(minute)}:00+01:00`;
}

/** The mock's clock runs on +01:00; keep generated instants in the same offset. */
function toLocalIso(epochMs: number): IsoInstant {
  return `${new Date(epochMs + 3_600_000).toISOString().slice(0, 19)}+01:00`;
}

function instantOf(date: IsoDate, minutesFromMidnight: number): IsoInstant {
  const dayOffset = Math.floor(minutesFromMidnight / 1440);
  const rest = ((minutesFromMidnight % 1440) + 1440) % 1440;
  return isoAt(addDays(date, dayOffset), Math.floor(rest / 60), rest % 60);
}

const DAYS_BACK = 400;
const DAYS: IsoDate[] = Array.from({ length: DAYS_BACK }, (_, index) =>
  addDays(MOCK_TODAY, index - (DAYS_BACK - 1)),
);

const NOW_MINUTES = 16 * 60 + 38;

/* ------------------------------------------------------------------- sleep */

const SLEEP_NOTES_DICTIONARY = [
  "The night comes from the watch's detailed sleep file.",
  "Stages are named the way Gadgetbridge names this file's numbers: light, REM, deep, awake and nap.",
];

const SLEEP_NOTES_BASIC = [
  "Only light and deep spans were available for this night, with no score or efficiency.",
  "The watch had no detailed record for this night, so only the start and end times were used.",
];

function buildStages(
  date: IsoDate,
  bedMinutes: number,
  asleepMinutes: number,
  source: "truSleep" | "basic",
): SleepStageRun[] {
  const stages: SleepStageRun[] = [];
  let cursor = bedMinutes;
  let remaining = asleepMinutes;
  let cycle = 0;
  // TruSleep values on this firmware: 1, 2 and 3. Named values 6/7 come from basic periods.
  const codes = source === "basic" ? [6, 7] : [1, 2, 3];
  while (remaining > 0) {
    const base = cycle % 4 === 0 ? 28 : cycle % 4 === 2 ? 22 : 40;
    const minutes = Math.min(remaining, Math.round(base + between(-7, 7)));
    if (minutes < 4) break;
    const code =
      source === "basic" ? codes[cycle % 2] : cycle % 4 === 1 ? codes[1] : cycle % 4 === 3 ? codes[2] : codes[0];
    const start = instantOf(date, cursor);
    const end = instantOf(date, cursor + minutes);
    stages.push({ start, end, code, label: stageLabel(code, source) });
    cursor += minutes;
    remaining -= minutes;
    cycle += 1;
    if (cycle % 3 === 0 && remaining > 12) {
      // A short wake gap: not a stage run, visible as a break in the hypnogram.
      cursor += Math.round(between(3, 8));
      remaining -= 5;
    }
  }
  return stages;
}

function makeNight(date: IsoDate, options: { basic?: boolean } = {}): SleepNight {
  const basic = options.basic ?? false;
  const bedMinutes = Math.round(between(22 * 60 + 40, 23 * 60 + 55));
  const asleepMinutes = Math.round(between(basic ? 360 : 380, basic ? 480 : 505));
  const latency = Math.round(between(4, basic ? 12 : 26));
  const awake = Math.round(between(8, basic ? 18 : 46));
  const awakeBeforeBed = bedMinutes + latency;
  const stages = buildStages(date, awakeBeforeBed, asleepMinutes, basic ? "basic" : "truSleep");
  const lastEnd = stages.at(-1)?.end ?? instantOf(date, awakeBeforeBed + asleepMinutes);
  const lastMinutes = Math.round((Date.parse(lastEnd) - Date.parse(isoAt(date, 0))) / 60_000);
  const wakeTime = instantOf(date, lastMinutes + awake);
  const efficiency = basic ? null : clamp(roundFor((asleepMinutes / (asleepMinutes + awake + latency)) * 100, 0), 70, 97);
  const score = basic
    ? null
    : clamp(
        Math.round(
          58 +
            (asleepMinutes - 360) * 0.075 +
            ((efficiency ?? 80) - 80) * 0.55 -
            (latency > 20 ? 4 : 0) +
            between(-6, 6),
        ),
        54,
        93,
      );
  const resting = Math.round(between(51, 59));
  return {
    date,
    source: basic ? "basic" : "dictionary",
    stageSource: basic ? "basic" : "truSleep",
    score,
    efficiency,
    asleepMinutes,
    awakeMinutes: awake,
    latencyMinutes: latency,
    bedTime: instantOf(date, bedMinutes),
    wakeTime,
    restingHr: { min: resting - 3, avg: resting, max: resting + Math.round(between(10, 26)) },
    spo2: { min: Math.round(between(94, 96)), avg: roundFor(between(96.2, 97.8), 0) },
    breathRate: roundFor(between(13.4, 16.2), 1),
    hrv: Math.round(between(34, 68)),
    stages,
    notes: basic ? SLEEP_NOTES_BASIC : SLEEP_NOTES_DICTIONARY,
  };
}

const NIGHTS = new Map<IsoDate, SleepNight>();
for (let offset = 0; offset < 70; offset += 1) {
  const date = addDays(MOCK_TODAY, -offset);
  if (offset === 3 || offset === 17) continue; // two skipped nights, so the list has gaps
  const basic = offset === 1 || offset === 9 || offset === 23 || offset === 42;
  NIGHTS.set(date, makeNight(date, { basic }));
}

/* --------------------------------------------------------------- day series */

interface GeneratedDay extends DayMetric {
  hourly: HourlySample[];
  confidence: "full" | "partial";
}

const HOUR_SHAPE = [
  0, 0, 0, 0, 0, 0.2, 0.8, 2.6, 3.4, 1.8, 1.1, 1.6, 3.2, 2.9, 1.5, 1.1, 2.3, 3.6, 3.1, 2.1, 1.3, 0.7,
  0.3, 0.1,
];

function weekdayFactor(date: IsoDate): number {
  const weekday = new Date(`${date}T00:00:00Z`).getUTCDay();
  if (weekday === 0) return 1.06;
  if (weekday === 6) return 1.22;
  if (weekday === 1) return 0.94;
  return 1;
}

const WORKOUT_PLAN: { date: IsoDate; kind: WorkoutKind; hour: number; minute: number; distance: number }[] = [];
{
  let offset = 0;
  const kinds: WorkoutKind[] = [
    "running",
    "walking",
    "strengthTraining",
    "running",
    "cycling",
    "yoga",
    "running",
    "hiking",
  ];
  while (offset < 30) {
    const date = addDays(MOCK_TODAY, -offset);
    const count = offset === 0 ? 1 : offset % 6 === 0 ? 2 : 1;
    for (let index = 0; index < count; index += 1) {
      const kind = offset === 0 ? "running" : kinds[Math.floor(between(0, kinds.length))];
      const hour = offset === 0 ? 9 : Math.round(between(7, 18));
      const minute = offset === 0 ? 12 : Math.round(between(0, 55));
      const distance =
        kind === "running"
          ? roundFor(between(5.2, 21.3), 2)
          : kind === "cycling"
            ? roundFor(between(18, 46), 1)
            : kind === "walking"
              ? roundFor(between(2.1, 7.8), 2)
              : kind === "hiking"
                ? roundFor(between(7.4, 14.2), 1)
                : 0;
      WORKOUT_PLAN.push({ date, kind, hour, minute, distance });
      offset += 0;
    }
    offset += 1;
  }
}

function daySteps(date: IsoDate): number {
  const workoutLoad = WORKOUT_PLAN.some((plan) => plan.date === date) ? 1_900 : 0;
  return Math.round(between(5_600, 10_900) * weekdayFactor(date) + workoutLoad);
}

function hourlyFor(date: IsoDate, steps: number): HourlySample[] {
  const isToday = date === MOCK_TODAY;
  const lastHour = isToday ? Math.floor(NOW_MINUTES / 60) : 23;
  const resting = NIGHTS.get(date)?.restingHr?.avg ?? 55;
  const workout = WORKOUT_PLAN.find((plan) => plan.date === date);
  const shares = HOUR_SHAPE.map((share) => share * between(0.72, 1.28));
  const shareTotal = shares.reduce((sum, value) => sum + value, 0);
  const samples: HourlySample[] = [];
  for (let hour = 0; hour <= lastHour; hour += 1) {
    const hourSteps = Math.max(0, Math.round((steps * shares[hour]) / shareTotal));
    const isWorkoutHour = workout ? hour === workout.hour : false;
    const heartRate = clamp(
      Math.round(resting + 2 + (isWorkoutHour ? 58 : hourSteps > 320 ? 21 : hourSteps > 90 ? 9 : 1) + between(-4, 4)),
      45,
      174,
    );
    samples.push({
      hour,
      steps: hourSteps,
      kcal: roundFor(hourSteps * 0.042, 0),
      distanceMeters: Math.round(hourSteps * 0.72),
      heartRate,
      stress: clamp(Math.round(20 + hourSteps / 22 + between(-6, 8)), 9, 82),
      spo2: Math.round(clamp(between(95, 99), 94, 99)),
    });
  }
  return samples;
}

function buildDay(date: IsoDate): GeneratedDay {
  const plannedSteps = daySteps(date);
  const hourly = hourlyFor(date, plannedSteps);
  const steps = hourly.reduce((sum, hour) => sum + (hour.steps ?? 0), 0);
  const kcal = hourly.reduce((sum, hour) => sum + (hour.kcal ?? 0), 0);
  const distanceMeters = hourly.reduce((sum, hour) => sum + (hour.distanceMeters ?? 0), 0);
  const hrValues = hourly.map((hour) => hour.heartRate ?? 0).filter((value) => value > 0);
  const night = NIGHTS.get(date);
  const resting = night?.restingHr?.avg ?? Math.round(between(52, 58));
  return {
    date,
    steps,
    kcal,
    distanceMeters,
    stepsRecorded: true,
    kcalRecorded: true,
    distanceRecorded: true,
    heartRateAvg: Math.round(hrValues.reduce((sum, value) => sum + value, 0) / Math.max(1, hrValues.length)),
    restingHeartRate: resting,
    stressAvg: Math.round(
      hourly.reduce((sum, hour) => sum + (hour.stress ?? 0), 0) / Math.max(1, hourly.length),
    ),
    spo2Avg: Math.round(
      hourly.reduce((sum, hour) => sum + (hour.spo2 ?? 0), 0) / Math.max(1, hourly.length),
    ),
    sleepScore: night?.score ?? null,
    hourly,
    confidence: date === MOCK_TODAY ? "partial" : "full",
  };
}

const GENERATED = new Map<IsoDate, GeneratedDay>(DAYS.map((date) => [date, buildDay(date)]));
const DAY_METRICS: DayMetric[] = [...GENERATED.values()].map((day) => ({
  date: day.date,
  steps: day.steps,
  kcal: day.kcal,
  distanceMeters: day.distanceMeters,
  stepsRecorded: day.stepsRecorded,
  kcalRecorded: day.kcalRecorded,
  distanceRecorded: day.distanceRecorded,
  heartRateAvg: day.heartRateAvg,
  restingHeartRate: day.restingHeartRate,
  stressAvg: day.stressAvg,
  spo2Avg: day.spo2Avg,
  sleepScore: day.sleepScore,
}));

/* ----------------------------------------------------------------- workouts */

const KIND_LABELS: Record<WorkoutKind, string> = {
  running: "Running",
  trailRun: "Trail run",
  indoorRun: "Indoor run",
  walking: "Walking",
  hiking: "Hiking",
  cycling: "Cycling",
  indoorCycle: "Indoor cycling",
  poolSwim: "Pool swim",
  openWaterSwim: "Open-water swim",
  strengthTraining: "Strength training",
  yoga: "Yoga",
  hiit: "HIIT",
  rowingMachine: "Rowing machine",
  elliptical: "Elliptical",
  unknown: "Unknown",
};

const DISTANCE_KINDS = new Set<WorkoutKind>([
  "running",
  "trailRun",
  "indoorRun",
  "walking",
  "hiking",
  "cycling",
  "indoorCycle",
  "poolSwim",
  "openWaterSwim",
  "rowingMachine",
  "elliptical",
]);

const OUTDOOR_KINDS = new Set<WorkoutKind>(["running", "trailRun", "walking", "hiking", "cycling"]);

function makeSamples(
  durationSeconds: number,
  kind: WorkoutKind,
  distanceMeters: number,
  seedFactor: number,
): WorkoutSample[] {
  const interval = 5;
  const count = Math.ceil(durationSeconds / interval);
  const samples: WorkoutSample[] = [];
  const baseSpeed = distanceMeters > 0 ? distanceMeters / durationSeconds : 0;
  const hasSpeed = DISTANCE_KINDS.has(kind);
  const isRun = kind === "running" || kind === "trailRun" || kind === "indoorRun";
  const baseHr =
    (isRun ? 140 : kind === "cycling" ? 128 : kind === "hiking" ? 118 : 104) +
    Math.round(Math.sin(seedFactor * 2.3) * 9);
  let altitude = 34 + seedFactor * 6;
  for (let index = 0; index < count; index += 1) {
    const t = index * interval;
    const progress = index / Math.max(1, count - 1);
    const warmup = clamp(progress / 0.15, 0, 1);
    const terrain = hasSpeed ? 1 + 0.13 * Math.sin(progress * Math.PI * 5 + seedFactor) : 0;
    const speed = hasSpeed
      ? Math.max(0.05, baseSpeed * terrain * (0.72 + 0.32 * warmup))
      : null;
    altitude += hasSpeed && OUTDOOR_KINDS.has(kind) ? Math.sin(progress * Math.PI * 4) * 0.14 : 0;
    samples.push({
      t,
      heartRate: clamp(Math.round(baseHr * (0.82 + 0.26 * warmup) + Math.sin(progress * 9) * 6), 62, 176),
      speedMps: speed === null ? null : roundFor(speed, 2),
      altitudeMeters: DISTANCE_KINDS.has(kind) ? roundFor(altitude, 1) : null,
      cadence: isRun ? Math.round(168 + 8 * Math.sin(progress * 7)) : null,
    });
  }

  // Make the speed series integrate to the summary's distance, so split distances and the
  // workout's own total agree to the metre.
  if (hasSpeed && distanceMeters > 0) {
    const integrated = samples.reduce((sum, sample) => sum + (sample.speedMps ?? 0), 0) * interval;
    const factor = integrated > 0 ? distanceMeters / integrated : 1;
    for (const sample of samples) {
      if (sample.speedMps !== null) sample.speedMps = Math.round(sample.speedMps * factor * 1000) / 1000;
    }
  }
  return samples;
}

interface BuiltWorkout {
  summary: WorkoutSummary;
  detail: WorkoutDetail;
  date: IsoDate;
}

function buildWorkouts(): BuiltWorkout[] {
  const built: BuiltWorkout[] = [];
  WORKOUT_PLAN.forEach((plan, index) => {
    const isRun = plan.kind === "running" || plan.kind === "trailRun" || plan.kind === "indoorRun";
    const isDistance = DISTANCE_KINDS.has(plan.kind);
    const distanceMeters = Math.round(plan.distance * 1000);
    const speedBase = isRun
      ? between(2.35, 3.05)
      : plan.kind === "cycling" || plan.kind === "indoorCycle"
        ? between(5.2, 7.4)
        : plan.kind === "hiking"
          ? between(0.9, 1.35)
          : between(1.1, 1.55);
    const durationSeconds = isDistance
      ? Math.round(distanceMeters / speedBase)
      : Math.round(between(24, 58) * 60);
    const samples = makeSamples(durationSeconds, plan.kind, distanceMeters, index * 0.3);
    const hrValues = samples.map((sample) => sample.heartRate ?? 0).filter((value) => value > 0);
    const avg = Math.round(hrValues.reduce((sum, value) => sum + value, 0) / Math.max(1, hrValues.length));
    const max = Math.max(...hrValues);
    const min = Math.min(...hrValues);
    const maxMet = isRun ? Math.round(between(620_000, 1_010_000)) : Math.round(between(320_000, 620_000));
    const vo2 = Math.round(((maxMet * 3.5) / 65_536) * 100) / 100;
    const kcal = Math.round((isRun ? 11.2 : isDistance ? 7.4 : 5.1) * (durationSeconds / 60));
    const startMinutes = plan.hour * 60 + plan.minute;
    const start = instantOf(plan.date, startMinutes);
    const id = `w-${1_840 - index}`;
    const zones: HrZone[] = [];
    const splits = isDistance ? buildSplits(samples) : [];
    const hasRoute = OUTDOOR_KINDS.has(plan.kind);
    const route: GeoPoint[] = hasRoute
      ? samples
          .filter((_, sampleIndex) => sampleIndex % 6 === 0)
          .map((sample, routeIndex, all) => {
            const progress = routeIndex / Math.max(1, all.length - 1);
            const lat = 52.5145 + Math.sin(progress * Math.PI * 2) * 0.0068;
            const lon = 13.3501 + Math.cos(progress * Math.PI * 2) * 0.0102 + progress * 0.004;
            return { lat, lon, t: sample.t };
          })
      : [];
    const summary: WorkoutSummary = {
      id,
      number: 1_840 - index,
      kind: plan.kind,
      kindLabel: KIND_LABELS[plan.kind],
      start,
      durationSeconds,
      distanceMeters,
      kcal,
      avgHeartRate: avg,
      maxHeartRate: max,
      minHeartRate: min,
      paceSecondsPerKm:
        isDistance && distanceMeters > 0 ? Math.round(durationSeconds / (distanceMeters / 1000)) : null,
      vo2Max: vo2,
      maxMet,
      load: Math.round(between(34, 132)),
      aerobicTe: roundFor(between(1.8, 4.6), 1),
      anaerobicTe: roundFor(between(0, 2.4), 1),
      hasRoute,
    };
    const altitudes = samples
      .map((sample) => sample.altitudeMeters)
      .filter((value): value is number => value !== null);
    let gain = 0;
    let loss = 0;
    for (let altitudeIndex = 1; altitudeIndex < altitudes.length; altitudeIndex += 1) {
      const delta = altitudes[altitudeIndex] - altitudes[altitudeIndex - 1];
      if (delta > 0) gain += delta;
      else loss -= delta;
    }
    const detail: WorkoutDetail = {
      ...summary,
      splits,
      zones,
      samples,
      route,
      sections: splits.slice(0, 6).map((split) => ({
        index: split.index,
        label: `Km ${split.index}`,
        seconds: split.seconds,
        distanceMeters: split.distanceMeters,
        avgHeartRate: split.avgHeartRate,
      })),
      elevation:
        altitudes.length > 1
          ? {
              gainMeters: Math.round(gain),
              lossMeters: Math.round(loss),
              minMeters: Math.round(Math.min(...altitudes)),
              maxMeters: Math.round(Math.max(...altitudes)),
            }
          : null,
      vo2MaxBaseline: null,
      hrMaxBaseline: null,
      notes:
        plan.kind === "poolSwim"
          ? ["Pool length and stroke counts are part of the workout summary."]
          : [],
    };
    built.push({ summary, detail, date: plan.date });
  });
  const highest = Math.max(
    0,
    ...built.map((workout) => workout.summary.maxHeartRate ?? 0),
  );
  for (const workout of built) {
    // Compare like with like: the median VO₂max of the same kind, never of a yoga session.
    const peers = built
      .filter((peer) => peer.summary.kind === workout.summary.kind && peer.summary.vo2Max !== null)
      .map((peer) => peer.summary.vo2Max as number)
      .sort((a, b) => a - b);
    workout.detail.vo2MaxBaseline = peers.length > 0 ? peers[Math.floor(peers.length / 2)] : null;
    workout.detail.hrMaxBaseline = highest > 0 ? highest : null;
    workout.detail.zones = buildZones(workout.detail.samples, {
      maxHeartRate: highest > 0 ? highest : (workout.summary.maxHeartRate ?? 180),
      restingHeartRate: 54,
      intervalSeconds: 5,
    });
  }
  return built;
}

const WORKOUTS = buildWorkouts().sort((a, b) => b.summary.start.localeCompare(a.summary.start));

/* -------------------------------------------------------------- day detail */

function detailLevel(score: number): "low" | "normal" | "high" {
  return score < 30 ? "low" : score < 60 ? "normal" : "high";
}

/** A date-seeded generator, so adding the detail read never shifts the shared mock's series. */
function detailRandom(date: IsoDate): () => number {
  let seed = 0x5eed_1234;
  for (const character of date) seed = (Math.imul(seed, 31) + character.charCodeAt(0)) >>> 0;
  return mulberry32(seed);
}

function minuteFromInstant(date: IsoDate, instant: string): number {
  return Math.round((Date.parse(instant) - Date.parse(isoAt(date, 0))) / 60_000);
}

/**
 * The mock day that demonstrates the workout gap fill.
 *
 * Its daily minute grid has no heart rate or steps inside the workout, as if the watch kept the
 * session in its workout store only; the fill then draws the workout samples in the charts.
 */
const WORKOUT_FILL_DATE = addDays(MOCK_TODAY, -1);

/** The day's stored workout samples, bucketed into per-minute heart rate, steps and kcal. */
function workoutMinutesFor(date: IsoDate): DayDetailWorkoutMinute[] {
  const dayStart = Date.parse(isoAt(date, 0));
  const byMinute = new Map<number, { heart: number[]; steps: number[] }>();
  for (const workout of WORKOUTS) {
    if (isoDateOf(workout.summary.start) !== date) continue;
    const start = Date.parse(workout.summary.start);
    for (const sample of workout.detail.samples) {
      const index = Math.floor((start + sample.t * 1_000 - dayStart) / 60_000);
      if (index < 0 || index >= 24 * 60) continue;
      const bucket = byMinute.get(index) ?? { heart: [], steps: [] };
      if (sample.heartRate !== null && sample.heartRate > 0) bucket.heart.push(sample.heartRate);
      if (sample.cadence !== null && sample.cadence > 0) bucket.steps.push(sample.cadence);
      byMinute.set(index, bucket);
    }
  }
  const mean = (values: number[]) =>
    values.length === 0
      ? null
      : Math.round(values.reduce((sum, value) => sum + value, 0) / values.length);
  return [...byMinute.entries()]
    .sort(([left], [right]) => left - right)
    .map(([index, bucket]) => {
      const workout = WORKOUTS.find(
        (entry) =>
          isoDateOf(entry.summary.start) === date &&
          index >= minuteFromInstant(date, entry.summary.start) &&
          index <
            minuteFromInstant(date, entry.summary.start) +
              Math.ceil(entry.summary.durationSeconds / 60),
      );
      const kcal =
        workout && workout.summary.durationSeconds > 0
          ? Math.max(
              1,
              Math.round(
                workout.summary.kcal / Math.max(1, workout.summary.durationSeconds / 60),
              ),
            )
          : null;
      return {
        ts: instantOf(date, index),
        heartRate: mean(bucket.heart),
        steps: mean(bucket.steps),
        kcal,
      };
    });
}

/**
 * A plausible minute grid for a generated mock day.
 *
 * Steps and calories keep each hour's existing total, while a share of the minutes are simply
 * absent (the watch's own gaps). Heart rate is present on most active minutes, resting rate only
 * around sleep and quiet time, and SpO₂ only on a handful, so every metric can be inspected with
 * its natural density.
 */
function buildDayDetail(date: IsoDate): DayDetail {
  const rand = detailRandom(date);
  const day = GENERATED.get(date);
  const minutes: DayDetailMinute[] = [];
  const stress: DayDetailStress[] = [];

  const workoutSpans = WORKOUTS.filter(
    (workout) => isoDateOf(workout.summary.start) === date,
  ).map((workout) => {
    const start = minuteFromInstant(date, workout.summary.start);
    return { start, end: start + workout.summary.durationSeconds / 60 };
  });

  if (day) {
    for (const hour of day.hourly) {
      const steps = hour.steps ?? 0;
      const kcal = hour.kcal ?? 0;
      const distance = hour.distanceMeters ?? 0;
      const hourStart = hour.hour * 60;
      const occupancy = steps > 0 ? 0.9 : 0.12;
      const slots: number[] = [];
      for (let minute = 0; minute < 60; minute += 1) {
        if (rand() < occupancy) slots.push(minute);
      }
      if (steps > 0 && slots.length === 0) slots.push(Math.floor(rand() * 60));
      if (slots.length === 0) continue;

      const weights = slots.map(() => 0.35 + rand());
      const totalWeight = weights.reduce((sum, weight) => sum + weight, 0) || 1;
      let assignedSteps = 0;
      let assignedKcal = 0;
      let assignedDistance = 0;
      slots.forEach((minute, index) => {
        const last = index === slots.length - 1;
        const stepValue = last
          ? Math.max(0, steps - assignedSteps)
          : Math.max(0, Math.round((steps * weights[index]) / totalWeight));
        assignedSteps += stepValue;
        const kcalValue = last
          ? Math.max(0, kcal - assignedKcal)
          : Math.max(0, Math.round((kcal * weights[index]) / totalWeight));
        assignedKcal += kcalValue;
        const distanceValue = last
          ? Math.max(0, distance - assignedDistance)
          : Math.max(0, Math.round((distance * weights[index]) / totalWeight));
        assignedDistance += distanceValue;

        const minuteOfDay = hourStart + minute;
        const inWorkout = workoutSpans.some(
          (span) => minuteOfDay >= span.start && minuteOfDay < span.end,
        );
        const heartRate =
          hour.heartRate !== null && (inWorkout || rand() < 0.92)
            ? clamp(Math.round(hour.heartRate + (rand() - 0.5) * 12), 45, 190)
            : null;
        const resting =
          day.restingHeartRate !== null &&
          ((hour.hour < 7 && rand() < 0.35) || (heartRate !== null && rand() < 0.05))
            ? clamp(Math.round(day.restingHeartRate + (rand() - 0.5) * 4), 40, 80)
            : null;
        const spo2 =
          hour.spo2 !== null && rand() < 0.16
            ? clamp(Math.round(hour.spo2 + (rand() - 0.5) * 2), 94, 100)
            : null;
        minutes.push({
          ts: instantOf(date, minuteOfDay),
          steps: stepValue,
          kcal: kcalValue,
          distanceMeters: distanceValue,
          heartRate,
          spo2,
          restingHeartRate: resting,
        });
      });

      if (hour.stress !== null && rand() > 0.18) {
        let cursor = hourStart + Math.round(rand() * 18);
        while (cursor < hourStart + 60) {
          const length = 10 + Math.round(rand() * 26);
          const score = clamp(Math.round(hour.stress + (rand() - 0.5) * 18), 5, 95);
          stress.push({
            startTs: instantOf(date, cursor),
            endTs: instantOf(date, Math.min(hourStart + 60, cursor + length)),
            score,
            level: detailLevel(score),
            clipped: false,
          });
          cursor += length + 8 + Math.round(rand() * 16);
        }
      }
    }

    // A quiet interval that began the previous evening and crossed midnight.
    const overnight = 16 + Math.round(rand() * 8);
    stress.unshift({
      startTs: instantOf(date, -20),
      endTs: instantOf(date, 12 + Math.round(rand() * 10)),
      score: overnight,
      level: detailLevel(overnight),
      clipped: true,
    });
  }

  const workouts: DayDetailWorkout[] = WORKOUTS.filter(
    (workout) => isoDateOf(workout.summary.start) === date,
  ).map((workout) => {
    const started = Date.parse(workout.summary.start);
    const dayStart = Date.parse(isoAt(date, 0));
    return {
      id: workout.summary.id,
      kind: workout.summary.kind,
      kindLabel: workout.summary.kindLabel,
      startTs: toLocalIso(Math.max(started, dayStart)),
      endTs: toLocalIso(
        Math.min(started + workout.summary.durationSeconds * 1_000, dayStart + 86_400_000),
      ),
      durationSeconds: workout.summary.durationSeconds,
      distanceMeters: workout.summary.distanceMeters,
      kcal: workout.summary.kcal,
    };
  });

  // The night that woke on this morning is the one the day view explains; the watch's own
  // dictionary key is the evening the night began.
  const sleep = NIGHTS.get(addDays(date, -1)) ?? NIGHTS.get(date) ?? null;

  // One day keeps its workout in the workout store only, so the fill is visible.
  if (date === WORKOUT_FILL_DATE) {
    for (const minute of minutes) {
      const clock = minuteFromInstant(date, minute.ts);
      if (workoutSpans.some((span) => clock >= span.start && clock < span.end)) {
        minute.heartRate = null;
        minute.steps = null;
      }
    }
  }

  return { date, minutes, stress, sleep, workouts, workoutMinutes: workoutMinutesFor(date) };
}

function workoutFallback(date: IsoDate): WorkoutSummary {
  return {
    id: `w-${date}`,
    number: 0,
    kind: "unknown",
    kindLabel: "Unknown",
    start: isoAt(date, 8),
    durationSeconds: 0,
    distanceMeters: 0,
    kcal: 0,
    avgHeartRate: null,
    maxHeartRate: null,
    minHeartRate: null,
    paceSecondsPerKm: null,
    vo2Max: null,
    maxMet: null,
    load: null,
    aerobicTe: null,
    anaerobicTe: null,
    hasRoute: false,
  };
}

/* ------------------------------------------------------------------- device */

const ALARMS: AlarmInfo[] = [
  { index: 0, enabled: true, hour: 6, minute: 45, repeatDays: [], name: "Weekdays" },
  { index: 1, enabled: false, hour: 8, minute: 10, repeatDays: [], name: "Weekend" },
];

const WATCH_SETTINGS: WatchSettingGroup[] = [
  {
    id: "alarms",
    title: "Alarms",
    description: "Read from the alarms stored on the watch.",
    rows: [
      { label: "Alarm 1", value: "06:45, on" },
      { label: "Alarm 2", value: "08:10, off" },
      { label: "Repeat days", value: "Not set on either alarm" },
      { label: "Smart alarm", value: "Not available on this watch" },
    ],
  },
  {
    id: "display",
    title: "Display and watchface",
    description: "The face the watch marks as current.",
    rows: [
      { label: "Watchface", value: "Digital grid" },
      { label: "Installed faces", value: "18 of 19 slots used" },
      { label: "Screen", value: "408 × 480, 1.82 in" },
      { label: "Brightness", value: "Not readable from this watch" },
    ],
  },
  {
    id: "sleep",
    title: "Sleep and sensors",
    description: "What the watch reports; thresholds cannot be read.",
    rows: [
      { label: "Sleep stages", value: "On" },
      { label: "Bedtime recorded", value: "On" },
      { label: "Blood oxygen", value: "Spot readings only" },
      { label: "Skin temperature", value: "Not measured by this watch" },
    ],
  },
  {
    id: "apps",
    title: "Apps and contacts",
    description: "On-watch storage, not the phone's library. Music has its own screen.",
    rows: [
      { label: "Apps", value: "Calendar, Weather" },
      { label: "Contacts", value: "Not supported by this watch" },
    ],
  },
];

/** Stored music for the Music screen; the tracks and playlists are invented. */
const MUSIC: MusicLibrary = {
  tracks: [
    { index: 0, title: "Glass Harbour", artist: "Neon Ferry", file: "glass_harbour.mp3" },
    { index: 1, title: "Low Tide", artist: "Neon Ferry", file: "low_tide.mp3" },
    { index: 2, title: "Paper Lanterns", artist: "Field Notes", file: "paper_lanterns.mp3" },
    { index: 3, title: "Northbound", artist: "Field Notes", file: "northbound.mp3" },
  ],
  playlists: [
    { id: 1, name: "Morning", tracks: 2 },
    { id: 2, name: "Long run", tracks: 3 },
  ],
  formats: ["mp3", "wav", "aac", "sbc"],
  maxTracks: 200,
  availableSpaceMb: 4_198,
  frameCount: 4,
  synced: true,
  readAt: MOCK_NOW,
};

/**
 * A local, network-free cover for the browser mock.
 *
 * The SVG is inlined as a data URI, so rows exercise the real `<img>` path (lazy loading,
 * `object-fit`, the error fallback) without a request leaving the loopback page.
 */
function mockCover(initials: string, background: string, foreground = "#f7f5ef"): string {
  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="120" height="120" viewBox="0 0 120 120">` +
    `<rect width="120" height="120" fill="${background}"/>` +
    `<text x="60" y="69" text-anchor="middle" font-family="sans-serif" font-size="34" ` +
    `font-weight="600" fill="${foreground}">${initials}</text></svg>`;
  return `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
}

/**
 * Synthetic Pocket Casts data for the mock data source.
 *
 * These are example show names and UUID-shaped ids, not a real account. Sizes are plausible
 * episode sizes so the transfer estimate and the fit checks show real numbers. `m4a` is deliberate:
 * the mock watch accepts mp3, wav, aac and sbc, so that row demonstrates a refusal.
 */
const PROVIDER_PODCASTS: ProviderItem[] = [
  {
    id: "11111111-1111-4111-8111-111111111111",
    title: "The Synthetic Signal",
    url: "",
    artist: "Example Studio",
    durationSeconds: null,
    sizeBytes: null,
    format: null,
    publishedAt: null,
    podcastId: null,
    imageUrl: mockCover("SS", "#3d6b8a"),
  },
  {
    id: "22222222-2222-4222-8222-222222222222",
    title: "Demo Harbour",
    url: "",
    artist: "Sample Audio Co.",
    durationSeconds: null,
    sizeBytes: null,
    format: null,
    publishedAt: null,
    podcastId: null,
    imageUrl: mockCover("DH", "#8a5a3d"),
  },
];

const PROVIDER_UP_NEXT: ProviderItem[] = [
  {
    id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1",
    title: "A one-second silence",
    url: "https://publisher.example/audio/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa1.mp3",
    artist: "The Synthetic Signal",
    durationSeconds: 42,
    sizeBytes: 780_000,
    format: "mp3",
    publishedAt: "2026-11-21T09:00:00Z",
    podcastId: "11111111-1111-4111-8111-111111111111",
    imageUrl: mockCover("SS", "#3d6b8a"),
  },
  {
    id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2",
    title: "Two minutes about demo data",
    url: "https://publisher.example/audio/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa2.mp3",
    artist: "The Synthetic Signal",
    durationSeconds: 120,
    sizeBytes: 2_100_000,
    format: "mp3",
    publishedAt: "2026-11-20T09:00:00Z",
    podcastId: "11111111-1111-4111-8111-111111111111",
    imageUrl: mockCover("SS", "#3d6b8a"),
  },
  {
    id: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb1",
    title: "Harbour lights",
    url: "https://publisher.example/audio/bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb1.mp3",
    artist: "Demo Harbour",
    durationSeconds: 95,
    sizeBytes: 1_540_000,
    format: "m4a",
    publishedAt: "2026-11-19T09:00:00Z",
    podcastId: "22222222-2222-4222-8222-222222222222",
    imageUrl: mockCover("DH", "#8a5a3d"),
  },
];

const PROVIDER_NEW_RELEASES: ProviderItem[] = [
  {
    id: "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa3",
    title: "Why fixtures beat live calls",
    url: "https://publisher.example/audio/aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaa3.mp3",
    artist: "The Synthetic Signal",
    durationSeconds: 180,
    sizeBytes: 3_200_000,
    format: "mp3",
    publishedAt: "2026-11-22T09:00:00Z",
    podcastId: "11111111-1111-4111-8111-111111111111",
    imageUrl: mockCover("SS", "#3d6b8a"),
  },
  {
    id: "bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb2",
    title: "The quiet pier",
    url: "https://publisher.example/audio/bbbbbbbb-bbbb-4bbb-8bbb-bbbbbbbbbbb2.mp3",
    artist: "Demo Harbour",
    durationSeconds: 150,
    sizeBytes: 2_600_000,
    format: "aac",
    publishedAt: "2026-11-22T08:00:00Z",
    podcastId: "22222222-2222-4222-8222-222222222222",
    imageUrl: mockCover("DH", "#8a5a3d"),
  },
];

const PROVIDER_EPISODES: Record<string, ProviderItem[]> = {
  "11111111-1111-4111-8111-111111111111": PROVIDER_UP_NEXT.filter(
    (item) => item.artist === "The Synthetic Signal",
  ).concat(
    PROVIDER_NEW_RELEASES.filter((item) => item.artist === "The Synthetic Signal"),
  ),
  "22222222-2222-4222-8222-222222222222": PROVIDER_UP_NEXT.filter(
    (item) => item.artist === "Demo Harbour",
  ).concat(PROVIDER_NEW_RELEASES.filter((item) => item.artist === "Demo Harbour")),
};

/** The demo manual playlist. */
const PROVIDER_PLAYLIST_MANUAL = "cccccccc-cccc-4ccc-8ccc-ccccccccccc1";
/** The demo smart playlist. */
const PROVIDER_PLAYLIST_SMART = "cccccccc-cccc-4ccc-8ccc-ccccccccccc2";

const PROVIDER_PLAYLISTS: ProviderPlaylist[] = [
  {
    id: PROVIDER_PLAYLIST_MANUAL,
    title: "Demo commute",
    kind: "manual",
    episodeCount: 2,
    ignoredRules: false,
  },
  {
    id: PROVIDER_PLAYLIST_SMART,
    title: "Short unplayed episodes",
    kind: "smart",
    episodeCount: null,
    ignoredRules: true,
  },
];

const PROVIDER_PLAYLIST_EPISODES: Record<string, ProviderItem[]> = {
  [PROVIDER_PLAYLIST_MANUAL]: [PROVIDER_UP_NEXT[0], PROVIDER_UP_NEXT[2]],
  [PROVIDER_PLAYLIST_SMART]: [PROVIDER_UP_NEXT[1], PROVIDER_NEW_RELEASES[1]],
};

/** Archived ids the demo account has hidden until Undo restores them. */
const mockArchivedEpisodes = new Set<string>();

function withoutArchived(items: ProviderItem[]): ProviderItem[] {
  return items.filter((item) => !mockArchivedEpisodes.has(item.id));
}

/** The mock's mutable copy, so `?mock=normal` demonstrates a delete like the app does. */
let mockMusic: MusicLibrary = {
  ...MUSIC,
  tracks: MUSIC.tracks.map((track) => ({ ...track })),
  playlists: MUSIC.playlists.map((playlist) => ({ ...playlist })),
};

const DEVICE: DeviceInfo = {
  deviceId: "dev-fit4-01",
  productModel: "Watch Fit 4",
  firmware: "20.0.0.58(C00M01)",
  hardware: "FT4-A",
  packageName: "com.huawei.health.watch.fit4",
  region: "Europe",
  serialMasked: "FF:FF:FF:xx:xx:xx",
  batteryPercent: 93,
  charging: false,
  serviceCount: 27,
  watchfaces: [
    {
      name: "Digital grid",
      fileName: "face_013.hwt",
      current: true,
      active: true,
      version: "2.10.5",
      factory: true,
      editable: false,
      photo: false,
      video: false,
      trial: false,
      kaleidoscope: false,
      kind: "factory",
    },
    {
      name: "Orbit",
      fileName: "face_021.hwt",
      current: false,
      active: false,
      version: "2.6.11",
      factory: true,
      editable: false,
      photo: false,
      video: false,
      trial: false,
      kaleidoscope: false,
      kind: "factory",
    },
    {
      name: "Tide",
      fileName: "face_064.hwt",
      current: false,
      active: false,
      version: "2.4.11",
      factory: true,
      editable: true,
      photo: false,
      video: false,
      trial: false,
      kaleidoscope: false,
      kind: "editable",
    },
    {
      name: "Street photo",
      fileName: "face_113.hwt",
      current: false,
      active: false,
      version: "2.3.10",
      factory: true,
      editable: true,
      photo: true,
      video: false,
      trial: false,
      kaleidoscope: false,
      kind: "photo",
    },
    {
      name: "Pulse",
      fileName: "face_148.hwt",
      current: false,
      active: false,
      version: "2.3.8",
      factory: true,
      editable: true,
      photo: false,
      video: false,
      trial: false,
      kaleidoscope: false,
      kind: "editable",
    },
    {
      name: "Film loop",
      fileName: "face_207.hwt",
      current: false,
      active: false,
      version: "2.1.7",
      factory: false,
      editable: false,
      photo: false,
      video: true,
      trial: false,
      kaleidoscope: false,
      kind: "video",
    },
    {
      name: "Trial bloom",
      fileName: "face_221.hwt",
      current: false,
      active: false,
      version: "2.1.1",
      factory: false,
      editable: false,
      photo: false,
      video: false,
      trial: true,
      kaleidoscope: false,
      kind: "trial",
    },
    {
      name: "Kaleido",
      fileName: "face_250.hwt",
      current: false,
      active: false,
      version: "2.3.21",
      factory: false,
      editable: false,
      photo: false,
      video: false,
      trial: false,
      kaleidoscope: true,
      kind: "other",
    },
  ],
  apps: [
    { name: "Calendar", version: "1.0.4", sizeKb: 212 },
    { name: "Weather", version: "2.3.1", sizeKb: 486 },
  ],
  music: { tracks: 4, playlists: MUSIC.playlists, availableSpaceMb: 4_198 },
  contacts: { supported: false, capacity: null },
  alarms: ALARMS,
  smartAlarmSupported: false,
  wearStatus: "On the wrist, paired 4 minutes ago",
  settings: WATCH_SETTINGS,
  readAt: MOCK_NOW,
};

const CAPABILITIES: CapabilityReport = {
  readAt: MOCK_NOW,
  rows: [
    { id: "activity", label: "Activity", gate: "service 0x07", status: "supported", note: "Per-minute steps, heart rate and SpO₂." },
    { id: "sleep", label: "Sleep", gate: "0x07 / dictionary 700013", status: "supported", note: "TruSleep dictionary stages 1–5." },
    { id: "workouts", label: "Workouts", gate: "service 0x17", status: "supported", note: "Summaries, samples, pace, sections; newSteps on." },
    { id: "workout-samples", label: "Workout samples", gate: "17/15 bit 0x02", status: "supported", note: "Sent as 06 = 1 in 17/0A." },
    { id: "files", label: "Files", gate: "07/16, 20/09, bit 106", status: "supported", note: "GPS and PDR parse; the stress file version is unparsed." },
    { id: "device", label: "Device information", gate: "service 0x01", status: "supported", note: "01/07 and 01/08 must be encrypted." },
    { id: "alarms", label: "Alarms", gate: "08/03", status: "supported", note: "Smart alarm is not advertised." },
    { id: "watchfaces", label: "Watchfaces", gate: "27/01, 27/02", status: "supported", note: "19 installed, names read with 27/06." },
    { id: "apps", label: "Apps", gate: "2A/03, 2A/06", status: "supported", note: "Two applications installed." },
    { id: "music", label: "Music", gate: "25/04, 25/05", status: "supported", note: "Nothing stored on the watch." },
    { id: "contacts", label: "Contacts", gate: "service 0x03", status: "not-supported", note: "0x03 is absent from the service list." },
    { id: "ecg", label: "ECG", gate: "expanded bit 106", status: "not-supported", note: "Bit 106 is clear on this unit." },
    { id: "temperature", label: "Skin temperature", gate: "expanded bit 29", status: "not-supported", note: "Bit 29 is clear on this unit." },
    { id: "hrv", label: "Heart-rate variability", gate: "expanded bit 235", status: "not-verified", note: "Acknowledged, but the dictionary returned no data." },
    { id: "emotion", label: "Emotion", gate: "expanded bit 206", status: "not-verified", note: "Acknowledged, but the dictionary returned no data." },
    { id: "sleep-apnea", label: "Sleep apnea", gate: "expanded bit 107", status: "not-verified", note: "Acknowledged, but the dictionary returned no data." },
    { id: "dictionary-sleep-sync", label: "Dictionary sleep sync", gate: "expanded bit 143", status: "not-verified", note: "Advertised; the files area uses this bit for the TruSleep dictionary." },
    { id: "bed-time-support", label: "Bed-time support", gate: "expanded bit 199", status: "not-verified", note: "Advertised; the files area uses this bit for sleep stage timing." },
    { id: "arrhythmia", label: "Arrhythmia", gate: "bits 113 / 168 / 255", status: "not-verified", note: "Advertised, not read by any command yet." },
    { id: "dual-rfcomm", label: "Dual RFCOMM channel", gate: "expanded bit 56", status: "not-supported", note: "2C answers on the main channel only." },
  ],
  services: [
    { id: "0x01", name: "device", commands: 12 },
    { id: "0x07", name: "fitness", commands: 9 },
    { id: "0x08", name: "alarms", commands: 4 },
    { id: "0x17", name: "workouts", commands: 8 },
    { id: "0x27", name: "watchfaces", commands: 4 },
    { id: "0x2A", name: "apps", commands: 5 },
    { id: "0x34", name: "p2p dictionary", commands: 3 },
  ],
  expandedBits: [
    { bit: 107, name: "sleep apnea", set: true },
    { bit: 143, name: "dictionary sleep sync", set: true },
    { bit: 199, name: "bed-time support", set: true },
    { bit: 206, name: "emotion", set: true },
    { bit: 235, name: "HRV", set: true },
    { bit: 29, name: "skin temperature", set: false },
    { bit: 106, name: "ECG", set: false },
  ],
};

const AREA_LABELS: Record<AreaId, string> = {
  device: "Device",
  activity: "Activity",
  sleep: "Sleep",
  workouts: "Workouts",
  alarms: "Alarms",
  watchfaces: "Watchfaces",
  apps: "Apps",
  music: "Music",
  files: "Files",
  p2p: "P2P dictionary",
};

/* ---------------------------------------------------------------- sync + log */

function areaRows(states: { area: AreaId; state: AreaProgress["state"]; records: number | null; message?: string }[]): AreaProgress[] {
  return states.map((entry) => ({
    area: entry.area,
    label: AREA_LABELS[entry.area],
    state: entry.state,
    records: entry.records,
    message: entry.message ?? null,
  }));
}

const SYNC_LOG: SyncRun[] = [
  {
    id: "sync-2201",
    startedAt: "2026-11-22T16:30:00+01:00",
    finishedAt: "2026-11-22T16:32:04+01:00",
    ok: true,
    trigger: "manual",
    deviceName: "Watch Fit 4",
    records: 312,
    durationMs: 124_000,
    note: null,
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 146 },
      { area: "sleep", state: "done", records: 1 },
      { area: "workouts", state: "done", records: 1 },
      { area: "music", state: "done", records: 4 },
      { area: "files", state: "done", records: 163 },
      { area: "p2p", state: "done", records: 0 },
    ]),
  },
  {
    id: "sync-2154",
    startedAt: "2026-11-22T07:40:00+01:00",
    finishedAt: "2026-11-22T07:44:12+01:00",
    ok: false,
    trigger: "scheduled",
    deviceName: "Watch Fit 4",
    records: 288,
    durationMs: 252_000,
    note: "The detailed sleep file had no new night; the night came from the start and end times.",
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 143 },
      { area: "sleep", state: "done", records: 1 },
      { area: "workouts", state: "done", records: 1 },
      { area: "files", state: "failed", records: 143, message: "The watch stopped answering after 3 blocks" },
      { area: "p2p", state: "skipped", records: 0, message: "Nothing new to read" },
    ]),
  },
  {
    id: "sync-2103",
    startedAt: "2026-11-21T21:12:00+01:00",
    finishedAt: "2026-11-21T21:16:40+01:00",
    ok: true,
    trigger: "connect",
    deviceName: "Watch Fit 4",
    records: 512,
    durationMs: 280_000,
    note: null,
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 288 },
      { area: "sleep", state: "done", records: 2 },
      { area: "workouts", state: "done", records: 2 },
      { area: "files", state: "done", records: 219 },
      { area: "p2p", state: "done", records: 0 },
    ]),
  },
  {
    id: "sync-2064",
    startedAt: "2026-11-21T07:38:00+01:00",
    finishedAt: "2026-11-21T07:41:22+01:00",
    ok: true,
    trigger: "scheduled",
    deviceName: "Watch Fit 4",
    records: 271,
    durationMs: 202_000,
    note: null,
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 141 },
      { area: "sleep", state: "done", records: 1 },
      { area: "workouts", state: "done", records: 0 },
      { area: "files", state: "skipped", records: 0, message: "No detailed sleep file" },
      { area: "p2p", state: "done", records: 0 },
    ]),
  },
  {
    id: "sync-2001",
    startedAt: "2026-11-20T18:04:00+01:00",
    finishedAt: "2026-11-20T18:09:12+01:00",
    ok: true,
    trigger: "manual",
    deviceName: "Watch Fit 4",
    records: 604,
    durationMs: 312_000,
    note: null,
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 302 },
      { area: "sleep", state: "done", records: 1 },
      { area: "workouts", state: "done", records: 3 },
      { area: "files", state: "done", records: 297 },
      { area: "p2p", state: "done", records: 0 },
    ]),
  },
  {
    id: "sync-1962",
    startedAt: "2026-11-20T07:35:00+01:00",
    finishedAt: "2026-11-20T07:38:40+01:00",
    ok: true,
    trigger: "scheduled",
    deviceName: "Watch Fit 4",
    records: 264,
    durationMs: 220_000,
    note: null,
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 138 },
      { area: "sleep", state: "done", records: 1 },
      { area: "workouts", state: "done", records: 0 },
      { area: "files", state: "done", records: 124 },
      { area: "p2p", state: "done", records: 0 },
    ]),
  },
  {
    id: "sync-1921",
    startedAt: "2026-11-19T18:02:00+01:00",
    finishedAt: "2026-11-19T18:07:10+01:00",
    ok: true,
    trigger: "manual",
    deviceName: "Watch Fit 4",
    records: 581,
    durationMs: 310_000,
    note: null,
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 296 },
      { area: "sleep", state: "done", records: 1 },
      { area: "workouts", state: "done", records: 3 },
      { area: "files", state: "done", records: 280 },
      { area: "p2p", state: "done", records: 0 },
    ]),
  },
  {
    id: "sync-1880",
    startedAt: "2026-11-19T07:31:00+01:00",
    finishedAt: "2026-11-19T07:35:02+01:00",
    ok: true,
    trigger: "scheduled",
    deviceName: "Watch Fit 4",
    records: 255,
    durationMs: 242_000,
    note: null,
    areas: areaRows([
      { area: "device", state: "done", records: 1 },
      { area: "activity", state: "done", records: 132 },
      { area: "sleep", state: "done", records: 1 },
      { area: "workouts", state: "done", records: 0 },
      { area: "files", state: "done", records: 121 },
      { area: "p2p", state: "done", records: 0 },
    ]),
  },
];

/* -------------------------------------------------------------------- trace */

function makeTraceEvent(seq: number): TraceEvent {
  const templates: Omit<TraceEvent, "seq" | "at">[] = [
    { direction: "out", area: "device", service: "0x01", command: "0x07", label: "Product info request", length: 34, tags: ["01", "02", "07", "09", "0A", "11"], keys: [] },
    { direction: "in", area: "device", service: "0x01", command: "0x07", label: "Product info reply", length: 212, tags: ["03", "07", "09", "0A", "0F"], keys: ["productModel", "softwareVersion", "serialNumber"] },
    { direction: "out", area: "activity", service: "0x07", command: "0x0A", label: "Activity count", length: 18, tags: ["81", "03", "04"], keys: [] },
    { direction: "in", area: "activity", service: "0x07", command: "0x0A", label: "Activity count reply", length: 8, tags: ["81", "02"], keys: ["count"] },
    { direction: "out", area: "activity", service: "0x07", command: "0x0B", label: "Activity data, index 142", length: 14, tags: ["81", "02"], keys: [] },
    { direction: "in", area: "activity", service: "0x07", command: "0x0B", label: "Activity records", length: 1_486, tags: ["81", "02", "03", "84"], keys: ["index", "baseTimestamp", "samples", "t", "steps", "kcal", "hr"] },
    { direction: "out", area: "workouts", service: "0x17", command: "0x07", label: "Workout count", length: 22, tags: ["81", "03", "04"], keys: [] },
    { direction: "in", area: "workouts", service: "0x17", command: "0x07", label: "Workout count reply", length: 26, tags: ["81", "02", "85"], keys: ["count", "dataCount", "paceCount"] },
    { direction: "out", area: "workouts", service: "0x17", command: "0x08", label: "Workout summary", length: 12, tags: ["81", "02"], keys: [] },
    { direction: "in", area: "workouts", service: "0x17", command: "0x08", label: "Workout summary reply", length: 178, tags: ["02", "04", "12", "10", "14"], keys: ["startISO", "duration", "maxMET", "vo2MaxMlKgMin", "typeName"] },
    { direction: "out", area: "files", service: "0x2C", command: "0x01", label: "File init", length: 46, tags: ["01", "02", "0C"], keys: [] },
    { direction: "in", area: "files", service: "0x2C", command: "0x01", label: "File init reply", length: 64, tags: ["81", "02", "04"], keys: ["dataSize", "dictId", "fileType"] },
    { direction: "out", area: "files", service: "0x2C", command: "0x04", label: "Block request", length: 30, tags: ["01", "02", "04"], keys: [] },
    { direction: "in", area: "files", service: "0x2C", command: "0x04", label: "Block reply", length: 4_096, tags: ["81", "02", "03"], keys: ["offset", "length"] },
    { direction: "out", area: "auth", service: null, command: null, label: "HiChain step", length: 96, tags: [], keys: [] },
    { direction: "in", area: "auth", service: null, command: null, label: "HiChain step accepted", length: 88, tags: [], keys: [] },
    { direction: "event", area: "link", service: null, command: null, label: "RFCOMM channel open", length: null, tags: [], keys: [] },
    { direction: "event", area: "link", service: null, command: null, label: "Watch busy, retry in 250 ms", length: null, tags: [], keys: [] },
  ];
  const template = templates[seq % templates.length];
  return {
    ...template,
    seq,
    at: toLocalIso(Date.parse(MOCK_NOW) - (TOTAL_TRACE - seq) * 3_400),
  };
}

const TOTAL_TRACE = 48;
let traceSeq = TOTAL_TRACE;

/* ---------------------------------------------------------------- mock state */

type MockMode = "normal" | "loading" | "empty" | "error" | "slow" | "zero";

function readMockMode(): MockMode {
  if (typeof window === "undefined") return "normal";
  const fromSearch = new URLSearchParams(window.location.search).get("mock");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("mock");
  const value = fromHash ?? fromSearch;
  if (
    value === "loading" ||
    value === "empty" ||
    value === "error" ||
    value === "slow" ||
    value === "zero" ||
    value === "normal"
  ) {
    return value;
  }
  return "normal";
}

const mockMode = readMockMode();

/**
 * The automatic-read screenshot state: `?music=stale`.
 *
 * The mock's clock normally equals every fixture's `readAt`, so On watch is always fresh. This
 * switch moves only the mock clock twenty minutes forward, which makes the music snapshot stale and
 * lets the automatic background read (and its inline status) be inspected without a watch.
 */
function readMusicStale(): boolean {
  if (typeof window === "undefined") return false;
  const fromSearch = new URLSearchParams(window.location.search).get("music");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("music");
  return (fromHash ?? fromSearch) === "stale";
}

const mockMusicStale = readMusicStale();
const MOCK_NOW_STALE = toLocalIso(Date.parse(MOCK_NOW) + 20 * 60_000);

/**
 * The battery screenshot state: `?battery=low` (15%) or `?battery=critical` (8%).
 *
 * A numeric `?battery=NN` also works for a one-off check. It only changes the mock connection and
 * device facts, so the low-level mark can be inspected without draining a real watch.
 */
function readMockBattery(): number | null {
  if (typeof window === "undefined") return null;
  const fromSearch = new URLSearchParams(window.location.search).get("battery");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const value = new URLSearchParams(hashQuery).get("battery") ?? fromSearch;
  if (value === null) return null;
  if (value === "low") return 15;
  if (value === "critical") return 8;
  const level = Number(value);
  return Number.isFinite(level) && level >= 0 && level <= 100 ? Math.round(level) : null;
}

const mockBattery = readMockBattery();

/** The same low level on both the link snapshot and the device facts. */
function withMockBattery<T extends { batteryPercent: number | null }>(value: T): T {
  return mockBattery === null ? value : { ...value, batteryPercent: mockBattery };
}

/**
 * The provider panel's screenshot state: `?provider=consent|signin|in|confirm`.
 *
 * Only the mock honours it; a Tauri build ignores the parameter. `confirm` additionally opens the
 * confirmation dialog from the Pocket Casts panel, so the batch dialog can be inspected without
 * driving clicks.
 */
type MockProviderView = "consent" | "signin" | "in" | "confirm";

function readProviderView(): MockProviderView | null {
  if (typeof window === "undefined") return null;
  const fromSearch = new URLSearchParams(window.location.search).get("provider");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("provider");
  const value = fromHash ?? fromSearch;
  if (value === "consent" || value === "signin" || value === "in" || value === "confirm") {
    return value;
  }
  return null;
}

export const mockProviderView = readProviderView();
let providerConsent = mockProviderView === "signin" || mockProviderView === "in" || mockProviderView === "confirm";
let providerSignedIn = mockProviderView === "in" || mockProviderView === "confirm";

/**
 * The account screenshot state: `?account=none` has no configured id, the default (`normal`) has
 * one set in the app. A configured mock account reports one saved pairing made with a different
 * id, so the change dialog's warning is reviewable.
 */
type MockAccountView = "app" | "none";

function readAccountView(): MockAccountView {
  if (typeof window === "undefined") return "app";
  const fromSearch = new URLSearchParams(window.location.search).get("account");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("account");
  return (fromHash ?? fromSearch) === "none" ? "none" : "app";
}

const mockAccountView = readAccountView();
/** The fake account every mock screenshot uses. */
export const MOCK_ACCOUNT_ID = "1234567890123";
let mockAccountId: string | null = mockAccountView === "none" ? null : MOCK_ACCOUNT_ID;
let mockPairingsAffected = mockAccountView === "none" ? 0 : 1;

/**
 * The startup screenshot state: `?startup=checking|unreachable|credential-missing|
 * credential-rejected|failed|off`. The default mock is a ready, remembered watch.
 */
type MockStartupView =
  | "ready"
  | "checking"
  | "unreachable"
  | "credential-missing"
  | "credential-rejected"
  | "failed"
  | "off";

function readStartupView(): MockStartupView | null {
  if (typeof window === "undefined") return null;
  const fromSearch = new URLSearchParams(window.location.search).get("startup");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("startup");
  const value = fromHash ?? fromSearch;
  switch (value) {
    case "ready":
    case "checking":
    case "unreachable":
    case "credential-missing":
    case "credential-rejected":
    case "failed":
    case "off":
      return value;
    default:
      return null;
  }
}

const mockStartupView = readStartupView() ?? "ready";
const mockStartupForced = readStartupView() !== null;

function startupStatusValue(): StartupStatus {
  const phase: StartupPhase =
    mockStartupView === "credential-missing"
      ? "credentialMissing"
      : mockStartupView === "credential-rejected"
        ? "credentialRejected"
        : mockStartupView;
  const detail =
    phase === "unreachable"
      ? "The saved watch did not answer the Bluetooth connection. Cached screens stay available; bring the watch close and try again."
      : phase === "credentialMissing"
        ? "No complete saved credential for the restored watch. Pair it to read the watch."
        : phase === "credentialRejected"
          ? "The watch rejected the saved credential. Pair again to restore access."
          : phase === "checking"
            ? "Checking the saved watch over one read-only connection. Cached screens stay available."
            : phase === "failed"
              ? "The saved watch could not be checked. Cached screens stay available; try again or pair the watch."
              : phase === "off"
                ? "Saved watch restored. The automatic startup check is off; cached screens stay available."
                : "Ready; the watch answered one authenticated check and the Bluetooth link is closed. Cached screens stay available.";
  return {
    knownWatch: true,
    checkOnOpen: phase !== "off",
    automaticCheck: phase === "ready",
    phase,
    detail,
    checkedAt: "2026-11-22T16:29:00+01:00",
  };
}

let mockStartup = startupStatusValue();

/** The same last-four mask the Rust helper prints. */
function maskAccountId(id: string): string {
  const visible = id.length > 4 ? 4 : 0;
  return `${"•".repeat(id.length - visible)}${id.slice(id.length - visible)}`;
}

function accountStatusValue(): AccountStatus {
  return {
    configured: mockAccountId !== null,
    masked: mockAccountId === null ? null : maskAccountId(mockAccountId),
    source: mockAccountId === null ? "none" : "app",
    pairingsAffected: mockPairingsAffected,
  };
}

function providerStatusValue(): ProviderStatus {
  return {
    provider: "pocket-casts",
    label: "Pocket Casts",
    available: true,
    demo: false,
    consentAccepted: providerConsent,
    signedIn: providerSignedIn,
    displayName: null,
    note: null,
  };
}

class MockDataError extends Error {
  constructor(message: string) {
    super(message);
    this.name = "MockDataError";
  }
}

/* ------------------------------------------------------------------ youtube */

/**
 * The YouTube source's screenshot state:
 * `?youtube=notice|missing-yt-dlp|missing-ffmpeg|playlist|downloading|single|mix|send`.
 *
 * The default is ready: both tools found, the notice accepted, a three-item playlist and a
 * two-track library. `single` answers a one-item video, `mix` a two-item generated list. `?mock=empty`
 * empties the library and `?mock=error` fails the reads. Only the mock honours this parameter; a
 * Tauri build ignores it.
 */
type MockYoutubeView =
  | "ready"
  | "notice"
  | "missing-yt-dlp"
  | "missing-ffmpeg"
  | "playlist"
  | "downloading"
  | "single"
  | "mix"
  | "send";

function readYoutubeView(): MockYoutubeView {
  if (typeof window === "undefined") return "ready";
  const fromSearch = new URLSearchParams(window.location.search).get("youtube");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("youtube");
  const value = fromHash ?? fromSearch;
  if (
    value === "notice" ||
    value === "missing-yt-dlp" ||
    value === "missing-ffmpeg" ||
    value === "playlist" ||
    value === "downloading" ||
    value === "single" ||
    value === "mix" ||
    value === "send"
  ) {
    return value;
  }
  return "ready";
}

export const MOCK_YT_DLP_MISSING =
  "yt-dlp was not found. Install it with `brew install yt-dlp`, then check again.";
export const MOCK_FFMPEG_MISSING =
  "ffmpeg was not found. Install it with `brew install ffmpeg`, then check again.";

const mockYoutubeView = readYoutubeView();
let youtubeNoticeAccepted = mockYoutubeView !== "notice";

const YOUTUBE_PLAYLIST_ID = "PLdemoPlaylist00000000000000000001";
const YOUTUBE_PLAYLIST_TITLE = "Example Playlist";
const YOUTUBE_UPLOADER = "Demo Channel";

const YOUTUBE_ITEMS: Omit<YoutubePlaylistItem, "inLibrary">[] = [
  {
    videoId: "demoTrack01",
    title: "Example Session One",
    artist: YOUTUBE_UPLOADER,
    durationSeconds: 214,
    estimatedBytes: 214 * 16_000,
    available: true,
    imageUrl: mockCover("1", "#7a3d55"),
  },
  {
    videoId: "demoTrack02",
    title: "Example Session Two",
    artist: YOUTUBE_UPLOADER,
    durationSeconds: 187,
    estimatedBytes: 187 * 16_000,
    available: true,
    imageUrl: mockCover("2", "#3d7a5a"),
  },
  {
    videoId: "demoTrack03",
    title: "Example Session Three",
    artist: YOUTUBE_UPLOADER,
    durationSeconds: 245,
    estimatedBytes: 245 * 16_000,
    available: true,
    imageUrl: mockCover("3", "#4a4a8a"),
  },
];

function youtubeLibraryTrack(
  item: Omit<YoutubePlaylistItem, "inLibrary">,
  onWatch: boolean,
  watchFile: string | null,
  playlistTitle: string | null = YOUTUBE_PLAYLIST_TITLE,
): LibraryTrack {
  return {
    id: item.videoId,
    title: item.title,
    artist: item.artist,
    durationSeconds: item.durationSeconds,
    sizeBytes: item.estimatedBytes ?? 1_000_000,
    format: "mp3",
    source: "youtube",
    playlistTitle,
    downloadedAt: MOCK_NOW,
    onWatch,
    watchFile,
  };
}

let youtubeLibrary: LibraryTrack[] = [
  youtubeLibraryTrack(YOUTUBE_ITEMS[0], true, "00000000-0000-4000-8000-000000000001.mp3"),
  youtubeLibraryTrack(YOUTUBE_ITEMS[1], false, null),
];

function youtubePlaylistValue(): YoutubePlaylist {
  return {
    playlistId: YOUTUBE_PLAYLIST_ID,
    title: YOUTUBE_PLAYLIST_TITLE,
    uploader: YOUTUBE_UPLOADER,
    source: "youtube",
    items: YOUTUBE_ITEMS.map((item) => ({
      ...item,
      inLibrary: youtubeLibrary.some((track) => track.id === item.videoId),
    })),
    unavailableCount: 0,
  };
}

function youtubeSingleValue(videoId: string | null): YoutubePlaylist {
  const item = YOUTUBE_ITEMS.find((entry) => entry.videoId === videoId) ?? YOUTUBE_ITEMS[1];
  return {
    playlistId: item.videoId,
    title: item.title,
    uploader: YOUTUBE_UPLOADER,
    source: "youtube",
    items: [
      {
        ...item,
        inLibrary: youtubeLibrary.some((track) => track.id === item.videoId),
      },
    ],
    unavailableCount: 0,
  };
}

function youtubeMixValue(): YoutubePlaylist {
  return {
    playlistId: "RDdemoMix000000000000000001",
    title: "Mix - Demo Channel",
    uploader: YOUTUBE_UPLOADER,
    source: "youtube",
    items: [YOUTUBE_ITEMS[1], YOUTUBE_ITEMS[0]].map((item) => ({
      ...item,
      inLibrary: youtubeLibrary.some((track) => track.id === item.videoId),
    })),
    unavailableCount: 0,
  };
}

function youtubeToolStatusValue(): YoutubeToolStatus {
  const installed = (path: string, version: string) => ({
    found: true,
    path,
    version,
    problem: null,
  });
  const missing = (problem: string) => ({
    found: false,
    path: null,
    version: null,
    problem,
  });
  return {
    ytDlp:
      mockYoutubeView === "missing-yt-dlp"
        ? missing(MOCK_YT_DLP_MISSING)
        : installed("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
    ffmpeg:
      mockYoutubeView === "missing-ffmpeg"
        ? missing(MOCK_FFMPEG_MISSING)
        : installed("/opt/homebrew/bin/ffmpeg", "8.0.1"),
    noticeAccepted: youtubeNoticeAccepted,
  };
}

function youtubeLibraryValue(): LibrarySummary {
  if (emptyIfAsked()) return { tracks: [], totalBytes: 0 };
  return {
    tracks: youtubeLibrary.map((track) => ({ ...track })),
    totalBytes: youtubeLibrary.reduce((sum, track) => sum + track.sizeBytes, 0),
  };
}


/* -------------------------------------------------------------- apple music */

/**
 * The Apple Music source's screenshot state:
 * `?apple=notice|missing|resolved|reading|downloading|library`.
 *
 * `resolved`, `reading` and `downloading` load the canned public playlist; `reading` then holds the
 * progress at "Matching 23 of 80" so the panel's progress state can be screenshotted, while
 * `downloading` starts the batch and holds the first row mid-download. `library` seeds one
 * YouTube-sourced row with Apple Music metadata and selects Transfers. Only the mock honours this
 * parameter; a Tauri build ignores it.
 */
type MockAppleMusicView =
  | "ready"
  | "notice"
  | "missing"
  | "resolved"
  | "reading"
  | "downloading"
  | "library";

function readAppleMusicView(): MockAppleMusicView {
  if (typeof window === "undefined") return "ready";
  const fromSearch = new URLSearchParams(window.location.search).get("apple");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("apple");
  const value = fromHash ?? fromSearch;
  if (
    value === "notice" ||
    value === "missing" ||
    value === "resolved" ||
    value === "reading" ||
    value === "downloading" ||
    value === "library"
  ) {
    return value;
  }
  return "ready";
}

const mockAppleMusicView = readAppleMusicView();
let appleMusicNoticeAccepted = mockAppleMusicView !== "notice";

const APPLE_MUSIC_PLAYLIST_ID = "pl.demoAppleMusic0000000000000001";
const APPLE_MUSIC_TITLE = "Example Apple Music Playlist";
const APPLE_MUSIC_ARTIST = "Demo Artist";

const APPLE_MUSIC_ITEMS: Omit<AppleMusicTrack, "inLibrary">[] = [
  {
    appleMusicId: "1111111111",
    title: "Example Session One",
    artist: APPLE_MUSIC_ARTIST,
    durationSeconds: 214,
    match: {
      videoId: "demoTopic01",
      title: "Example Session One",
      channel: `${APPLE_MUSIC_ARTIST} - Topic`,
      durationSeconds: 214,
      confidence: "high",
    },
    durationMismatch: false,
  },
  {
    appleMusicId: "2222222222",
    title: "Example Session Three",
    artist: APPLE_MUSIC_ARTIST,
    durationSeconds: 245,
    match: {
      videoId: "demoLive03",
      title: "Example Session Three (Live)",
      channel: "Cover Channel",
      durationSeconds: 232,
      confidence: "low",
    },
    durationMismatch: true,
  },
  {
    appleMusicId: "3333333333",
    title: "Example Session Nine",
    artist: APPLE_MUSIC_ARTIST,
    durationSeconds: 201,
    match: null,
    durationMismatch: false,
  },
];

function appleMusicLibraryTrack(track: Omit<AppleMusicTrack, "inLibrary">, onWatch: boolean): LibraryTrack {
  return {
    id: track.match?.videoId ?? track.appleMusicId,
    title: track.title,
    artist: track.artist,
    durationSeconds: track.durationSeconds,
    sizeBytes: (track.durationSeconds ?? 0) * 16_000,
    format: "mp3",
    source: "youtube",
    playlistTitle: APPLE_MUSIC_TITLE,
    downloadedAt: MOCK_NOW,
    onWatch,
    watchFile: onWatch ? "00000000-0000-4000-8000-000000000005.mp3" : null,
  };
}

if (mockAppleMusicView === "library") {
  youtubeLibrary = [appleMusicLibraryTrack(APPLE_MUSIC_ITEMS[1], false), ...youtubeLibrary];
}

function appleMusicResolveValue(): AppleMusicResolveResult {
  return {
    kind: "playlist",
    appleMusicId: APPLE_MUSIC_PLAYLIST_ID,
    title: APPLE_MUSIC_TITLE,
    items: APPLE_MUSIC_ITEMS.map((item) => ({
      ...item,
      inLibrary:
        item.match !== null && youtubeLibrary.some((track) => track.id === item.match?.videoId),
    })),
    unmatchedCount: APPLE_MUSIC_ITEMS.filter((item) => item.match === null).length,
    truncated: false,
    reportedTotal: APPLE_MUSIC_ITEMS.length,
  };
}

function appleMusicToolStatusValue(): YoutubeToolStatus {
  const base = youtubeToolStatusValue();
  const status =
    mockAppleMusicView === "missing"
      ? {
          ...base,
          ytDlp: {
            found: false,
            path: null,
            version: null,
            problem: MOCK_YT_DLP_MISSING,
          },
        }
      : base;
  return { ...status, noticeAccepted: appleMusicNoticeAccepted };
}


/* ------------------------------------------------------------------ spotify */

/**
 * The Spotify source's screenshot state:
 * `?spotify=notice|missing|resolved|reading|downloading|library`.
 *
 * `resolved`, `reading` and `downloading` load the canned Spotify list; `reading` then holds the
 * progress at "Matching 23 of 80" so the panel's progress state can be screenshotted, while
 * `downloading` starts the batch and holds the first row mid-download. `library` seeds one
 * Spotify-sourced row and selects Transfers. Only the mock honours this parameter; a Tauri build
 * ignores it.
 */
type MockSpotifyView =
  | "ready"
  | "notice"
  | "missing"
  | "resolved"
  | "reading"
  | "downloading"
  | "library";

function readSpotifyView(): MockSpotifyView {
  if (typeof window === "undefined") return "ready";
  const fromSearch = new URLSearchParams(window.location.search).get("spotify");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("spotify");
  const value = fromHash ?? fromSearch;
  if (
    value === "notice" ||
    value === "missing" ||
    value === "resolved" ||
    value === "reading" ||
    value === "downloading" ||
    value === "library"
  ) {
    return value;
  }
  return "ready";
}

export const MOCK_SPOTDL_MISSING =
  "spotDL was not found. Install it with `brew install pipx`, then `pipx install spotdl`, then check again.";

const mockSpotifyView = readSpotifyView();
let spotifyNoticeAccepted = mockSpotifyView !== "notice";

/** The canned cancellation error; it matches the backend's `SpotifyCancelled` sentence. */
const MOCK_SPOTIFY_CANCELLED = "The Spotify read was cancelled.";

/** The running mock read's interrupt, so a screenshot can exercise Cancel like the real command. */
let cancelSpotifyResolve: (() => void) | null = null;

const SPOTIFY_PLAYLIST_ID = "demoSpotifyPlaylist001";
const SPOTIFY_PLAYLIST_TITLE = "Example Spotify Playlist";
const SPOTIFY_ARTIST = "Demo Artist";

const SPOTIFY_ITEMS: Omit<SpotifyTrack, "inLibrary">[] = [
  {
    spotifyId: "demoSpotifyTrack000001",
    title: "Example Session Three",
    artists: [SPOTIFY_ARTIST],
    durationSeconds: 245,
    album: "Example Album",
    match: { videoId: "demoTrack03", title: "Example Session Three", durationSeconds: 245 },
    durationMismatch: false,
    imageUrl: mockCover("S1", "#2f6f5f"),
  },
  {
    spotifyId: "demoSpotifyTrack000002",
    title: "Example Session Three (Live)",
    artists: [SPOTIFY_ARTIST],
    durationSeconds: 232,
    album: "Example Live Album",
    match: { videoId: "demoTrack04", title: "Example Session Three (Live)", durationSeconds: 245 },
    durationMismatch: true,
    imageUrl: mockCover("S2", "#2f6f5f"),
  },
  {
    spotifyId: "demoSpotifyTrack000003",
    title: "Example Session Nine",
    artists: [SPOTIFY_ARTIST],
    durationSeconds: 201,
    album: null,
    match: null,
    durationMismatch: false,
    imageUrl: mockCover("S3", "#2f6f5f"),
  },
];

function spotifyLibraryTrack(track: Omit<SpotifyTrack, "inLibrary">, onWatch: boolean): LibraryTrack {
  return {
    id: track.match?.videoId ?? track.spotifyId,
    title: track.title,
    artist: track.artists.join(", "),
    durationSeconds: track.durationSeconds,
    sizeBytes: (track.durationSeconds ?? 0) * 16_000,
    format: "mp3",
    source: "spotify",
    playlistTitle: SPOTIFY_PLAYLIST_TITLE,
    downloadedAt: MOCK_NOW,
    onWatch,
    watchFile: onWatch ? "00000000-0000-4000-8000-000000000004.mp3" : null,
  };
}

if (mockSpotifyView === "library") {
  youtubeLibrary = [spotifyLibraryTrack(SPOTIFY_ITEMS[1], false), ...youtubeLibrary];
}

function spotifyResolveValue(): SpotifyResolveResult {
  return {
    kind: "playlist",
    spotifyId: SPOTIFY_PLAYLIST_ID,
    title: SPOTIFY_PLAYLIST_TITLE,
    items: SPOTIFY_ITEMS.map((item) => ({
      ...item,
      inLibrary:
        item.match !== null &&
        youtubeLibrary.some((track) => track.id === item.match?.videoId),
    })),
    unmatchedCount: SPOTIFY_ITEMS.filter((item) => item.match === null).length,
  };
}

function spotifyToolStatusValue(): SpotifyToolStatus {
  const installed = (path: string, version: string) => ({
    found: true,
    path,
    version,
    problem: null,
  });
  return {
    spotdl:
      mockSpotifyView === "missing"
        ? { found: false, path: null, version: null, problem: MOCK_SPOTDL_MISSING }
        : installed("/opt/homebrew/bin/spotdl", "4.2.11"),
    ytDlp: installed("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
    ffmpeg: installed("/opt/homebrew/bin/ffmpeg", "8.0.1"),
    noticeAccepted: spotifyNoticeAccepted,
  };
}

/** The upload stages shared with the Files mock, so every queue row looks the same. */
function mockUploadStages(total: number): MusicUploadProgress[] {
  return [
    { stage: "announced", sent: 0, total, elapsedMs: 0, connection: 1, maxConnections: 1, fraction: 0 },
    { stage: "identified", sent: 0, total, elapsedMs: 420, connection: 1, maxConnections: 1, fraction: 0.02 },
    { stage: "transferring", sent: Math.round(total / 2), total, elapsedMs: 18_000, connection: 1, maxConnections: 1, fraction: 0.52 },
    { stage: "transferring", sent: total, total, elapsedMs: 34_000, connection: 1, maxConnections: 1, fraction: 1 },
    { stage: "metadata", sent: total, total, elapsedMs: 35_000, connection: 1, maxConnections: 1, fraction: 1 },
    { stage: "complete", sent: total, total, elapsedMs: 35_200, connection: 1, maxConnections: 1, fraction: 1 },
  ];
}

function mockUploadResult(
  track: LibraryTrack,
  fileId: number,
): MusicUploadResult {
  return {
    fileName: `${track.artist} - ${track.title}.mp3`,
    title: track.title,
    artist: track.artist,
    fileId,
    songIndex: fileId,
    metadataSent: true,
    watchFileName: `00000000-0000-4000-8000-00000000000${fileId}.mp3`,
    bytesSent: track.sizeBytes,
  };
}


function latency(): Promise<void> {
  if (mockMode === "loading") return new Promise(() => {});
  const base = mockMode === "slow" ? 1_400 : 160;
  return new Promise((resolve) => {
    setTimeout(resolve, base + Math.round(random() * 180));
  });
}

function failIfAsked(what: string): void {
  if (mockMode === "error") {
    throw new MockDataError(`${what} could not be read. The watch did not answer before the helper timed out.`);
  }
}

function emptyIfAsked(): boolean {
  return mockMode === "empty";
}

/* ---------------------------------------------------------------- the source */

const syncListeners = new Set<(progress: SyncProgress) => void>();
const traceListeners = new Set<(event: TraceEvent) => void>();
const connectionListeners = new Set<(snapshot: ConnectionSnapshot) => void>();

const CONNECTION: ConnectionSnapshot = {
  phase: "connected",
  deviceId: "dev-fit4-01",
  deviceName: "Watch Fit 4",
  since: "2026-11-22T16:30:00+01:00",
  detail: "Bluetooth link",
  batteryPercent: 93,
  charging: false,
  pairing: "paired",
  lastSync: {
    finishedAt: "2026-11-22T16:29:00+01:00",
    outcome: "ok",
    failedAreas: 0,
    readAreas: 6,
    totalAreas: 6,
  },
  model: {
    id: "watch-fit-4",
    displayName: "HUAWEI WATCH FIT 4",
    verified: true,
    support: "verified",
    family: "harmonyFit",
    quirksInheritedFrom: null,
    transactionsEncrypted: true,
    uploadRateBytesPerSecond: 70 * 1024,
    connectionTimeLimitSeconds: null,
    watchfaceScreen: { width: 408, height: 480, hwHdCode: "HWHD13" },
  },
};

/**
 * The mock starts live, like the app, and the Settings switch flips it for this browser session
 * only: no store is written and reloading the page starts live again.
 */
/** A screenshot may start in demo mode: `?demo=fit3` (also `watch-fit-4` and `magicwatch2`). */
function readDemoModel(): string | null {
  if (typeof window === "undefined") return null;
  const fromSearch = new URLSearchParams(window.location.search).get("demo");
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const fromHash = new URLSearchParams(hashQuery).get("demo");
  const value = fromHash ?? fromSearch;
  return value !== null && DEMO_MODEL_NAMES.has(value) ? value : null;
}

/** Every simulator model name the browser mock can seed. */
const DEMO_MODEL_NAMES = new Set([
  "watch-fit-4",
  "fit3",
  "fit4pro",
  "fit5",
  "fit5pro",
  "magicwatch2",
]);

const demoFromUrl = readDemoModel();
let demoEnabled = demoFromUrl !== null;
let demoModel = demoFromUrl ?? "watch-fit-4";

/** The Fit family rows the simulator plays, as the real registry rows report them. */
const FIT_FAMILY_MODELS = {
  fit3: {
    id: "huawei-watch-fit-3",
    displayName: "HUAWEI WATCH FIT 3",
    productModel: "Watch Fit 3 SIM",
    firmware: "SIM-1.0.0.3",
    hardware: "SIM-HW-FIT3",
    batteryPercent: 88,
    deviceId: "dev-fit3-01",
    demoName: "SIM Fit 3 (demo)",
  },
  fit4pro: {
    id: "huawei-watch-fit-4-pro",
    displayName: "HUAWEI WATCH FIT 4 Pro",
    productModel: "Watch Fit 4 Pro SIM",
    firmware: "SIM-1.0.0.4",
    hardware: "SIM-HW-FIT4P",
    batteryPercent: 90,
    deviceId: "dev-fit4pro-01",
    demoName: "SIM Fit 4 Pro (demo)",
  },
  fit5: {
    id: "huawei-watch-fit-5",
    displayName: "HUAWEI WATCH FIT 5",
    productModel: "Watch Fit 5 SIM",
    firmware: "SIM-1.0.0.5",
    hardware: "SIM-HW-FIT5",
    batteryPercent: 86,
    deviceId: "dev-fit5-01",
    demoName: "SIM Fit 5 (demo)",
  },
  fit5pro: {
    id: "huawei-watch-fit-5-pro",
    displayName: "HUAWEI WATCH FIT 5 Pro",
    productModel: "Watch Fit 5 Pro SIM",
    firmware: "SIM-1.0.0.6",
    hardware: "SIM-HW-FIT5P",
    batteryPercent: 84,
    deviceId: "dev-fit5pro-01",
    demoName: "SIM Fit 5 Pro (demo)",
  },
} as const;

/** The MagicWatch 2's model facts, as the real registry row reports them. */
const MAGICWATCH2_MODEL = {
  id: "honor-magic-watch-2",
  displayName: "HONOR MagicWatch 2",
  verified: false,
  support: "unverified",
  family: "other",
  quirksInheritedFrom: null,
  transactionsEncrypted: false,
  uploadRateBytesPerSecond: null,
  connectionTimeLimitSeconds: null,
  watchfaceScreen: null,
} as const;

/** The published Fit family screen, matching the simulator's `27/01` answer. */
const FIT_FAMILY_SCREEN = { width: 408, height: 480, hwHdCode: "HWHD13" } as const;

function fitFamilyVariant(): (typeof FIT_FAMILY_MODELS)[keyof typeof FIT_FAMILY_MODELS] | null {
  return demoModel in FIT_FAMILY_MODELS
    ? FIT_FAMILY_MODELS[demoModel as keyof typeof FIT_FAMILY_MODELS]
    : null;
}

/** A demo watch's model facts; the browser mock has no live registry lookup. */
function demoConnection(): ConnectionSnapshot {
  if (!demoEnabled) return CONNECTION;
  if (demoModel === "magicwatch2") {
    return {
      ...CONNECTION,
      deviceId: "dev-magicwatch2-01",
      deviceName: "SIM MagicWatch 2 (demo)",
      batteryPercent: 71,
      model: { ...MAGICWATCH2_MODEL },
    };
  }
  const variant = fitFamilyVariant();
  if (variant === null) return CONNECTION;
  return {
    ...CONNECTION,
    deviceId: variant.deviceId,
    deviceName: variant.demoName,
    batteryPercent: variant.batteryPercent,
    model: {
      id: variant.id,
      displayName: variant.displayName,
      verified: false,
      support: "experimental",
      family: "harmonyFit",
      quirksInheritedFrom: "watch-fit-4",
      transactionsEncrypted: true,
      uploadRateBytesPerSecond: null,
      connectionTimeLimitSeconds: null,
      watchfaceScreen: FIT_FAMILY_SCREEN,
    },
  };
}

/** The demo watch's device facts; the MagicWatch 2 lacks music and watchfaces. */
function demoDevice(): DeviceInfo {
  if (!demoEnabled) return DEVICE;
  if (demoModel === "magicwatch2") {
    return {
      ...DEVICE,
      deviceId: "dev-magicwatch2-01",
      productModel: "MagicWatch 2",
      firmware: "SIM-9.0.0.2",
      hardware: "SIM-HW-MW2",
      packageName: "com.huawei.health",
      batteryPercent: 71,
      serviceCount: 24,
      watchfaces: [],
    };
  }
  const variant = fitFamilyVariant();
  if (variant === null) return DEVICE;
  return {
    ...DEVICE,
    deviceId: variant.deviceId,
    productModel: variant.productModel.replace(" SIM", ""),
    firmware: variant.firmware,
    hardware: variant.hardware,
    batteryPercent: variant.batteryPercent,
  };
}

function demoStatus(): DemoStatus {
  return {
    enabled: demoEnabled,
    label: demoEnabled ? "Simulator · demo data" : "Live watch",
    directory: demoEnabled ? "Browser mock · no store" : "",
    model: demoModel,
  };
}

let streamingTrace: ReturnType<typeof setInterval> | null = null;

function ensureTraceStream(): void {
  if (streamingTrace !== null || traceListeners.size === 0) return;
  if (mockMode === "loading" || mockMode === "error") return;
  streamingTrace = setInterval(() => {
    if (traceListeners.size === 0) {
      if (streamingTrace !== null) clearInterval(streamingTrace);
      streamingTrace = null;
      return;
    }
    traceSeq += 1;
    const event = makeTraceEvent(traceSeq);
    for (const listener of traceListeners) listener(event);
  }, 2_600);
}

const DEVICES: DeviceSummary[] = [
  {
    id: "dev-fit4-01",
    name: "Watch Fit 4",
    model: "Watch Fit 4",
    firmware: "20.0.0.58",
    addressMasked: "AA:BB:CC:DD:EE:FF",
    pairing: "paired",
    lastSeen: "2026-11-22T16:38:00+01:00",
  },
  {
    id: "dev-fit4-02",
    name: "Watch Fit 4 (second)",
    model: "Watch Fit 4",
    firmware: "20.0.0.52",
    addressMasked: "11:22:33:44:55:66",
    pairing: "unpaired",
    lastSeen: null,
  },
  {
    id: "dev-fit4-03",
    name: "Watch Fit 4 (re-paired with phone)",
    model: "Watch Fit 4",
    firmware: "20.0.0.58",
    addressMasked: "22:33:44:55:66:77",
    pairing: "attention",
    lastSeen: "2026-11-19T08:10:00+01:00",
  },
];

function syncRunFor(request: SyncRequest, started: IsoInstant, finished: IsoInstant): SyncRun {
  const areas = areaRows(
    request.areas.map((area) => ({
      area,
      state: "done" as const,
      records: area === "activity" ? 147 : area === "files" ? 168 : area === "workouts" ? 2 : 1,
    })),
  );
  return {
    id: `sync-${Date.now()}`,
    startedAt: started,
    finishedAt: finished,
    ok: true,
    trigger: "manual",
    deviceName: "Watch Fit 4",
    areas,
    records: areas.reduce((sum, area) => sum + (area.records ?? 0), 0),
    durationMs: Date.parse(finished) - Date.parse(started),
    note: null,
  };
}

async function simulateSync(request: SyncRequest): Promise<SyncRun> {
  failIfAsked("Sync");
  const started = MOCK_NOW;
  const id = `sync-${Date.now()}`;
  let areas: AreaProgress[] = request.areas.map((area) => ({
    area,
    label: AREA_LABELS[area],
    state: "pending",
    records: null,
    message: null,
  }));

  const emit = (stage: string) => {
    for (const listener of syncListeners) {
      listener({
        id,
        startedAt: started,
        stage,
        areas: areas.map((area) => ({ ...area })),
        fraction: syncFraction(areas),
      });
    }
  };
  emit("Opening the session");
  await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 2_000 : 450));

  for (const [index, area] of request.areas.entries()) {
    areas = areas.map((row) =>
      row.area === area ? { ...row, state: "running", message: "Reading" } : row,
    );
    emit(`Reading ${AREA_LABELS[area]}`);
    await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 1_600 : 520));
    const records = area === "activity" ? 147 + index : area === "files" ? 168 : area === "workouts" ? 3 : 1;
    areas = areas.map((row) =>
      row.area === area
        ? { ...row, state: "done", records, message: null }
        : row,
    );
    emit(`Read ${AREA_LABELS[area]}`);
  }

  const run = syncRunFor(request, started, toLocalIso(Date.parse(started) + 62_000));
  return { ...run, areas, id };
}

export const mockSource: DataSource = {
  now() {
    return mockMusicStale ? MOCK_NOW_STALE : MOCK_NOW;
  },

  async openExternal(url: string) {
    // The browser preview has no Tauri command; keep the mock's links usable without navigating
    // the preview window itself.
    if (typeof window !== "undefined") {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  },

  async listDevices() {
    await latency();
    failIfAsked("The device list");
    return emptyIfAsked() ? [] : DEVICES;
  },

  async connection() {
    await latency();
    failIfAsked("The connection state");
    if (emptyIfAsked()) {
      return { ...demoConnection(), phase: "disconnected", deviceId: null, deviceName: "No watch", batteryPercent: null };
    }
    if (mockStartupForced) {
      // The startup screenshot states show the honest closed-link words, not the mock's always-on
      // session: the check closes the link by design.
      const phase =
        mockStartupView === "checking"
          ? "authenticating"
          : "disconnected";
      const pairing =
        mockStartupView === "credential-rejected"
          ? "attention"
          : mockStartupView === "credential-missing"
            ? "unpaired"
            : "paired";
      return withMockBattery<ConnectionSnapshot>({
        ...demoConnection(),
        phase,
        pairing,
        detail: mockStartup.detail,
      });
    }
    return withMockBattery(demoConnection());
  },

  onConnectionChange(listener) {
    connectionListeners.add(listener);
    return () => connectionListeners.delete(listener);
  },

  async startupStatus() {
    await latency();
    failIfAsked("The startup setting");
    return { ...mockStartup };
  },

  async startupCheck(manual = false) {
    await latency();
    failIfAsked("The startup check");
    if (!manual && !mockStartup.checkOnOpen) return { ...mockStartup };
    mockStartup = {
      ...mockStartup,
      phase: "ready",
      checkOnOpen: true,
      automaticCheck: true,
      detail:
        "Ready; the watch answered one authenticated check and the Bluetooth link is closed. Cached screens stay available.",
      checkedAt: MOCK_NOW,
    };
    return { ...mockStartup };
  },

  async setStartupCheck(enabled) {
    await latency();
    failIfAsked("The startup setting");
    mockStartup = { ...mockStartup, checkOnOpen: enabled };
    return { ...mockStartup };
  },

  async demoStatus() {
    await latency();
    failIfAsked("The data source");
    return demoStatus();
  },

  async setDemoMode(enabled, model) {
    await latency();
    failIfAsked("The data source switch");
    demoEnabled = enabled;
    if (typeof model === "string") demoModel = model;
    return demoStatus();
  },

  async accountStatus() {
    await latency();
    failIfAsked("The Huawei account");
    return accountStatusValue();
  },

  async setAccountId(userId, confirmed) {
    await latency();
    failIfAsked("The Huawei account change");
    const trimmed = userId.trim();
    if (!/^\d{1,64}$/.test(trimmed)) {
      throw new MockDataError("The Huawei account ID must be 1–64 digits.");
    }
    const affected = mockAccountId !== null && mockAccountId !== trimmed ? 1 : 0;
    if (affected > 0 && !confirmed) {
      throw new MockDataError(
        "Saved pairings were made with a different Huawei account ID; you will need to pair the watch again. Confirm the change to continue.",
      );
    }
    mockAccountId = trimmed;
    mockPairingsAffected = affected;
    return accountStatusValue();
  },

  async clearAccountId() {
    await latency();
    failIfAsked("Removing the Huawei account");
    mockAccountId = null;
    mockPairingsAffected = 0;
    return accountStatusValue();
  },

  async startSync(request) {
    if (mockMode === "loading") return new Promise(() => {});
    return simulateSync(request);
  },

  async cancelSync() {
    await Promise.resolve();
    for (const listener of syncListeners) {
      listener({
        id: "cancelled",
        startedAt: new Date().toISOString(),
        stage: "Cancelled",
        areas: [],
        fraction: 0,
      });
    }
  },

  onSyncProgress(listener) {
    syncListeners.add(listener);
    return () => syncListeners.delete(listener);
  },

  async syncLog(limit) {
    await latency();
    failIfAsked("The sync log");
    return emptyIfAsked() ? [] : SYNC_LOG.slice(0, limit);
  },

  async syncStatus(): Promise<AreaSyncStatus[]> {
    await latency();
    failIfAsked("The sync status");
    const areas = Object.keys(AREA_LABELS) as AreaId[];
    if (emptyIfAsked()) {
      return areas.map((area) => ({
        area,
        label: AREA_LABELS[area],
        finishedAt: null,
        outcome: null,
        records: null,
        message: null,
        notRead: false,
        lastOkAt: null,
      }));
    }
    return areas.map((area) => {
      // The newest run decides the outcome; the newest run that read the area proves it was read.
      const lastOkRun = SYNC_LOG.find((run) =>
        run.areas.some((entry) => entry.area === area && entry.state === "done"),
      );
      for (const run of SYNC_LOG) {
        const row = run.areas.find((entry) => entry.area === area);
        if (!row) continue;
        return {
          area,
          label: AREA_LABELS[area],
          finishedAt: run.finishedAt,
          outcome:
            row.state === "done" ? "ok" : row.state === "skipped" ? "skipped" : row.state === "failed" ? "error" : null,
          records: row.records,
          message: row.message,
          notRead: row.message?.startsWith("Not read:") ?? false,
          lastOkAt: lastOkRun?.finishedAt ?? null,
        };
      }
      return {
        area,
        label: AREA_LABELS[area],
        finishedAt: null,
        outcome: null,
        records: null,
        message: null,
        notRead: false,
        lastOkAt: null,
      };
    });
  },

  async daySummary(date) {
    await latency();
    failIfAsked("Today's activity");
    if (mockMode === "zero") {
      const hourly: HourlySample[] = Array.from({ length: 12 }, (_, index) => ({
        hour: 7 + index,
        steps: 0,
        kcal: 0,
        distanceMeters: 0,
        heartRate: 58 + (index % 4),
        stress: 20 + (index % 5),
        spo2: 97,
      }));
      return {
        date,
        steps: 0,
        stepsGoal: 10_000,
        kcal: 0,
        distanceMeters: 0,
        stepsRecorded: true,
        kcalRecorded: true,
        distanceRecorded: true,
        activeMinutes: 0,
        heartRate: { min: 58, avg: 62, resting: 55, max: 61 },
        stress: { avg: 22, max: 24, level: "low" },
        spo2: { avg: 97, min: 97, latest: 97 },
        sleep: null,
        batteryPercent: 93,
        lastSyncAt: "2026-11-22T16:30:00+01:00",
        hourly,
      };
    }
    if (emptyIfAsked()) {
      return {
        date,
        steps: 0,
        stepsGoal: 10_000,
        kcal: 0,
        distanceMeters: 0,
        stepsRecorded: false,
        kcalRecorded: false,
        distanceRecorded: false,
        activeMinutes: 0,
        heartRate: { min: null, avg: null, resting: null, max: null },
        stress: null,
        spo2: { avg: null, min: null, latest: null },
        sleep: null,
        batteryPercent: null,
        lastSyncAt: null,
        hourly: [],
      };
    }
    const day = GENERATED.get(date);
    if (!day) throw new MockDataError(`No activity record for ${date}.`);
    const night = NIGHTS.get(date) ?? null;
    const hours = day.hourly;
    const hrValues = hours.map((hour) => hour.heartRate).filter((value): value is number => value !== null);
    const spo2Values = hours.map((hour) => hour.spo2).filter((value): value is number => value !== null);
    const stressValues = hours.map((hour) => hour.stress).filter((value): value is number => value !== null);
    const stressAvg = Math.round(stressValues.reduce((sum, value) => sum + value, 0) / Math.max(1, stressValues.length));
    return {
      date,
      steps: day.steps,
      stepsGoal: 10_000,
      kcal: day.kcal,
      distanceMeters: day.distanceMeters,
      stepsRecorded: true,
      kcalRecorded: true,
      distanceRecorded: true,
      activeMinutes: hours.filter((hour) => (hour.steps ?? 0) > 180).length * 7,
      heartRate: {
        min: Math.min(...hrValues),
        avg: day.heartRateAvg,
        resting: day.restingHeartRate,
        max: Math.max(...hrValues),
      },
      stress: {
        avg: stressAvg,
        max: Math.max(...stressValues),
        level: stressAvg < 30 ? "low" : stressAvg < 55 ? "normal" : "high",
      },
      spo2: {
        avg: roundFor(spo2Values.reduce((sum, value) => sum + value, 0) / Math.max(1, spo2Values.length), 0),
        min: Math.min(...spo2Values),
        latest: spo2Values.at(-1) ?? 0,
      },
      sleep: night
        ? {
            date: night.date,
            score: night.score,
            efficiency: night.efficiency,
            asleepMinutes: night.asleepMinutes,
            bedTime: night.bedTime,
            wakeTime: night.wakeTime,
          }
        : null,
      batteryPercent: CONNECTION.batteryPercent,
      lastSyncAt: "2026-11-22T16:30:00+01:00",
      hourly: hours,
    };
  },

  async dayDetail(date) {
    await latency();
    failIfAsked("The day details");
    if (emptyIfAsked() || mockMode === "zero") {
      return { date, minutes: [], stress: [], sleep: null, workouts: [], workoutMinutes: [] };
    }
    return buildDayDetail(date);
  },

  async dailyMetrics(from, to) {
    await latency();
    failIfAsked("The daily metrics");
    if (emptyIfAsked()) return [];
    if (mockMode === "zero") {
      return [
        {
          date: to,
          steps: 0,
          kcal: 0,
          distanceMeters: 0,
          stepsRecorded: true,
          kcalRecorded: true,
          distanceRecorded: true,
          heartRateAvg: 62,
          restingHeartRate: 55,
          stressAvg: 22,
          spo2Avg: 97,
          sleepScore: null,
        },
      ].filter((day) => day.date >= from && day.date <= to);
    }
    return DAY_METRICS.filter((day) => day.date >= from && day.date <= to);
  },

  async metricSeries(metric: MetricId, range: RangeKey) {
    await latency();
    failIfAsked(`${METRIC_LABEL(metric)} trend`);
    if (emptyIfAsked()) {
      return {
        ...aggregateMetric([], metric, range),
        points: [],
      };
    }
    return aggregateMetric(DAY_METRICS, metric, range);
  },

  async sleepConsistency(limit) {
    await latency();
    failIfAsked("Sleep consistency");
    const nights = emptyIfAsked()
      ? []
      : [...NIGHTS.values()].sort((a, b) => b.date.localeCompare(a.date)).slice(0, limit);
    return summarizeConsistency(nights);
  },

  async sleepNights(limit) {
    await latency();
    failIfAsked("The sleep list");
    if (emptyIfAsked()) return [];
    return [...NIGHTS.values()].sort((a, b) => b.date.localeCompare(a.date)).slice(0, limit);
  },

  async sleepNight(date) {
    await latency();
    failIfAsked(`Sleep for ${date}`);
    const night = NIGHTS.get(date);
    if (!night) throw new MockDataError(`No sleep record for ${date}. The watch has no night for that date.`);
    return night;
  },

  async workouts() {
    await latency();
    failIfAsked("The workout list");
    if (emptyIfAsked()) return [];
    return WORKOUTS.map((workout) => workout.summary);
  },

  async workout(id) {
    await latency();
    failIfAsked("The workout");
    const found = WORKOUTS.find((workout) => workout.summary.id === id);
    if (!found) {
      return { ...workoutFallback(MOCK_TODAY), id, splits: [], zones: [], samples: [], route: [], sections: [], elevation: null, vo2MaxBaseline: null, hrMaxBaseline: null, notes: [] };
    }
    return found.detail;
  },

  async deviceInfo() {
    await latency();
    failIfAsked("Device information");
    if (emptyIfAsked()) {
      return {
        ...demoDevice(),
        watchfaces: [],
        apps: [],
        alarms: [],
        music: { tracks: 0, playlists: [], availableSpaceMb: 0 },
        settings: [],
        batteryPercent: null,
      };
    }
    return withMockBattery(demoDevice());
  },

  async capabilities() {
    await latency();
    failIfAsked("The capability map");
    if (emptyIfAsked()) {
      // The real state before the first sync: the command rejects with `CommandError::NotRead`,
      // which the Device screen turns into its "not read yet" empty states rather than an error.
      throw new MockDataError("The capabilities read has not been made for this watch.");
    }
    return CAPABILITIES;
  },

  async music() {
    await latency();
    failIfAsked("The music list");
    if (emptyIfAsked()) {
      return {
        tracks: [],
        playlists: [],
        formats: [],
        maxTracks: null,
        availableSpaceMb: null,
        frameCount: 0,
        synced: false,
        readAt: MOCK_NOW,
      };
    }
    return {
      ...mockMusic,
      tracks: mockMusic.tracks.map((track) => ({ ...track })),
      playlists: mockMusic.playlists.map((playlist) => ({ ...playlist })),
    };
  },

  async deleteMusic(request: MusicDeleteRequest) {
    await latency();
    failIfAsked("The music delete");
    const trackIds = new Set(request.trackIds);
    const playlistIds = new Set(request.playlistIds);
    const tracks = mockMusic.tracks.filter(
      (track) => track.index === null || !trackIds.has(track.index),
    );
    const playlists = mockMusic.playlists.filter(
      (playlist) => playlist.id === null || !playlistIds.has(playlist.id),
    );
    mockMusic = {
      ...mockMusic,
      tracks,
      playlists,
      frameCount: tracks.length,
    };
    return {
      trackIds: [...trackIds],
      playlistIds: [...playlistIds],
      elapsedMs: 420,
    };
  },

  async manageWatchface(request: WatchfaceManageRequest): Promise<WatchfaceManageResult> {
    await latency();
    failIfAsked("The watchface change");
    const target = DEVICE.watchfaces.find((face) => face.fileName === request.fileName);
    if (target === undefined) {
      throw new MockDataError(
        "That face is no longer in the saved watchface list. Use Sync now to read the watch again.",
      );
    }
    if (request.operation === "delete") {
      if (target.factory) {
        throw new MockDataError(
          "That is a factory watchface. This build never deletes a factory face.",
        );
      }
      if (target.active) {
        throw new MockDataError(
          "That is the watchface the watch is showing. Switch to another face first.",
        );
      }
      DEVICE.watchfaces = DEVICE.watchfaces.filter((face) => face.fileName !== request.fileName);
    } else {
      DEVICE.watchfaces = DEVICE.watchfaces.map((face) => ({
        ...face,
        active: face.fileName === request.fileName,
        current: face.fileName === request.fileName,
      }));
    }
    return {
      operation: request.operation,
      fileName: request.fileName,
      acknowledged: true,
      activeAfter: DEVICE.watchfaces.find((face) => face.active)?.fileName ?? null,
      faces: DEVICE.watchfaces.map((face) => ({ ...face })),
      elapsedMs: 420,
    };
  },

  async uploadMusic(request: MusicUploadRequest, onProgress: (progress: MusicUploadProgress) => void) {
    failIfAsked("The music upload");
    const total = request.data.length;
    const storedName = "3f6c1f9e-0000-4000-8000-000000000001.mp3";
    // The Fit 4 order: the transfer finishes, then the watch asks for the title and artist.
    const stages: MusicUploadProgress[] = [
      { stage: "announced", sent: 0, total, elapsedMs: 0, connection: 1, maxConnections: 1, fraction: 0 },
      { stage: "identified", sent: 0, total, elapsedMs: 420, connection: 1, maxConnections: 1, fraction: 0.02 },
      { stage: "transferring", sent: Math.round(total / 2), total, elapsedMs: 18_000, connection: 1, maxConnections: 1, fraction: 0.52 },
      { stage: "transferring", sent: total, total, elapsedMs: 34_000, connection: 1, maxConnections: 1, fraction: 1 },
      { stage: "metadata", sent: total, total, elapsedMs: 35_000, connection: 1, maxConnections: 1, fraction: 1 },
      { stage: "complete", sent: total, total, elapsedMs: 35_200, connection: 1, maxConnections: 1, fraction: 1 },
    ];
    for (const stage of stages) {
      onProgress(stage);
      await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 900 : 220));
    }
    return {
      fileName: request.fileName,
      title: request.title,
      artist: request.artist,
      fileId: 1,
      songIndex: 1,
      metadataSent: true,
      watchFileName: storedName,
      bytesSent: total,
    };
  },

  async providerStatus() {
    await latency();
    failIfAsked("The Pocket Casts account");
    return providerStatusValue();
  },

  async acceptProviderNotice() {
    await latency();
    failIfAsked("The Pocket Casts notice");
    providerConsent = true;
    return providerStatusValue();
  },

  async pocketCastsSignIn(email, password) {
    await latency();
    failIfAsked("Pocket Casts sign-in");
    if (email.trim() === "" || password.length === 0 || password === "wrong") {
      throw new MockDataError(
        "Pocket Casts did not accept that email and password. If this account uses Google or Apple sign-in, it has no Pocket Casts password to enter here.",
      );
    }
    providerConsent = true;
    providerSignedIn = true;
    return providerStatusValue();
  },

  async providerSignOut() {
    await latency();
    failIfAsked("Pocket Casts sign-out");
    providerSignedIn = false;
    return providerStatusValue();
  },

  async providerSubscriptions() {
    await latency();
    failIfAsked("The Pocket Casts subscriptions");
    if (!providerSignedIn) throw new MockDataError("Sign in to Pocket Casts again.");
    return emptyIfAsked() ? [] : PROVIDER_PODCASTS;
  },

  async providerPodcastEpisodes(_provider, podcastId) {
    await latency();
    failIfAsked("The Pocket Casts episodes");
    if (!providerSignedIn) throw new MockDataError("Sign in to Pocket Casts again.");
    return emptyIfAsked() ? [] : withoutArchived(PROVIDER_EPISODES[podcastId] ?? []);
  },

  async providerNewReleases() {
    await latency();
    failIfAsked("The Pocket Casts new releases");
    if (!providerSignedIn) throw new MockDataError("Sign in to Pocket Casts again.");
    return emptyIfAsked() ? [] : withoutArchived(PROVIDER_NEW_RELEASES);
  },

  async providerUpNext() {
    await latency();
    failIfAsked("The Pocket Casts Up Next");
    if (!providerSignedIn) throw new MockDataError("Sign in to Pocket Casts again.");
    return emptyIfAsked() ? [] : withoutArchived(PROVIDER_UP_NEXT);
  },

  async providerPlaylists() {
    await latency();
    failIfAsked("The Pocket Casts playlists");
    if (!providerSignedIn) throw new MockDataError("Sign in to Pocket Casts again.");
    return emptyIfAsked() ? [] : PROVIDER_PLAYLISTS;
  },

  async providerPlaylistEpisodes(_provider, playlistId) {
    await latency();
    failIfAsked("The Pocket Casts playlist episodes");
    if (!providerSignedIn) throw new MockDataError("Sign in to Pocket Casts again.");
    return emptyIfAsked()
      ? []
      : withoutArchived(PROVIDER_PLAYLIST_EPISODES[playlistId] ?? []);
  },

  async providerArchiveEpisodes(_provider, items: ProviderArchiveItem[], archive: boolean) {
    await latency();
    failIfAsked("The Pocket Casts archive");
    if (!providerSignedIn) throw new MockDataError("Sign in to Pocket Casts again.");
    for (const item of items) {
      if (archive) mockArchivedEpisodes.add(item.id);
      else mockArchivedEpisodes.delete(item.id);
    }
  },

  async uploadProviderEpisode(
    request: ProviderUploadRequest,
    onDownloadProgress: (progress: ProviderDownloadProgress) => void,
    onProgress: (progress: MusicUploadProgress) => void,
  ) {
    failIfAsked("The episode download");
    const total = request.expectedSizeBytes ?? 1_000_000;
    const download: ProviderDownloadProgress[] = [
      { provider: request.provider, episodeId: request.episodeId, received: 0, total, fraction: 0 },
      { provider: request.provider, episodeId: request.episodeId, received: Math.round(total / 2), total, fraction: 0.5 },
      { provider: request.provider, episodeId: request.episodeId, received: total, total, fraction: 1 },
    ];
    for (const progress of download) {
      onDownloadProgress(progress);
      await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 700 : 180));
    }
    const stages: MusicUploadProgress[] = [
      { stage: "announced", sent: 0, total, elapsedMs: 0, connection: 1, maxConnections: 1, fraction: 0 },
      { stage: "identified", sent: 0, total, elapsedMs: 420, connection: 1, maxConnections: 1, fraction: 0.02 },
      { stage: "transferring", sent: Math.round(total / 2), total, elapsedMs: 18_000, connection: 1, maxConnections: 1, fraction: 0.52 },
      { stage: "transferring", sent: total, total, elapsedMs: 34_000, connection: 1, maxConnections: 1, fraction: 1 },
      { stage: "metadata", sent: total, total, elapsedMs: 35_000, connection: 1, maxConnections: 1, fraction: 1 },
      { stage: "complete", sent: total, total, elapsedMs: 35_200, connection: 1, maxConnections: 1, fraction: 1 },
    ];
    for (const stage of stages) {
      onProgress(stage);
      await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 900 : 220));
    }
    return {
      fileName: providerFileName(
        request.artist,
        request.title,
        request.expectedFormat ?? "mp3",
      ),
      title: request.title,
      artist: request.artist,
      fileId: 2,
      songIndex: 2,
      metadataSent: true,
      watchFileName: "3f6c1f9e-0000-4000-8000-000000000002.mp3",
      bytesSent: total,
    };
  },

  async youtubeToolStatus() {
    await latency();
    failIfAsked("The YouTube tools");
    return youtubeToolStatusValue();
  },

  async youtubeAcceptNotice() {
    await latency();
    failIfAsked("The YouTube notice");
    youtubeNoticeAccepted = true;
    return youtubeToolStatusValue();
  },

  async youtubeResolvePlaylist(url) {
    await latency();
    failIfAsked("The YouTube playlist");
    if (
      !url.includes("youtube") ||
      (!url.includes("list=") && !url.includes("v=") && !url.includes("youtu.be/"))
    ) {
      throw new MockDataError(
        "Paste a public YouTube or YouTube Music playlist, mix or video link.",
      );
    }
    if (mockYoutubeView === "missing-yt-dlp" || mockYoutubeView === "missing-ffmpeg") {
      throw new MockDataError(
        mockYoutubeView === "missing-yt-dlp" ? MOCK_YT_DLP_MISSING : MOCK_FFMPEG_MISSING,
      );
    }
    if (!youtubeNoticeAccepted) {
      throw new MockDataError(
        "YouTube network access is off. Read and accept the YouTube notice before loading a YouTube link.",
      );
    }
    const parsed = new URL(url);
    const list = parsed.searchParams.get("list");
    const video = parsed.searchParams.get("v");
    if (
      mockYoutubeView === "single" ||
      (video !== null && (list === null || list.startsWith("RD")))
    ) {
      return youtubeSingleValue(video);
    }
    if (
      mockYoutubeView === "mix" ||
      (list !== null && list.startsWith("RD") && !list.startsWith("RDMM"))
    ) {
      return youtubeMixValue();
    }
    return youtubePlaylistValue();
  },

  async youtubeDownload(
    request: YoutubeDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ) {
    failIfAsked("The YouTube download");
    if (!youtubeNoticeAccepted) {
      throw new MockDataError(
        "YouTube network access is off. Read and accept the YouTube notice before loading a YouTube link.",
      );
    }
    const items: YoutubeDownloadResult["items"] = [];
    for (const videoId of request.videoIds) {
      const existing = youtubeLibrary.find((track) => track.id === videoId);
      const item = YOUTUBE_ITEMS.find((entry) => entry.videoId === videoId);
      let track: LibraryTrack;
      if (existing) {
        // A fresh download replaces the row's playlist context, like the real manifest.
        track = { ...existing, playlistTitle: request.playlist?.title ?? null };
      } else if (item) {
        track = youtubeLibraryTrack(item, false, null, request.playlist?.title ?? null);
      } else {
        items.push({
          videoId,
          ok: false,
          track: null,
          error: "That video is not in the demo playlist.",
        });
        continue;
      }
      const total = track.sizeBytes;
      const progress: YoutubeDownloadProgress[] = [
        { videoId, stage: "downloading", fraction: 0, bytes: 0, message: null },
        { videoId, stage: "downloading", fraction: 0.5, bytes: Math.round(total / 2), message: null },
        { videoId, stage: "downloading", fraction: 1, bytes: total, message: null },
        { videoId, stage: "converting", fraction: 1, bytes: total, message: null },
        { videoId, stage: "done", fraction: 1, bytes: total, message: null },
      ];
      for (const event of progress) {
        onProgress(event);
        if (
          mockYoutubeView === "downloading" &&
          videoId === request.videoIds[0] &&
          event.fraction === 0.5
        ) {
          // Screenshot state: hold the first item mid-download so the progress bars and Cancel are
          // visible. Virtual time stops before this timer; the app never takes this branch.
          await new Promise((resolve) => setTimeout(resolve, 30_000));
        }
        await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 500 : 90));
      }
      youtubeLibrary = existing
        ? youtubeLibrary.map((entry) => (entry.id === track.id ? track : entry))
        : [track, ...youtubeLibrary];
      items.push({ videoId, ok: true, track, error: null });
    }
    return { items, cancelled: false };
  },

  async youtubeCancelDownload() {
    // The mock batch runs between awaits; a screenshot cannot observe a mid-batch cancel.
  },

  async spotifyToolStatus() {
    await latency();
    failIfAsked("The Spotify tools");
    return spotifyToolStatusValue();
  },

  async spotifyAcceptNotice() {
    await latency();
    failIfAsked("The Spotify notice");
    spotifyNoticeAccepted = true;
    return spotifyToolStatusValue();
  },

  async spotifyResolve(url, onProgress) {
    failIfAsked("The Spotify link");
    if (!url.includes("open.spotify.com")) {
      throw new MockDataError("Paste a public Spotify playlist, album or track link.");
    }
    if (mockSpotifyView === "missing") {
      throw new MockDataError(MOCK_SPOTDL_MISSING);
    }
    if (!spotifyNoticeAccepted) {
      throw new MockDataError(
        "Spotify network access is off. Read and accept the Spotify notice before loading a link.",
      );
    }
    if (cancelSpotifyResolve !== null) {
      throw new MockDataError(
        "A Spotify link is already loading. Wait for it to finish or cancel it.",
      );
    }
    let cancelled = false;
    const checkCancelled = () => {
      if (cancelled) throw new MockDataError(MOCK_SPOTIFY_CANCELLED);
    };
    cancelSpotifyResolve = () => {
      cancelled = true;
    };
    try {
      // Staged like the real run: start, read the list, match each song. `reading` holds at
      // "Matching 23 of 80" until Cancel, which the mock rejects like the backend does.
      const total = 80;
      onProgress({ stage: "starting", completed: null, total: null });
      await latency();
      checkCancelled();
      onProgress({ stage: "readingList", completed: null, total: null });
      await latency();
      checkCancelled();
      if (mockSpotifyView === "reading") {
        onProgress({ stage: "matching", completed: 23, total });
        await new Promise<never>((_, reject) => {
          cancelSpotifyResolve = () => {
            cancelled = true;
            reject(new MockDataError(MOCK_SPOTIFY_CANCELLED));
          };
        });
      }
      for (const completed of [23, 61, total]) {
        checkCancelled();
        onProgress({ stage: "matching", completed, total });
        await latency();
      }
      checkCancelled();
      onProgress({ stage: "done", completed: total, total });
      await latency();
      checkCancelled();
      return spotifyResolveValue();
    } finally {
      cancelSpotifyResolve = null;
    }
  },

  async spotifyCancelResolve() {
    cancelSpotifyResolve?.();
  },

  async spotifyDownload(
    request: SpotifyDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ) {
    failIfAsked("The Spotify download");
    if (!spotifyNoticeAccepted) {
      throw new MockDataError(
        "Spotify network access is off. Read and accept the Spotify notice before loading a link.",
      );
    }
    const items: SpotifyDownloadResult["items"] = [];
    for (const requested of request.items) {
      let track = youtubeLibrary.find((entry) => entry.id === requested.videoId);
      if (!track) {
        const seed = SPOTIFY_ITEMS.find((entry) => entry.spotifyId === requested.spotifyId);
        track = {
          id: requested.videoId,
          title: requested.title,
          artist: requested.artist,
          durationSeconds: requested.durationSeconds,
          sizeBytes: (requested.durationSeconds ?? (seed?.durationSeconds ?? 0)) * 16_000,
          format: "mp3",
          source: "spotify",
          playlistTitle: request.collection?.title ?? SPOTIFY_PLAYLIST_TITLE,
          downloadedAt: MOCK_NOW,
          onWatch: false,
          watchFile: null,
        };
      }
      const total = track.sizeBytes;
      const progress: YoutubeDownloadProgress[] = [
        { videoId: requested.videoId, stage: "downloading", fraction: 0, bytes: 0, message: null },
        { videoId: requested.videoId, stage: "downloading", fraction: 0.5, bytes: Math.round(total / 2), message: null },
        { videoId: requested.videoId, stage: "downloading", fraction: 1, bytes: total, message: null },
        { videoId: requested.videoId, stage: "converting", fraction: 1, bytes: total, message: null },
        { videoId: requested.videoId, stage: "done", fraction: 1, bytes: total, message: null },
      ];
      for (const event of progress) {
        onProgress(event);
        if (
          mockSpotifyView === "downloading" &&
          requested === request.items[0] &&
          event.fraction === 0.5
        ) {
          await new Promise((resolve) => setTimeout(resolve, 30_000));
        }
        await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 500 : 90));
      }
      if (!youtubeLibrary.some((entry) => entry.id === track.id)) {
        youtubeLibrary = [track, ...youtubeLibrary];
      }
      items.push({
        spotifyId: requested.spotifyId,
        videoId: requested.videoId,
        ok: true,
        track,
        error: null,
      });
    }
    return { items, cancelled: false };
  },

  async appleMusicToolStatus() {
    await latency();
    failIfAsked("The Apple Music tools");
    return appleMusicToolStatusValue();
  },

  async appleMusicAcceptNotice() {
    await latency();
    failIfAsked("The Apple Music notice");
    appleMusicNoticeAccepted = true;
    return appleMusicToolStatusValue();
  },

  async appleMusicResolve(url, onProgress) {
    failIfAsked("The Apple Music link");
    if (!url.includes("music.apple.com")) {
      throw new MockDataError("Paste a public Apple Music playlist or album link.");
    }
    if (mockAppleMusicView === "missing") {
      throw new MockDataError(MOCK_YT_DLP_MISSING);
    }
    if (!appleMusicNoticeAccepted) {
      throw new MockDataError(
        "Apple Music network access is off. Read and accept the Apple Music notice before loading a link.",
      );
    }
    // Staged like the real run: start, read the page, match each track. `reading` deliberately never
    // settles so the "Matching 23 of 80" screenshot is deterministic.
    const total = 80;
    onProgress({ stage: "starting", completed: null, total: null });
    await latency();
    onProgress({ stage: "readingList", completed: null, total: null });
    await latency();
    if (mockAppleMusicView === "reading") {
      onProgress({ stage: "matching", completed: 23, total });
      return new Promise<never>(() => {});
    }
    for (const completed of [23, 61, total]) {
      onProgress({ stage: "matching", completed, total });
      await latency();
    }
    onProgress({ stage: "done", completed: total, total });
    await latency();
    return appleMusicResolveValue();
  },

  async appleMusicDownload(
    request: AppleMusicDownloadRequest,
    onProgress: (progress: YoutubeDownloadProgress) => void,
  ) {
    failIfAsked("The Apple Music download");
    if (!appleMusicNoticeAccepted) {
      throw new MockDataError(
        "Apple Music network access is off. Read and accept the Apple Music notice before loading a link.",
      );
    }
    const items: AppleMusicDownloadResult["items"] = [];
    for (const requested of request.items) {
      let track = youtubeLibrary.find((entry) => entry.id === requested.videoId);
      if (!track) {
        track = {
          id: requested.videoId,
          title: requested.title,
          artist: requested.artist,
          durationSeconds: requested.durationSeconds,
          sizeBytes: (requested.durationSeconds ?? 0) * 16_000,
          format: "mp3",
          source: "youtube",
          playlistTitle: request.collection?.title ?? APPLE_MUSIC_TITLE,
          downloadedAt: MOCK_NOW,
          onWatch: false,
          watchFile: null,
        };
      }
      const total = track.sizeBytes;
      const progress: YoutubeDownloadProgress[] = [
        { videoId: requested.videoId, stage: "downloading", fraction: 0, bytes: 0, message: null },
        { videoId: requested.videoId, stage: "downloading", fraction: 0.5, bytes: Math.round(total / 2), message: null },
        { videoId: requested.videoId, stage: "downloading", fraction: 1, bytes: total, message: null },
        { videoId: requested.videoId, stage: "converting", fraction: 1, bytes: total, message: null },
        { videoId: requested.videoId, stage: "done", fraction: 1, bytes: total, message: null },
      ];
      for (const event of progress) {
        onProgress(event);
        if (
          mockAppleMusicView === "downloading" &&
          requested === request.items[0] &&
          event.fraction === 0.5
        ) {
          await new Promise((resolve) => setTimeout(resolve, 30_000));
        }
        await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 500 : 90));
      }
      if (!youtubeLibrary.some((entry) => entry.id === track.id)) {
        youtubeLibrary = [track, ...youtubeLibrary];
      }
      items.push({
        appleMusicId: requested.appleMusicId,
        videoId: requested.videoId,
        ok: true,
        track,
        error: null,
      });
    }
    return { items, cancelled: false };
  },


  async libraryTracks() {
    await latency();
    failIfAsked("The YouTube library");
    return youtubeLibraryValue();
  },

  async libraryDelete(ids: string[]) {
    await latency();
    failIfAsked("The YouTube library delete");
    const removed = new Set(ids);
    youtubeLibrary = youtubeLibrary.filter((track) => !removed.has(track.id));
    return youtubeLibraryValue();
  },

  async uploadLibraryTrack(
    id: string,
    _confirmed: boolean,
    _experimentalConfirmed: boolean,
    onProgress: (progress: MusicUploadProgress) => void,
  ) {
    failIfAsked("The YouTube upload");
    const track = youtubeLibrary.find((entry) => entry.id === id);
    if (!track) {
      throw new MockDataError("That library track is no longer available.");
    }
    for (const stage of mockUploadStages(track.sizeBytes)) {
      onProgress(stage);
      await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 900 : 220));
    }
    const result = mockUploadResult(track, 3);
    youtubeLibrary = youtubeLibrary.map((entry) =>
      entry.id === id ? { ...entry, onWatch: true, watchFile: result.watchFileName } : entry,
    );
    return result;
  },

  async traceEvents(afterSeq) {
    await latency();
    failIfAsked("The trace");
    if (emptyIfAsked()) return [];
    const end = Math.min(TOTAL_TRACE, Math.max(afterSeq + 1, 30));
    const events: TraceEvent[] = [];
    for (let seq = afterSeq + 1; seq <= end; seq += 1) events.push(makeTraceEvent(seq));
    return events;
  },

  onTraceEvent(listener) {
    traceListeners.add(listener);
    ensureTraceStream();
    return () => {
      traceListeners.delete(listener);
      if (traceListeners.size === 0 && streamingTrace !== null) {
        clearInterval(streamingTrace);
        streamingTrace = null;
      }
    };
  },

  async pair(deviceId, onProgress) {
    const stages: PairProgress[] = [
      { stage: "discovering", fraction: 0.08, title: "Finding the watch", detail: "Scanning the paired devices on the main channel." },
      { stage: "selecting", fraction: 0.2, title: "Checking the watch", detail: `${DEVICES.find((device) => device.id === deviceId)?.name ?? "The watch"} answered.` },
      { stage: "connecting", fraction: 0.42, title: "Connecting", detail: "Bluetooth link open; the watch is asking for confirmation on screen." },
      { stage: "authenticating", fraction: 0.68, title: "Authenticating", detail: "Authenticating. Accept the pairing prompt on the watch." },
      { stage: "capabilities", fraction: 0.88, title: "Reading the feature list", detail: "The watch answered the feature questions." },
    ];
    for (const stage of stages) {
      onProgress(stage);
      await new Promise((resolve) => setTimeout(resolve, mockMode === "slow" ? 1_500 : 800));
    }
    if (mockMode === "error") {
      const outcome: PairOutcome = { ok: false, deviceName: null, message: "The watch declined the pairing step." };
      onProgress({ stage: "failed", fraction: 1, title: "Pairing failed", detail: outcome.message ?? "" });
      return outcome;
    }
    const name = DEVICES.find((device) => device.id === deviceId)?.name ?? "Watch Fit 4";
    const device = DEVICES.find((entry) => entry.id === deviceId);
    if (device) device.pairing = "paired";
    onProgress({ stage: "done", fraction: 1, title: "Paired", detail: `${name} is ready. The credential is stored on this Mac.` });
    return { ok: true, deviceName: name, message: null };
  },
};

function METRIC_LABEL(metric: MetricId): string {
  return metric.charAt(0).toUpperCase() + metric.slice(1);
}

/* ------------------------------------------------------------------ helpers */

/** Count of generated daily rows, used by Diagnostics' data summary. */
export function generatedDayCount(): number {
  return DAY_METRICS.length;
}
