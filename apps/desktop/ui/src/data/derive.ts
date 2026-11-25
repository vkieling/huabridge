/**
 * Pure transforms between the data source's rows and what a screen draws.
 *
 * Everything here is unit-tested (`derive.test.ts`); the screens do no arithmetic of their own, so
 * a total shown twice is computed once.
 */

import { addDays, formatMonth, isoMinutes, monthKey, weekdayIndex } from "./format";
import type {
  AreaProgress,
  DayCoverage,
  HrZone,
  IsoDate,
  MetricId,
  MetricPoint,
  MetricSeries,
  RangeKey,
  SleepConsistency,
  SleepNight,
  SleepStageRun,
  WorkoutSample,
  WorkoutSplit,
} from "./types";

/* ------------------------------------------------------------------ metrics */

export interface DayMetric {
  date: IsoDate;
  steps: number;
  kcal: number;
  distanceMeters: number;
  /** Per-metric presence; absent on the live path until the backend DTO carries it. */
  coverage?: DayCoverage;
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
 * A positive sum proves itself. A zero does not: the Rust DTO carries no nullable steps/kcal/
 * distance, so a zero could be a recorded zero or the absence of a sample. Only the optional
 * per-metric coverage can make that call; without it a zero is treated as missing. Heart rate,
 * stress, SpO₂ and sleep score already have nullable values and are their own evidence.
 */
export function dayMetricRecorded(day: DayMetric, metric: MetricId): boolean {
  const value = metricValue(day, metric);
  if (value === null) return false;
  if (metric === "steps" || metric === "calories" || metric === "distance") {
    const field = metric === "calories" ? "kcal" : metric === "distance" ? "distanceMeters" : "steps";
    const coverage = day.coverage?.[field];
    if (coverage !== undefined) return coverage;
    return value > 0;
  }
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
 * recorded" from "recorded zero". Coverage is checked per metric, never inferred from another
 * metric; a recorded zero with `coverage.steps` stays zero.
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

const ZONE_BOUNDS = [
  { zone: 1 as const, label: "Z1", low: 0.5, high: 0.6 },
  { zone: 2 as const, label: "Z2", low: 0.6, high: 0.7 },
  { zone: 3 as const, label: "Z3", low: 0.7, high: 0.8 },
  { zone: 4 as const, label: "Z4", low: 0.8, high: 0.9 },
  { zone: 5 as const, label: "Z5", low: 0.9, high: 1.0 },
];

/**
 * Time in heart-rate zones as a share of the observed maximum, the way the watch's own summary
 * reports it. A sample below 50 % of the maximum is outside the zones and not counted.
 */
export function buildZones(
  samples: WorkoutSample[],
  options: { maxHeartRate: number; restingHeartRate: number; intervalSeconds?: number },
): HrZone[] {
  const interval = options.intervalSeconds ?? 1;
  const max = options.maxHeartRate;
  const zones = ZONE_BOUNDS.map((bound) => ({
    zone: bound.zone,
    label: bound.label,
    minBpm:
      bound.zone === 1
        ? Math.max(Math.round(max * bound.low), options.restingHeartRate + 1)
        : Math.round(max * bound.low),
    maxBpm: bound.zone === 5 ? max : Math.round(max * bound.high),
    seconds: 0,
  }));

  for (const sample of samples) {
    if (sample.heartRate === null) continue;
    const match = zones.find((zone) => sample.heartRate !== null && sample.heartRate >= zone.minBpm && sample.heartRate <= zone.maxBpm);
    if (match) match.seconds += interval;
  }
  return zones;
}

/* ------------------------------------------------------------------- splits */

/**
 * Kilometre splits from the per-second sample series. Distance comes from the speed field;
 * elevation gain from consecutive altitude readings. The last partial kilometre is kept when it
 * covers at least 100 m, so a 21.3 km run ends on a `0.30 km` split. Each split carries the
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
 * The label for a raw sleep stage code. Only `0x06` (light) and `0x07` (deep) are named by
 * Gadgetbridge; the Fit 4 returns 1, 2, 3 and TruSleep returns its own values, so those stay raw.
 * Spec: `docs/data/sleep.md`, `HuaweiTrueSleepSequenceDataParser.java`.
 */
export function stageLabel(code: number, source: "truSleep" | "basic"): string {
  if (source === "basic") {
    if (code === 6) return "Light";
    if (code === 7) return "Deep";
    return `Stage ${code}`;
  }
  // The dictionary's numbers, named as Gadgetbridge names them
  // (`HuaweiSleepSessionProvider.sleepStageToActivityKind`): 1 light, 2 REM, 3 deep, 4 awake, 5 nap.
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
