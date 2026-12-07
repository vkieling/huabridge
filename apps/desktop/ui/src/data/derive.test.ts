/**
 * Tests for the transforms the screens draw from: range aggregation, heart-rate zones, kilometre
 * splits, sleep stage naming and totals, sync progress and sleep consistency.
 */

import { describe, expect, it } from "vitest";

import {
  aggregateMetric,
  buildSplits,
  buildZones,
  dayHasRecords,
  hrZoneBounds,
  metricWindow,
  resolveHrZoneReference,
  stageLabel,
  stageTotals,
  summarizeConsistency,
  syncFraction,
  weekdayAverage,
  type DayMetric,
  type HrZoneConfig,
} from "./derive";
import { addDays, formatDistance, formatDuration, formatPace } from "./format";
import type { AreaProgress, SleepNight, SleepStageRun, WorkoutKind, WorkoutSample } from "./types";

function day(date: string, steps: number, overrides: Partial<DayMetric> = {}): DayMetric {
  return {
    date,
    steps,
    kcal: Math.round(steps * 0.04),
    distanceMeters: Math.round(steps * 0.72),
    stepsRecorded: true,
    kcalRecorded: true,
    distanceRecorded: true,
    heartRateAvg: 74,
    restingHeartRate: 54,
    stressAvg: 28,
    spo2Avg: 97,
    sleepScore: 80,
    ...overrides,
  };
}

function seriesDays(count: number, base = 5_000): DayMetric[] {
  return Array.from({ length: count }, (_, index) => {
    const date = addDays("2026-11-22", -(count - 1 - index));
    return day(date, base + index * 100, { restingHeartRate: 60 - (index % 7) });
  });
}

function sample(t: number, overrides: Partial<WorkoutSample> = {}): WorkoutSample {
  return { t, heartRate: 150, speedMps: 3, altitudeMeters: 40, cadence: 170, ...overrides };
}

