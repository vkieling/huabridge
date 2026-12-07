/**
 * Pure transforms between the data source's rows and what a screen draws.
 *
 * Everything here is unit-tested (`derive.test.ts`); the screens do no arithmetic of their own, so
 * a total shown twice is computed once.
 */

import { addDays, formatMonth, isoMinutes, monthKey, weekdayIndex } from "./format";
import type {
  AreaProgress,
  HrMaxSource,
  HrZone,
  HrZoneMethod,
  HrZoneMethodChoice,
  HrZoneMethodSource,
  HrZoneThresholds,
  IsoDate,
  MetricId,
  MetricPoint,
  MetricSeries,
  RangeKey,
  RestingHrSource,
  SleepConsistency,
  SleepNight,
  SleepStageRun,
  WorkoutKind,
  WorkoutSample,
  WorkoutSplit,
} from "./types";
import type { Prefs } from "../lib/prefs";

/* ------------------------------------------------------------------ metrics */

export interface DayMetric {
  date: IsoDate;
  steps: number;
  kcal: number;
  distanceMeters: number;
  /** Each metric's own presence, including a recorded zero. */
  stepsRecorded: boolean;
  kcalRecorded: boolean;
  distanceRecorded: boolean;
  /** Null when the day had no heart-rate sample; means skip it instead of counting a zero. */
  heartRateAvg: number | null;
  /** Null when the watch recorded no resting value that day. */
  restingHeartRate: number | null;
  stressAvg: number | null;
  /** Null when the day had no SpO₂ sample; means skip it instead of counting a zero. */
  spo2Avg: number | null;
  sleepScore: number | null;
}

export interface MetricConfig {
  label: string;
  unit: string;
  aggregate: "sum" | "mean";
  better: "higher" | "lower";
  goal: number | null;
  digits: 0 | 1 | 2;
}

export const METRIC_CONFIG: Record<MetricId, MetricConfig> = {
  steps: { label: "Steps", unit: "steps", aggregate: "sum", better: "higher", goal: 10_000, digits: 0 },
  calories: { label: "Calories", unit: "kcal", aggregate: "sum", better: "higher", goal: 400, digits: 0 },
  distance: { label: "Distance", unit: "km", aggregate: "sum", better: "higher", goal: 8, digits: 2 },
  heartRate: { label: "Average heart rate", unit: "bpm", aggregate: "mean", better: "lower", goal: null, digits: 0 },
  restingHeartRate: {
    label: "Resting heart rate",
    unit: "bpm",
    aggregate: "mean",
    better: "lower",
    goal: null,
    digits: 0,
  },
  stress: { label: "Stress", unit: "/ 100", aggregate: "mean", better: "lower", goal: null, digits: 0 },
  spo2: { label: "Blood oxygen", unit: "%", aggregate: "mean", better: "higher", goal: null, digits: 0 },
  sleepScore: { label: "Sleep score", unit: "/ 100", aggregate: "mean", better: "higher", goal: null, digits: 0 },
};

/** Distance is stored in metres and shown in kilometres. */
export function metricValue(day: DayMetric, metric: MetricId): number | null {
  switch (metric) {
    case "steps":
      return day.steps;
    case "calories":
      return day.kcal;
    case "distance":
      return day.distanceMeters / 1000;
    case "heartRate":
      return day.heartRateAvg;
    case "restingHeartRate":
      return day.restingHeartRate;
    case "stress":
      return day.stressAvg;
    case "spo2":
      return day.spo2Avg;
    case "sleepScore":
      return day.sleepScore;
  }
}

interface Bucket {
  key: string;
  label?: string;
  values: number[];
  date: IsoDate;
}

function monthKeysThrough(latest: IsoDate, count: number): string[] {
  const [year, month] = latest.split("-").map(Number);
  const keys: string[] = [];
  for (let back = count - 1; back >= 0; back -= 1) {
    const date = new Date(Date.UTC(year, month - 1 - back, 1));
    keys.push(date.toISOString().slice(0, 7));
  }
  return keys;
}

