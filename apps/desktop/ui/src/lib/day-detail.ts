/**
 * Day details maths, kept out of the screen so it can be tested without a canvas.
 *
 * Every value is on the watch's own local clock: an ISO instant's date part decides whether it
 * belongs to the selected day or to the evening before, and its clock fields place it on the
 * 00:00–24:00 axis. A missing reading is `null` all the way to the chart, never a zero.
 */

import type {
  DayDetail,
  DayDetailMinute,
  DayDetailStress,
  DayDetailWorkout,
} from "../data/types";

export const DAY_DETAIL_METRICS = [
  "heartRate",
  "steps",
  "calories",
  "distance",
  "stress",
  "spo2",
  "sleep",
] as const;

export type DayDetailMetric = (typeof DAY_DETAIL_METRICS)[number];

export const DAY_DETAIL_LABELS: Record<DayDetailMetric, string> = {
  heartRate: "Heart rate",
  steps: "Steps",
  calories: "Calories",
  distance: "Distance",
  stress: "Stress",
  spo2: "SpO₂",
  sleep: "Sleep",
};

export const DAY_DETAIL_UNITS: Record<DayDetailMetric, string> = {
  heartRate: "bpm",
  steps: "steps",
  calories: "kcal",
  distance: "m",
  stress: "/ 100",
  spo2: "%",
  sleep: "",
};

export const DAY_DETAIL_STORAGE_KEY = "fit-reader.day-detail.metrics";

/** The minute of the selected local day an instant belongs to; the evening before is negative. */
export function minuteOfDay(instant: string, day: string): number {
  const date = instant.slice(0, 10);
  const hour = Number(instant.slice(11, 13));
  const minute = Number(instant.slice(14, 16));
  if (!Number.isFinite(hour) || !Number.isFinite(minute)) return 0;
  const clock = hour * 60 + minute;
  if (date === day) return clock;
  return date < day ? clock - 24 * 60 : clock + 24 * 60;
}

/** A cursor label on the 24-hour axis, clamped to the day. */
export function formatMinute(minute: number | null | undefined): string {
  if (minute === null || minute === undefined || !Number.isFinite(minute)) return "—";
  const clamped = Math.min(24 * 60, Math.max(0, Math.round(minute)));
  if (clamped === 24 * 60) return "24:00";
  const hour = Math.floor(clamped / 60);
  return `${String(hour).padStart(2, "0")}:${String(clamped % 60).padStart(2, "0")}`;
}

/** The band a stress score falls into, matching the day card's thresholds. */
export function levelForScore(score: number): "low" | "normal" | "high" {
  return score < 30 ? "low" : score < 60 ? "normal" : "high";
}

/** One value per minute of the day; a missing minute stays null. */
export function minuteValues(
  detail: DayDetail,
  key: "steps" | "kcal" | "distanceMeters" | "heartRate" | "spo2" | "restingHeartRate",
): (number | null)[] {
  const values: (number | null)[] = Array.from({ length: 24 * 60 }, () => null);
  for (const minute of detail.minutes) {
    const index = minuteOfDay(minute.ts, detail.date);
    if (index < 0 || index >= values.length) continue;
    values[index] = minute[key];
  }
  return values;
}

/** One workout-sample value per minute of the day; minutes without a sample stay null. */
export function workoutMinuteValues(
  detail: DayDetail,
  key: "heartRate" | "steps" | "kcal",
): (number | null)[] {
  const values: (number | null)[] = Array.from({ length: 24 * 60 }, () => null);
  for (const minute of detail.workoutMinutes) {
    const index = minuteOfDay(minute.ts, detail.date);
    if (index < 0 || index >= values.length) continue;
    values[index] = minute[key];
  }
  return values;
}

/**
 * A workout fill over the daily series.
 *
 * A workout sample only fills a minute whose stored daily value is null; a stored reading always
 * wins. `filled` holds just the filling values so the chart can draw them in a lighter tint, and
 * `values` is the combined series for the axis and the readout.
 */
