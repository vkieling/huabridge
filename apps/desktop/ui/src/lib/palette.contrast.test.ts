/**
 * The area palette must stay legible in both themes.
 *
 * Each base hue is used as text or an icon somewhere in the chrome (a nav icon, a badge, a chip
 * mark), so it has to clear WCAG AA for normal text on --surface: 4.5:1. These are the values the
 * doc's table quotes, checked here so a future tweak cannot quietly drop below the line.
 */

import { describe, expect, it } from "vitest";

import { AREA_KEYS, areaSoftToken, areaToken, contrastRatio } from "./palette";

// The UI tsconfig carries no Node types: the runner, not the app, reads the stylesheet as text.
// @ts-expect-error node:fs exists only in the test environment.
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("../index.css", import.meta.url), "utf8");

function block(selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(`(?:^|\\n)${escaped}\\s*\\{([^}]*)\\}`).exec(css);
  expect(match, `${selector} rule`).not.toBeNull();
  return match?.[1] ?? "";
}

function hexToken(blockText: string, name: string): string {
  const match = new RegExp(`--${name}:\\s*(#[0-9a-fA-F]{6})`).exec(blockText);
  expect(match, `--${name} token`).not.toBeNull();
  return match?.[1] ?? "#000000";
}

const themes = [
  { name: "light", block: block(":root") },
  { name: "dark", block: block(':root[data-theme="dark"]') },
];

describe("area palette", () => {
  it.each(themes.flatMap((theme) => AREA_KEYS.map((area) => ({ ...theme, area }))))(
    "$area clears 4.5:1 on $name --surface",
    ({ block: themeBlock, area }) => {
      const surface = hexToken(themeBlock, "surface");
      const base = hexToken(themeBlock, areaToken(area).replace(/^--/, ""));
      expect(contrastRatio(base, surface)).toBeGreaterThanOrEqual(4.5);
    },
  );

  it.each(themes)("gives every area a soft tint in the $name theme", ({ block: themeBlock }) => {
    const surface = hexToken(themeBlock, "surface");
    for (const area of AREA_KEYS) {
      const soft = hexToken(themeBlock, areaSoftToken(area).replace(/^--/, ""));
      expect(soft).not.toBe(surface);
    }
  });
});
