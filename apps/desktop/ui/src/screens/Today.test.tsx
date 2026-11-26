/**
 * Today's layout and history behaviour.
 *
 * The screen renders from the same mock `DataSource` the browser states use, seeded through the
 * exact React Query keys the screen asks for. Vitest has no DOM and does not process CSS, so the
 * tests check the structure the stylesheet keys on and the links/controls the user acts on; the
 * measured pixel result is checked in the browser screenshots.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import { sportSymbolFor } from "../components/WorkoutKindIcon";
import { addDays, isoDateOf } from "../data/format";
import { MOCK_TODAY, mockSource } from "../data/mock";
import type { DaySummary, WorkoutSummary } from "../data/types";
import { dataScope, dataScopeKey, type DataScope } from "../lib/data-scope";
import { sportColor } from "../lib/palette";
import { keys } from "../lib/keys";
import { selectDay } from "../lib/today-date";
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

const EMPTY_DAY: DaySummary = {
  date: MOCK_TODAY,
  steps: 0,
  stepsGoal: 10_000,
  kcal: 0,
  distanceMeters: 0,
  stepsRecorded: false,
  kcalRecorded: false,
  distanceRecorded: false,
  activeMinutes: 0,
  heartRate: { min: null, avg: null, resting: null, max: null },
  stress: null,
  spo2: { avg: null, min: null, latest: null },
  sleep: null,
  batteryPercent: null,
  lastSyncAt: null,
  hourly: [],
};

interface RenderOptions {
  /** The `?date=` value, including malformed and future values the screen must correct. */
  date?: string;
  day?: DaySummary;
  dayError?: string;
  historyError?: string;
  historyPending?: boolean;
  workouts?: WorkoutSummary[];
  pending?: boolean;
  busy?: boolean;
  scope?: DataScope;
}