/**
 * Aggregate daily rows into the selected window.
 *
 * `week` and `month` are daily buckets ending on the latest day in `days`; `year` is monthly
 * buckets over the last 12 months. Sum metrics add their buckets, mean metrics average them. A
 * day with no reading is a `null` point and is left out of every mean, so an empty day neither
 * counts as 0 nor enters the denominator.
 */
export function aggregateMetric(
  days: DayMetric[],
  metric: MetricId,
  range: RangeKey,
): MetricSeries {
  const config = METRIC_CONFIG[metric];
  const sorted = [...days].sort((a, b) => a.date.localeCompare(b.date));
  if (sorted.length === 0) {
    return {
      metric,
      label: config.label,
      unit: config.unit,
      range,
      bucket: range === "year" ? "month" : "day",
      points: [],
      average: null,
      aggregate: config.aggregate,
      total: null,
      best: null,
      baseline: null,
      goal: config.goal,
    };
  }
  const latest = sorted[sorted.length - 1].date;
  const bucket: "day" | "month" = range === "year" ? "month" : "day";
  const byDate = new Map(sorted.map((entry) => [entry.date, entry]));

  const buckets: Bucket[] = [];
  if (bucket === "day") {
    const windowDays = range === "week" ? 7 : 30;
    const from = addDays(latest, -(windowDays - 1));
    for (let offset = 0; offset < windowDays; offset += 1) {
      const date = addDays(from, offset);
      const entry = byDate.get(date);
      const value = entry ? metricValue(entry, metric) : null;
      buckets.push({ key: date, date, values: value === null ? [] : [value] });
    }
  } else {
    const firstMonth = monthKeysThrough(latest, 12)[0];
    const inWindow = sorted.filter((entry) => entry.date >= `${firstMonth}-01` && entry.date <= latest);
    for (const key of monthKeysThrough(latest, 12)) {
      const values = inWindow
        .filter((entry) => monthKey(entry.date) === key)
        .map((entry) => metricValue(entry, metric))
        .filter((value): value is number => value !== null);
      buckets.push({
        key,
        label: formatMonth(key).split(" ")[0],
        date: `${key}-01`,
        values,
      });
    }
  }

  const points: MetricPoint[] = buckets.map((entry) => {
    if (entry.values.length === 0) return { date: entry.date, value: null, bucketLabel: entry.label };
    const value =
      config.aggregate === "sum"
        ? entry.values.reduce((sum, part) => sum + part, 0)
        : entry.values.reduce((sum, part) => sum + part, 0) / entry.values.length;
    return {
      date: entry.key.length === 7 ? `${entry.key}-01` : entry.key,
      value: roundFor(value, config.digits),
      bucketLabel: entry.label,
    };
  });

  const present = points.filter((point): point is MetricPoint & { value: number } => point.value !== null);
  const average =
    present.length === 0
      ? null
      : roundFor(
          present.reduce((sum, point) => sum + point.value, 0) / present.length,
          config.digits,
        );
  const total =
    config.aggregate === "sum" && present.length > 0
      ? roundFor(
          present.reduce((sum, point) => sum + point.value, 0),
          config.digits,
        )
      : null;
  const bestPoint = present.reduce<MetricPoint | null>((best, point) => {
    if (!best || best.value === null) return point;
    const better = config.better === "higher" ? point.value > best.value : point.value < best.value;
    return better ? point : best;
  }, null);

  const baseline =
    range === "year" ? null : averageOfMetric(sorted.slice(-30), metric, config.digits);

  return {
    metric,
    label: config.label,
    unit: config.unit,
    range,
    bucket,
    points,
    average,
    aggregate: config.aggregate,
    total,
    best: bestPoint && bestPoint.value !== null ? { date: bestPoint.date, value: bestPoint.value } : null,
    baseline,
    goal: config.goal,
  };
}

function averageOfMetric(days: DayMetric[], metric: MetricId, digits: 0 | 1 | 2): number | null {
  const values = days
    .map((day) => metricValue(day, metric))
    .filter((value): value is number => value !== null);
  if (values.length === 0) return null;
  return roundFor(values.reduce((sum, value) => sum + value, 0) / values.length, digits);
}

export function roundFor(value: number, digits: 0 | 1 | 2): number {
  const factor = digits === 0 ? 1 : digits === 1 ? 10 : 100;
  return Math.round(value * factor) / factor;
}