export function fillWorkoutGaps(
  daily: (number | null)[],
  workout: (number | null)[],
): { values: (number | null)[]; filled: (number | null)[] } {
  const values: (number | null)[] = [];
  const filled: (number | null)[] = [];
  const length = Math.max(daily.length, workout.length);
  for (let index = 0; index < length; index += 1) {
    const stored = daily[index] ?? null;
    const sample = workout[index] ?? null;
    values.push(stored ?? sample);
    filled.push(stored === null ? sample : null);
  }
  return { values, filled };
}

/**
 * The chips that are actually drawn.
 *
 * A metric with no data for this day starts hidden without changing the saved choice; a toggle on
 * this day overrides that. Navigating to another day drops the overrides, so its own data decides
 * again.
 */
export function effectiveVisibility(
  saved: Record<DayDetailMetric, boolean>,
  has: Record<DayDetailMetric, boolean>,
  overrides: Partial<Record<DayDetailMetric, boolean>>,
): Record<DayDetailMetric, boolean> {
  return Object.fromEntries(
    DAY_DETAIL_METRICS.map((metric) => [
      metric,
      overrides[metric] ?? (saved[metric] && has[metric]),
    ]),
  ) as Record<DayDetailMetric, boolean>;
}

/**
 * A running total over a minute series.
 *
 * A gap carries the previous total forward, so the line stays continuous while the raw bars keep
 * their gaps. The first point is zero at midnight.
 */
export function cumulativeValues(values: (number | null)[]): (number | null)[] {
  let total = 0;
  return values.map((value) => {
    if (value !== null) total += value;
    return total;
  });
}

/** The value at a minute, or null when the minute has no reading. */
export function valueAt(values: (number | null)[], minute: number | null): number | null {
  if (minute === null || minute < 0 || minute >= values.length) return null;
  return values[Math.round(minute)] ?? null;
}

/** Workout spans in minute coordinates, clipped to the day. */
export function workoutRuns(detail: DayDetail): {
  start: number;
  end: number;
  label: string;
  kind: DayDetailWorkout["kind"];
}[] {
  return detail.workouts
    .map((workout: DayDetailWorkout) => ({
      start: minuteOfDay(workout.startTs, detail.date),
      end: minuteOfDay(workout.endTs, detail.date),
      label: workout.kindLabel,
      kind: workout.kind,
    }))
    .filter((run) => run.end > 0 && run.start < 24 * 60)
    .map((run) => ({
      start: Math.max(0, run.start),
      end: Math.min(24 * 60, run.end),
      label: run.label,
      kind: run.kind,
    }));
}

/** Stress intervals in minute coordinates, clipped to the day. */
export function stressRuns(detail: DayDetail): {
  start: number;
  end: number;
  score: number;
  level: "low" | "normal" | "high";
  label: string;
}[] {
  return detail.stress
    .map((entry: DayDetailStress) => {
      const start = Math.max(0, minuteOfDay(entry.startTs, detail.date));
      const end = Math.min(24 * 60, minuteOfDay(entry.endTs, detail.date));
      return {
        start,
        end,
        score: entry.score,
        level: entry.level,
        label: `${formatMinute(start)}–${formatMinute(end)} · ${entry.score} / 100`,
      };
    })
    .filter((run) => run.end > run.start);
}

/** The stress interval under a minute, if one covers it. */
export function stressAt(
  detail: DayDetail,
  minute: number | null,
): { start: number; end: number; score: number; level: "low" | "normal" | "high" } | null {
  if (minute === null) return null;
  return (
    stressRuns(detail).find((run) => minute >= run.start && minute < run.end) ?? null
  );
}