describe("aggregateMetric", () => {
  it("sums seven daily buckets for the week and reports the total", () => {
    const days = seriesDays(10);
    const series = aggregateMetric(days, "steps", "week");
    expect(series.points).toHaveLength(7);
    const expected = days.slice(-7).reduce((sum, entry) => sum + entry.steps, 0);
    expect(series.total).toBe(expected);
    expect(series.average).toBe(Math.round(expected / 7));
    expect(series.best?.value).toBe(Math.max(...days.slice(-7).map((entry) => entry.steps)));
    expect(series.goal).toBe(10_000);
    expect(series.bucket).toBe("day");
  });

  it("averages mean metrics instead of summing them", () => {
    const days = seriesDays(30).map((entry, index) => ({
      ...entry,
      heartRateAvg: 70 + (index % 5),
    }));
    const series = aggregateMetric(days, "heartRate", "month");
    expect(series.aggregate).toBe("mean");
    expect(series.total).toBeNull();
    expect(series.points).toHaveLength(30);
    const mean = days.reduce((sum, entry) => sum + (entry.heartRateAvg ?? 0), 0) / days.length;
    expect(series.average).toBe(Math.round(mean));
  });

  it("leaves days without a reading out of a mean instead of counting a zero", () => {
    const days = [
      day("2026-11-20", 900, { heartRateAvg: 60, restingHeartRate: 54 }),
      day("2026-11-21", 0, { heartRateAvg: null, restingHeartRate: null }),
      day("2026-11-22", 1_200, { heartRateAvg: 80, restingHeartRate: 58 }),
    ];
    const heart = aggregateMetric(days, "heartRate", "week");
    expect(heart.points.at(-2)?.value).toBeNull();
    expect(heart.average).toBe(70);
    const resting = aggregateMetric(days, "restingHeartRate", "week");
    expect(resting.points.at(-2)?.value).toBeNull();
    expect(resting.average).toBe(56);
  });

  it("leaves a day without blood oxygen out of the mean too", () => {
    const days = [
      day("2026-11-20", 900, { spo2Avg: 97 }),
      day("2026-11-21", 800, { spo2Avg: null }),
      day("2026-11-22", 1_200, { spo2Avg: 95 }),
    ];
    const series = aggregateMetric(days, "spo2", "week");
    expect(series.points.at(-2)?.value).toBeNull();
    expect(series.average).toBe(96);
  });

  it("buckets a year into twelve months and keeps partial months honest", () => {
    const days = seriesDays(400);
    const series = aggregateMetric(days, "steps", "year");
    expect(series.bucket).toBe("month");
    expect(series.points).toHaveLength(12);
    // Twelve calendar months, December 2025 through November 2026.
    const inWindow = days.filter((entry) => entry.date >= "2025-12-01");
    const expected = inWindow.reduce((sum, entry) => sum + entry.steps, 0);
    expect(series.total).toBe(expected);
    expect(series.points.every((point) => point.bucketLabel && point.bucketLabel.length <= 3)).toBe(true);
  });

  it("picks the lowest day as best for a measure where lower is better", () => {
    const days = seriesDays(7).map((entry, index) => ({ ...entry, restingHeartRate: 60 - index }));
    const series = aggregateMetric(days, "restingHeartRate", "week");
    expect(series.best?.value).toBe(54);
    expect(series.best?.date).toBe(days[days.length - 1].date);
  });

  it("keeps empty buckets as null and returns no total", () => {
    const days = [day("2026-11-20", 900), day("2026-11-22", 1_200)];
    const series = aggregateMetric(days, "steps", "week");
    expect(series.points).toHaveLength(7);
    expect(series.points.filter((point) => point.value === null)).toHaveLength(5);
    expect(series.points[4].date).toBe("2026-11-20");
    expect(series.points[4].value).toBe(900);
    const sleep = aggregateMetric([{ ...day("2026-11-22", 100), sleepScore: null }], "sleepScore", "week");
    expect(sleep.points[0].value).toBeNull();
    expect(sleep.total).toBeNull();
  });

  it("computes the 30-day baseline for the week and month views", () => {
    const days = seriesDays(40);
    const series = aggregateMetric(days, "steps", "month");
    const mean = days.slice(-30).reduce((sum, entry) => sum + entry.steps, 0) / 30;
    expect(series.baseline).toBe(Math.round(mean));
  });
});

describe("metricWindow", () => {
  it("anchors the window to the selected day even when the store has no row for it", () => {
    const days = [
      day("2026-11-18", 4_000),
      // A recorded zero has its own steps flag; heart rate alone must not imply steps.
      day("2026-11-20", 0, { heartRateAvg: 58, stepsRecorded: true }),
      day("2026-11-21", 0, { heartRateAvg: 58, stepsRecorded: false }),
    ];

    const window = metricWindow(days, "steps", "2026-11-22", 7);

    expect(window).toHaveLength(7);
    expect(window[0]).toEqual({ date: "2026-11-16", value: null });
    expect(window[2]).toEqual({ date: "2026-11-18", value: 4_000 });
    // A present row with steps recorded is a measured zero.
    expect(window[4]).toEqual({ date: "2026-11-20", value: 0 });
    // A zero without the steps flag stays a gap even though heart rate was recorded.
    expect(window[5]).toEqual({ date: "2026-11-21", value: null });
    expect(window[6]).toEqual({ date: "2026-11-22", value: null });
  });

  it("walks the window across a DST change as calendar days", () => {
    const window = metricWindow([day("2026-03-29", 1_234)], "steps", "2026-03-31", 4);

    expect(window.map((point) => point.date)).toEqual([
      "2026-03-28",
      "2026-03-29",
      "2026-03-30",
      "2026-03-31",
    ]);
  });

  it("treats the store's zero-filled placeholder as a gap, not a measured zero", () => {
    const placeholder = day("2026-11-21", 0, {
      kcal: 0,
      distanceMeters: 0,
      stepsRecorded: false,
      kcalRecorded: false,
      distanceRecorded: false,
      heartRateAvg: null,
      restingHeartRate: null,
      stressAvg: null,
      spo2Avg: null,
      sleepScore: null,
    });

    expect(dayHasRecords(placeholder)).toBe(false);
    expect(metricWindow([placeholder], "steps", "2026-11-22", 2)[0]).toEqual({
      date: "2026-11-21",
      value: null,
    });
    // A night-only row is still a reading for its own metric.
    expect(dayHasRecords({ ...placeholder, sleepScore: 81 })).toBe(true);
  });
});

