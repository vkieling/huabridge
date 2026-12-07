/**
 * Workout history arithmetic: date windows, Monday-based weeks, missing measures, summary-based
 * personal bests, the same-sport comparison and the URL state that keeps the list intact.
 */

import { describe, expect, it } from "vitest";

import type { WorkoutDetail, WorkoutKind, WorkoutSummary } from "../data/types";
import {
  compareWorkouts,
  formatElevationGain,
  formatPeriodLabel,
  inWorkoutRange,
  matchesWorkoutKind,
  parseWorkoutListQuery,
  personalBests,
  resolveWorkoutRange,
  sameWorkoutSport,
  sortedWorkouts,
  sportPeriodOverview,
  weekStartOf,
  workoutDetailHref,
  workoutListSearch,
} from "./workouts";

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

function summary(
  id: string,
  kind: WorkoutKind,
  start: string,
  overrides: Partial<WorkoutSummary> = {},
): WorkoutSummary {
  return {
    id,
    number: Number(id.replace(/\D/g, "")) || 1,
    kind,
    kindLabel: KIND_LABELS[kind],
    start,
    durationSeconds: 1_800,
    distanceMeters: 5_000,
    elevationGainMeters: 100,
    kcal: 300,
    avgHeartRate: 145,
    maxHeartRate: 170,
    minHeartRate: 98,
    paceSecondsPerKm: 360,
    vo2Max: 44,
    maxMet: 12,
    load: 70,
    aerobicTe: 3,
    anaerobicTe: 1,
    hasRoute: true,
    ...overrides,
  };
}

function detail(
  id: string,
  kind: WorkoutKind,
  start: string,
  overrides: Partial<WorkoutDetail> = {},
): WorkoutDetail {
  return {
    ...summary(id, kind, start),
    splits: [],
    zones: [],
    samples: [],
    route: [],
    sections: [],
    elevation: null,
    vo2MaxBaseline: null,
    hrMaxBaseline: null,
    hrZoneMethod: "mhr",
    hrZoneMethodSource: "fallback",
    recordedHrZoneMethod: null,
    hrMaxSource: "observed",
    restingHrSource: "auto",
    hrMaxReference: 0,
    hrMaxCorrection: 0,
    restingHrReference: 0,
    export: { gpx: true, tcx: true, tcxReason: null },
    notes: [],
    ...overrides,
  };
}

