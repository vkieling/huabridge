/**
 * The Workouts empty state: "never synced" and "synced, but empty" are different problems and say
 * so. The component is rendered to static markup; the sync-status query is seeded through the
 * React Query cache, which is the same data the screen reads at runtime.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import type { AreaSyncStatus, WorkoutSummary } from "../data/types";
import { keys } from "../lib/keys";
import Workouts from "./Workouts";

function status(area: AreaSyncStatus["area"], outcome: AreaSyncStatus["outcome"]): AreaSyncStatus {
  return {
    area,
    label: area,
    finishedAt: outcome === null ? null : "2026-11-22T16:32:04+01:00",
    outcome,
    records: outcome === "ok" ? 0 : null,
    message: null,
  };
}

function render(statuses: AreaSyncStatus[], workouts: WorkoutSummary[] = [], busy = false): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.workouts, workouts);
  client.setQueryData(keys.syncStatus, statuses);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/workouts"]}>
        <AppActionsContext.Provider value={{ openSync: () => {}, syncBusy: busy }}>
          <Workouts />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Workouts empty state", () => {
  it("offers a workouts-only sync when the area has no successful run", () => {
    const markup = render([status("workouts", null)]);

    expect(markup).toContain("Workouts have not been synced yet");
    expect(markup).toContain("Sync workouts");
    expect(markup).not.toContain("No workouts in the window");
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