describe("weekdayAverage", () => {
  it("averages the same weekday and excludes the day in question", () => {
    const days = seriesDays(28);
    const series = aggregateMetric(days, "steps", "month");
    const date = "2026-11-22";
    const weekday = new Date(`${date}T00:00:00Z`).getUTCDay();
    const matching = series.points.filter(
      (point) => point.value !== null && point.date !== date && new Date(`${point.date}T00:00:00Z`).getUTCDay() === weekday,
    );
    const expected = Math.round(matching.reduce((sum, point) => sum + (point.value ?? 0), 0) / matching.length);
    expect(weekdayAverage(series, weekday, date)).toBe(expected);
  });
});

describe("hr zones", () => {
  function zoneConfig(overrides: Partial<HrZoneConfig> = {}): HrZoneConfig {
    return {
      method: "mhr",
      recordedMethod: null,
      maxSource: "observed",
      age: null,
      manualMaxHeartRate: null,
      observedMaxHeartRate: 200,
      sessionMaxHeartRate: 195,
      restingSource: "auto",
      manualRestingHeartRate: null,
      autoRestingHeartRate: 60,
      customThresholds: null,
      ...overrides,
    };
  }

  it.each([
    ["mhr", [100, 120, 140, 160, 180]],
    ["hrr", [143, 164, 178, 183, 193]],
    ["lthr", [120, 143, 159, 174, 183]],
  ] as const)("uses the %s lower bounds at 200/60 bpm", (method, expected) => {
    const zones = hrZoneBounds(method, 200, 60);

    expect(zones.map((zone) => zone.minBpm)).toEqual(expected);
    expect(zones.map((zone) => zone.maxBpm)).toEqual([...expected.slice(1), 220]);
  });

  it.each([
    ["mhr", [40, 55, 65, 75, 85], [80, 110, 130, 150, 170]],
    ["hrr", [50, 60, 70, 80, 90], [130, 144, 158, 172, 186]],
    ["lthr", [60, 70, 80, 90, 100], [107, 125, 143, 161, 179]],
  ] as const)("honours custom %s thresholds", (method, custom, expected) => {
    const zones = hrZoneBounds(method, 200, 60, {
      [method]: custom,
    });

    expect(zones.map((zone) => zone.minBpm)).toEqual(expected);
  });

  it("ignores an incomplete or unordered custom threshold list", () => {
    const zones = hrZoneBounds("mhr", 200, 60, { mhr: [40, 55, 65, 75] });

    expect(zones.map((zone) => zone.minBpm)).toEqual([100, 120, 140, 160, 180]);
  });

  it.each([
    ["recorded", "hrr", "hrr", "workout"],
    ["recorded", null, "mhr", "fallback"],
    ["lthr", "hrr", "lthr", "settings"],
  ] as const)(
    "resolves the %s preference with a %s recorded method to %s",
    (method, recordedMethod, expectedMethod, expectedSource) => {
      const reference = resolveHrZoneReference(
        zoneConfig({ method, recordedMethod }),
      );

      expect(reference.method).toBe(expectedMethod);
      expect(reference.methodSource).toBe(expectedSource);
    },
  );

  it.each([
    // source, age, observed, session, manual, expected source and max
    ["age", 30, 200, 195, null, "age", 190],
    ["age", null, 200, 195, null, "observed", 200],
    ["age", null, null, 195, null, "observed", 195],
    ["observed", 30, 200, 185, null, "observed", 185],
    ["observed", 30, 200, 195, null, "age", 190],
    ["observed", null, 180, 195, null, "observed", 180],
    ["manual", 30, 200, 195, 172, "manual", 172],
  ] as const)(
    "resolves the maximum from %s (age %s, observed %s, session %s, manual %s)",
    (maxSource, age, observedMaxHeartRate, sessionMaxHeartRate, manualMaxHeartRate, expectedSource, expectedMax) => {
      const reference = resolveHrZoneReference(
        zoneConfig({ maxSource, age, observedMaxHeartRate, sessionMaxHeartRate, manualMaxHeartRate }),
      );

      expect(reference.maxSource).toBe(expectedSource);
      expect(reference.maxHeartRate).toBe(expectedMax);
    },
  );

  it.each([
    // The watch's own posture code: 1 upright, 2 sitting, 3 swimming, 4 other.
    [1, null, 0],
    [2, null, 6],
    [3, null, 10],
    [4, null, 5],
    // Without a code the kind is mapped exactly as Gadgetbridge maps its activity kinds.
    [null, "running", 0],
    [null, "cycling", 6],
    [null, "poolSwim", 10],
    [null, "yoga", 5],
    // A kind Gadgetbridge leaves unmapped keeps the plain age estimate.
    [null, "strengthTraining", 0],
    [null, "unknown", 0],
    // An invalid code is not a reported posture, so the kind is used instead.
    [9, "cycling", 6],
    // A reported posture wins over a kind that would suggest another one.
    [2, "running", 6],
  ] as const)(
    "subtracts the posture correction for type %s and kind %s",
    (postureType, workoutKind, correction) => {
      const reference = resolveHrZoneReference(
        zoneConfig({
          maxSource: "age",
          age: 30,
          postureType,
          workoutKind: workoutKind as WorkoutKind | null,
        }),
      );

      expect(reference.maxHeartRateCorrection).toBe(correction);
      expect(reference.maxHeartRate).toBe(190 - correction);
    },
  );

  it("does not apply a posture correction to a maximum that is not age-based", () => {
    const reference = resolveHrZoneReference(
      zoneConfig({ maxSource: "observed", age: null, observedMaxHeartRate: 200, postureType: 2 }),
    );

    expect(reference.maxHeartRate).toBe(200);
    expect(reference.maxHeartRateCorrection).toBe(0);
  });

  it("counts each sample by the time to the next one and caps a pause", () => {
    const samples = [
      sample(0, { heartRate: 110 }),
      sample(10, { heartRate: 170 }),
      sample(70, { heartRate: 150 }),
      sample(400, { heartRate: 110 }),
    ];
    const result = buildZones(samples, zoneConfig());
    const seconds = Object.fromEntries(result.zones.map((zone) => [zone.zone, zone.seconds]));

    expect(seconds).toEqual({ 1: 70, 2: 0, 3: 60, 4: 60, 5: 0 });
    expect(result.zones.reduce((sum, zone) => sum + zone.seconds, 0)).toBe(190);
  });

  it("leaves samples below Z1 out of every zone", () => {
    const samples = [
      sample(0, { heartRate: 80 }),
      sample(1, { heartRate: 120 }),
      sample(2, { heartRate: 150 }),
    ];
    const result = buildZones(samples, zoneConfig());

    expect(result.zones.reduce((sum, zone) => sum + zone.seconds, 0)).toBe(2);
    expect(result.zones.find((zone) => zone.zone === 1)?.seconds).toBe(0);
    expect(result.zones.find((zone) => zone.zone === 2)?.seconds).toBe(1);
    expect(result.zones.find((zone) => zone.zone === 3)?.seconds).toBe(1);
  });

  it("returns the method and the references it used", () => {
    const result = buildZones([sample(0, { heartRate: 150 })], zoneConfig({
      maxSource: "age",
      age: 30,
      restingSource: "manual",
      manualRestingHeartRate: 52,
    }));

    expect(result.hrZoneMethod).toBe("mhr");
    expect(result.hrMaxSource).toBe("age");
    expect(result.restingHrSource).toBe("manual");
    expect(result.hrMaxReference).toBe(190);
    expect(result.restingHrReference).toBe(52);
  });

  it("falls back to the observed references when a manual value is unusable", () => {
    const result = buildZones([sample(0, { heartRate: 150 })], zoneConfig({
      maxSource: "manual",
      manualMaxHeartRate: null,
      restingSource: "manual",
      manualRestingHeartRate: null,
    }));

    expect(result.hrMaxSource).toBe("observed");
    expect(result.hrMaxReference).toBe(200);
    expect(result.restingHrSource).toBe("auto");
    expect(result.restingHrReference).toBe(60);
  });
});

