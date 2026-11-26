/**
 * The app frame is the only thing that clips a screen; the sheet is the only scroller.
 *
 * A `.sr-only` caption is absolutely positioned, so it only stays inside a clipped ancestor when
 * that ancestor is also its containing block. Without one, the Device screen's Sync log caption
 * took the initial containing block, escaped the sheet, and made the whole document scroll into
 * blank space past the 900px frame; a fieldset legend did the same on Settings at narrow widths.
 * The sheet and the table wrapper therefore have to stay positioned.
 */

import { describe, expect, it } from "vitest";

// The UI tsconfig carries no Node types: the runner, not the app, reads this stylesheet as text.
// @ts-expect-error node:fs exists only in the test environment.
import { readFileSync } from "node:fs";

const css = readFileSync(new URL("./index.css", import.meta.url), "utf8");

/** The declarations of the first rule whose selector matches exactly. */
function declarations(selector: string): string {
  const escaped = selector.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const match = new RegExp(`(?:^|\\n)${escaped}\\s*\\{([^}]*)\\}`).exec(css);
  expect(match, `${selector} rule`).not.toBeNull();
  return match?.[1] ?? "";
}

/** A six-digit hex token from a rule block. */
function token(block: string, name: string): string {
  const match = new RegExp(`--${name}:\\s*(#[0-9a-fA-F]{6})`).exec(block);
  expect(match, `--${name} token`).not.toBeNull();
  return match?.[1] ?? "#000000";
}

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((index) => {
    const value = Number.parseInt(hex.slice(index, index + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
}

function contrast(first: string, second: string): number {
  const a = luminance(first);
  const b = luminance(second);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}

describe("route map tokens", () => {
  it("keeps the map magenta separate from the chart teal, light and dark", () => {
    const light = declarations(":root");
    const dark = declarations(':root[data-theme="dark"]');

    expect(light).toMatch(/--map-route:\s*#d1196a/);
    expect(light).toMatch(/--map-route-casing:\s*#ffffff/);
    expect(dark).toMatch(/--map-route:\s*#df1470/);
    expect(dark).toMatch(/--map-route-casing:\s*#14161a/);
    // The chart family is untouched; the map only adds tokens.
    expect(light).toMatch(/--chart-1:\s*#1b6c80/);
    expect(dark).toMatch(/--chart-1:\s*#65bccd/);
  });

  it("colours marker discs and rings from tokens without intercepting the map", () => {
    const marker = declarations(".route-split-marker");

    expect(marker).toMatch(/background:\s*var\(--map-route\)/);
    expect(marker).toMatch(/border:\s*2px solid var\(--map-route-casing\)/);
    expect(marker).toMatch(/pointer-events:\s*none/);
    expect(marker).toMatch(/width:\s*18px/);
  });

  it("themes MapLibre's attribution with app tokens at >=4.5:1 in both themes", () => {
    const attribution = declarations(".map .maplibregl-ctrl.maplibregl-ctrl-attrib");
    const link = declarations(".map .maplibregl-ctrl-attrib a");
    const light = declarations(":root");
    const dark = declarations(':root[data-theme="dark"]');

    expect(attribution).toMatch(/background:\s*var\(--surface\)/);
    expect(attribution).toMatch(/color:\s*var\(--muted\)/);
    expect(link).toMatch(/color:\s*var\(--accent-ink\)/);

    for (const block of [light, dark]) {
      const surface = token(block, "surface");
      expect(contrast(token(block, "muted"), surface)).toBeGreaterThanOrEqual(4.5);
      expect(contrast(token(block, "accent-ink"), surface)).toBeGreaterThanOrEqual(4.5);
    }
  });
});

describe("health colour cues", () => {
  it("marks the selected night with a thin sleep-coloured edge, not only the grey row", () => {
    const selected = declarations('.night-list .list-row[aria-current="true"]');

    expect(selected).toMatch(/box-shadow:\s*inset 2px 0 0 var\(--area-sleep\)/);
  });

  it("keeps the steps goal bar thin and activity-coloured", () => {
    const track = declarations(".kpi-progress");
    const fill = declarations(".kpi-progress span");

    expect(track).toMatch(/height:\s*2px/);
    expect(track).toMatch(/background:\s*var\(--area-activity-soft\)/);
    expect(fill).toMatch(/background:\s*var\(--area-activity\)/);
  });
});

describe("upload confirmation list", () => {
  it("scrolls a long batch and wraps long file names inside the dialog", () => {
    const list = declarations(".upload-confirm-list");
    const item = declarations(".upload-confirm-list li");
    const name = declarations(".upload-confirm-name");

    expect(list).toMatch(/list-style:\s*decimal/);
    expect(list).toMatch(/max-height:\s*220px/);
    expect(list).toMatch(/min-width:\s*0/);
    expect(list).toMatch(/overflow-y:\s*auto/);
    expect(item).toMatch(/min-width:\s*0/);
    expect(item).toMatch(/overflow-wrap:\s*anywhere/);
    expect(name).toMatch(/overflow-wrap:\s*anywhere/);
  });
});

describe("selectable music rows", () => {
  it("centres the checkbox on the title pair and keeps extra lines below it", () => {
    const row = declarations(".select-row");
    const checkbox = declarations(".select-row > .row-check");
    const main = declarations(".select-row-main");
    const extra = declarations(".select-row-extra");

    expect(row).toMatch(/display:\s*grid/);
    expect(row).toMatch(/align-items:\s*center/);
    expect(checkbox).toMatch(/grid-row:\s*1/);
    expect(main).toMatch(/grid-row:\s*1/);
    expect(extra).toMatch(/grid-column:\s*3/);
    expect(extra).toMatch(/grid-row:\s*2/);
  });
});

describe("selectable track rows", () => {
  it("is a pointer target with a hover cue only while the row is selectable", () => {
    const row = declarations('.table-selectable tbody tr[data-selectable="true"]');
    const inert = declarations('.table-selectable tbody tr[data-selectable="false"]:hover');

    expect(row).toMatch(/cursor:\s*pointer/);
    // The generic `.table tbody tr:hover` must not make an inert row look clickable.
    expect(inert).toMatch(/background:\s*transparent/);
  });

  it("tints a selected row with the neutral active token and centres its checkbox", () => {
    const selected = declarations('.table-selectable tbody tr[data-selected="true"]');
    const hovered = declarations('.table-selectable tbody tr[data-selected="true"]:hover');
    const checkbox = declarations(".table-selectable td.check > .row-check");

    expect(selected).toMatch(/background:\s*var\(--active\)/);
    // Selection is one neutral tone step, never the accent hue.
    expect(selected).not.toMatch(/accent/);
    expect(hovered).toMatch(/background:\s*color-mix\(/);
    // A block checkbox fills its cell's content box, so the cell's middle alignment centres it.
    expect(checkbox).toMatch(/display:\s*block/);
  });
});

describe("page scroll ownership", () => {
  it("keeps the sheet the containing block for its absolutely positioned children", () => {
    const sheet = declarations(".sheet");

    expect(sheet).toMatch(/position:\s*relative/);
    expect(sheet).toMatch(/overflow:\s*hidden/);
  });

  it("keeps the table wrapper the sr-only caption's containing block", () => {
    const wrap = declarations(".table-wrap");

    expect(wrap).toMatch(/position:\s*relative/);
    expect(wrap).toMatch(/overflow-x:\s*auto/);
  });

  it("takes sr-only captions out of flow inside those frames", () => {
    const srOnly = declarations(".sr-only");

    expect(srOnly).toMatch(/position:\s*absolute/);
    expect(srOnly).toMatch(/width:\s*1px/);
    expect(srOnly).toMatch(/height:\s*1px/);
  });
});
