/**
 * Today's vertical rhythm: the headline strip and the panel groups below it are sibling blocks of
 * the page, and every block below the strip carries the class that owns the gap.
 *
 * Vitest does not process CSS and there is no DOM here, so this checks the structure the stylesheet
 * keys on rather than measured pixels; the px result is verified in the browser.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import { sportSymbolFor } from "../components/WorkoutKindIcon";
import { MOCK_TODAY, mockSource } from "../data/mock";
import { keys } from "../lib/keys";
import Today from "./Today";

const VOID_ELEMENTS = new Set([
  "area",
  "base",
  "br",
  "col",
  "embed",
  "hr",
  "img",
  "input",
  "link",
  "meta",
  "source",
  "track",
  "wbr",
]);

/** Class attributes of the elements directly inside the page container, in source order. */
function pageBlocks(markup: string): string[] {
  const classes: string[] = [];
  let depth = 0;
  for (const match of markup.matchAll(/<(\/?)([a-zA-Z][\w-]*)([^>]*)>/g)) {
    const [tag, closing, name, attributes] = match;
    if (closing) {
      depth -= 1;
      continue;
    }
    if (depth === 0) classes.push(/class="([^"]*)"/.exec(attributes)?.[1] ?? "");
    if (!tag.endsWith("/>") && !VOID_ELEMENTS.has(name.toLowerCase())) depth += 1;
  }
  return classes;
}

async function renderToday(busy = false): Promise<string> {
  const [day, month, workouts] = await Promise.all([
    mockSource.daySummary(MOCK_TODAY),
    mockSource.metricSeries("steps", "month"),
    mockSource.workouts(),
  ]);
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.today(MOCK_TODAY), day);
  client.setQueryData(keys.series("steps", "month"), month);
  client.setQueryData(keys.workouts, workouts);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AppActionsContext.Provider value={{ openSync: () => {}, syncBusy: busy, uploadBusy: false, manageBusy: false }}>
          <Today />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Today layout", () => {
  it("puts the header, the headline strip and then spaced section blocks in the page", async () => {
    const blocks = await renderToday().then(pageBlocks);

    expect(blocks[0]).toBe("page-header");
    expect(blocks[1]).toBe("kpi-strip");
    // The strip has no gap of its own; everything below it must be a `.section`, the class whose
    // top margin keeps one rhythm between sibling blocks. A plain wrapper would collapse the gap.
    expect(blocks.slice(2).length).toBeGreaterThan(0);
    for (const className of blocks.slice(2)) {
      expect(className.split(" ")).toContain("section");
    }
  });

  it("disables the header refresh while the shell's sync is running", async () => {
    const markup = await renderToday(true);

    expect(markup).toMatch(/<button[^>]*aria-label="Refresh this screen"[^>]*disabled/);
  });

  it("shows each recent workout's sport symbol beside its label", async () => {
    const workouts = await mockSource.workouts();
    const recent = workouts.slice(0, 3);
    const markup = await renderToday();

    expect(recent.length).toBeGreaterThan(0);
    expect(markup.match(/data-sport=/g)?.length).toBe(recent.length);
    for (const workout of recent) {
      expect(markup, workout.kindLabel).toContain(workout.kindLabel);
      expect(markup, workout.kindLabel).toContain(`data-sport="${sportSymbolFor(workout.kind)}"`);
    }
  });
});
