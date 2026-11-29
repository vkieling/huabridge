/**
 * Workout history arithmetic: date windows, Monday-based weeks, missing measures, summary-based
 * personal bests, the same-sport comparison and the URL state that keeps the list intact.
 */

import { describe, expect, it } from "vitest";

import type { WorkoutDetail, WorkoutKind, WorkoutSummary } from "../data/types";
import {
  compareWorkouts,
  formatElevationGain,
  formatWeekRange,
  inWorkoutRange,
  matchesWorkoutKind,
  parseWorkoutListQuery,
  personalBests,
  resolveWorkoutRange,
  sameWorkoutSport,
  sortedWorkouts,
  summarizeSportPeriod,
  weekEndOf,
  weekStartOf,
  weeklyTrainingSummaries,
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
    export: { gpx: true, tcx: true, tcxReason: null },
    notes: [],
    ...overrides,
  };
}

describe("workout date windows", () => {
  it("resolves the presets from the local today and reports the window it used", () => {
    expect(resolveWorkoutRange(parseWorkoutListQuery(""), [], "2026-11-22")).toMatchObject({
      preset: "30d",
      from: "2026-10-24",
      to: "2026-11-22",
      label: "Last 30 days",
      invalid: false,
    });
    expect(
      resolveWorkoutRange(parseWorkoutListQuery("range=week"), [], "2026-11-19"),
    ).toMatchObject({ from: "2026-11-16", to: "2026-11-19", label: "This week" });
    expect(
      resolveWorkoutRange(parseWorkoutListQuery("range=12m"), [], "2026-11-22"),
    ).toMatchObject({ from: "2025-11-23", to: "2026-11-22" });
  });

  it("starts All stored at the oldest local workout date and ends today", () => {
    const workouts = [
      summary("1", "running", "2026-11-22T23:30:00-05:00"),
      summary("2", "walking", "2025-01-15T08:00:00+01:00"),
    ];
    expect(resolveWorkoutRange(parseWorkoutListQuery("range=all"), workouts, "2026-11-22")).toMatchObject({
      from: "2025-01-15",
      to: "2026-11-22",
      label: "All stored history",
    });
  });

  it("falls back to 30 days for a reversed or missing custom range and says so", () => {
    expect(
      resolveWorkoutRange(
        parseWorkoutListQuery("range=custom&from=2026-11-20&to=2026-11-10"),
        [],
        "2026-11-22",
      ),
    ).toMatchObject({ preset: "custom", from: "2026-10-24", to: "2026-11-22", invalid: true });
    expect(
      resolveWorkoutRange(parseWorkoutListQuery("range=custom"), [], "2026-11-22"),
    ).toMatchObject({ invalid: true });
  });

  it("uses the local date part of an offset instant, not the UTC date", () => {
    const late = summary("1", "running", "2026-11-22T23:30:00-05:00");
    expect(inWorkoutRange(late, "2026-11-22", "2026-11-22")).toBe(true);
    expect(inWorkoutRange(late, "2026-11-23", "2026-11-23")).toBe(false);
  });

  it("starts weeks on Monday and closes them on Sunday", () => {
    expect(weekStartOf("2026-11-22")).toBe("2026-11-16");
    expect(weekEndOf("2026-11-16")).toBe("2026-11-22");
    expect(weekStartOf("2026-11-16")).toBe("2026-11-16");
    expect(weekStartOf("2026-11-23")).toBe("2026-11-23");
    expect(formatWeekRange("2026-11-16")).toBe("Mon 16 Nov – Sun 22 Nov");
  });
});