describe("buildSplits", () => {
  it("turns a steady speed series into kilometre splits that add up", () => {
    const samples = Array.from({ length: 2_000 }, (_, index) =>
      sample(index, { altitudeMeters: 40 + index / 10 }),
    );
    const splits = buildSplits(samples);
    expect(splits).toHaveLength(6);
    expect(splits.reduce((sum, split) => sum + split.distanceMeters, 0)).toBe(6_000);
    expect(Math.abs(splits.reduce((sum, split) => sum + split.seconds, 0) - 2_000)).toBeLessThanOrEqual(2);
    for (const split of splits) {
      expect(split.paceSecondsPerKm).toBeGreaterThan(330);
      expect(split.paceSecondsPerKm).toBeLessThan(336);
      expect(split.elevationGainMeters).toBeGreaterThan(30);
    }
  });

  it("keeps a partial final kilometre when it covers at least 100 m", () => {
    const samples = Array.from({ length: 600 }, (_, index) => sample(index, { speedMps: 2.5 }));
    const splits = buildSplits(samples);
    expect(splits).toHaveLength(2);
    expect(splits[0].distanceMeters).toBe(1_000);
    expect(splits[1].distanceMeters).toBe(500);
    expect(splits[1].paceSecondsPerKm).toBe(400);
  });

  it("drops a final fragment under 100 m and returns nothing without speed", () => {
    const samples = Array.from({ length: 410 }, (_, index) => sample(index, { speedMps: 2.5 }));
    expect(buildSplits(samples)).toHaveLength(1);
    expect(buildSplits([sample(0, { speedMps: null })])).toHaveLength(0);
  });

  it("records the workout-relative time each split ends at", () => {
    const samples = Array.from({ length: 2_000 }, (_, index) => sample(index, { speedMps: 3 }));
    const splits = buildSplits(samples);

    // 3 m/s: the kilometre boundaries fall every 333.33 s; the last push is the track's end.
    expect(splits[0].endSeconds).toBeCloseTo(1_000 / 3, 6);
    expect(splits[1].endSeconds).toBeCloseTo(2_000 / 3, 6);
    expect(splits[splits.length - 1].endSeconds).toBe(2_000);
    // End times stay consistent with the per-split `seconds` the table already prints.
    expect(Math.round(splits[0].endSeconds)).toBe(splits[0].seconds);
  });

  it("gives the partial final split the true end of the sample series", () => {
    const samples = Array.from({ length: 600 }, (_, index) => sample(index, { speedMps: 2.5 }));
    const splits = buildSplits(samples);

    expect(splits.map((split) => split.endSeconds)).toEqual([400, 600]);
    expect(splits.map((split) => split.distanceMeters)).toEqual([1_000, 500]);
  });
});

