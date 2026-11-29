/**
 * Workout-history helpers: the list's URL state, calendar-week summaries, summary-based personal
 * bests and a same-sport comparison. Everything here is pure so the Workouts screen keeps its
 * arithmetic in one tested place and never reads the watch.
 */

import {
  addDays,
  formatDate,
  formatDay,
  formatDistance,
  formatDuration,
  formatFixed,
  formatInt,
  formatPace,
  isoDateOf,
  weekdayIndex,
} from "../data/format";
import type { IsoDate, WorkoutDetail, WorkoutKind, WorkoutSummary } from "../data/types";
import { sportColor, sportForKind, type SportKey } from "./palette";

export type WorkoutKindFilter = "all" | "running" | "walking" | "cycling" | "strength" | "other";
export type WorkoutSort = "newest" | "longest" | "distance" | "vo2";
export type WorkoutRangePreset = "week" | "30d" | "12m" | "all" | "custom";

export const DEFAULT_WORKOUT_RANGE: WorkoutRangePreset = "30d";
export const DEFAULT_WORKOUT_KIND: WorkoutKindFilter = "all";
export const DEFAULT_WORKOUT_SORT: WorkoutSort = "newest";

export const WORKOUT_FILTER_OPTIONS: { value: WorkoutKindFilter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "running", label: "Running" },
  { value: "walking", label: "Walking" },
  { value: "cycling", label: "Cycling" },
  { value: "strength", label: "Strength" },
  { value: "other", label: "Other" },
];

export const WORKOUT_SORT_OPTIONS: { value: WorkoutSort; label: string }[] = [
  { value: "newest", label: "Newest" },
  { value: "longest", label: "Longest" },
  { value: "distance", label: "Distance" },
  { value: "vo2", label: "VO₂max" },
];

export const WORKOUT_RANGE_OPTIONS: { value: WorkoutRangePreset; label: string }[] = [
  { value: "week", label: "This week" },
  { value: "30d", label: "30 days" },
  { value: "12m", label: "12 months" },
  { value: "all", label: "All stored" },
  { value: "custom", label: "Custom" },
];

/** The list's query-string state. A missing or unknown value falls back to the screen's default. */
export interface WorkoutListQuery {
  range: WorkoutRangePreset;
  kind: WorkoutKindFilter;
  sort: WorkoutSort;
  /** Custom-range start, only kept when it is a real ISO calendar day. */
  from: IsoDate | "";
  /** Custom-range end, only kept when it is a real ISO calendar day. */
  to: IsoDate | "";
}

/** A resolved local-date window, with the preset that produced it. */
export interface ResolvedWorkoutRange {
  preset: WorkoutRangePreset;
  from: IsoDate;
  to: IsoDate;
  label: string;
  /** A custom range whose dates were missing, malformed or reversed. */
  invalid: boolean;
}

/** One sport's totals over a date window. Null means no session recorded that measure. */
export interface SportPeriodSummary {
  sport: SportKey;
  sessions: number;
  /** The watch summary's recorded workout time; it is not moving time and may include pauses. */
  recordedSeconds: number | null;
  distanceMeters: number | null;
  elevationGainMeters: number | null;
}

/** One calendar week and sport, with the equivalent prior period beside it. */
export interface WeeklyTrainingRow {
  weekStart: IsoDate;
  weekEnd: IsoDate;
  periodStart: IsoDate;
  periodEnd: IsoDate;
  previousFrom: IsoDate;
  previousTo: IsoDate;
  /** The week is clipped by the selected range or by today. */
  partial: boolean;
  /** Today falls inside this calendar week. */
  current: boolean;
  sport: SportKey;
  sessions: number;
  priorSessions: number;
  /** False when stored history does not reach the prior window, so its zero is unknown. */
  priorKnown: boolean;
  recordedSeconds: number | null;
  priorRecordedSeconds: number | null;
  distanceMeters: number | null;
  priorDistanceMeters: number | null;
  elevationGainMeters: number | null;
  priorElevationGainMeters: number | null;
}