/**
 * Whether a daily row carries this metric's own reading.
 *
 * Steps, calories and distance use their own Rust-provided flags, so a recorded zero is a reading
 * and a missing metric stays missing even when another metric has rows. The nullable measures are
 * their own evidence.
 */
export function dayMetricRecorded(day: DayMetric, metric: MetricId): boolean {
  if (metricValue(day, metric) === null) return false;
  if (metric === "steps") return day.stepsRecorded;
  if (metric === "calories") return day.kcalRecorded;
  if (metric === "distance") return day.distanceRecorded;
  return true;
}

/** True when at least one of the daily row's measures was recorded. */
export function dayHasRecords(day: DayMetric): boolean {
  return (
    dayMetricRecorded(day, "steps") ||
    dayMetricRecorded(day, "calories") ||
    dayMetricRecorded(day, "distance") ||
    day.heartRateAvg !== null ||
    day.restingHeartRate !== null ||
    day.stressAvg !== null ||
    day.spo2Avg !== null ||
    day.sleepScore !== null
  );
}

/**
 * One value per calendar day in a fixed window ending on `last`.
 *
 * Unlike `aggregateMetric`, the window is anchored to the requested last day even when the store
 * has no row for it (a day at the edge of a partial sync, or an empty range): a missing row is
 * `null`, not a zero, so the chart can keep its seven-day frame and still distinguish "never
 * recorded" from "recorded zero". Presence is checked per metric, never inferred from another
 * metric; a recorded zero with `stepsRecorded` stays zero.
 */
export function metricWindow(
  days: DayMetric[],
  metric: MetricId,
  last: IsoDate,
  length: number,
): MetricPoint[] {
  const byDate = new Map(days.map((entry) => [entry.date, entry]));
  return Array.from({ length }, (_, index) => {
    const date = addDays(last, index - (length - 1));
    const entry = byDate.get(date);
    return { date, value: entry && dayMetricRecorded(entry, metric) ? metricValue(entry, metric) : null };
  });
}

/** The mean for one weekday in a series, excluding a chosen date (today itself). */
export function weekdayAverage(series: MetricSeries, weekday: number, excludeDate: string): number | null {
  const values = series.points
    .filter((point) => point.value !== null && point.date !== excludeDate)
    .filter((point) => weekdayIndex(point.date) === weekday)
    .map((point) => point.value as number);
  if (values.length === 0) return null;
  return roundFor(values.reduce((sum, value) => sum + value, 0) / values.length, 0);
}

/* -------------------------------------------------------------------- zones */

/**
 * Huawei / Gadgetbridge lower bounds for Z1..Z5, as percentages.
 *
 * MHR: percent of the maximum. HRR: percent of the reserve added to resting. LTHR: percent of the
 * lactate-threshold estimate (resting + 85 % of the reserve).
 */
export const HR_ZONE_DEFAULT_THRESHOLDS: Record<HrZoneMethod, HrZoneThresholds> = {
  mhr: [50, 60, 70, 80, 90],
  hrr: [59, 74, 84, 88, 95],
  lthr: [67, 80, 89, 97, 102],
};

/** A gap longer than this is a pause or a dropped sample, not extra time in a zone. */
const MAX_SAMPLE_GAP_SECONDS = 60;

/** Broad labels for a method, shared by App settings and the workout card. */
export function hrZoneMethodLabel(method: HrZoneMethod): string {
  switch (method) {
    case "hrr":
      return "Heart-rate reserve";
    case "lthr":
      return "Lactate threshold";
    case "mhr":
      return "Maximum heart rate";
  }
}

/** How the maximum reference was chosen, for the settings preview and the workout card. */
export const HR_MAX_SOURCE_LABEL: Record<HrMaxSource, string> = {
  observed: "observed maximum",
  age: "220 − age",
  manual: "manual maximum",
};

/** How the resting reference was chosen. */
export const HR_RESTING_SOURCE_LABEL: Record<RestingHrSource, string> = {
  auto: "session minimum",
  manual: "manual resting value",
};