describe("workout date windows", () => {
  function resolve(search: string, today: string, workouts: WorkoutSummary[] = []) {
    return resolveWorkoutRange(parseWorkoutListQuery(search), workouts, today);
  }

  it("defaults to the Monday-start week that contains today", () => {
    expect(resolve("", "2026-11-22")).toMatchObject({
      preset: "week",
      from: "2026-11-16",
      to: "2026-11-22",
      label: "16–22 Nov 2026",
      periodStart: "",
      current: true,
      previousAt: "2026-11-09",
      nextAt: "",
      invalid: false,
    });
    // On a Monday the same week is one day long so far, and its label still names the week.
    expect(resolve("", "2026-11-23")).toMatchObject({
      from: "2026-11-23",
      to: "2026-11-23",
      label: "23–29 Nov 2026",
      nextAt: "",
    });
  });

  it("steps months across a year boundary and stops the next step at today", () => {
    expect(resolve("range=month", "2026-11-22")).toMatchObject({
      from: "2026-11-01",
      to: "2026-11-22",
      label: "November 2026",
      periodStart: "",
      current: true,
      previousAt: "2026-10-01",
      nextAt: "",
    });
    expect(resolve("range=month&at=2026-10-15", "2026-11-22")).toMatchObject({
      from: "2026-10-01",
      to: "2026-10-31",
      label: "October 2026",
      periodStart: "2026-10-01",
      current: false,
      previousAt: "2026-09-01",
      nextAt: "2026-11-01",
    });
    expect(resolve("range=month&at=2025-12-20", "2026-11-22")).toMatchObject({
      from: "2025-12-01",
      to: "2025-12-31",
      label: "December 2025",
      previousAt: "2025-11-01",
      nextAt: "2026-01-01",
    });
    expect(resolve("range=month&at=2026-01-31", "2026-11-22")).toMatchObject({
      from: "2026-01-01",
      to: "2026-01-31",
      label: "January 2026",
      previousAt: "2025-12-01",
      nextAt: "2026-02-01",
    });
  });

  it("keeps a leap February whole and clamps a date one month earlier", () => {
    expect(resolve("range=month&at=2024-02-29", "2026-11-22")).toMatchObject({
      from: "2024-02-01",
      to: "2024-02-29",
      label: "February 2024",
      previousAt: "2024-01-01",
    });
    expect(resolve("range=month&at=2024-03-31", "2026-11-22")).toMatchObject({
      from: "2024-03-01",
      to: "2024-03-31",
      previousAt: "2024-02-01",
      nextAt: "2024-04-01",
    });
  });

  it("resolves the current year and treats a future anchor as the current period", () => {
    expect(resolve("range=year", "2026-11-22")).toMatchObject({
      from: "2026-01-01",
      to: "2026-11-22",
      label: "2026",
      periodStart: "",
      current: true,
      previousAt: "2025-01-01",
      nextAt: "",
    });
    expect(resolve("range=year&at=2024-02-29", "2026-11-22")).toMatchObject({
      from: "2024-01-01",
      to: "2024-12-31",
      label: "2024",
      previousAt: "2023-01-01",
      nextAt: "2025-01-01",
    });
    expect(resolve("range=week&at=2026-12-01", "2026-11-22")).toMatchObject({
      from: "2026-11-16",
      to: "2026-11-22",
      periodStart: "",
      nextAt: "",
    });
  });

  it("starts All stored at the oldest local workout date and ends today", () => {
    const workouts = [
      summary("1", "running", "2026-11-22T23:30:00-05:00"),
      summary("2", "walking", "2025-01-15T08:00:00+01:00"),
    ];
    expect(resolve("range=all", "2026-11-22", workouts)).toMatchObject({
      from: "2025-01-15",
      to: "2026-11-22",
      label: "All stored history",
      periodStart: "",
      nextAt: "",
    });
  });

  it("falls back to the current week for a reversed or missing custom range and says so", () => {
    expect(resolve("range=custom&from=2026-11-20&to=2026-11-10", "2026-11-22")).toMatchObject({
      preset: "custom",
      from: "2026-11-16",
      to: "2026-11-22",
      invalid: true,
      periodStart: "",
    });
    expect(resolve("range=custom", "2026-11-22")).toMatchObject({ invalid: true });
  });

  it("uses the local date part of an offset instant, not the UTC date", () => {
    const late = summary("1", "running", "2026-11-22T23:30:00-05:00");
    expect(inWorkoutRange(late, "2026-11-22", "2026-11-22")).toBe(true);
    expect(inWorkoutRange(late, "2026-11-23", "2026-11-23")).toBe(false);
  });

  it("starts weeks on Monday and labels a full or split week", () => {
    expect(weekStartOf("2026-11-22")).toBe("2026-11-16");
    expect(weekStartOf("2026-11-16")).toBe("2026-11-16");
    expect(weekStartOf("2026-11-23")).toBe("2026-11-23");
    expect(formatPeriodLabel("week", "2026-11-16")).toBe("16–22 Nov 2026");
    expect(formatPeriodLabel("week", "2026-10-26")).toBe("26 Oct 2026 – 1 Nov 2026");
    expect(formatPeriodLabel("month", "2026-11-01")).toBe("November 2026");
    expect(formatPeriodLabel("year", "2026-01-01")).toBe("2026");
  });
});