/** The three summary-based records the Workouts screen shows. */
export interface PersonalBests {
  longestRun: WorkoutSummary | null;
  longestRide: WorkoutSummary | null;
  biggestClimb: WorkoutSummary | null;
}

export interface WorkoutComparisonRow {
  label: string;
  left: string;
  right: string;
}

export interface WorkoutComparison {
  sport: SportKey;
  rows: WorkoutComparisonRow[];
}

const STRENGTH_KINDS = new Set(["strengthTraining", "hiit", "yoga", "rowingMachine", "elliptical"]);

const SPORT_ORDER: SportKey[] = ["run", "walk", "cycle", "strength", "swim", "other"];

const SPORT_NAMES: Record<SportKey, string> = {
  run: "Running",
  walk: "Walking",
  cycle: "Cycling",
  strength: "Strength",
  swim: "Swimming",
  other: "Other",
};

/** Elevation gain is meaningful for these outdoor distance sessions only. */
const ELEVATION_KINDS = new Set<WorkoutKind>(["running", "trailRun", "walking", "hiking", "cycling"]);

/** A real `YYYY-MM-DD` day, rejecting a date the calendar would roll over. */
export function isIsoDate(value: string): boolean {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(value)) return false;
  const parsed = new Date(`${value}T00:00:00Z`);
  return !Number.isNaN(parsed.getTime()) && parsed.toISOString().slice(0, 10) === value;
}

function isRangePreset(value: string | null): value is WorkoutRangePreset {
  return (
    value === "30d" ||
    value === "week" ||
    value === "12m" ||
    value === "all" ||
    value === "custom"
  );
}

function isKindFilter(value: string | null): value is WorkoutKindFilter {
  return (
    value === "all" ||
    value === "running" ||
    value === "walking" ||
    value === "cycling" ||
    value === "strength" ||
    value === "other"
  );
}

function isSort(value: string | null): value is WorkoutSort {
  return value === "newest" || value === "longest" || value === "distance" || value === "vo2";
}

/** Reads the list's filters from a URL query string or a React Router search object. */
export function parseWorkoutListQuery(search: string | URLSearchParams): WorkoutListQuery {
  const params = typeof search === "string" ? new URLSearchParams(search) : search;
  const range = params.get("range");
  const kind = params.get("kind");
  const sort = params.get("sort");
  const from = params.get("from") ?? "";
  const to = params.get("to") ?? "";
  return {
    range: isRangePreset(range) ? range : DEFAULT_WORKOUT_RANGE,
    kind: isKindFilter(kind) ? kind : DEFAULT_WORKOUT_KIND,
    sort: isSort(sort) ? sort : DEFAULT_WORKOUT_SORT,
    from: isIsoDate(from) ? from : "",
    to: isIsoDate(to) ? to : "",
  };
}

/** The query string for a list state; defaults are omitted so the default URL stays clean. */
export function workoutListSearch(query: WorkoutListQuery): string {
  const params = new URLSearchParams();
  if (query.range !== DEFAULT_WORKOUT_RANGE) params.set("range", query.range);
  if (query.range === "custom") {
    if (query.from) params.set("from", query.from);
    if (query.to) params.set("to", query.to);
  }
  if (query.kind !== DEFAULT_WORKOUT_KIND) params.set("kind", query.kind);
  if (query.sort !== DEFAULT_WORKOUT_SORT) params.set("sort", query.sort);
  return params.toString();
}

/** A detail link that carries the list's filter, sort and range back to the list. */
export function workoutDetailHref(id: string, search: string): string {
  return `/workouts/${encodeURIComponent(id)}${search ? `?${search}` : ""}`;
}

