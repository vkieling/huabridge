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