describe("workout list query", () => {
  it("omits defaults and round-trips the filter, sort, period anchor and detail search", () => {
    const defaults = parseWorkoutListQuery("");
    expect(workoutListSearch(defaults)).toBe("");
    expect(workoutDetailHref("42", "")).toBe("/workouts/42");

    const query = parseWorkoutListQuery(
      "range=month&at=2026-09-01&kind=running&sort=distance",
    );
    expect(workoutListSearch(query)).toBe("range=month&at=2026-09-01&kind=running&sort=distance");
    expect(workoutDetailHref("w-1", workoutListSearch(query))).toBe(
      "/workouts/w-1?range=month&at=2026-09-01&kind=running&sort=distance",
    );

    const custom = parseWorkoutListQuery(
      "range=custom&from=2026-09-01&to=2026-09-30&kind=running&sort=distance",
    );
    expect(workoutListSearch(custom)).toBe(
      "range=custom&from=2026-09-01&to=2026-09-30&kind=running&sort=distance",
    );
  });

  it("maps the old rolling presets to their calendar period", () => {
    expect(parseWorkoutListQuery("range=30d").range).toBe("month");
    expect(parseWorkoutListQuery("range=12m").range).toBe("year");
    expect(parseWorkoutListQuery("range=12w").range).toBe("week");
    expect(workoutListSearch(parseWorkoutListQuery("range=30d"))).toBe("range=month");
  });

  it("drops unknown values, a malformed anchor and malformed custom days", () => {
    const query = parseWorkoutListQuery(
      "range=forever&kind=swim&sort=fastest&from=2026-02-30&to=2026-09-01&at=2026-02-30",
    );
    expect(query.range).toBe("week");
    expect(query.kind).toBe("all");
    expect(query.sort).toBe("newest");
    expect(query.from).toBe("");
    expect(query.to).toBe("2026-09-01");
    expect(query.at).toBe("");
    // `at` only belongs to a steppable period; a custom or all window drops it.
    expect(workoutListSearch(parseWorkoutListQuery("range=all&at=2026-01-01"))).toBe("range=all");
  });

  it("filters and sorts without mutating the stored list", () => {
    const workouts = [
      summary("1", "running", "2026-11-20T08:00:00+01:00", { durationSeconds: 1_000 }),
      summary("2", "trailRun", "2026-11-21T08:00:00+01:00", { durationSeconds: 3_000 }),
      summary("3", "cycling", "2026-11-22T08:00:00+01:00", { durationSeconds: 2_000 }),
    ];
    expect(workouts.filter((workout) => matchesWorkoutKind(workout, "running")).map((w) => w.id)).toEqual([
      "1",
      "2",
    ]);
    expect(sortedWorkouts(workouts, "longest").map((w) => w.id)).toEqual(["2", "3", "1"]);
    expect(workouts.map((workout) => workout.id)).toEqual(["1", "2", "3"]);
  });
});