/** The local-date window of a preset, resolved against today and the stored history. */
export function resolveWorkoutRange(
  query: WorkoutListQuery,
  workouts: WorkoutSummary[],
  today: IsoDate,
): ResolvedWorkoutRange {
  if (query.range === "custom") {
    if (query.from && query.to && query.from <= query.to) {
      return {
        preset: "custom",
        from: query.from,
        to: query.to,
        label: `${formatDate(query.from)} – ${formatDate(query.to)}`,
        invalid: false,
      };
    }
    const fallback = lastDays(today, 30);
    return { ...fallback, preset: "custom", label: "Last 30 days", invalid: true };
  }
  if (query.range === "all") {
    const dates = workouts
      .map((workout) => isoDateOf(workout.start))
      .filter(isIsoDate)
      .sort((left, right) => left.localeCompare(right));
    return {
      preset: "all",
      from: dates[0] ?? today,
      to: today,
      label: "All stored history",
      invalid: false,
    };
  }
  if (query.range === "week") {
    return { from: weekStartOf(today), to: today, preset: "week", label: "This week", invalid: false };
  }
  if (query.range === "12m") {
    return { ...lastDays(today, 365), preset: "12m", label: "Last 12 months", invalid: false };
  }
  return { ...lastDays(today, 30), preset: "30d", label: "Last 30 days", invalid: false };
}

function lastDays(today: IsoDate, days: number): Pick<ResolvedWorkoutRange, "from" | "to"> {
  return { from: addDays(today, -(days - 1)), to: today };
}

/** True when a workout's local start date falls inside the inclusive window. */
export function inWorkoutRange(workout: WorkoutSummary, from: IsoDate, to: IsoDate): boolean {
  const date = isoDateOf(workout.start);
  return date >= from && date <= to;
}

/** The list's kind filter. */
export function matchesWorkoutKind(workout: WorkoutSummary, filter: WorkoutKindFilter): boolean {
  if (filter === "all") return true;
  if (filter === "running") {
    return workout.kind === "running" || workout.kind === "trailRun" || workout.kind === "indoorRun";
  }
  if (filter === "walking") return workout.kind === "walking" || workout.kind === "hiking";
  if (filter === "cycling") return workout.kind === "cycling" || workout.kind === "indoorCycle";
  if (filter === "strength") return STRENGTH_KINDS.has(workout.kind);
  return (
    !["running", "trailRun", "indoorRun", "walking", "hiking", "cycling", "indoorCycle"].includes(
      workout.kind,
    ) && !STRENGTH_KINDS.has(workout.kind)
  );
}

/** Newest, longest, distance or VO₂max ordering; a missing value sorts last. */
export function sortedWorkouts(workouts: WorkoutSummary[], sort: WorkoutSort): WorkoutSummary[] {
  return [...workouts].sort((left, right) => {
    if (sort === "longest") return right.durationSeconds - left.durationSeconds;
    if (sort === "distance") return right.distanceMeters - left.distanceMeters;
    if (sort === "vo2") return (right.vo2Max ?? -1) - (left.vo2Max ?? -1);
    return right.start.localeCompare(left.start);
  });
}

export function sportLabel(sport: SportKey): string {
  return SPORT_NAMES[sport];
}

const SPORT_REPRESENTATIVE: Record<SportKey, WorkoutKind> = {
  run: "running",
  walk: "walking",
  cycle: "cycling",
  strength: "strengthTraining",
  swim: "poolSwim",
  other: "unknown",
};

/** The sport family's palette hue, for a weekly row's mark. */
export function sportKeyColor(sport: SportKey): string {
  return sportColor(SPORT_REPRESENTATIVE[sport]);
}

/**
 * Whether two sessions are the same sport for comparison.
 *
 * The broad families are enough for running, walking, riding and swimming variants. "Other" is
 * too broad (yoga and a rowing machine are not one sport), so it needs the exact watch kind.
 */
export function sameWorkoutSport(left: WorkoutSummary, right: WorkoutSummary): boolean {
  const sport = sportForKind(left.kind);
  if (sport !== sportForKind(right.kind)) return false;
  return sport === "other" ? left.kind === right.kind : true;
}