/** The posture a session is done in; Huawei scales its age-based maximum by it. */
type HrZonePosture = "upright" | "sitting" | "swimming" | "other";

/**
 * Bpm Huawei subtracts from an age-based maximum for the session's posture.
 *
 * `HuaweiHeartRateZonesSpec.getHRCorrection` keeps an upright session unchanged and lowers the
 * others, so a seated or swimming session's zones match what the watch would use.
 */
const HR_ZONE_POSTURE_CORRECTION: Record<HrZonePosture, number> = {
  upright: 0,
  sitting: 6,
  swimming: 10,
  other: 5,
};

/**
 * The posture Gadgetbridge infers from an activity it has no summary code for.
 *
 * Mirrors `HuaweiWorkoutUtils.getHRZonePostureTypeByActivity`; a kind without an entry there
 * (strength, HIIT) has no posture and gets no correction.
 */
const HR_ZONE_POSTURE_BY_KIND: Partial<Record<WorkoutKind, HrZonePosture>> = {
  running: "upright",
  indoorRun: "upright",
  walking: "upright",
  hiking: "upright",
  elliptical: "upright",
  cycling: "sitting",
  indoorCycle: "sitting",
  rowingMachine: "sitting",
  poolSwim: "swimming",
  openWaterSwim: "swimming",
  yoga: "other",
};

/**
 * The session's posture: the watch's own `1`–`4` code when it sent one, else the kind's mapping.
 *
 * Any other summary value is not a posture the watch reported, so the kind is tried instead.
 */
function hrZonePosture(postureType: number | null | undefined, kind: WorkoutKind | null | undefined): HrZonePosture | null {
  switch (postureType) {
    case 1:
      return "upright";
    case 2:
      return "sitting";
    case 3:
      return "swimming";
    case 4:
      return "other";
  }
  return kind ? HR_ZONE_POSTURE_BY_KIND[kind] ?? null : null;
}

function isHrZoneMethod(value: unknown): value is HrZoneMethod {
  return value === "mhr" || value === "hrr" || value === "lthr";
}

/** Plausible bpm; anything else acts as "not set". */
function validBpm(value: number | null | undefined): value is number {
  return typeof value === "number" && Number.isFinite(value) && value > 0;
}

/** The five lower bounds, using the custom list only when it is complete and ascending. */
function lowerBounds(method: HrZoneMethod, custom: readonly number[] | null | undefined): HrZoneThresholds {
  if (
    Array.isArray(custom) &&
    custom.length === 5 &&
    custom.every((part, index) => Number.isFinite(part) && part > 0 && (index === 0 || part > custom[index - 1]))
  ) {
    return custom as HrZoneThresholds;
  }
  return HR_ZONE_DEFAULT_THRESHOLDS[method];
}

function thresholdFor(
  custom: HrZoneConfig["customThresholds"],
  method: HrZoneMethod,
): readonly number[] | null {
  const value = custom?.[method];
  return Array.isArray(value) && value.length === 5 ? value : null;
}

/**
 * The bpm bounds for one method. Zone N spans [bound N, bound N+1); Z5 is open-ended and only
 * capped for display/counting at 10 % above the reference maximum.
 */
export function hrZoneBounds(
  method: HrZoneMethod,
  maxHeartRate: number,
  restingHeartRate: number,
  custom?: HrZoneConfig["customThresholds"],
): HrZone[] {
  const max = validBpm(maxHeartRate) ? maxHeartRate : 0;
  const resting = validBpm(restingHeartRate) ? restingHeartRate : 0;
  const reserve = Math.max(0, max - resting);
  const lactateThreshold = resting + reserve * 0.85;
  const percentages = lowerBounds(method, thresholdFor(custom, method));
  const lower = percentages.map((percent) => {
    if (method === "mhr") return Math.round((max * percent) / 100);
    if (method === "hrr") return Math.round(resting + (reserve * percent) / 100);
    return Math.round((lactateThreshold * percent) / 100);
  });
  const cap = Math.max(Math.round(max * 1.1), lower[4] + 1);
  return lower.map((minBpm, index) => ({
    zone: (index + 1) as HrZone["zone"],
    label: `Z${index + 1}`,
    minBpm,
    maxBpm: index === 4 ? cap : lower[index + 1],
    seconds: 0,
  }));
}

