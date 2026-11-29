/**
 * The Workouts list: the empty state distinguishes "never synced" from "synced, but empty", and
 * every session row keeps its kind label and link while gaining a decorative sport symbol. The
 * component is rendered to static markup; the queries are seeded through the React Query cache,
 * which is the same data the screen reads at runtime.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import type { AreaSyncStatus, WorkoutKind, WorkoutSummary } from "../data/types";
import { keys } from "../lib/keys";
import { resetSyncSelectionForTests, setSyncSelection } from "../lib/sync-selection";
import Workouts from "./Workouts";

function status(area: AreaSyncStatus["area"], outcome: AreaSyncStatus["outcome"]): AreaSyncStatus {
  return {
    area,
    label: area,
    finishedAt: outcome === null ? null : "2026-11-22T16:32:04+01:00",
    outcome,
    records: outcome === "ok" ? 0 : null,
    message: null,
    lastOkAt: outcome === "ok" ? "2026-11-22T16:32:04+01:00" : null,
  };
}

function render(
  statuses: AreaSyncStatus[],
  workouts: WorkoutSummary[] = [],
  busy = false,
  entry = "/workouts",
): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.workouts(), workouts);
  client.setQueryData(keys.syncStatus, statuses);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[entry]}>
        <AppActionsContext.Provider value={{ openSync: () => {}, syncBusy: busy, uploadBusy: false, manageBusy: false }}>
          <Workouts />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Workouts empty state", () => {
  afterEach(() => resetSyncSelectionForTests());

  it("offers a workouts-only sync when the area has no successful run", () => {
    const markup = render([status("workouts", null)]);

    expect(markup).toContain("Workouts have not been synced yet");
    expect(markup).toContain("Sync workouts");
    expect(markup).not.toContain("No workouts in the window");
  });

  it("says the area is excluded when the saved selection leaves workouts out", () => {
    setSyncSelection(["sleep", "music"]);

    const markup = render([status("workouts", null)]);

    expect(markup).toContain("Workouts are not in your sync selection");
    expect(markup).toContain("Your saved sync selection leaves out the workouts area");
    expect(markup).not.toContain("Workouts have not been synced yet");
    expect(markup).toContain("Sync workouts");
  });

  it("keeps the window text once a workouts sync succeeded with no sessions", () => {
    const markup = render([status("workouts", "ok")]);

    expect(markup).toContain("No workouts in the window");
    expect(markup).toContain("The watch returned no workouts for the selected date range.");
    expect(markup).not.toContain("Workouts have not been synced yet");
  });

  it("treats a failed workouts run as unsynced", () => {
    const markup = render([status("workouts", "error")]);

    expect(markup).toContain("Workouts have not been synced yet");
    expect(markup).toContain("Sync workouts");
  });

  it("disables its sync controls while the shell's sync is running", () => {
    const unsynced = render([status("workouts", null)], [], true);
    const empty = render([status("workouts", "ok")], [], true);

    expect(unsynced).toMatch(/<button[^>]*disabled[^>]*>Sync workouts<\/button>/);
    expect(empty).toMatch(/<button[^>]*disabled[^>]*>Sync the watch<\/button>/);
  });
});

const KIND_LABELS: Record<WorkoutKind, string> = {
  running: "Running",
  trailRun: "Trail run",
  indoorRun: "Indoor run",
  walking: "Walking",
  hiking: "Hiking",
  cycling: "Cycling",
  indoorCycle: "Indoor cycling",
  poolSwim: "Pool swim",
  openWaterSwim: "Open-water swim",
  strengthTraining: "Strength training",
  yoga: "Yoga",
  hiit: "HIIT",
  rowingMachine: "Rowing machine",
  elliptical: "Elliptical",
  unknown: "Unknown",
};

function workout(
  id: string,
  kind: WorkoutKind,
  start: string,
  overrides: Partial<WorkoutSummary> = {},
): WorkoutSummary {
  return {
    id,
    number: 1,
    kind,
    kindLabel: KIND_LABELS[kind],
    start,
    durationSeconds: 2_100,
    distanceMeters: 5_200,
    elevationGainMeters: 180,
    kcal: 320,
    avgHeartRate: 142,
    maxHeartRate: 171,
    minHeartRate: 96,
    paceSecondsPerKm: 330,
    vo2Max: 44.2,
    maxMet: 12.6,
    load: 84,
    aerobicTe: 3.1,
    anaerobicTe: 1.2,
    hasRoute: true,
    ...overrides,
  };
}

describe("Workouts table layout", () => {
  it("reads Date and Workout from the left and keeps the numeric columns compact", () => {
    const markup = render(
      [status("workouts", "ok")],
      [workout("run-1", "running", "2026-11-22T09:12:00+01:00")],
    );

    expect(markup).toContain('<th scope="col" class="num col-date">Date</th>');
    expect(markup).toContain('<th scope="col" class="col-kind">Workout</th>');
    expect(markup).toContain('<th scope="col" class="num col-vo2">VO₂max</th>');
    expect(markup).toContain('<td class="num col-date">');
    // Date and Workout share the table's left edge; Workout absorbs the spare width.
    expect(markup).toContain('<td class="identity col-kind">');
  });

});

describe("Workouts sport symbols", () => {
  it("places a decorative symbol beside every retained kind label in cards and table", () => {
    const markup = render(
      [status("workouts", "ok")],
      [
        workout("run-1", "running", "2026-11-22T09:12:00+01:00"),
        workout("cycle-1", "cycling", "2026-11-21T17:40:00+01:00", {
          distanceMeters: 24_000,
          paceSecondsPerKm: null,
        }),
        workout("swim-1", "poolSwim", "2026-11-20T07:05:00+01:00"),
      ],
    );

    for (const label of ["Running", "Cycling", "Pool swim"]) {
      expect(markup).toContain(label);
    }
    for (const symbol of ["run", "cycle", "swim"]) {
      expect(markup.split(`data-sport="${symbol}"`).length - 1).toBe(2);
    }
    expect(markup).toContain('aria-hidden="true"');
  });

  it("keeps links and labels intact and keeps the chosen sort order", () => {
    const markup = render(
      [status("workouts", "ok")],
      [
        workout("older", "walking", "2026-11-19T08:00:00+01:00"),
        workout("newer", "trailRun", "2026-11-22T08:00:00+01:00"),
      ],
    );

    expect(markup).toContain('href="/workouts/newer"');
    expect(markup).toContain('href="/workouts/older"');
    expect(markup).toContain("Trail run");
    expect(markup).toContain("Walking");
    expect(markup.indexOf('data-sport="trail"')).toBeLessThan(markup.indexOf('data-sport="walk"'));
    const listStart = markup.indexOf('class="workout-cards"');
    expect(markup.indexOf("Trail run", listStart)).toBeLessThan(markup.indexOf("Walking", listStart));
  });

  it("tints each sport symbol and filter mark with its sport token", () => {
    const markup = render(
      [status("workouts", "ok")],
      [
        workout("run-1", "running", "2026-11-22T09:12:00+01:00"),
        workout("cycle-1", "cycling", "2026-11-21T17:40:00+01:00"),
        workout("swim-1", "poolSwim", "2026-11-20T07:05:00+01:00"),
      ],
    );

    for (const sport of ["run", "cycle", "swim"]) {
      expect(markup, sport).toContain(`style="color:var(--sport-${sport})"`);
    }
    // The filter control can show the same hue as a small dot beside each sport.
    for (const sport of ["run", "walk", "cycle", "strength", "other"]) {
      expect(markup, sport).toContain(`style="background:var(--sport-${sport})"`);
    }
    const filter = markup.slice(
      markup.indexOf('aria-label="Workout type"'),
      markup.indexOf('id="workout-sort"'),
    );
    expect(filter.split('class="segmented-dot"').length - 1).toBe(5);
  });

  it("uses the neutral symbol for an unknown kind without hiding its label", () => {
    const markup = render(
      [status("workouts", "ok")],
      [workout("unknown-1", "unknown", "2026-11-22T08:00:00+01:00", { distanceMeters: 0 })],
    );

    expect(markup).toContain("Unknown");
    expect(markup.split('data-sport="generic"').length - 1).toBe(2);
  });
});

describe("Workouts local date range", () => {
  const old = workout("old-yoga", "unknown", "2026-09-01T08:00:00+02:00", {
    durationSeconds: 2_400,
    distanceMeters: 0,
    elevationGainMeters: null,
  });
  const recent = workout("recent-run", "unknown", "2026-11-20T08:00:00+01:00", {
    durationSeconds: 2_400,
    distanceMeters: 0,
    elevationGainMeters: null,
  });

  it("defaults to the current Monday–Sunday week with calendar presets only", () => {
    const markup = render([status("workouts", "ok")], [recent, old]);

    expect(markup).toContain('href="/workouts/recent-run"');
    expect(markup).not.toContain('href="/workouts/old-yoga"');
    expect(markup).toContain("16–22 Nov 2026");
    expect(markup).toContain('aria-label="Workout date range"');
    expect(markup).not.toContain("30 days");
    expect(markup).not.toContain("12 months");
    // The week is the current one, so stepping forward has nowhere to go.
    expect(markup).toContain('aria-label="Previous week"');
    expect(markup).toMatch(/<button[^>]*aria-label="Next week"[^>]*disabled/);
  });

  it("keeps a stepped month in the URL and restores it on detail links", () => {
    const september = workout("sep-run", "running", "2026-09-10T08:00:00+02:00");
    const markup = render(
      [status("workouts", "ok")],
      [september, recent],
      false,
      "/workouts?range=month&at=2026-09-01",
    );

    expect(markup).toContain("September 2026");
    expect(markup).toContain('href="/workouts/sep-run?range=month&amp;at=2026-09-01"');
    expect(markup).not.toContain('href="/workouts/recent-run');
    expect(markup).toContain('aria-label="Previous month"');
    expect(markup).not.toMatch(/<button[^>]*aria-label="Next month"[^>]*disabled/);
  });

  it("reaches older stored sessions with All stored", () => {
    const markup = render([status("workouts", "ok")], [recent, old], false, "/workouts?range=all");

    expect(markup).toContain('href="/workouts/recent-run?range=all"');
    expect(markup).toContain('href="/workouts/old-yoga?range=all"');
    expect(markup).toContain("All stored history");
  });

  it("distinguishes an empty date range from an empty filter and offers all stored history", () => {
    const markup = render(
      [status("workouts", "ok")],
      [recent],
      false,
      "/workouts?range=custom&from=2026-08-01&to=2026-08-31",
    );

    expect(markup).toContain("No workouts in this date range");
    expect(markup).toContain("Show all stored workouts");
    expect(markup).not.toContain("No sessions of that kind");
  });

  it("applies a custom local-date range and keeps the detail query on its links", () => {
    const markup = render(
      [status("workouts", "ok")],
      [recent, old],
      false,
      "/workouts?range=custom&from=2026-08-25&to=2026-09-05&kind=other&sort=longest",
    );

    expect(markup).toContain('href="/workouts/old-yoga?range=custom&amp;from=2026-08-25&amp;to=2026-09-05&amp;kind=other&amp;sort=longest"');
    expect(markup).not.toContain('href="/workouts/recent-run?range=custom');
    expect(markup).toContain("25 Aug 2026 – 5 Sep 2026");
  });
});

describe("Workouts overview", () => {
  const running = workout("run-1", "running", "2026-11-20T08:00:00+01:00", {
    durationSeconds: 1_800,
    distanceMeters: 5_000,
    elevationGainMeters: 120,
  });
  const secondRun = workout("run-2", "trailRun", "2026-11-21T08:00:00+01:00", {
    durationSeconds: 1_800,
    distanceMeters: 5_000,
    elevationGainMeters: 30,
  });
  const cycling = workout("ride-1", "cycling", "2026-11-19T10:00:00+01:00", {
    durationSeconds: 3_600,
    distanceMeters: 20_000,
    elevationGainMeters: null,
  });
  const priorRun = workout("run-prior", "running", "2026-11-12T08:00:00+01:00", {
    durationSeconds: 2_400,
    distanceMeters: 6_000,
    elevationGainMeters: 200,
  });

  /** Just the overview table, so a sport named again in the sessions list cannot answer for it. */
  function overviewOf(markup: string): string {
    const start = markup.indexOf(">Sport</th>");
    const end = markup.indexOf("</table>", start);
    expect(start).toBeGreaterThan(-1);
    return markup.slice(start, end);
  }

  it("sits above the sessions table with one aggregated row per sport", () => {
    const markup = render([status("workouts", "ok")], [running, secondRun, cycling]);
    const overview = overviewOf(markup);

    expect(markup.indexOf(">Overview<")).toBeLessThan(markup.indexOf(">Date</th>"));
    expect(overview.split(">Running<").length - 1).toBe(1);
    expect(overview).toContain("+150 m");
    expect(overview).toContain("10.00 km");
    expect(overview).toContain("1 h");
  });

  it("follows the sport filter and compares every row with the prior period", () => {
    const markup = render(
      [status("workouts", "ok")],
      [running, cycling, priorRun],
      false,
      "/workouts?kind=running",
    );
    const overview = overviewOf(markup);

    expect(overview).toContain(">Running<");
    expect(overview).not.toContain(">Cycling<");
    expect(overview).toContain("prior 1");
    expect(overview).toContain("prior 40 m");
    expect(overview).toContain("prior +200 m");
  });

  it("adds a total row only when several sports are listed", () => {
    const both = overviewOf(render([status("workouts", "ok")], [running, cycling]));
    expect(both).toContain(">Total<");
    expect(both).toContain("25.00 km");

    const single = overviewOf(render([status("workouts", "ok")], [running]));
    expect(single).not.toContain(">Total<");
  });

  it("keeps the recorded-time note and omits the prior for All stored history", () => {
    const markup = render(
      [status("workouts", "ok")],
      [running, priorRun],
      false,
      "/workouts?range=all",
    );
    const all = overviewOf(markup);
    expect(markup).toContain("not moving time");
    expect(all).not.toContain("prior 1");
    expect(markup).toContain("no prior period");
  });

  it("shows an empty overview when the period has no sessions", () => {
    const markup = render(
      [status("workouts", "ok")],
      [running],
      false,
      "/workouts?range=month&at=2026-09-01",
    );

    expect(markup).toContain("No sessions in this range");
    expect(markup).not.toContain(">Sport</th>");
  });
});