async function renderToday(options: RenderOptions = {}): Promise<string> {
  const selected = selectDay(options.date, MOCK_TODAY).date;
  const from = addDays(selected, -29);
  const scopeKey = options.scope ? dataScopeKey(options.scope) : undefined;
  const client = new QueryClient({
    // An errored, data-less query must keep its error result through the server render.
    defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } },
  });

  if (!options.pending) {
    if (options.dayError) {
      await client
        .fetchQuery({
          queryKey: keys.today(selected, scopeKey),
          queryFn: async () => {
            throw new Error(options.dayError);
          },
        })
        .catch(() => undefined);
    } else {
      client.setQueryData(
        keys.today(selected, scopeKey),
        options.day ?? (await mockSource.daySummary(selected)),
      );
    }

    if (!options.historyPending) {
      if (options.historyError) {
        await client
          .fetchQuery({
            queryKey: keys.dailyMetrics(from, selected, scopeKey),
            queryFn: async () => {
              throw new Error(options.historyError);
            },
          })
          .catch(() => undefined);
      } else {
        client.setQueryData(
          keys.dailyMetrics(from, selected, scopeKey),
          await mockSource.dailyMetrics(from, selected),
        );
      }
    }

    client.setQueryData(
      keys.workouts(scopeKey),
      options.workouts ?? (await mockSource.workouts()),
    );
  }

  const entry = options.date ? `/?date=${encodeURIComponent(options.date)}` : "/";
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[entry]}>
        <AppActionsContext.Provider
          value={{
            openSync: () => {},
            syncBusy: options.busy ?? false,
            uploadBusy: false,
            manageBusy: false,
            scope: options.scope,
          }}
        >
          <Today />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Today layout", () => {
  it("puts the header, the day controls, the totals and one four-block layout in order", async () => {
    const blocks = await renderToday().then(pageBlocks);

    expect(blocks[0]).toBe("page-header");
    expect(blocks[1]).toBe("today-toolbar");
    expect(blocks[2]).toBe("kpi-strip");
    expect(blocks[3]).toBe("section today-layout");
    expect(blocks.filter((name) => name === "section today-layout")).toHaveLength(1);
  });

  it("orders the blocks chart, sleep, workouts, week for the narrow-screen stack", async () => {
    const markup = await renderToday();
    const main = markup.indexOf('class="panel today-main dayband-panel"');
    const sleep = markup.indexOf('class="panel today-sleep"');
    const workouts = markup.indexOf('class="panel today-workouts"');
    const week = markup.indexOf('class="panel today-week"');

    expect(main).toBeGreaterThan(-1);
    expect(sleep).toBeGreaterThan(main);
    expect(workouts).toBeGreaterThan(sleep);
    expect(week).toBeGreaterThan(workouts);
    expect(markup).not.toContain("What these reads cover");
    expect(markup).not.toContain('class="coverage"');
  });

  it("uses the same four-block layout while loading, with the controls available", async () => {
    const markup = await renderToday({ pending: true });

    expect(markup).toContain('class="today-toolbar"');
    expect(markup).toContain('aria-busy="true"');
    expect(markup).toContain('class="panel today-main dayband-panel"');
    expect(markup).toContain('class="panel today-sleep"');
    expect(markup).toContain('class="panel today-workouts"');
    expect(markup).toContain('class="panel today-week"');
    expect(markup).toContain("Reading today&#x27;s activity");
  });

  it("keeps the same layout and the day controls when the day read fails", async () => {
    const markup = await renderToday({ dayError: "The store did not answer." });

    expect(markup).toContain('class="today-toolbar"');
    expect(markup).toContain('class="section today-layout"');
    expect(markup).toContain('role="alert"');
    expect(markup).toContain("The store did not answer.");
    expect(markup).toContain("Today&#x27;s saved activity could not be read");
  });

  it("disables the header refresh while the shell's sync is running", async () => {
    const markup = await renderToday({ busy: true });

    expect(markup).toMatch(/<button[^>]*aria-label="Refresh this screen"[^>]*disabled/);
  });

  it("links the day band to Day details and calls the band hourly", async () => {
    const markup = await renderToday();

    expect(markup).toContain('href="/today/detail?date=2026-11-22"');
    expect(markup).toContain("Day details →");
    expect(markup).not.toContain("Steps for the month →");
    expect(markup).toContain("Hour by hour");
    expect(markup).not.toContain("Minute by minute");
  });

  it("keeps the selected date in the Day details link of a past day", async () => {
    const markup = await renderToday({ date: "2026-11-16" });

    expect(markup).toContain('href="/today/detail?date=2026-11-16"');
    expect(markup.match(/Day details →/g)).toHaveLength(1);
  });

  it("renders the saved day while the secondary history is still loading", async () => {
    const markup = await renderToday({ historyPending: true });

    expect(markup).toContain('class="kpi-strip"');
    expect(markup).toContain("loading the 30-day comparison");
    expect(markup).toContain("Loading this week");
    expect(markup).not.toContain("Reading this day&#x27;s saved activity");
  });

  it("says a historical load comes from this Mac, not from the watch", async () => {
    const markup = await renderToday({ date: "2026-11-16", pending: true });

    expect(markup).toContain("Reading Monday 16 November from the history saved on this Mac.");
    expect(markup).toContain("this day&#x27;s saved activity");
    expect(markup).not.toContain("from the watch");
  });

  it("reads the day through the shell's device/store scope", async () => {
    const markup = await renderToday({
      scope: dataScope("AA:BB:CC:DD:EE:FF", "live"),
    });

    expect(markup).toContain("5,781");
  });

  it("starts another watch pending instead of showing the cached watch's day", () => {
    const a = dataScope("AA:BB:CC:DD:EE:FF", "live");
    const b = dataScope("FF:FF:FF:xx:xx:xx", "live");
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(keys.today(MOCK_TODAY, dataScopeKey(a)), {
      ...EMPTY_DAY,
      steps: 123_456,
      stepsRecorded: true,
      kcalRecorded: true,
      distanceRecorded: true,
    });

    const markup = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={["/"]}>
          <AppActionsContext.Provider
            value={{
              openSync: () => {},
              syncBusy: false,
              uploadBusy: false,
              manageBusy: false,
              scope: b,
            }}
          >
            <Today />
          </AppActionsContext.Provider>
        </MemoryRouter>
      </QueryClientProvider>,
    );

    expect(markup).toContain("Reading today&#x27;s saved activity");
    expect(markup).not.toContain("123,456");
  });
});