describe("sport overview", () => {
  const WEEK = { preset: "week", from: "2026-11-16", to: "2026-11-22" } as const;

  function weekWorkouts(): WorkoutSummary[] {
    return [
      summary("run-1", "running", "2026-11-17T08:00:00+01:00", {
        durationSeconds: 1_800,
        distanceMeters: 5_000,
        elevationGainMeters: 120,
      }),
      summary("run-2", "trailRun", "2026-11-21T08:00:00+01:00", {
        durationSeconds: 1_200,
        distanceMeters: 3_000,
        elevationGainMeters: 30,
      }),
      summary("run-prior", "running", "2026-11-12T08:00:00+01:00", {
        durationSeconds: 2_400,
        distanceMeters: 6_000,
        elevationGainMeters: 200,
      }),
      summary("ride", "cycling", "2026-11-20T10:00:00+01:00", {
        durationSeconds: 3_600,
        distanceMeters: 20_000,
        elevationGainMeters: null,
      }),
      summary("strength", "strengthTraining", "2026-11-18T18:00:00+01:00", {
        durationSeconds: 0,
        distanceMeters: 0,
        elevationGainMeters: null,
      }),
      // Stored history reaches before the prior window, so an empty prior week is a real zero.
      summary("old-walk", "walking", "2026-11-01T08:00:00+01:00"),
    ];
  }

  it("sums every session of a sport over the period and compares the previous period", () => {
    const overview = sportPeriodOverview(weekWorkouts(), WEEK, "2026-11-22");

    expect(overview.prior).toEqual({ from: "2026-11-09", to: "2026-11-15" });
    // The old walk falls before both windows, so walking is not listed.
    expect(overview.rows.map((row) => row.sport)).toEqual(["run", "cycle", "strength"]);
    expect(overview.rows[0]).toMatchObject({
      sessions: 2,
      recordedSeconds: 3_000,
      distanceMeters: 8_000,
      elevationGainMeters: 150,
      priorSessions: 1,
      priorKnown: true,
      priorRecordedSeconds: 2_400,
      priorDistanceMeters: 6_000,
      priorElevationGainMeters: 200,
    });
    expect(overview.rows[1]).toMatchObject({
      sessions: 1,
      recordedSeconds: 3_600,
      distanceMeters: 20_000,
      elevationGainMeters: null,
      priorSessions: 0,
      priorKnown: true,
      priorDistanceMeters: null,
    });
    expect(overview.rows[2]).toMatchObject({
      sessions: 1,
      recordedSeconds: null,
      distanceMeters: null,
      elevationGainMeters: null,
    });
    expect(overview.total).toMatchObject({
      sessions: 4,
      priorSessions: 1,
      recordedSeconds: 6_600,
      distanceMeters: 28_000,
      elevationGainMeters: 150,
      priorRecordedSeconds: 2_400,
      priorDistanceMeters: 6_000,
    });
  });

  it("keeps the sport filter on both the period and its prior window", () => {
    const overview = sportPeriodOverview(weekWorkouts(), WEEK, "2026-11-22", "running");

    expect(overview.rows.map((row) => row.sport)).toEqual(["run"]);
    expect(overview.rows[0]).toMatchObject({ sessions: 2, priorSessions: 1 });
    expect(overview.total).toBeNull();
  });

  it.each(["rowingMachine", "elliptical"] as const)(
    "keeps %s in Other rather than Strength, in the filter and the overview row",
    (kind) => {
      const session = summary("session", kind, "2026-11-20T08:00:00+01:00");

      expect(matchesWorkoutKind(session, "other")).toBe(true);
      expect(matchesWorkoutKind(session, "strength")).toBe(false);
      expect(sportPeriodOverview([session], WEEK, "2026-11-22").rows.map((row) => row.sport)).toEqual(
        ["other"],
      );
    },
  );

  it("includes a prior-only sport and keeps an out-of-history prior unknown", () => {
    const overview = sportPeriodOverview(
      [
        summary("swim", "poolSwim", "2026-11-11T07:00:00+01:00"),
        summary("run", "running", "2026-11-20T08:00:00+01:00"),
      ],
      WEEK,
      "2026-11-22",
    );

    expect(overview.rows.map((row) => row.sport)).toEqual(["run", "swim"]);
    expect(overview.rows[0]).toMatchObject({
      sessions: 1,
      priorSessions: 0,
      priorKnown: false,
      priorRecordedSeconds: null,
    });
    // A drop from a prior session stays visible as a real zero in this period.
    expect(overview.rows[1]).toMatchObject({
      sessions: 0,
      priorSessions: 1,
      priorKnown: true,
    });
  });

  it("compares a custom range with the equally long span before it", () => {
    const overview = sportPeriodOverview(
      [
        summary("in", "running", "2026-11-20T08:00:00+01:00"),
        summary("before", "walking", "2026-11-16T08:00:00+01:00"),
        summary("outside", "cycling", "2026-11-12T08:00:00+01:00"),
      ],
      { preset: "custom", from: "2026-11-18", to: "2026-11-22" },
      "2026-11-22",
    );

    expect(overview.prior).toEqual({ from: "2026-11-13", to: "2026-11-17" });
    expect(overview.rows.map((row) => row.sport)).toEqual(["run", "walk"]);
    expect(overview.rows[1]).toMatchObject({ sessions: 0, priorSessions: 1 });
  });

  it("omits the prior for All stored history and keeps a missing measure null", () => {
    const workouts = [
      summary("old", "running", "2024-03-10T08:00:00+01:00", {
        durationSeconds: 0,
        distanceMeters: 0,
        elevationGainMeters: 0,
      }),
      summary("new", "running", "2026-11-20T08:00:00+01:00", {
        durationSeconds: 1_800,
        distanceMeters: 5_000,
        elevationGainMeters: 120,
      }),
    ];
    const range = resolveWorkoutRange(parseWorkoutListQuery("range=all"), workouts, "2026-11-22");
    const overview = sportPeriodOverview(workouts, range, "2026-11-22");

    expect(overview.prior).toBeNull();
    expect(overview.rows).toHaveLength(1);
    expect(overview.rows[0]).toMatchObject({
      sessions: 2,
      recordedSeconds: 1_800,
      distanceMeters: 5_000,
      elevationGainMeters: 120,
      priorSessions: 0,
      priorKnown: false,
    });
    expect(overview.total).toBeNull();

    // A recorded zero gain is a measurement; a zero duration and distance were not recorded.
    const zero = sportPeriodOverview(
      [summary("zero", "running", "2026-11-20T08:00:00+01:00", {
        durationSeconds: 0,
        distanceMeters: 0,
        elevationGainMeters: 0,
      })],
      WEEK,
      "2026-11-22",
    );
    expect(zero.rows[0]).toMatchObject({
      sessions: 1,
      recordedSeconds: null,
      distanceMeters: null,
      elevationGainMeters: 0,
    });
    expect(formatElevationGain(0)).toBe("0 m");
    expect(formatElevationGain(null)).toBe("—");
  });
});

