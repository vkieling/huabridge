/**
 * The meaning → token maps beyond the areas: sport families, sleep stages and heart-rate zones.
 *
 * A screen names a meaning, and these functions turn it into the one CSS custom property that
 * carries that meaning. The tests pin the collapse rules (trail run shares run, hiking shares
 * walking) and the zone and stage clamps, so a screen never has to know a hue.
 */

import { describe, expect, it } from "vitest";

import type { WorkoutKind } from "../data/types";
import {
  areaTint,
  hrZoneColor,
  hrZoneSoftColor,
  resolveColor,
  sleepStageColor,
  sleepStageFor,
  sportColor,
  sportForKind,
  sportSoftColor,
} from "./palette";

describe("sport families", () => {
  it.each([
    ["running", "run"],
    ["trailRun", "run"],
    ["indoorRun", "run"],
    ["walking", "walk"],
    ["hiking", "walk"],
    ["cycling", "cycle"],
    ["indoorCycle", "cycle"],
    ["poolSwim", "swim"],
    ["openWaterSwim", "swim"],
    ["strengthTraining", "strength"],
    ["hiit", "strength"],
    ["yoga", "other"],
    ["rowingMachine", "other"],
    ["elliptical", "other"],
    ["unknown", "other"],
  ] as [WorkoutKind, string][])("collapses %s to %s", (kind, sport) => {
    expect(sportForKind(kind)).toBe(sport);
  });

  it("falls back to the neutral family for a missing or unexpected kind", () => {
    expect(sportForKind(null)).toBe("other");
    expect(sportForKind(undefined)).toBe("other");
    expect(sportForKind("paragliding" as WorkoutKind)).toBe("other");
  });

  it("returns the sport pair of tokens", () => {
    expect(sportColor("running")).toBe("var(--sport-run)");
    expect(sportSoftColor("hiking")).toBe("var(--sport-walk-soft)");
    expect(sportColor("poolSwim")).toBe("var(--sport-swim)");
    expect(sportColor("unknown")).toBe("var(--sport-other)");
  });
});

describe("sleep stages", () => {
  it("maps the contract labels without guessing an unknown one", () => {
    expect(sleepStageFor("Light")).toBe("light");
    expect(sleepStageFor("Deep")).toBe("deep");
    expect(sleepStageFor("REM")).toBe("rem");
    expect(sleepStageFor("Awake")).toBe("awake");
    expect(sleepStageFor("Nap")).toBe("nap");
    expect(sleepStageFor("Stage 4")).toBe("unknown");
    expect(sleepStageColor("REM")).toBe("var(--sleep-rem)");
  });
});

describe("canvas colours", () => {
  it("resolves a token and the color-mix areaTint builds", () => {
    expect(resolveColor("var(--area-activity)")).toBe("#17795b");
    expect(resolveColor(areaTint("activity", 70))).toMatch(/^#[0-9a-f]{6}$/);
    expect(resolveColor(areaTint("activity", 100))).toBe(resolveColor("var(--area-activity)"));
    // A literal or an expression this module does not build passes through unchanged.
    expect(resolveColor("#123456")).toBe("#123456");
    expect(resolveColor("currentColor")).toBe("currentColor");
  });
});

describe("heart-rate zones", () => {
  it("clamps and rounds a zone before naming its token", () => {
    expect(hrZoneColor(1)).toBe("var(--hr-zone-1)");
    expect(hrZoneColor(5)).toBe("var(--hr-zone-5)");
    expect(hrZoneColor(0)).toBe("var(--hr-zone-1)");
    expect(hrZoneColor(9)).toBe("var(--hr-zone-5)");
    expect(hrZoneColor(3.4)).toBe("var(--hr-zone-3)");
    expect(hrZoneSoftColor(4)).toBe("var(--hr-zone-4-soft)");
  });
});