describe("Today navigation", () => {
  it("offers previous, date and a disabled next on today", async () => {
    const markup = await renderToday();

    expect(markup).toContain('aria-label="Previous day, Sat 21 Nov"');
    expect(markup).toMatch(/<button[^>]*disabled[^>]*aria-label="Next day"/);
    expect(markup).toContain('type="date"');
    expect(markup).toContain('max="2026-11-22"');
    expect(markup).toContain('value="2026-11-22"');
  });

  it("marks Today as the current day with a disabled button, not an accent pill", async () => {
    const markup = await renderToday();
    const today = /<button(?=[^>]*class="btn btn-sm")(?=[^>]*aria-current="date")(?=[^>]*disabled)[^>]*>Today<\/button>/;

    expect(markup).toMatch(today);
    expect(markup).not.toContain('<span class="pill pill-accent">Today</span>');
  });

  it("gives a past day its next link and a real Today button back to the undated route", async () => {
    const markup = await renderToday({ date: "2026-11-16" });

    expect(markup).toContain('aria-label="Previous day, Sun 15 Nov"');
    expect(markup).toContain('aria-label="Next day, Tue 17 Nov"');
    expect(markup).toContain('href="/?date=2026-11-17"');
    expect(markup).toMatch(/<a class="btn btn-sm" href="\/"[^>]*>Today<\/a>/);
    expect(markup).not.toContain('aria-current="date"');
    expect(markup).toContain('value="2026-11-16"');
  });

  it("falls back to today for a future date without reading it", async () => {
    const markup = await renderToday({ date: "2099-01-01" });

    expect(markup).toContain("2099-01-01 is in the future");
    expect(markup).toMatch(/<button[^>]*aria-current="date"[^>]*>Today<\/button>/);
    expect(markup).not.toContain('value="2099-01-01"');
  });

  it("drops the explanatory toolbar caption", async () => {
    const markup = await renderToday();

    expect(markup).not.toContain("Reads the stored history");
  });

  it("falls back to today for a malformed date and says so", async () => {
    const markup = await renderToday({ date: "2026-02-30" });

    expect(markup).toContain("2026-02-30 is not a calendar day");
    expect(markup).toContain('value="2026-11-22"');
  });

  it("makes each of the seven steps bars a day shortcut", async () => {
    const markup = await renderToday();

    expect(markup.match(/Show this day/g)).toHaveLength(7);
    expect(markup).toContain('aria-label="Steps for the seven days to Sun 22 Nov"');
  });
});