export interface HrZoneConfig {
  /** The stored preference; `recorded` resolves against `recordedMethod`. */
  method: HrZoneMethodChoice;
  /** The method the workout's own summary carried, when it had one. */
  recordedMethod?: HrZoneMethod | null;
  maxSource: HrMaxSource;
  /** 220 − age; absent until the person enters one. */
  age?: number | null;
  manualMaxHeartRate?: number | null;
  /** The 30-day observed baseline, when the store has one. */
  observedMaxHeartRate?: number | null;
  /** The session's own maximum, used when no 30-day baseline exists. */
  sessionMaxHeartRate?: number | null;
  /** The watch's own posture code: 1 upright, 2 sitting, 3 swimming, 4 other. */
  postureType?: number | null;
  /** The session kind, used for the posture when the summary carried no code. */
  workoutKind?: WorkoutKind | null;
  restingSource: RestingHrSource;
  manualRestingHeartRate?: number | null;
  /** The session's minimum, which is how the app has always stood in for resting HR. */
  autoRestingHeartRate?: number | null;
  /** Custom Z1..Z5 lower-bound percentages per method; null keeps the defaults. */
  customThresholds?: Partial<Record<HrZoneMethod, readonly number[] | null>> | null;
}

export interface HrZoneReference {
  method: HrZoneMethod;
  methodSource: HrZoneMethodSource;
  recordedMethod: HrZoneMethod | null;
  maxSource: HrMaxSource;
  restingSource: RestingHrSource;
  maxHeartRate: number;
  restingHeartRate: number;
  /** Bpm Huawei's posture table took off an age-based maximum; 0 when no correction applied. */
  maxHeartRateCorrection: number;
}

/** 220 − age, or null when no usable age is set. */
function ageLimitBpm(age: number | null | undefined): number | null {
  if (typeof age !== "number" || !Number.isFinite(age) || age <= 0) return null;
  return Math.round(220 - age);
}

/**
 * The method and the two bpm references every zone bound depends on.
 *
 * An age-based maximum is Huawei's `220 − age`, lowered by the posture correction. Without an age
 * the app falls back to what it observed; an observation above `220 − age` is a spike and is
 * ignored, so the session maximum or the age limit stands in. A manual maximum is used as typed.
 */
export function resolveHrZoneReference(config: HrZoneConfig): HrZoneReference {
  const recordedMethod = isHrZoneMethod(config.recordedMethod) ? config.recordedMethod : null;
  const method = config.method === "recorded" ? (recordedMethod ?? "mhr") : config.method;
  const methodSource: HrZoneMethodSource =
    config.method !== "recorded" ? "settings" : recordedMethod ? "workout" : "fallback";

  const ageLimit = ageLimitBpm(config.age);
  const withinAgeLimit = (value: number) => ageLimit === null || value <= ageLimit;
  let maxSource = config.maxSource;
  let maxHeartRate = 0;
  if (maxSource === "manual" && validBpm(config.manualMaxHeartRate)) {
    maxHeartRate = Math.round(config.manualMaxHeartRate);
  } else if (maxSource === "age" && ageLimit !== null) {
    maxHeartRate = Math.max(0, ageLimit);
  } else {
    // `observed`, or `age` without a usable age: the app has no estimate to stand on.
    maxSource = "observed";
    const observed =
      validBpm(config.observedMaxHeartRate) && withinAgeLimit(config.observedMaxHeartRate)
        ? Math.round(config.observedMaxHeartRate)
        : null;
    const session =
      validBpm(config.sessionMaxHeartRate) && withinAgeLimit(config.sessionMaxHeartRate)
        ? Math.round(config.sessionMaxHeartRate)
        : null;
    if (observed !== null) {
      maxHeartRate = observed;
    } else if (session !== null) {
      maxHeartRate = session;
    } else if (ageLimit !== null) {
      // Both observations are above the estimate, so the estimate itself is the reference.
      maxSource = "age";
      maxHeartRate = Math.max(0, ageLimit);
    }
  }

  let maxHeartRateCorrection = 0;
  if (maxSource === "age" && validBpm(maxHeartRate)) {
    const posture = hrZonePosture(config.postureType, config.workoutKind);
    if (posture !== null) {
      maxHeartRateCorrection = HR_ZONE_POSTURE_CORRECTION[posture];
      maxHeartRate = Math.max(1, maxHeartRate - maxHeartRateCorrection);
    }
  }

  let restingSource = config.restingSource;
  let restingHeartRate = 0;
  if (restingSource === "manual" && validBpm(config.manualRestingHeartRate)) {
    restingHeartRate = Math.round(config.manualRestingHeartRate);
  } else {
    restingSource = "auto";
    restingHeartRate = Math.round(config.autoRestingHeartRate ?? 0);
  }
  if (!validBpm(restingHeartRate)) restingHeartRate = 0;
  // A resting value at or above the maximum would make the reserve zero or negative.
  if (validBpm(maxHeartRate) && restingHeartRate >= maxHeartRate) {
    restingHeartRate = Math.max(0, maxHeartRate - 1);
  }

  return {
    method,
    methodSource,
    recordedMethod,
    maxSource,
    restingSource,
    maxHeartRate: validBpm(maxHeartRate) ? maxHeartRate : 0,
    restingHeartRate,
    maxHeartRateCorrection,
  };
}

