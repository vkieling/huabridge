/**
 * Day details maths without a canvas.
 *
 * These are the pieces the charts share: the minute mapping (including an evening that belongs to
 * the day before), gap-preserving series, the cumulative line, stress ranges, visibility storage
 * and the text the shared readout prints.
 */

import { describe, expect, it } from "vitest";

import type { DayDetail } from "../data/types";
import {
  cumulativeValues,
  effectiveVisibility,
  fillWorkoutGaps,
  formatMinute,
  levelForScore,
  metricAt,
  minuteOfDay,
  minuteValues,
  readDetailVisibility,
  stressAt,
  tableRows,
  valueAt,
  workoutMinuteValues,
  writeDetailVisibility,
  DAY_DETAIL_STORAGE_KEY,
} from "./day-detail";

const DAY = "2026-11-22";

function detail(overrides: Partial<DayDetail> = {}): DayDetail {
  return {
    date: DAY,
    minutes: [
      {
        ts: `${DAY}T08:00:00+01:00`,
        steps: 0,
        kcal: 0,
        distanceMeters: 0,
        heartRate: 62,
        spo2: null,
        restingHeartRate: 55,
      },
      {
        ts: `${DAY}T08:03:00+01:00`,
        steps: 40,
        kcal: 2,
        distanceMeters: 29,
        heartRate: null,
        spo2: 97,
        restingHeartRate: null,
      },
    ],
    stress: [
      {
        startTs: `${DAY}T07:40:00+01:00`,
        endTs: `${DAY}T08:10:00+01:00`,
        score: 64,
        level: "high",
        clipped: false,
      },
      {
        startTs: `2026-11-21T23:40:00+01:00`,
        endTs: `${DAY}T00:15:00+01:00`,
        score: 22,
        level: "low",
        clipped: true,
      },
    ],
    sleep: {
      date: "2026-11-21",
      score: 82,
      efficiency: 91,
      asleepMinutes: 430,
      bedTime: `2026-11-21T23:00:00+01:00`,
      wakeTime: `${DAY}T06:30:00+01:00`,
      source: "dictionary",
      stageSource: "truSleep",
      awakeMinutes: 22,
      latencyMinutes: 10,
      restingHr: null,
      spo2: null,
      breathRate: null,
      hrv: null,
      stages: [
        {
          start: `2026-11-21T23:00:00+01:00`,
          end: `${DAY}T01:00:00+01:00`,
          code: 1,
          label: "Light",
        },
        {
          start: `${DAY}T01:00:00+01:00`,
          end: `${DAY}T02:00:00+01:00`,
          code: 2,
          label: "REM",
        },
      ],
      notes: [],
    },
    workouts: [
      {
        id: "w-1",
        kind: "running",
        kindLabel: "Running",
        startTs: `${DAY}T09:00:00+01:00`,
        endTs: `${DAY}T09:45:00+01:00`,
        durationSeconds: 2_700,
        distanceMeters: 8_000,
        kcal: 500,
      },
    ],
    workoutMinutes: [],
    ...overrides,
  };
}

describe("day detail minute mapping", () => {
  it("places instants on the selected day's clock, including the evening before", () => {
    expect(minuteOfDay(`${DAY}T08:03:00+01:00`, DAY)).toBe(483);
    expect(minuteOfDay(`2026-11-21T23:40:00+01:00`, DAY)).toBe(-20);
    expect(minuteOfDay(`2026-11-23T00:05:00+01:00`, DAY)).toBe(1_445);
  });

  it("prints exact HH:MM labels and clamps the axis ends", () => {
    expect(formatMinute(0)).toBe("00:00");
    expect(formatMinute(483)).toBe("08:03");
    expect(formatMinute(1_439.6)).toBe("24:00");
    expect(formatMinute(1_500)).toBe("24:00");
    expect(formatMinute(null)).toBe("—");
  });

  it("keeps a missing minute null instead of turning it into zero", () => {
    const values = minuteValues(detail(), "heartRate");
    expect(values[480]).toBe(62);
    expect(values[481]).toBeNull();
    expect(values[482]).toBeNull();
    expect(values[483]).toBeNull();
  });

  it("keeps a recorded zero a zero", () => {
    const values = minuteValues(detail(), "steps");
    expect(values[480]).toBe(0);
    expect(values[483]).toBe(40);
    expect(values[484]).toBeNull();
  });

  it("carries a cumulative total across a gap without inventing readings", () => {
    const values = cumulativeValues([null, 0, 40, null, 10]);
    expect(values).toEqual([0, 0, 40, 40, 50]);
    expect(valueAt(values, 3)).toBe(40);
    expect(valueAt([1, null], 1)).toBeNull();
  });
});