/** Every stage run on the day, for the sleep band. */
export function sleepStageRuns(detail: DayDetail): {
  start: number;
  end: number;
  label: string;
  row: number;
}[] {
  const night = detail.sleep;
  if (!night || night.stages.length === 0) return [];
  const rows = [...new Set(night.stages.map((stage) => stage.label))];
  return night.stages
    .map((stage) => ({
      start: Math.max(0, minuteOfDay(stage.start, detail.date)),
      end: Math.min(24 * 60, minuteOfDay(stage.end, detail.date)),
      label: stage.label,
      row: rows.indexOf(stage.label),
    }))
    .filter((run) => run.end > run.start);
}

/** The stage under a minute, if the night covers it. */
export function sleepAt(detail: DayDetail, minute: number | null): string | null {
  if (minute === null) return null;
  return sleepStageRuns(detail).find((run) => minute >= run.start && minute < run.end)?.label ?? null;
}

/** A metric's text value at the cursor, with its unit, or "No data". */
export function metricAt(detail: DayDetail, metric: DayDetailMetric, minute: number | null): string {
  if (metric === "stress") {
    const interval = stressAt(detail, minute);
    if (!interval) return "No data";
    return `${formatMinute(interval.start)}–${formatMinute(interval.end)} · ${interval.score} / 100 · ${interval.level}`;
  }
  if (metric === "sleep") {
    return sleepAt(detail, minute) ?? "No data";
  }
  const key =
    metric === "heartRate"
      ? "heartRate"
      : metric === "steps"
        ? "steps"
        : metric === "calories"
          ? "kcal"
          : metric === "distance"
            ? "distanceMeters"
            : "spo2";
  const value = valueAt(minuteValues(detail, key), minute);
  if (value === null) return "No data";
  return `${value} ${DAY_DETAIL_UNITS[metric]}`.trim();
}

/** The stored minutes that carry the given measure, for a chart's table. */
export function tableRows(
  detail: DayDetail,
  measure: "heartRate" | "steps" | "kcal" | "distanceMeters" | "spo2" | "restingHeartRate",
): { minute: number; value: number }[] {
  return detail.minutes
    .map((minute: DayDetailMinute) => ({
      minute: minuteOfDay(minute.ts, detail.date),
      value: minute[measure],
    }))
    .filter(
      (row): row is { minute: number; value: number } =>
        row.value !== null && row.minute >= 0 && row.minute < 24 * 60,
    );
}

/** Visibility map read from storage; all metrics are visible when nothing valid is saved. */
export function readDetailVisibility(
  storage: Pick<Storage, "getItem"> | null | undefined = typeof window === "undefined"
    ? null
    : window.localStorage,
): Record<DayDetailMetric, boolean> {
  const all = Object.fromEntries(
    DAY_DETAIL_METRICS.map((metric) => [metric, true]),
  ) as Record<DayDetailMetric, boolean>;
  if (!storage) return all;
  try {
    const raw = storage.getItem(DAY_DETAIL_STORAGE_KEY);
    if (!raw) return all;
    const saved: unknown = JSON.parse(raw);
    if (!Array.isArray(saved)) return all;
    const hidden = new Set(saved.filter((value): value is string => typeof value === "string"));
    for (const metric of DAY_DETAIL_METRICS) all[metric] = !hidden.has(metric);
    return all;
  } catch {
    return all;
  }
}

/** Persist the hidden metrics; the stored shape is a short list of names, never the data. */
export function writeDetailVisibility(
  visible: Record<DayDetailMetric, boolean>,
  storage: Pick<Storage, "setItem"> | null | undefined = typeof window === "undefined"
    ? null
    : window.localStorage,
): void {
  if (!storage) return;
  const hidden = DAY_DETAIL_METRICS.filter((metric) => !visible[metric]);
  try {
    storage.setItem(DAY_DETAIL_STORAGE_KEY, JSON.stringify(hidden));
  } catch {
    // A full or disabled store is not a reason to break the screen; the choice just does not stick.
  }
}
