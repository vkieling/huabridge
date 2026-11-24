/**
 * Sleep-stage fills are keyed by the canonical label, not by the order stages happen to appear
 * in. The checks cover the two readers' shared names, a missing or reordered stage set, and the
 * neutral fallback for raw codes.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { SleepNight, SleepStageRun } from "../../data/types";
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

  it("keeps a label's fill stable when other stages are missing or reordered", () => {
    const full = new Map(CANONICAL.map((label) => [label, stageFill(label)]));

    for (const label of CANONICAL) {
      expect(stageFill(label)).toBe(full.get(label));
    }
    expect([stageFill("Deep"), stageFill("Light")]).toEqual([
      full.get("Deep"),
      full.get("Light"),
    ]);
    expect(stageFill("REM")).toBe(full.get("REM"));
  });

  it("gives the basic and detailed readers the same names the same fill", () => {
    // `stageLabel` is the common contract; both readers produce these exact labels.
    const basic = ["Light", "Deep"].map(stageFill);
    const detailed = ["Light", "REM", "Deep"].map(stageFill);

    expect(basic).toEqual([detailed[0], detailed[2]]);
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

  it("does not recolour the remaining stages when one is absent", () => {
    const withoutRem = renderToStaticMarkup(
      <Hypnogram
        night={night([
          run("2026-11-22T23:00:00+01:00", "2026-11-22T23:30:00+01:00", 1, "Light"),
          run("2026-11-22T23:30:00+01:00", "2026-11-23T00:00:00+01:00", 3, "Deep"),
        ])}
      />,
    );

    expect(fills(withoutRem)).toEqual(["var(--sleep-light)", "var(--sleep-deep)"]);
    expect(swatches(withoutRem)).toEqual(["var(--sleep-light)", "var(--sleep-deep)"]);
  });
});
