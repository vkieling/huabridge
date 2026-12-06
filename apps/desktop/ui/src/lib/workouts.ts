/**
 * Workout-history helpers: the list's URL state, the per-sport period overview, summary-based
 * personal bests and a same-sport comparison. Everything here is pure so the Workouts screen keeps
 * its arithmetic in one tested place and never reads the watch.
 */

import {
  addDays,
  daysBetween,
  formatDate,
  formatDistance,
  formatDuration,
  formatFixed,
  formatInt,
  formatMonthLong,
  formatPace,
  isoDateOf,
  weekdayIndex,
} from "../data/format";
import type { IsoDate, WorkoutDetail, WorkoutKind, WorkoutSummary } from "../data/types";
import { sportColor, sportForKind, type SportKey } from "./palette";

export type WorkoutKindFilter = "all" | "running" | "walking" | "cycling" | "strength" | "other";
export type WorkoutSort = "newest" | "longest" | "distance" | "vo2";
/** Calendar periods; `all` and `custom` are windows rather than a single period. */
export type WorkoutRangePreset = "week" | "month" | "year" | "all" | "custom";
/** A calendar period length: the unit the range and its prior span follow. */
type PeriodUnit = "week" | "month" | "year";

export const DEFAULT_WORKOUT_RANGE: WorkoutRangePreset = "week";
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
  { value: "week", label: "Week" },
  { value: "month", label: "Month" },
  { value: "year", label: "Year" },
  { value: "all", label: "All stored" },
  { value: "custom", label: "Custom" },
];

/** Old links keep working: a rolling 30 days is this month, 12 months is this year. */
function rangeAlias(value: string | null): WorkoutRangePreset | null {
  if (value === "30d") return "month";
  if (value === "12m") return "year";
  if (value === "12w") return "week";
  return null;
}

/** The list's query-string state. A missing or unknown value falls back to the screen's default. */
export interface WorkoutListQuery {
  range: WorkoutRangePreset;
  kind: WorkoutKindFilter;
  sort: WorkoutSort;
  /** Custom-range start, only kept when it is a real ISO calendar day. */
  from: IsoDate | "";
  /** Custom-range end, only kept when it is a real ISO calendar day. */
  to: IsoDate | "";
  /** A steppable period's first day; empty is the current period, so the default URL stays clean. */
  at: IsoDate | "";
}

/** A resolved local-date window, with the preset that produced it. */
export interface ResolvedWorkoutRange {
  preset: WorkoutRangePreset;
  from: IsoDate;
  to: IsoDate;
  /** The period's calendar name: `17–23 Nov 2026`, `November 2026`, `2026`. */
  label: string;
  /** A custom range whose dates were missing, malformed or reversed. */
  invalid: boolean;
  /** The period's first calendar day; empty for a current period, `all` or `custom`. */
  periodStart: IsoDate | "";
  /** Today falls in this calendar period. */
  current: boolean;
  /** `at` anchors for the neighbouring periods, when a step exists. */
  previousAt: IsoDate | "";
  nextAt: IsoDate | "";
}

/** One sport's totals over a date window. Null means no session recorded that measure. */
interface SportPeriodSummary {
  sport: SportKey;
  sessions: number;
  /** The watch summary's recorded workout time; it is not moving time and may include pauses. */
  recordedSeconds: number | null;
  distanceMeters: number | null;
  elevationGainMeters: number | null;
}

/** The measures a sport overview row and its total share. Null is a measure none recorded. */
export interface SportOverviewTotals {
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

/** One sport over the whole selected period, with the equivalent prior period beside it. */
export interface SportOverviewRow extends SportOverviewTotals {
  sport: SportKey;
}

/** The panel's data: a row per sport, a total when several are listed, and the prior window. */
export interface SportOverview {
  rows: SportOverviewRow[];
  /** Present only when more than one sport is listed. */
  total: SportOverviewTotals | null;
  /** The compared window; null for All stored, which has no prior period. */
  prior: { from: IsoDate; to: IsoDate } | null;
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

const SPORT_ORDER: SportKey[] = ["run", "walk", "cycle", "strength", "swim", "other"];

/** Each kind filter names one of the palette's sport families. */
const FILTER_SPORT: Record<Exclude<WorkoutKindFilter, "all">, SportKey> = {
  running: "run",
  walking: "walk",
  cycling: "cycle",
  strength: "strength",
  other: "other",
};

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
    value === "week" ||
    value === "month" ||
    value === "year" ||
    value === "all" ||
    value === "custom"
  );
}