describe("workout list query", () => {
  it("omits defaults and round-trips the filter, sort, range and detail search", () => {
    const defaults = parseWorkoutListQuery("");
    expect(workoutListSearch(defaults)).toBe("");
    expect(workoutDetailHref("42", "")).toBe("/workouts/42");

    const query = parseWorkoutListQuery(
      "range=custom&from=2026-09-01&to=2026-09-30&kind=running&sort=distance",
    );
    expect(workoutListSearch(query)).toBe(
      "range=custom&from=2026-09-01&to=2026-09-30&kind=running&sort=distance",
    );
    expect(workoutDetailHref("w-1", workoutListSearch(query))).toBe(
      "/workouts/w-1?range=custom&from=2026-09-01&to=2026-09-30&kind=running&sort=distance",
    );
  });

  it("drops unknown values and malformed custom days", () => {
    const query = parseWorkoutListQuery(
      "range=forever&kind=swim&sort=fastest&from=2026-02-30&to=2026-09-01",
    );
    expect(query.range).toBe("30d");
    expect(query.kind).toBe("all");
    expect(query.sort).toBe("newest");
    expect(query.from).toBe("");
    expect(query.to).toBe("2026-09-01");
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

describe("weekly training summaries", () => {
  it("groups sports, keeps missing measures empty and compares the same days one week earlier", () => {
    const workouts = [
      summary("run-current", "running", "2026-11-20T08:00:00+01:00", {
        durationSeconds: 1_800,
        distanceMeters: 5_000,
        elevationGainMeters: 120,
      }),
      summary("run-prior", "trailRun", "2026-11-12T08:00:00+01:00", {
        durationSeconds: 2_400,
        distanceMeters: 6_000,
        elevationGainMeters: 200,
      }),
      summary("ride", "cycling", "2026-11-21T10:00:00+01:00", {
        durationSeconds: 3_600,
        distanceMeters: 20_000,
        elevationGainMeters: null,
      }),
      summary("strength", "strengthTraining", "2026-11-19T18:00:00+01:00", {
        durationSeconds: 0,
        distanceMeters: 0,
        elevationGainMeters: null,
      }),
    ];

    const rows = weeklyTrainingSummaries(workouts, { from: "2026-11-18", to: "2026-11-22" }, "2026-11-22");
    const run = rows.find((row) => row.sport === "run");
    expect(run).toMatchObject({
      weekStart: "2026-11-16",
      periodStart: "2026-11-18",
      periodEnd: "2026-11-22",
      previousFrom: "2026-11-11",
      previousTo: "2026-11-15",
      partial: true,
      current: true,
      sessions: 1,
      priorSessions: 1,
      priorKnown: true,
      recordedSeconds: 1_800,
      priorRecordedSeconds: 2_400,
      distanceMeters: 5_000,
      priorDistanceMeters: 6_000,
      elevationGainMeters: 120,
      priorElevationGainMeters: 200,
    });

    const cycle = rows.find((row) => row.sport === "cycle");
    expect(cycle).toMatchObject({
      sessions: 1,
      priorSessions: 0,
      elevationGainMeters: null,
      priorElevationGainMeters: null,
    });

    const strength = rows.find((row) => row.sport === "strength");
    expect(strength).toMatchObject({
      sessions: 1,
      recordedSeconds: null,
      distanceMeters: null,
      elevationGainMeters: null,
    });
  });

  it("includes a prior-only sport so a drop to zero is visible", () => {
    const prior = summary("prior", "poolSwim", "2026-11-12T07:00:00+01:00");
    const rows = weeklyTrainingSummaries([prior], { from: "2026-11-18", to: "2026-11-22" }, "2026-11-22");
    expect(rows.find((row) => row.sport === "swim")).toMatchObject({
      sessions: 0,
      priorSessions: 1,
      priorKnown: true,
    });
  });

  it("marks a prior window before the first stored session as unknown rather than zero", () => {
    const rows = weeklyTrainingSummaries(
      [summary("only", "running", "2026-11-20T08:00:00+01:00")],
      { from: "2026-11-18", to: "2026-11-22" },
      "2026-11-22",
    );
    expect(rows.find((row) => row.sport === "run")).toMatchObject({
      sessions: 1,
      priorSessions: 0,
      priorKnown: false,
    });
  });

  it("keeps a zero prior count when stored history starts before the prior window", () => {
    const rows = weeklyTrainingSummaries(
      [
        summary("old", "running", "2026-11-01T08:00:00+01:00"),
        summary("current", "running", "2026-11-20T08:00:00+01:00"),
      ],
      { from: "2026-11-18", to: "2026-11-22" },
      "2026-11-22",
    );
    expect(rows.find((row) => row.sport === "run")).toMatchObject({
      sessions: 1,
      priorSessions: 0,
      priorKnown: true,
    });
  });

  it("marks a full past week complete and clips only the last partial week", () => {
    const rows = weeklyTrainingSummaries(
      [
        summary("old", "running", "2026-11-10T08:00:00+01:00"),
        summary("new", "running", "2026-11-18T08:00:00+01:00"),
      ],
      { from: "2026-11-02", to: "2026-11-18" },
      "2026-11-18",
    );
    const past = rows.find((row) => row.weekStart === "2026-11-09");
    const current = rows.find((row) => row.weekStart === "2026-11-16");
    expect(past).toMatchObject({ partial: false, current: false });
    expect(current).toMatchObject({ partial: true, current: true, periodEnd: "2026-11-18" });
  });

  it("sums only real measures and keeps a recorded zero gain", () => {
    const totals = summarizeSportPeriod(
      [
        summary("a", "running", "2026-11-20T08:00:00+01:00", {
          durationSeconds: 0,
          distanceMeters: 0,
          elevationGainMeters: 0,
        }),
      ],
      "2026-11-18",
      "2026-11-22",
    ).get("run");
    expect(totals).toMatchObject({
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