describe("summary-based personal bests", () => {
  it("picks the longest recorded run and ride distance and the biggest outdoor climb", () => {
    const bests = personalBests([
      summary("short-run", "running", "2026-11-20T08:00:00+01:00", {
        durationSeconds: 1_800,
        distanceMeters: 5_000,
        elevationGainMeters: 50,
      }),
      summary("long-run", "trailRun", "2026-11-10T08:00:00+01:00", {
        durationSeconds: 4_200,
        distanceMeters: 12_000,
        elevationGainMeters: 300,
      }),
      summary("indoor", "indoorRun", "2026-11-13T08:00:00+01:00", {
        durationSeconds: 9_999,
        distanceMeters: 15_000,
        elevationGainMeters: null,
      }),
      summary("long-ride", "cycling", "2026-11-12T08:00:00+02:00", {
        durationSeconds: 5_400,
        distanceMeters: 42_000,
        elevationGainMeters: 480,
      }),
      summary("indoor-ride", "indoorCycle", "2026-11-14T08:00:00+01:00", {
        durationSeconds: 7_200,
        distanceMeters: 30_000,
        elevationGainMeters: null,
      }),
    ]);
    expect(bests.longestRun?.id).toBe("indoor");
    expect(bests.longestRide?.id).toBe("long-ride");
    expect(bests.biggestClimb?.id).toBe("long-ride");
  });

  it("uses a stable tie break for equal records", () => {
    const bests = personalBests([
      summary("older", "running", "2026-11-10T08:00:00+01:00", {
        distanceMeters: 10_000,
      }),
      summary("newer", "running", "2026-11-20T08:00:00+01:00", {
        distanceMeters: 10_000,
      }),
      summary("z-ride", "cycling", "2026-11-12T08:00:00+01:00", {
        distanceMeters: 20_000,
      }),
      summary("a-ride", "cycling", "2026-11-12T08:00:00+01:00", {
        distanceMeters: 20_000,
      }),
    ]);
    expect(bests.longestRun?.id).toBe("newer");
    expect(bests.longestRide?.id).toBe("a-ride");
  });

  it("leaves a record empty when the summary has no positive distance or elevation", () => {
    const bests = personalBests([
      summary("run", "running", "2026-11-20T08:00:00+01:00", {
        durationSeconds: 3_600,
        distanceMeters: 0,
        elevationGainMeters: null,
      }),
      summary("ride", "cycling", "2026-11-21T08:00:00+01:00", {
        durationSeconds: 3_600,
        distanceMeters: 0,
        elevationGainMeters: null,
      }),
    ]);
    expect(bests.longestRun).toBeNull();
    expect(bests.longestRide).toBeNull();
    expect(bests.biggestClimb).toBeNull();
  });
});