/** True for the presets that select one calendar period and can step to a neighbour. */
export function isPeriodPreset(
  preset: WorkoutRangePreset,
): preset is "week" | "month" | "year" {
  return preset === "week" || preset === "month" || preset === "year";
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
  const rawRange = params.get("range");
  const kind = params.get("kind");
  const sort = params.get("sort");
  const from = params.get("from") ?? "";
  const to = params.get("to") ?? "";
  const at = params.get("at") ?? "";
  return {
    range: isRangePreset(rawRange)
      ? rawRange
      : (rangeAlias(rawRange) ?? DEFAULT_WORKOUT_RANGE),
    kind: isKindFilter(kind) ? kind : DEFAULT_WORKOUT_KIND,
    sort: isSort(sort) ? sort : DEFAULT_WORKOUT_SORT,
    from: isIsoDate(from) ? from : "",
    to: isIsoDate(to) ? to : "",
    at: isIsoDate(at) ? at : "",
  };
}

/** The query string for a list state; defaults are omitted so the default URL stays clean. */
export function workoutListSearch(query: WorkoutListQuery): string {
  const params = new URLSearchParams();
  if (query.range !== DEFAULT_WORKOUT_RANGE) params.set("range", query.range);
  if (query.range === "custom") {
    if (query.from) params.set("from", query.from);
    if (query.to) params.set("to", query.to);
  } else if (isPeriodPreset(query.range) && query.at) {
    params.set("at", query.at);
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
        periodStart: "",
        current: query.to >= today,
        previousAt: "",
        nextAt: "",
      };
    }
    return { ...periodRange("week", today), preset: "custom", invalid: true };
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
      periodStart: "",
      current: true,
      previousAt: "",
      nextAt: "",
    };
  }
  return periodRange(query.range, today, query.at);
}

/**
 * One calendar week, month or year, clipped to today.
 *
 * `at` anchors a past period; a missing, malformed or future anchor is the current period. The
 * period is always its full calendar span in the label (`17–23 Nov 2026`), while `to` stops at
 * today so nothing past it is read or counted.
 */
function periodRange(
  preset: PeriodUnit,
  today: IsoDate,
  at: IsoDate | "" = "",
): ResolvedWorkoutRange {
  const currentStart = startOfPeriod(today, preset);
  const requested = at !== "" && at <= today ? startOfPeriod(at, preset) : currentStart;
  const periodEnd = endOfPeriod(requested, preset);
  const current = requested === currentStart;
  const next = nextPeriodStart(requested, preset);
  return {
    preset,
    from: requested,
    to: periodEnd > today ? today : periodEnd,
    label: formatPeriodLabel(preset, requested),
    invalid: false,
    periodStart: current ? "" : requested,
    current,
    previousAt: shiftPeriod(requested, preset, -1),
    nextAt: next <= today ? next : "",
  };
}

