/**
 * The Sleep empty state and its stale-night subtitle.
 *
 * The real nights on this watch live in the files area's TruSleep dictionary, so a missing files
 * sync is a different problem from a watch with no night at all. The component is rendered to
 * static markup with the queries seeded through the React Query cache.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import type { AreaSyncStatus, SleepNight, SourceStatus } from "../data/types";
import { keys } from "../lib/keys";
import { resetSyncSelectionForTests, setSyncSelection } from "../lib/sync-selection";
import Sleep from "./Sleep";

function filesStatus(outcome: AreaSyncStatus["outcome"]): AreaSyncStatus {
  return {
    area: "files",
    label: "Files",
    finishedAt: outcome === null ? null : "2026-11-22T16:32:04+01:00",
    outcome,
    records: null,
    message: null,
    lastOkAt: outcome === "ok" ? "2026-11-22T16:32:04+01:00" : null,
  };
}

function night(date: string): SleepNight {
  return {
    date,
    score: 80,
    efficiency: 90,
    asleepMinutes: 420,
    bedTime: `${date}T23:00:00+01:00`,
    wakeTime: `${date}T07:00:00+01:00`,
    source: "dictionary",
    stageSource: "truSleep",
    awakeMinutes: 20,
    latencyMinutes: 10,
    restingHr: null,
    spo2: null,
    breathRate: null,
    hrv: null,
    stages: [],
    notes: [],
  };
}

function source(
  id: string,
  label: string,
  state: SourceStatus["state"],
  origin: string | null = null,
): SourceStatus {
  return {
    source: id,
    label,
    state,
    detail: null,
    origin,
    windowSince: "2026-10-23T16:32:04+01:00",
    windowUntil: "2026-11-22T16:32:04+01:00",
    attemptedAt: "2026-11-22T16:32:04+01:00",
    lastSuccessAt: state === "ok" || state === "empty" ? "2026-11-22T16:32:04+01:00" : null,
    lastSuccessOrigin: state === "ok" || state === "empty" ? origin : null,
    lastSuccessWindowSince: state === "ok" || state === "empty" ? "2026-10-23T16:32:04+01:00" : null,
    lastSuccessWindowUntil: state === "ok" || state === "empty" ? "2026-11-22T16:32:04+01:00" : null,
  };
}

function render(
  status: AreaSyncStatus,
  nights: SleepNight[],
  busy = false,
  sources: SourceStatus[] = [
    source("sleep-basic", "Basic sleep", nights.length > 0 ? "ok" : "notSynced", "07/0D"),
    source(
      "files-sleep",
      "Detailed sleep",
      status.outcome === "ok" ? "ok" : "notSynced",
      "TruSleep dictionary",
    ),
    source("stress", "Stress", "ok", "rrisqi_data.bin"),
  ],
): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.nights(30), nights);
  client.setQueryData(keys.syncStatus, [status]);
  client.setQueryData(keys.sourceStatus, sources);
  // The screen selects the latest night, so seed that detail too; the tiles live there.
  if (nights[0]) client.setQueryData(keys.night(nights[0].date), nights[0]);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/sleep"]}>
        <AppActionsContext.Provider value={{ openSync: () => {}, syncBusy: busy, uploadBusy: false, manageBusy: false }}>
          <Sleep />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Sleep night rows", () => {
  afterEach(() => resetSyncSelectionForTests());

  it("labels a night without stages with a neutral Times only badge and no score", () => {
    const markup = render(filesStatus("ok"), [
      { ...night("2026-11-21"), source: "basic", score: null, efficiency: null, stages: [] },
    ]);

    expect(markup).toContain(">Times only</span>");
    expect(markup).toContain('title="Only bedtime and wake-up were recorded; no stages"');
    expect(markup).not.toContain("· times");
    // The score column keeps an em dash rather than an invented value.
    expect(markup).toContain(">—</span>");
  });

  it("does not badge a night whose stages were read", () => {
    const markup = render(filesStatus("ok"), [night("2026-11-21")]);

    expect(markup).not.toContain("Times only");
  });

  it("marks the selected night and gives the summary tiles the sleep area cue", () => {
    const markup = render(filesStatus("ok"), [night("2026-11-21"), night("2026-11-20")]);

    expect(markup).toContain('aria-current="true"');
    // Every summary tile carries the sleep hue before its label.
    expect(markup).toContain("--area-color:var(--area-sleep)");
    expect(markup.match(/stat-area-dot/g)?.length).toBeGreaterThanOrEqual(6);
  });

  it("drops the explanatory header caption", () => {
    const markup = render(filesStatus("ok"), [night("2026-11-21")]);

    expect(markup).not.toContain("Score and stages arrive with each sync");
  });
});

describe("Sleep empty state", () => {
  afterEach(() => resetSyncSelectionForTests());

  it("points a missing files sync at the TruSleep dictionary", () => {
    const markup = render(filesStatus(null), []);

    expect(markup).toContain("No sleep records yet");
    expect(markup).toContain("TruSleep dictionary");
    expect(markup).toContain("Sync files");
  });

  it("says files is excluded rather than never synced when the selection leaves it out", () => {
    setSyncSelection(["sleep"]);

    const markup = render(filesStatus(null), []);

    expect(markup).toContain("Detailed sleep is not in your sync selection");
    expect(markup).toContain("leaves out the files area");
    expect(markup).not.toContain("No sleep records yet");
    expect(markup).toContain("Sync files");
  });

  it("keeps the plain empty text once files were read", () => {
    const markup = render(filesStatus("ok"), []);

    expect(markup).toContain("No nights recorded");
    expect(markup).not.toContain("No sleep records yet");
  });

  it("shows both source states and calls a successful empty window empty, not failed", () => {
    const markup = render(filesStatus("ok"), [], false, [
      source("sleep-basic", "Basic sleep", "empty", "07/0D"),
      source("files-sleep", "Detailed sleep", "empty", "TruSleep dictionary"),
      source("stress", "Stress", "ok", "rrisqi_data.bin"),
    ]);

    expect(markup).toContain("Basic sleep");
    expect(markup).toContain("Detailed sleep");
    expect(markup).toContain(">No data</span>");
    expect(markup).toContain("Read ");
    expect(markup).toContain("No sleep in this window");
    expect(markup).toContain("That is not a zero-length night");
  });

  it("separates an unsupported detailed-sleep source from a failed or unreadable one", () => {
    const unsupported = render(filesStatus("skipped"), [], false, [
      source("sleep-basic", "Basic sleep", "ok", "07/0D"),
      source("files-sleep", "Detailed sleep", "unsupported"),
    ]);
    expect(unsupported).toContain("Detailed sleep is not supported");
    expect(unsupported).toContain(">Not supported</span>");

    const failed = render(filesStatus("error"), [], false, [
      source("sleep-basic", "Basic sleep", "ok", "07/0D"),
      source("files-sleep", "Detailed sleep", "failed"),
    ]);
    expect(failed).toContain("The detailed sleep read failed");
    expect(failed).toContain(">Failed</span>");

    const unrecognized = render(filesStatus("ok"), [], false, [
      source("sleep-basic", "Basic sleep", "ok", "07/0D"),
      source("files-sleep", "Detailed sleep", "unrecognized"),
    ]);
    expect(unrecognized).toContain("Detailed sleep format not recognized");
    expect(unrecognized).toContain(">Format not recognized</span>");
    expect(unrecognized).toContain("Open Diagnostics");

    const stale = render(filesStatus("ok"), [], false, [
      source("sleep-basic", "Basic sleep", "ok", "07/0D"),
      source("files-sleep", "Detailed sleep", "stale", "TruSleep dictionary"),
    ]);
    expect(stale).toContain("Only older sleep records");
    expect(stale).toContain(">Old data</span>");
    expect(stale).toContain("Nothing from this");
  });

  it("shows the date of a months-old latest night", () => {
    const markup = render(filesStatus("ok"), [night("2026-06-12")]);

    expect(markup).toContain("the latest is 12 Jun 2026");
    expect(markup).toContain("1 night on record");
  });

  it("disables its sync controls while the shell's sync is running", () => {
    const files = render(filesStatus(null), [], true);
    const nights = render(filesStatus("ok"), [], true);

    expect(files).toMatch(/<button[^>]*disabled[^>]*>Sync files<\/button>/);
    expect(nights).toMatch(/<button[^>]*disabled[^>]*>Sync the watch<\/button>/);
  });
});