describe("same-sport workout comparison", () => {
  it("compares duration, distance, pace, heart rate, elevation and splits", () => {
    const left = detail("1", "running", "2026-11-20T08:00:00+01:00", {
      durationSeconds: 1_800,
      distanceMeters: 5_000,
      paceSecondsPerKm: 360,
      avgHeartRate: 148,
      maxHeartRate: 170,
      elevationGainMeters: 120,
      splits: [
        { index: 1, distanceMeters: 1_000, seconds: 360, endSeconds: 360, paceSecondsPerKm: 360, elevationGainMeters: 0, avgHeartRate: 145 },
        { index: 2, distanceMeters: 1_000, seconds: 300, endSeconds: 660, paceSecondsPerKm: 300, elevationGainMeters: 0, avgHeartRate: 152 },
      ],
    });
    const right = detail("2", "trailRun", "2026-11-21T08:00:00+01:00", {
      durationSeconds: 2_400,
      distanceMeters: 6_000,
      paceSecondsPerKm: 400,
      avgHeartRate: 140,
      maxHeartRate: 165,
      elevationGainMeters: 240,
      splits: [],
    });

    const comparison = compareWorkouts(left, right);
    expect(comparison?.sport).toBe("run");
    const rows = Object.fromEntries(comparison?.rows.map((row) => [row.label, row]) ?? []);
    expect(rows.Duration).toMatchObject({ left: "30 m", right: "40 m" });
    expect(rows.Distance).toMatchObject({ left: "5.00 km", right: "6.00 km" });
    expect(rows.Pace).toMatchObject({ left: "6:00 /km", right: "6:40 /km" });
    expect(rows["Average heart rate"]).toMatchObject({ left: "148 bpm", right: "140 bpm" });
    expect(rows["Elevation gain"]).toMatchObject({ left: "+120 m", right: "+240 m" });
    expect(rows.Splits.left).toBe("2 splits · fastest 5:00 /km");
    expect(rows.Splits.left).not.toContain("1 splits");
    expect(rows.Splits.right).toBe("—");
  });

  it("keeps the summary measures when neither session has a split series", () => {
    const left = detail("1", "running", "2026-11-20T08:00:00+01:00", {
      durationSeconds: 1_800,
      distanceMeters: 5_000,
      paceSecondsPerKm: 360,
      avgHeartRate: 148,
      maxHeartRate: 170,
      elevationGainMeters: 120,
      splits: [],
    });
    const right = detail("2", "running", "2026-11-21T08:00:00+01:00", {
      durationSeconds: 2_400,
      distanceMeters: 6_000,
      paceSecondsPerKm: 400,
      avgHeartRate: 140,
      maxHeartRate: 165,
      elevationGainMeters: 240,
      splits: [],
    });
    const rows = Object.fromEntries(
      compareWorkouts(left, right)?.rows.map((row) => [row.label, row]) ?? [],
    );
    expect(rows.Duration).toMatchObject({ left: "30 m", right: "40 m" });
    expect(rows.Distance).toMatchObject({ left: "5.00 km", right: "6.00 km" });
    expect(rows.Pace).toMatchObject({ left: "6:00 /km", right: "6:40 /km" });
    expect(rows["Average heart rate"]).toMatchObject({ left: "148 bpm", right: "140 bpm" });
    expect(rows["Elevation gain"]).toMatchObject({ left: "+120 m", right: "+240 m" });
    expect(rows.Splits).toMatchObject({ left: "—", right: "—" });
  });

  it("shows speed for a ride and keeps every missing measure a dash", () => {
    const left = detail("1", "cycling", "2026-11-20T08:00:00+01:00", {
      durationSeconds: 3_600,
      distanceMeters: 20_000,
      paceSecondsPerKm: 180,
      avgHeartRate: null,
      maxHeartRate: null,
      elevationGainMeters: null,
      splits: [],
    });
    const right = detail("2", "cycling", "2026-11-21T08:00:00+01:00", {
      durationSeconds: 0,
      distanceMeters: 0,
      paceSecondsPerKm: null,
      avgHeartRate: null,
      maxHeartRate: null,
      elevationGainMeters: null,
      splits: [],
    });
    const rows = Object.fromEntries(
      compareWorkouts(left, right)?.rows.map((row) => [row.label, row]) ?? [],
    );
    expect(rows.Speed.left).toBe("20.0 km/h");
    expect(rows.Speed.right).toBe("—");
    expect(rows["Average heart rate"]).toMatchObject({ left: "—", right: "—" });
    expect(rows["Elevation gain"]).toMatchObject({ left: "—", right: "—" });
    expect(rows.Duration).toMatchObject({ left: "1 h", right: "—" });
  });

  it("refuses two different sports and two unreadable details", () => {
    expect(
      compareWorkouts(
        detail("1", "running", "2026-11-20T08:00:00+01:00"),
        detail("2", "cycling", "2026-11-21T08:00:00+01:00"),
      ),
    ).toBeNull();
    expect(
      compareWorkouts(detail("0", "running", "2026-11-20T08:00:00+01:00", { number: 0 }), null),
    ).toBeNull();
  });

  it("treats broad running variants as one sport but keeps Other exact", () => {
    expect(
      sameWorkoutSport(
        summary("1", "running", "2026-11-20T08:00:00+01:00"),
        summary("2", "trailRun", "2026-11-21T08:00:00+01:00"),
      ),
    ).toBe(true);
    expect(
      sameWorkoutSport(
        summary("1", "yoga", "2026-11-20T08:00:00+01:00"),
        summary("2", "rowingMachine", "2026-11-21T08:00:00+01:00"),
      ),
    ).toBe(false);
    expect(
      sameWorkoutSport(
        summary("1", "yoga", "2026-11-20T08:00:00+01:00"),
        summary("2", "yoga", "2026-11-21T08:00:00+01:00"),
      ),
    ).toBe(true);
  });
});
