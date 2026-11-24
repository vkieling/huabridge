/**
 * The workout kind symbols: every typed kind maps to its own shape, unknown and unexpected values
 * fall back to the neutral spark, and the drawing stays decorative and theme-aware.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { WorkoutKind } from "../data/types";
import { WorkoutKindIcon, sportSymbolFor } from "./WorkoutKindIcon";

const EXPECTED: [WorkoutKind, string][] = [
  ["running", "run"],
  ["trailRun", "trail"],
  ["indoorRun", "treadmill"],
  ["walking", "walk"],
  ["hiking", "hike"],
  ["cycling", "cycle"],
  ["indoorCycle", "indoor-cycle"],
  ["poolSwim", "swim"],
  ["openWaterSwim", "open-water-swim"],
  ["strengthTraining", "strength"],
  ["yoga", "yoga"],
  ["hiit", "hiit"],
  ["rowingMachine", "row"],
  ["elliptical", "elliptical"],
  ["unknown", "generic"],
];

describe("WorkoutKindIcon", () => {
  it("maps every typed workout kind to its sport symbol", () => {
    for (const [kind, symbol] of EXPECTED) {
      expect(sportSymbolFor(kind), kind).toBe(symbol);
    }
  });

  it("falls back to the neutral symbol for missing or unexpected values", () => {
    expect(sportSymbolFor(null)).toBe("generic");
    expect(sportSymbolFor(undefined)).toBe("generic");
    expect(sportSymbolFor("")).toBe("generic");
    expect(sportSymbolFor("paragliding")).toBe("generic");
  });

  it("treats inherited object keys as unexpected values", () => {
    for (const key of ["constructor", "toString", "__proto__", "hasOwnProperty", "valueOf"]) {
      expect(sportSymbolFor(key), key).toBe("generic");
    }

    const markup = renderToStaticMarkup(<WorkoutKindIcon kind="constructor" />);
    expect(markup).toContain('data-sport="generic"');
    expect(markup).toContain("<path");
  });

  it("draws a different shape per symbol, except the documented shared pair", () => {
    const kindsByShape = new Map<string, string[]>();
    for (const [kind, symbol] of EXPECTED) {
      const markup = renderToStaticMarkup(<WorkoutKindIcon kind={kind} />);
      const shape = markup.slice(markup.indexOf(">") + 1, markup.lastIndexOf("</svg>"));
      kindsByShape.set(shape, [...(kindsByShape.get(shape) ?? []), symbol]);
    }

    // indoor cycling has no own Tabler outline, so it intentionally reuses the bike drawing; the
    // label carries the distinction. Every other symbol must stay visually distinct.
    const shared = [...kindsByShape.values()].filter((symbols) => symbols.length > 1);
    expect(shared).toEqual([["cycle", "indoor-cycle"]]);
  });

  it("stays decorative and follows the theme colour", () => {
    const markup = renderToStaticMarkup(<WorkoutKindIcon kind="running" />);

    expect(markup).toContain('aria-hidden="true"');
    expect(markup).toContain('focusable="false"');
    expect(markup).toContain('stroke="currentColor"');
    expect(markup).not.toContain("<title");
    expect(markup).not.toContain('role="img"');
  });

  it("renders the fallback for an unexpected runtime kind", () => {
    const markup = renderToStaticMarkup(<WorkoutKindIcon kind={"kayaking" as WorkoutKind} />);

    expect(markup).toContain('data-sport="generic"');
  });
});