/** Monday of the local calendar week containing `date`. */
export function weekStartOf(date: IsoDate): IsoDate {
  return addDays(date, -((weekdayIndex(date) + 6) % 7));
}

/** The Sunday that closes the week starting at `weekStart`. */
export function weekEndOf(weekStart: IsoDate): IsoDate {
  return addDays(weekStart, 6);
}

/** `Mon 16 Nov – Sun 22 Nov`. */
export function formatWeekRange(weekStart: IsoDate): string {
  return `${formatDay(weekStart)} – ${formatDay(weekEndOf(weekStart))}`;
}

/** Signed metres for a recorded gain, or a dash when the watch did not report one. */
export function formatElevationGain(meters: number | null): string {
  if (meters === null) return "—";
  return meters > 0 ? `+${formatInt(meters)} m` : "0 m";
}

function addMeasure(current: number | null, value: number | null): number | null {
  if (value === null) return current;
  return (current ?? 0) + value;
}

function emptyPeriod(sport: SportKey): SportPeriodSummary {
  return {
    sport,
    sessions: 0,
    recordedSeconds: null,
    distanceMeters: null,
    elevationGainMeters: null,
  };
}

interface WorkoutIndex {
  byDate: Map<IsoDate, WorkoutSummary[]>;
  oldestStart: IsoDate | null;
}

/** Bucket every workout by its local start date once, so each week reads only its own days. */
function buildWorkoutIndex(workouts: WorkoutSummary[], kind: WorkoutKindFilter): WorkoutIndex {
  const byDate = new Map<IsoDate, WorkoutSummary[]>();
  let oldestStart: IsoDate | null = null;
  for (const workout of workouts) {
    const date = isoDateOf(workout.start);
    if (!isIsoDate(date)) continue;
    if (oldestStart === null || date < oldestStart) oldestStart = date;
    if (!matchesWorkoutKind(workout, kind)) continue;
    const rows = byDate.get(date);
    if (rows) rows.push(workout);
    else byDate.set(date, [workout]);
  }
  return { byDate, oldestStart };
}

function addWorkout(totals: SportPeriodSummary, workout: WorkoutSummary): void {
  totals.sessions += 1;
  totals.recordedSeconds = addMeasure(
    totals.recordedSeconds,
    workout.durationSeconds > 0 ? workout.durationSeconds : null,
  );
  totals.distanceMeters = addMeasure(
    totals.distanceMeters,
    workout.distanceMeters > 0 ? workout.distanceMeters : null,
  );
  totals.elevationGainMeters = addMeasure(
    totals.elevationGainMeters,
    workout.elevationGainMeters ?? null,
  );
}

function summarizeIndexed(
  index: WorkoutIndex,
  from: IsoDate,
  to: IsoDate,
): Map<SportKey, SportPeriodSummary> {
  const bySport = new Map<SportKey, SportPeriodSummary>();
  for (let date = from; date <= to; date = addDays(date, 1)) {
    for (const workout of index.byDate.get(date) ?? []) {
      const sport = sportForKind(workout.kind);
      const totals = bySport.get(sport) ?? emptyPeriod(sport);
      addWorkout(totals, workout);
      bySport.set(sport, totals);
    }
  }
  return bySport;
}

/** Totals per sport for the inclusive local-date window. */
export function summarizeSportPeriod(
  workouts: WorkoutSummary[],
  from: IsoDate,
  to: IsoDate,
): Map<SportKey, SportPeriodSummary> {
  return summarizeIndexed(buildWorkoutIndex(workouts, "all"), from, to);
}

/**
 * One row per week and sport in the range.
 *
 * Weeks start on Monday in the workout's local date. A week clipped by the selected range or by
 * today is marked partial, and its comparison window is the same number of days one week earlier
 * (not the whole previous calendar week). The previous window may include stored sessions outside
 * the selected range, because it is a like-for-like comparison rather than another list filter.
 */