describe("Today history", () => {
  it("uses a historical heading, a past-day week and no battery or so-far wording", async () => {
    const markup = await renderToday({ date: "2026-11-16" });

    expect(markup).toContain("Monday 16 November");
    expect(markup).not.toContain("battery 93%");
    expect(markup).not.toContain("so far");
    expect(markup).toContain("Seven days to Mon 16 Nov");
    expect(markup).toContain("Best day in the last 30 days:");
  });

  it("shows every workout of a day with more than one session", async () => {
    const selected = addDays(MOCK_TODAY, -6);
    const all = await mockSource.workouts();
    const dayWorkouts = all.filter((workout) => isoDateOf(workout.start) === selected);
    const markup = await renderToday({ date: selected });

    expect(dayWorkouts.length).toBe(2);
    for (const workout of dayWorkouts) {
      expect(markup, workout.kindLabel).toContain(workout.kindLabel);
      expect(markup, workout.kindLabel).toContain(`data-sport="${sportSymbolFor(workout.kind)}"`);
    }
    expect(markup).toContain("2 workouts ·");
    expect(markup).toContain("2 workouts marked in the band");
  });

  it("keeps today's fallback night and labels it with its own date", async () => {
    const day = await mockSource.daySummary(MOCK_TODAY);
    const night = day.sleep;
    expect(night).not.toBeNull();
    const fallback = { ...night!, date: "2026-11-15" };
    const markup = await renderToday({ day: { ...day, sleep: fallback } });

    expect(markup).toContain("battery 93%");
    expect(markup).toContain("(Sun 15 Nov)");
    expect(markup).toContain("Most recent recorded night (Sun 15 Nov).");
  });

  it("distinguishes an empty record from a measured zero-step day", async () => {
    const empty = await renderToday({ day: EMPTY_DAY });
    expect(empty).toContain("Nothing recorded for today yet");
    expect(empty).toContain("No data");
    expect(empty).not.toContain('<span class="kpi-value">0<span class="unit">steps</span>');

    const zero: DaySummary = {
      ...EMPTY_DAY,
      stepsRecorded: true,
      kcalRecorded: true,
      distanceRecorded: true,
      heartRate: { min: 58, avg: 60, resting: 58, max: 64 },
      hourly: [
        { hour: 8, steps: 0, kcal: 0, distanceMeters: 0, heartRate: 60, stress: null, spo2: null },
      ],
    };
    const measured = await renderToday({ day: zero });
    expect(measured).not.toContain("Nothing recorded for today yet");
    expect(measured).toContain("0 steps so far");

    const past = await renderToday({
      date: "2026-11-16",
      day: { ...zero, date: "2026-11-16" },
    });
    expect(past).toContain("Recorded 0 steps that day");
  });

  it("shows a dash for a zero when the steps flag is false", async () => {
    const missingSteps: DaySummary = {
      ...EMPTY_DAY,
      heartRate: { min: 58, avg: 60, resting: 58, max: 64 },
      hourly: [
        { hour: 8, steps: 0, kcal: 0, distanceMeters: 0, heartRate: 60, stress: null, spo2: null },
      ],
    };
    const markup = await renderToday({ day: missingSteps, historyPending: true });
    const steps = /<a class="kpi" href="\/trends\/steps"[\s\S]*?<\/a>/.exec(markup)?.[0] ?? "";

    expect(steps).toContain("—");
    expect(steps).toContain("No data");
    expect(steps).not.toContain("0<span");
  });

  it("keeps the day numbers when only the history window fails", async () => {
    const markup = await renderToday({ historyError: "The history window did not answer." });

    expect(markup).toContain("Steps");
    expect(markup).toContain("The history window did not answer.");
    expect(markup).not.toContain("Nothing recorded for today yet");
  });

  it("says a historical day has no sleep rather than borrowing the latest night", async () => {
    const day = await mockSource.daySummary(MOCK_TODAY);
    const markup = await renderToday({
      date: "2026-11-16",
      day: { ...day, date: "2026-11-16", sleep: null },
    });

    expect(markup).toContain("No sleep record for this date");
    expect(markup).not.toContain("Most recent recorded night");
  });

  it("shows each of today's workouts with its sport symbol", async () => {
    const workouts = await mockSource.workouts();
    const today = workouts.filter((workout) => isoDateOf(workout.start) === MOCK_TODAY);
    const markup = await renderToday();

    expect(today.length).toBeGreaterThan(0);
    for (const workout of today) {
      expect(markup, workout.kindLabel).toContain(workout.kindLabel);
      expect(markup, workout.kindLabel).toContain(`data-sport="${sportSymbolFor(workout.kind)}"`);
    }
  });
});

describe("Today colour cues", () => {
  const KPI_AREAS: [string, string][] = [
    ["steps", "activity"],
    ["calories", "calories"],
    ["heartRate", "heart"],
    ["stress", "stress"],
    ["spo2", "spo2"],
  ];

  function kpiBlock(markup: string, href: string): string {
    return new RegExp(`<a class="kpi" href="${href}"[\\s\\S]*?</a>`).exec(markup)?.[0] ?? "";
  }

  it("puts each measure's area cue before its KPI label", async () => {
    const markup = await renderToday();

    for (const [href, area] of KPI_AREAS) {
      const block = kpiBlock(markup, `/trends/${href}`);
      expect(block, href).toContain("stat-area-dot");
      expect(block, href).toContain(`--area-color:var(--area-${area})`);
    }
    // Sleep score follows the night even when it links to the sleep route.
    const sleep = /<a class="kpi" href="\/sleep[^"]*"[\s\S]*?<\/a>/.exec(markup)?.[0] ?? "";
    expect(sleep).toContain("--area-color:var(--area-sleep)");
  });

  it("draws a thin activity progress bar under the steps value only", async () => {
    const markup = await renderToday();
    const steps = kpiBlock(markup, "/trends/steps");

    expect(steps).toContain('class="kpi-progress"');
    expect(steps).toMatch(/<span style="width:\d+%"><\/span>/);
    expect(kpiBlock(markup, "/trends/calories")).not.toContain("kpi-progress");
  });

  it("tints each workout symbol with its sport token and leaves the label ink", async () => {
    const workouts = await mockSource.workouts();
    const today = workouts.filter((workout) => isoDateOf(workout.start) === MOCK_TODAY);
    const markup = await renderToday();

    for (const workout of today) {
      expect(markup, workout.kindLabel).toContain(`style="color:${sportColor(workout.kind)}"`);
    }
  });
});
