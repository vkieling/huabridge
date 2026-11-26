/**
 * Colour lives in the stylesheet and in `lib/palette.ts`, nowhere else.
 *
 * A screen that writes `#1b6c80` or `rgb(…)` in a component quietly forks the palette: the dark
 * theme cannot answer it, the contrast test never sees it, and the next area gets a second source
 * of truth. This guard fails on a new literal in `.ts`/`.tsx`. The allow-list is deliberately
 * short; add to it with a reason, not to make a red test green.
 */

import { describe, expect, it } from "vitest";

// The UI tsconfig carries no Node types: the runner, not the app, walks the source tree.
// @ts-expect-error node:fs exists only in the test environment.
import { readdirSync, readFileSync } from "node:fs";

const SRC = new URL("../", import.meta.url);

/**
 * Files that may legitimately carry a literal:
 * - `lib/palette.ts` holds the light-theme canvas fallbacks;
 * - tests may spell an expected colour;
 * - the mock's cover illustrations and the watch artwork are content, not UI chrome.
 */
const ALLOWED = [
  /^lib\/palette\.ts$/,
  /\.test\.tsx?$/,
  /^data\/mock(?:\.|$)/,
  /^components\/WatchArt\.tsx$/,
  /^lib\/watch-art\.ts$/,
];

const LITERAL = /#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsla?\(/;

function sourceFiles(directory: URL, prefix = ""): { path: string; text: string }[] {
  const files: { path: string; text: string }[] = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const path = `${prefix}${entry.name}`;
    if (entry.isDirectory()) {
      files.push(...sourceFiles(new URL(`${entry.name}/`, directory), `${path}/`));
    } else if (/\.tsx?$/.test(entry.name)) {
      files.push({
        path,
        text: readFileSync(new URL(entry.name, directory), "utf8"),
      });
    }
  }
  return files;
}

describe("colour literal guard", () => {
  it("keeps hex and rgb colours out of app code", () => {
    const offenders = sourceFiles(SRC)
      .filter((file) => !ALLOWED.some((pattern) => pattern.test(file.path)))
      .flatMap((file) =>
        file.text
          .split("\n")
          .map((line, index) => ({ line, number: index + 1 }))
          .filter(({ line }) => LITERAL.test(line))
          .map(({ line, number }) => `${file.path}:${number}: ${line.trim()}`),
      );

    expect(
      offenders,
      "Use a token from index.css through lib/palette.ts instead of a literal colour.",
    ).toEqual([]);
  });
});