/** The app preferences as a zone config for one workout. */
export function zoneConfigFromPrefs(
  prefs: Prefs,
  context: {
    recordedMethod?: HrZoneMethod | null;
    observedMaxHeartRate?: number | null;
    sessionMaxHeartRate?: number | null;
    autoRestingHeartRate?: number | null;
    postureType?: number | null;
    workoutKind?: WorkoutKind | null;
  },
): HrZoneConfig {
  return {
    method: prefs.zoneMethod,
    recordedMethod: context.recordedMethod ?? null,
    maxSource: prefs.maxHeartRateSource,
    age: prefs.maxHeartRateAge,
    manualMaxHeartRate: prefs.maxHeartRateManual,
    observedMaxHeartRate: context.observedMaxHeartRate ?? null,
    sessionMaxHeartRate: context.sessionMaxHeartRate ?? null,
    postureType: context.postureType ?? null,
    workoutKind: context.workoutKind ?? null,
    restingSource: prefs.restingHeartRateSource,
    manualRestingHeartRate: prefs.restingHeartRateManual,
    autoRestingHeartRate: context.autoRestingHeartRate ?? null,
    customThresholds: prefs.zoneThresholds,
  };
}

export interface HrZoneResult {
  zones: HrZone[];
  hrZoneMethod: HrZoneMethod;
  hrZoneMethodSource: HrZoneMethodSource;
  recordedHrZoneMethod: HrZoneMethod | null;
  hrMaxSource: HrMaxSource;
  restingHrSource: RestingHrSource;
  hrMaxReference: number;
  /** Bpm the posture took off an age-based maximum; 0 when the reference needed no correction. */
  hrMaxCorrection: number;
  restingHrReference: number;
}

/**
 * Time in heart-rate zones, weighted by each sample's own time until the next one.
 *
 * A sample at 400 s after the previous reading is a pause, so its weight is capped at 60 s; the
 * final sample keeps the previous gap. A sample below Z1, or above Z5's display cap, is not
 * counted. The method and the max/resting references come back with the zones so the card can say
 * how they were chosen.
 */
export function buildZones(samples: WorkoutSample[], config: HrZoneConfig): HrZoneResult {
  const reference = resolveHrZoneReference(config);
  const zones = hrZoneBounds(
    reference.method,
    reference.maxHeartRate,
    reference.restingHeartRate,
    config.customThresholds,
  );

  let previousGap = 1;
  for (let index = 0; index < samples.length; index += 1) {
    const sample = samples[index];
    const next = samples[index + 1];
    const gap = next ? Math.max(1, next.t - sample.t) : Math.max(1, previousGap);
    const seconds = Math.min(gap, MAX_SAMPLE_GAP_SECONDS);
    previousGap = seconds;
    if (sample.heartRate === null) continue;
    for (let zoneIndex = zones.length - 1; zoneIndex >= 0; zoneIndex -= 1) {
      const zone = zones[zoneIndex];
      if (sample.heartRate >= zone.minBpm && sample.heartRate <= zone.maxBpm) {
        zone.seconds += seconds;
        break;
      }
    }
  }
  for (const zone of zones) zone.seconds = Math.round(zone.seconds);

  return {
    zones,
    hrZoneMethod: reference.method,
    hrZoneMethodSource: reference.methodSource,
    recordedHrZoneMethod: reference.recordedMethod,
    hrMaxSource: reference.maxSource,
    restingHrSource: reference.restingSource,
    hrMaxReference: reference.maxHeartRate,
    hrMaxCorrection: reference.maxHeartRateCorrection,
    restingHrReference: reference.restingHeartRate,
  };
}

