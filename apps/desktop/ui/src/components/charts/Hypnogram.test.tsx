/**
 * Sleep-stage fills are keyed by the canonical label, not by the order stages happen to appear
 * in. The checks cover the two readers' shared names, a missing or reordered stage set, and the
 * neutral fallback for raw codes.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { SleepNight, SleepStageRun } from "../../data/types";
import { stageLabel } from "../../data/derive";
import { Hypnogram } from "./Hypnogram";
import { stageFill } from "./sleep-stage-colors";

const CANONICAL = ["Light", "REM", "Deep", "Awake", "Nap"];

function run(start: string, end: string, code: number, label: string): SleepStageRun {
  return { start, end, code, label };
}

function night(stages: SleepStageRun[]): SleepNight {
  return {
    date: "2026-11-22",
    source: "dictionary",
    stageSource: "truSleep",
    score: 78,
    efficiency: 92,
    asleepMinutes: 430,
    awakeMinutes: 20,
    latencyMinutes: 12,
    bedTime: "2026-11-22T23:00:00+01:00",
    wakeTime: "2026-11-23T07:10:00+01:00",
    restingHr: { min: 50, avg: 54, max: 72 },
    spo2: { min: 95, avg: 97 },
    breathRate: 14.2,
    hrv: 48,
    stages,
    notes: [],
  };
}

function fills(markup: string): string[] {
  return [...markup.matchAll(/<rect[^>]*style="fill:([^"]+)"/g)].map((match) => match[1]);
}

function swatches(markup: string): string[] {
  return [...markup.matchAll(/class="stage-swatch" style="background:([^"]+)"/g)].map(
    (match) => match[1],
  );
}

describe("stageFill", () => {
  it("maps every canonical label to its own semantic token", () => {
    expect(CANONICAL.map(stageFill)).toEqual([
      "var(--sleep-light)",
      "var(--sleep-rem)",
      "var(--sleep-deep)",
      "var(--sleep-awake)",
      "var(--sleep-nap)",
    ]);
    expect(new Set(CANONICAL.map(stageFill)).size).toBe(CANONICAL.length);
  });

  it("gives labels decoded from basic 6/7 and TruSleep 1/3 the same fill", () => {
    const basic = [stageLabel(6, "basic"), stageLabel(7, "basic")];
    const detailed = [stageLabel(1, "truSleep"), stageLabel(3, "truSleep")];

    expect(basic).toEqual(["Light", "Deep"]);
    expect(detailed).toEqual(["Light", "Deep"]);
    expect(basic.map(stageFill)).toEqual(detailed.map(stageFill));
  });

  it("uses a neutral fallback for raw codes, never a known stage colour", () => {
    const fallback = "var(--sleep-unknown)";

    expect(stageFill("Stage 6")).toBe(fallback);
    expect(stageFill("Stage 99")).toBe(fallback);
    expect(CANONICAL.map(stageFill)).not.toContain(fallback);
  });
});

describe("Hypnogram stage colours", () => {
  const stages = [
    run("2026-11-22T23:00:00+01:00", "2026-11-22T23:30:00+01:00", 1, "Light"),
    run("2026-11-22T23:30:00+01:00", "2026-11-23T00:00:00+01:00", 2, "REM"),
    run("2026-11-23T00:00:00+01:00", "2026-11-23T00:20:00+01:00", 3, "Deep"),
    run("2026-11-23T00:20:00+01:00", "2026-11-23T00:30:00+01:00", 4, "Awake"),
    run("2026-11-23T00:30:00+01:00", "2026-11-23T00:40:00+01:00", 5, "Nap"),
    run("2026-11-23T00:40:00+01:00", "2026-11-23T00:50:00+01:00", 99, "Stage 99"),
  ];

  it("draws every run and its legend swatch in the same stage token", () => {
    const markup = renderToStaticMarkup(<Hypnogram night={night(stages)} />);
    const expected = CANONICAL.map((label) => stageFill(label)).concat(
      "var(--sleep-unknown)",
    );

    expect(fills(markup)).toEqual(expected);
    expect(swatches(markup)).toEqual(expected);
  });

  it("follows each run's label when REM is missing and when the runs are reversed", () => {
    const light = run("2026-11-22T23:00:00+01:00", "2026-11-22T23:30:00+01:00", 1, "Light");
    const deep = run("2026-11-22T23:30:00+01:00", "2026-11-23T00:00:00+01:00", 3, "Deep");

    const subset = renderToStaticMarkup(<Hypnogram night={night([light, deep])} />);
    expect(fills(subset)).toEqual(["var(--sleep-light)", "var(--sleep-deep)"]);
    expect(swatches(subset)).toEqual(["var(--sleep-light)", "var(--sleep-deep)"]);

    const reversed = renderToStaticMarkup(<Hypnogram night={night([deep, light])} />);
    expect(fills(reversed)).toEqual(["var(--sleep-deep)", "var(--sleep-light)"]);
    // The legend is ordered by raw code, so it stays Light then Deep while the runs reverse.
    expect(swatches(reversed)).toEqual(["var(--sleep-light)", "var(--sleep-deep)"]);
  });
});