export function weeklyTrainingSummaries(
  workouts: WorkoutSummary[],
  range: Pick<ResolvedWorkoutRange, "from" | "to">,
  today: IsoDate,
  kind: WorkoutKindFilter = "all",
): WeeklyTrainingRow[] {
  if (range.from > range.to || range.from > today) return [];
  const index = buildWorkoutIndex(workouts, kind);
  const rows: WeeklyTrainingRow[] = [];
  let weekStart = weekStartOf(range.from);
  while (weekStart <= range.to && weekStart <= today) {
    const weekEnd = weekEndOf(weekStart);
    const periodStart = weekStart < range.from ? range.from : weekStart;
    const periodEnd = earliest(weekEnd, range.to, today);
    if (periodStart <= periodEnd) {
      const previousFrom = addDays(periodStart, -7);
      const previousTo = addDays(periodEnd, -7);
      const current = summarizeIndexed(index, periodStart, periodEnd);
      const previous = summarizeIndexed(index, previousFrom, previousTo);
      const sports = new Set<SportKey>([...current.keys(), ...previous.keys()]);
      const ordered = SPORT_ORDER.filter((sport) => sports.has(sport));
      for (const sport of ordered) {
        const now = current.get(sport) ?? emptyPeriod(sport);
        const before = previous.get(sport) ?? emptyPeriod(sport);
        if (now.sessions === 0 && before.sessions === 0) continue;
        // A zero is only known when stored history reaches the prior window's first day, or when
        // that sport actually has a session there. Otherwise the empty row is unknown history.
        const priorKnown =
          index.oldestStart !== null &&
          (before.sessions > 0 || previousFrom >= index.oldestStart);
        rows.push({
          weekStart,
          weekEnd,
          periodStart,
          periodEnd,
          previousFrom,
          previousTo,
          partial: periodStart !== weekStart || periodEnd !== weekEnd,
          current: today >= weekStart && today <= weekEnd,
          sport,
          sessions: now.sessions,
          priorSessions: before.sessions,
          priorKnown,
          recordedSeconds: now.recordedSeconds,
          priorRecordedSeconds: before.recordedSeconds,
          distanceMeters: now.distanceMeters,
          priorDistanceMeters: before.distanceMeters,
          elevationGainMeters: now.elevationGainMeters,
          priorElevationGainMeters: before.elevationGainMeters,
        });
      }
    }
    weekStart = addDays(weekStart, 7);
  }
  // Latest week first; within a week the sport rail's order decides.
  return rows.sort((left, right) => {
    if (left.weekStart !== right.weekStart) return right.weekStart.localeCompare(left.weekStart);
    return SPORT_ORDER.indexOf(left.sport) - SPORT_ORDER.indexOf(right.sport);
  });
}

function earliest(...dates: IsoDate[]): IsoDate {
  return dates.reduce((first, next) => (next < first ? next : first));
}

/**
 * Deterministic tie break for equal records: the newer session wins, then the smaller id.
 *
 * A watch resync can store the same workout number again; the id makes the result stable even when
 * two sessions share a recorded start.
 */
function isPreferredTie(candidate: WorkoutSummary, best: WorkoutSummary): boolean {
  if (candidate.start !== best.start) return candidate.start > best.start;
  return candidate.id < best.id;
}

function distanceRecord(
  workouts: WorkoutSummary[],
  matches: (workout: WorkoutSummary) => boolean,
): WorkoutSummary | null {
  let best: WorkoutSummary | null = null;
  for (const workout of workouts) {
    if (!matches(workout) || workout.distanceMeters <= 0) continue;
    if (
      best === null ||
      workout.distanceMeters > best.distanceMeters ||
      (workout.distanceMeters === best.distanceMeters && isPreferredTie(workout, best))
    ) {
      best = workout;
    }
  }
  return best;
}

/**
 * Summary-only records: the longest recorded run and ride distance, and the biggest recorded
 * outdoor climb. Indoor runs and rides are included whenever the watch recorded their distance.
 */