function isoOf(year: number, month: number, day: number): IsoDate {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${String(year).padStart(4, "0")}-${pad(month)}-${pad(day)}`;
}

function dateParts(date: IsoDate): { year: number; month: number; day: number } {
  const [year, month, day] = date.split("-").map(Number);
  return { year, month, day };
}

function daysInMonth(year: number, month: number): number {
  return new Date(Date.UTC(year, month, 0)).getUTCDate();
}

/** The first day of the week/month/year period that contains `date`. */
function startOfPeriod(date: IsoDate, unit: PeriodUnit): IsoDate {
  if (unit === "week") return weekStartOf(date);
  if (unit === "month") return `${date.slice(0, 7)}-01`;
  return `${date.slice(0, 4)}-01-01`;
}

/** The last day of a period that starts on `start`. */
function endOfPeriod(start: IsoDate, unit: PeriodUnit): IsoDate {
  if (unit === "week") return addDays(start, 6);
  if (unit === "month") return addDays(nextPeriodStart(start, unit), -1);
  return `${start.slice(0, 4)}-12-31`;
}

/** The first day of the period after the one that starts on `start`. */
function nextPeriodStart(start: IsoDate, unit: PeriodUnit): IsoDate {
  if (unit === "week") return addDays(start, 7);
  if (unit === "month") {
    const { year, month } = dateParts(start);
    return month === 12 ? isoOf(year + 1, 1, 1) : isoOf(year, month + 1, 1);
  }
  return isoOf(dateParts(start).year + 1, 1, 1);
}

/** Moves a date one week/month/year earlier or later, clamping to the shorter month. */
function shiftPeriod(date: IsoDate, unit: PeriodUnit, direction: 1 | -1): IsoDate {
  if (unit === "week") return addDays(date, 7 * direction);
  const { year, month, day } = dateParts(date);
  if (unit === "month") {
    const index = year * 12 + (month - 1) + direction;
    const targetYear = Math.floor(index / 12);
    const targetMonth = index - targetYear * 12 + 1;
    return isoOf(targetYear, targetMonth, Math.min(day, daysInMonth(targetYear, targetMonth)));
  }
  const targetYear = year + direction;
  return isoOf(targetYear, month, Math.min(day, daysInMonth(targetYear, month)));
}

/**
 * The calendar name of a period: `17–23 Nov 2026`, `November 2026`, `2026`.
 *
 * A week inside one month compresses the repeated month, matching the date range the custom
 * fields already show; a week across two months spells both dates out.
 */
export function formatPeriodLabel(unit: PeriodUnit, start: IsoDate): string {
  if (unit === "year") return start.slice(0, 4);
  if (unit === "month") return formatMonthLong(start.slice(0, 7));
  const end = addDays(start, 6);
  if (start.slice(0, 7) === end.slice(0, 7)) {
    return `${dateParts(start).day}–${formatDate(end)}`;
  }
  return `${formatDate(start)} – ${formatDate(end)}`;
}

/** True when a workout's local start date falls inside the inclusive window. */
export function inWorkoutRange(workout: WorkoutSummary, from: IsoDate, to: IsoDate): boolean {
  const date = isoDateOf(workout.start);
  return date >= from && date <= to;
}

/**
 * The list's kind filter, which follows the same sport families as the palette.
 *
 * A family filter is the overview row it would produce, so the rowing machine and the elliptical
 * are Other rather than Strength, and the swim kinds stay in Swimming.
 */
export function matchesWorkoutKind(workout: WorkoutSummary, filter: WorkoutKindFilter): boolean {
  if (filter === "all") return true;
  return sportForKind(workout.kind) === FILTER_SPORT[filter];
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

/** The watch kind whose symbol and colour stand for a sport family. */
export function sportKind(sport: SportKey): WorkoutKind {
  return SPORT_REPRESENTATIVE[sport];
}

/** The sport family's palette hue, for a sport row's mark. */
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

/** Every sport's totals in the inclusive local-date window, honouring the kind filter. */
function summarizeSports(
  workouts: WorkoutSummary[],
  from: IsoDate,
  to: IsoDate,
  kind: WorkoutKindFilter,
): Map<SportKey, SportPeriodSummary> {
  const bySport = new Map<SportKey, SportPeriodSummary>();
  for (const workout of workouts) {
    if (!matchesWorkoutKind(workout, kind)) continue;
    const date = isoDateOf(workout.start);
    if (date < from || date > to) continue;
    const sport = sportForKind(workout.kind);
    const totals = bySport.get(sport) ?? emptyPeriod(sport);
    addWorkout(totals, workout);
    bySport.set(sport, totals);
  }
  return bySport;
}

/** The oldest stored local start date, which says whether a prior window is real history. */
function oldestWorkoutDate(workouts: WorkoutSummary[]): IsoDate | null {
  let oldest: IsoDate | null = null;
  for (const workout of workouts) {
    const date = isoDateOf(workout.start);
    if (!isIsoDate(date)) continue;
    if (oldest === null || date < oldest) oldest = date;
  }
  return oldest;
}

/**
 * The window a period is compared against.
 *
 * A week, month or year compares against the same span one unit earlier (so a month clipped at
 * today compares against the matching days of the previous month); a custom range compares against
 * the equally long span immediately before it. All stored history has no prior period.
 */
function priorWindow(
  range: Pick<ResolvedWorkoutRange, "preset" | "from" | "to">,
): { from: IsoDate; to: IsoDate } | null {
  if (range.preset === "all") return null;
  if (range.preset === "custom") {
    const to = addDays(range.from, -1);
    return { from: addDays(to, -daysBetween(range.from, range.to)), to };
  }
  return {
    from: shiftPeriod(range.from, range.preset, -1),
    to: shiftPeriod(range.to, range.preset, -1),
  };
}

/** The whole-period sum across every listed sport, shown when more than one is listed. */
function overviewTotal(rows: SportOverviewRow[]): SportOverviewTotals | null {
  if (rows.length < 2) return null;
  // A total's prior is only a measured comparison when every listed sport has known history there.
  const priorKnown = rows.every((row) => row.priorKnown);
  return {
    sessions: rows.reduce((sum, row) => sum + row.sessions, 0),
    priorSessions: rows.reduce((sum, row) => sum + row.priorSessions, 0),
    priorKnown,
    recordedSeconds: rows.reduce<number | null>(
      (sum, row) => addMeasure(sum, row.recordedSeconds),
      null,
    ),
    priorRecordedSeconds: priorKnown
      ? rows.reduce<number | null>((sum, row) => addMeasure(sum, row.priorRecordedSeconds), null)
      : null,
    distanceMeters: rows.reduce<number | null>(
      (sum, row) => addMeasure(sum, row.distanceMeters),
      null,
    ),
    priorDistanceMeters: priorKnown
      ? rows.reduce<number | null>((sum, row) => addMeasure(sum, row.priorDistanceMeters), null)
      : null,
    elevationGainMeters: rows.reduce<number | null>(
      (sum, row) => addMeasure(sum, row.elevationGainMeters),
      null,
    ),
    priorElevationGainMeters: priorKnown
      ? rows.reduce<number | null>(
          (sum, row) => addMeasure(sum, row.priorElevationGainMeters),
          null,
        )
      : null,
  };
}

/**
 * One row per sport over the whole selected period, with the equivalent prior period beside it.
 *
 * The window is the range at the top of the screen, clipped at today, and the kind filter narrows
 * both windows. Only sports with a session in either window are listed, so a drop to zero stays
 * visible. Prior figures follow `priorWindow`; a prior window that starts before the oldest stored
 * session and holds no session for that sport is unknown history, not a measured zero.
 */
export function sportPeriodOverview(
  workouts: WorkoutSummary[],
  range: Pick<ResolvedWorkoutRange, "preset" | "from" | "to">,
  today: IsoDate,
  kind: WorkoutKindFilter = "all",
): SportOverview {
  const to = range.to > today ? today : range.to;
  if (range.from > to) return { rows: [], total: null, prior: null };
  const current = summarizeSports(workouts, range.from, to, kind);
  const prior = priorWindow(range);
  const previous = prior
    ? summarizeSports(workouts, prior.from, prior.to, kind)
    : new Map<SportKey, SportPeriodSummary>();
  const oldest = oldestWorkoutDate(workouts);
  const sports = new Set<SportKey>([...current.keys(), ...previous.keys()]);
  const rows: SportOverviewRow[] = [];
  for (const sport of SPORT_ORDER.filter((key) => sports.has(key))) {
    const now = current.get(sport) ?? emptyPeriod(sport);
    const before = previous.get(sport) ?? emptyPeriod(sport);
    if (now.sessions === 0 && before.sessions === 0) continue;
    // A zero is only known when stored history reaches the prior window's first day, or when that
    // sport actually has a session there. Otherwise the empty row is unknown history.
    const priorKnown =
      prior !== null && oldest !== null && (before.sessions > 0 || prior.from >= oldest);
    rows.push({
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
  return { rows, total: overviewTotal(rows), prior };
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
