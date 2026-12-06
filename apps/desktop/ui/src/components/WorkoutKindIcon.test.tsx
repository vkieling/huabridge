/**
 * The workout kind symbols: every typed kind maps to its own shape, unknown and unexpected values
 * fall back to the neutral spark, and the drawing stays decorative and theme-aware.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { WorkoutKindIcon, sportSymbolFor } from "./WorkoutKindIcon";

describe("WorkoutKindIcon", () => {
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
});