export function personalBests(workouts: WorkoutSummary[]): PersonalBests {
  const run = distanceRecord(workouts, (workout) => sportForKind(workout.kind) === "run");
  const ride = distanceRecord(workouts, (workout) => sportForKind(workout.kind) === "cycle");
  let biggestClimb: WorkoutSummary | null = null;
  for (const workout of workouts) {
    if (!ELEVATION_KINDS.has(workout.kind)) continue;
    const gain = workout.elevationGainMeters;
    if (gain === null || gain <= 0) continue;
    if (
      biggestClimb === null ||
      gain > (biggestClimb.elevationGainMeters ?? 0) ||
      (gain === (biggestClimb.elevationGainMeters ?? 0) && isPreferredTie(workout, biggestClimb))
    ) {
      biggestClimb = workout;
    }
  }
  return { longestRun: run, longestRide: ride, biggestClimb };
}

function speedKph(workout: WorkoutDetail): number | null {
  if (workout.distanceMeters <= 0 || workout.durationSeconds <= 0) return null;
  return workout.distanceMeters / 1000 / (workout.durationSeconds / 3600);
}

function recordedGain(workout: WorkoutDetail): number | null {
  return workout.elevation?.gainMeters ?? workout.elevationGainMeters ?? null;
}

function splitSummary(workout: WorkoutDetail): string {
  if (workout.splits.length === 0) return "—";
  const fastest = Math.min(...workout.splits.map((split) => split.paceSecondsPerKm));
  const count = workout.splits.length === 1 ? "split" : "splits";
  return `${workout.splits.length} ${count} · fastest ${formatPace(fastest)}`;
}

function activityValue(workout: WorkoutDetail, sport: SportKey): string {
  if (sport === "run" || sport === "walk") {
    return workout.paceSecondsPerKm === null ? "—" : formatPace(workout.paceSecondsPerKm);
  }
  const speed = speedKph(workout);
  return speed === null ? "—" : `${formatFixed(speed, 1)} km/h`;
}

/**
 * Two sessions side by side, only when they are the same sport. Missing measures stay a dash;
 * duration and distance are never invented from the other session. Splits come from the stored
 * detail read, so a summary-only session says they were not recorded.
 */
export function compareWorkouts(
  left: WorkoutDetail | null,
  right: WorkoutDetail | null,
): WorkoutComparison | null {
  if (!left || !right || left.number === 0 || right.number === 0) return null;
  const sport = sportForKind(left.kind);
  if (!sameWorkoutSport(left, right)) return null;
  const activityLabel = sport === "run" || sport === "walk" ? "Pace" : "Speed";
  return {
    sport,
    rows: [
      {
        label: "Duration",
        left: left.durationSeconds > 0 ? formatDuration(left.durationSeconds) : "—",
        right: right.durationSeconds > 0 ? formatDuration(right.durationSeconds) : "—",
      },
      {
        label: "Distance",
        left: left.distanceMeters > 0 ? formatDistance(left.distanceMeters) : "—",
        right: right.distanceMeters > 0 ? formatDistance(right.distanceMeters) : "—",
      },
      {
        label: activityLabel,
        left: activityValue(left, sport),
        right: activityValue(right, sport),
      },
      {
        label: "Average heart rate",
        left: left.avgHeartRate === null ? "—" : `${formatInt(left.avgHeartRate)} bpm`,
        right: right.avgHeartRate === null ? "—" : `${formatInt(right.avgHeartRate)} bpm`,
      },
      {
        label: "Max heart rate",
        left: left.maxHeartRate === null ? "—" : `${formatInt(left.maxHeartRate)} bpm`,
        right: right.maxHeartRate === null ? "—" : `${formatInt(right.maxHeartRate)} bpm`,
      },
      {
        label: "Elevation gain",
        left: formatElevationGain(recordedGain(left)),
        right: formatElevationGain(recordedGain(right)),
      },
      {
        label: "Splits",
        left: splitSummary(left),
        right: splitSummary(right),
      },
    ],
  };
}