/* ------------------------------------------------------------------- splits */

/**
 * Kilometre splits from the per-second sample series. Distance comes from the speed field;
 * elevation gain from consecutive altitude readings. The last partial kilometre is kept when it
 * covers at least 100 m, so an 18.4 km run ends on a `0.40 km` split. Each split carries the
 * workout-relative time it ends at, which the route map uses to place its marker.
 */
export function buildSplits(samples: WorkoutSample[]): WorkoutSplit[] {
  const usable = samples.filter((sample) => sample.speedMps !== null);
  if (usable.length === 0) return [];
  const splits: WorkoutSplit[] = [];
  let distance = 0;
  let nextMark = 1000;
  let splitStart = usable[0].t;
  let splitStartDistance = 0;
  let elevation = 0;
  let previousAltitude: number | null = null;
  let hrSum = 0;
  let hrCount = 0;
  let lastT = usable[0].t;

  const push = (endT: number, endDistance: number) => {
    const seconds = Math.max(0, endT - splitStart);
    const meters = Math.max(1, endDistance - splitStartDistance);
    splits.push({
      index: splits.length + 1,
      distanceMeters: Math.round(meters),
      seconds: Math.round(seconds),
      // Keep the unrounded boundary: the marker is placed by interpolating between GPS points.
      endSeconds: endT,
      paceSecondsPerKm: Math.round(seconds / (meters / 1000)),
      elevationGainMeters: Math.round(elevation),
      avgHeartRate: hrCount > 0 ? Math.round(hrSum / hrCount) : null,
    });
    splitStart = endT;
    splitStartDistance = endDistance;
    elevation = 0;
    hrSum = 0;
    hrCount = 0;
  };

  for (let index = 0; index < usable.length; index += 1) {
    const sample = usable[index];
    const next = usable[index + 1];
    const dt = next ? Math.max(1, next.t - sample.t) : 1;
    const step = (sample.speedMps ?? 0) * dt;
    const previousDistance = distance;
    distance += step;
    if (sample.altitudeMeters !== null) {
      if (previousAltitude !== null && sample.altitudeMeters > previousAltitude) {
        elevation += sample.altitudeMeters - previousAltitude;
      }
      previousAltitude = sample.altitudeMeters;
    }
    if (sample.heartRate !== null) {
      hrSum += sample.heartRate;
      hrCount += 1;
    }
    lastT = sample.t + dt;

    while (distance >= nextMark && step > 0) {
      const share = (nextMark - previousDistance) / step;
      const boundaryT = sample.t + share * dt;
      push(boundaryT, nextMark);
      nextMark += 1000;
    }
  }

  const remainder = distance - splitStartDistance;
  if (remainder >= 100) push(lastT, distance);
  return splits;
}

/* -------------------------------------------------------------------- sleep */

/**
 * The label for a raw sleep stage code. Only `0x06` (light) and `0x07` (deep) are named; the
 * Fit 4 returns 1, 2, 3 and TruSleep returns its own values, so those stay raw.
 * Spec: `docs/data/sleep.md`.
 */
export function stageLabel(code: number, source: "truSleep" | "basic"): string {
  if (source === "basic") {
    if (code === 6) return "Light";
    if (code === 7) return "Deep";
    return `Stage ${code}`;
  }
  // The dictionary's numbers: 1 light, 2 REM, 3 deep, 4 awake, 5 nap.
  switch (code) {
    case 1:
      return "Light";
    case 2:
      return "REM";
    case 3:
      return "Deep";
    case 4:
      return "Awake";
    case 5:
      return "Nap";
    default:
      return `Stage ${code}`;
  }
}