describe("sleep stage naming", () => {
  it.each<[number, "truSleep" | "basic", string]>([
    [6, "basic", "Light"],
    [7, "basic", "Deep"],
    [1, "basic", "Stage 1"],
    [1, "truSleep", "Light"],
    [2, "truSleep", "REM"],
    [3, "truSleep", "Deep"],
    [4, "truSleep", "Awake"],
    [5, "truSleep", "Nap"],
    [6, "truSleep", "Stage 6"],
  ])("names code %i from %s as %s", (code, source, label) => {
    expect(stageLabel(code, source)).toBe(label);
  });

  it("totals minutes by code and keeps the codes in order", () => {
    const stages: SleepStageRun[] = [
      { start: "2026-11-21T23:00:00+01:00", end: "2026-11-22T00:30:00+01:00", code: 1, label: "Stage 1" },
      { start: "2026-11-22T00:30:00+01:00", end: "2026-11-22T01:00:00+01:00", code: 2, label: "Stage 2" },
      { start: "2026-11-22T01:00:00+01:00", end: "2026-11-22T01:45:00+01:00", code: 1, label: "Stage 1" },
    ];
    const totals = stageTotals(stages);
    expect(totals.map((entry) => entry.code)).toEqual([1, 2]);
    expect(totals[0].minutes).toBe(135);
    expect(totals[1].minutes).toBe(30);
    expect(totals[0].share).toBeCloseTo(135 / 165, 5);
  });
});