describe("day detail workout fill", () => {
  function withWorkoutMinutes(): DayDetail {
    return detail({
      workoutMinutes: [
        { ts: `${DAY}T09:01:00+01:00`, heartRate: 120, steps: 48, kcal: 6 },
        { ts: `${DAY}T09:30:00+01:00`, heartRate: 130, steps: null, kcal: 5 },
      ],
    });
  }

  it("places the workout samples on the same minute grid as the day", () => {
    const values = workoutMinuteValues(withWorkoutMinutes(), "heartRate");
    expect(values[541]).toBe(120);
    expect(values[570]).toBe(130);
    expect(values[540]).toBeNull();
  });

  it("fills only a minute the day itself left empty", () => {
    const daily: (number | null)[] = Array.from({ length: 24 * 60 }, () => null);
    const workout: (number | null)[] = Array.from({ length: 24 * 60 }, () => null);
    daily[10] = 70;
    workout[10] = 150;
    workout[11] = 152;
    const { values, filled } = fillWorkoutGaps(daily, workout);
    expect(values[10]).toBe(70);
    expect(filled[10]).toBeNull();
    expect(values[11]).toBe(152);
    expect(filled[11]).toBe(152);
    expect(filled[12]).toBeNull();
  });
});

describe("day detail readout", () => {
  it("uses the day card's stress thresholds", () => {
    expect(levelForScore(29)).toBe("low");
    expect(levelForScore(30)).toBe("normal");
    expect(levelForScore(59)).toBe("normal");
    expect(levelForScore(60)).toBe("high");
  });

  it("returns a stress interval range rather than a single minute value", () => {
    const interval = stressAt(detail(), 470);
    expect(interval?.start).toBe(460);
    expect(interval?.end).toBe(490);
    expect(interval?.score).toBe(64);
    expect(interval?.level).toBe("high");
    expect(stressAt(detail(), 490)).toBeNull();
    expect(metricAt(detail(), "stress", 470)).toContain("07:40–08:10");
    expect(metricAt(detail(), "stress", 470)).toContain("64 / 100");
  });

  it("says No data for a measure and a minute without one", () => {
    expect(metricAt(detail(), "spo2", 480)).toBe("No data");
    expect(metricAt(detail(), "heartRate", 483)).toBe("No data");
    expect(metricAt(detail(), "heartRate", 480)).toBe("62 bpm");
    expect(metricAt(detail(), "steps", 480)).toBe("0 steps");
  });

  it("lists only the stored points in a table, including a zero", () => {
    expect(tableRows(detail(), "steps")).toEqual([
      { minute: 480, value: 0 },
      { minute: 483, value: 40 },
    ]);
    expect(tableRows(detail(), "spo2")).toEqual([{ minute: 483, value: 97 }]);
  });
});

describe("day detail metric visibility", () => {
  function storage(saved: string | null) {
    return {
      getItem: (key: string) => (key === DAY_DETAIL_STORAGE_KEY ? saved : null),
      setItem: () => undefined,
    };
  }

  it("shows every metric when nothing is stored", () => {
    const visible = readDetailVisibility(storage(null));
    expect(Object.values(visible).every(Boolean)).toBe(true);
  });

  it("restores the hidden metrics and ignores malformed storage", () => {
    const visible = readDetailVisibility(storage(JSON.stringify(["steps", "stress"])));
    expect(visible.steps).toBe(false);
    expect(visible.stress).toBe(false);
    expect(visible.heartRate).toBe(true);
    expect(readDetailVisibility(storage("{not json")).heartRate).toBe(true);
  });

  it("persists only the hidden metric names", () => {
    let written: string | null = null;
    const store = {
      setItem: (_key: string, value: string) => {
        written = value;
      },
    };
    writeDetailVisibility(
      {
        heartRate: true,
        steps: false,
        calories: true,
        distance: true,
        stress: false,
        spo2: true,
        sleep: true,
      },
      store,
    );
    expect(JSON.parse(written ?? "[]")).toEqual(["steps", "stress"]);
  });

  it("hides a no-data metric for the current day only and lets a toggle override it", () => {
    const saved = effectiveVisibility(
      {
        heartRate: true,
        steps: true,
        calories: true,
        distance: true,
        stress: true,
        spo2: true,
        sleep: true,
      },
      {
        heartRate: true,
        steps: false,
        calories: true,
        distance: false,
        stress: true,
        spo2: false,
        sleep: false,
      },
      {},
    );
    expect(saved.steps).toBe(false);
    expect(saved.heartRate).toBe(true);
    // The saved choice is untouched: the no-data metrics are only hidden for this render.
    const overridden = effectiveVisibility(
      {
        heartRate: true,
        steps: true,
        calories: true,
        distance: true,
        stress: true,
        spo2: true,
        sleep: true,
      },
      {
        heartRate: true,
        steps: false,
        calories: true,
        distance: false,
        stress: true,
        spo2: false,
        sleep: false,
      },
      { steps: true },
    );
    expect(overridden.steps).toBe(true);
    expect(overridden.distance).toBe(false);
  });
});
