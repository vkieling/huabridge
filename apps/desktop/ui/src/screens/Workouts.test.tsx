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

function render(statuses: AreaSyncStatus[], workouts: WorkoutSummary[] = [], busy = false): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.workouts(), workouts);
  client.setQueryData(keys.syncStatus, statuses);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/workouts"]}>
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
    expect(markup).toContain("The watch returned no workouts for the last 30 days.");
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

  it("drops the explanatory header caption", () => {
    const markup = render(
      [status("workouts", "ok")],
      [workout("run-1", "running", "2026-11-22T09:12:00+01:00")],
    );

    expect(markup).not.toContain("Samples read with each session");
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
    expect(markup.split('class="segmented-dot"').length - 1).toBe(5);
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