describe("syncFraction", () => {
  const area = (state: AreaProgress["state"]): AreaProgress => ({
    area: "activity",
    label: "Activity",
    state,
    records: null,
    message: null,
  });

  it("counts finished areas in full and a running one by half", () => {
    expect(syncFraction([area("done"), area("running"), area("pending")])).toBeCloseTo(0.5, 5);
    expect(syncFraction([area("done"), area("failed")])).toBe(1);
    expect(syncFraction([area("skipped"), area("done"), area("done"), area("done")])).toBe(1);
    expect(syncFraction([])).toBe(0);
  });
});

describe("summarizeConsistency", () => {
  function night(date: string, bedHour: number, bedMinute: number, wakeHour: number): SleepNight {
    return {
      date,
      source: "dictionary",
      stageSource: "truSleep",
      score: 80,
      efficiency: 91,
      asleepMinutes: 420,
      awakeMinutes: 20,
      latencyMinutes: 10,
      bedTime: `2026-11-${date}T${String(bedHour).padStart(2, "0")}:${String(bedMinute).padStart(2, "0")}:00+01:00`,
      wakeTime: `2026-11-22T${String(wakeHour).padStart(2, "0")}:10:00+01:00`,
      restingHr: { min: 50, avg: 54, max: 70 },
      spo2: { min: 95, avg: 97 },
      breathRate: 14.5,
      hrv: 48,
      stages: [],
      notes: [],
    };
  }

  it("finds the median bedtime and the nights within half an hour of it", () => {
    const consistency = summarizeConsistency([
      night("19", 23, 0, 7),
      night("20", 23, 10, 7),
      night("21", 23, 20, 7),
      night("22", 0, 10, 7),
    ]);
    expect(consistency.windowNights).toBe(4);
    expect(consistency.withinHalfHour).toBe(3);
    expect(consistency.medianBedMinutes).toBe(315);
  });
});

describe("formatting", () => {
  it.each<[string, string, string]>([
    ["duration over an hour", formatDuration(4_320), "1 h 12 m"],
    ["duration under an hour", formatDuration(2_520), "42 m"],
    ["duration under a minute", formatDuration(38), "38 s"],
    ["pace", formatPace(342), "5:42 /km"],
    ["missing pace", formatPace(null), "—"],
    ["short distance", formatDistance(840), "840 m"],
    ["long distance", formatDistance(12_430), "12.43 km"],
  ])("formats the %s", (_what, actual, expected) => {
    expect(actual).toBe(expected);
  });
});