describe("Workouts personal bests", () => {
  it("shows summary records only and never a fastest-distance claim", () => {
    const markup = render(
      [status("workouts", "ok")],
      [
        workout("long-run", "running", "2026-10-01T08:00:00+02:00", {
          durationSeconds: 4_200,
          distanceMeters: 12_000,
          elevationGainMeters: 160,
        }),
        workout("long-ride", "cycling", "2026-10-02T10:00:00+02:00", {
          durationSeconds: 5_400,
          distanceMeters: 42_000,
          elevationGainMeters: 480,
        }),
      ],
      false,
      "/workouts?tab=bests",
    );

    expect(markup).toContain("Personal bests");
    expect(markup).toContain("Longest run");
    expect(markup).toContain("Longest ride");
    expect(markup).toContain("Biggest climb");
    expect(markup).not.toContain("Overview");
    expect(markup).not.toContain('aria-label="Workout date range"');
    expect(markup).not.toContain('aria-label="Previous week"');
    expect(markup).toContain("/workouts/long-run?tab=bests");
    expect(markup).toContain("12.00 km");
    expect(markup).toContain("42.00 km");
    expect(markup).toContain("1 h 10 m");
    expect(markup).toContain("1 h 30 m");
    expect(markup).toContain("+480 m");
    expect(markup).toContain("including indoor sessions");
    expect(markup).not.toContain("Fastest 5K");
    expect(markup).not.toContain("fastest 10K");
    expect(markup).not.toContain("Recovery score");
  });
});