export interface StageTotal {
  code: number;
  label: string;
  minutes: number;
  share: number;
}

/** Minutes per stage label, ordered by raw code, computed from the hypnogram's runs. */
export function stageTotals(stages: SleepStageRun[]): StageTotal[] {
  const byCode = new Map<number, { label: string; minutes: number }>();
  let total = 0;
  for (const stage of stages) {
    const minutes = Math.max(0, (Date.parse(stage.end) - Date.parse(stage.start)) / 60_000);
    if (minutes === 0) continue;
    total += minutes;
    const existing = byCode.get(stage.code);
    if (existing) existing.minutes += minutes;
    else byCode.set(stage.code, { label: stage.label, minutes });
  }
  return [...byCode.entries()]
    .sort(([a], [b]) => a - b)
    .map(([code, entry]) => ({
      code,
      label: entry.label,
      minutes: Math.round(entry.minutes),
      share: total === 0 ? 0 : entry.minutes / total,
    }));
}

/** Minutes from 18:00, so a bedtime just after midnight keeps sorting after 23:00. */
export function sleepClockMinutes(instant: string): number {
  const minutes = isoMinutes(instant);
  return minutes < 12 * 60 ? minutes + 24 * 60 - 18 * 60 : minutes - 18 * 60;
}

export function summarizeConsistency(nights: SleepNight[]): SleepConsistency {
  const rows = nights
    .map((night) => ({
      date: night.date,
      bedMinutes: sleepClockMinutes(night.bedTime),
      wakeMinutes: sleepClockMinutes(night.wakeTime),
      asleepMinutes: night.asleepMinutes,
    }))
    .sort((a, b) => a.date.localeCompare(b.date));
  if (rows.length === 0) {
    return {
      nights: [],
      medianBedMinutes: 0,
      medianWakeMinutes: 0,
      withinHalfHour: 0,
      windowNights: 0,
    };
  }
  const median = (values: number[]) => {
    const sorted = [...values].sort((a, b) => a - b);
    const middle = Math.floor(sorted.length / 2);
    return sorted.length % 2 === 0
      ? Math.round((sorted[middle - 1] + sorted[middle]) / 2)
      : sorted[middle];
  };
  const medianBed = median(rows.map((row) => row.bedMinutes));
  return {
    nights: rows,
    medianBedMinutes: medianBed,
    medianWakeMinutes: median(rows.map((row) => row.wakeMinutes)),
    withinHalfHour: rows.filter((row) => Math.abs(row.bedMinutes - medianBed) <= 30).length,
    windowNights: rows.length,
  };
}

/* --------------------------------------------------------------------- sync */

/** Progress over a sync's areas: a finished area counts 1, a running one a half. */
export function syncFraction(areas: AreaProgress[]): number {
  if (areas.length === 0) return 0;
  const score = areas.reduce((sum, area) => {
    if (area.state === "done" || area.state === "skipped" || area.state === "failed") return sum + 1;
    if (area.state === "running") return sum + 0.5;
    return sum;
  }, 0);
  return Math.min(1, score / areas.length);
}

export function syncRecordCount(areas: AreaProgress[]): number {
  return areas.reduce((sum, area) => sum + (area.state === "done" ? area.records ?? 0 : 0), 0);
}

export function failedAreas(areas: AreaProgress[]): AreaProgress[] {
  return areas.filter((area) => area.state === "failed");
}

/* -------------------------------------------------------------------- routes */

/** Bounding box of a route, with a small margin; used by the map when no tiles are loaded. */
export function routeBounds(
  points: { lat: number; lon: number }[],
): [[number, number], [number, number]] | null {
  if (points.length === 0) return null;
  const lats = points.map((point) => point.lat);
  const lons = points.map((point) => point.lon);
  const pad = 0.0015;
  return [
    [Math.min(...lons) - pad, Math.min(...lats) - pad],
    [Math.max(...lons) + pad, Math.max(...lats) + pad],
  ];
}
