/**
 * The sync dialog's labels.
 *
 * The dialog is a Radix portal, so its words are exported as pure functions and tested here rather
 * than through a DOM: the title and the per-area pill must tell a dead link ("Watch unreachable",
 * "Not read") from a partial read ("3 of 6 read") and from a cancelled run.
 */

import { describe, expect, it } from "vitest";

import type { AreaProgress, SyncRun } from "../data/types";
import {
  CANCELLED_SYNC_NOTE,
  UNREACHABLE_SYNC_NOTE,
  syncRunSummary,
} from "../lib/sync-status";
import { syncAreaStateLabel, syncDialogTitle } from "./SyncDialog";

function area(
  state: AreaProgress["state"],
  label: string,
  message: string | null = null,
): AreaProgress {
  return {
    area: label.toLowerCase() as AreaProgress["area"],
    label,
    state,
    records: state === "done" ? 12 : null,
    message,
  };
}

function run(overrides: Partial<SyncRun> = {}): SyncRun {
  return {
    id: "sync-dialog",
    startedAt: "2026-11-23T09:58:00+01:00",
    finishedAt: "2026-11-23T09:59:45+01:00",
    ok: false,
    trigger: "manual",
    deviceName: "Watch Fit 4",
    areas: [],
    records: 0,
    durationMs: 105_000,
    note: null,
    ...overrides,
  };
}

const NOT_READ = "Not read: the watch did not accept a connection.";

describe("syncDialogTitle", () => {
  it("counts the areas read in a partial run", () => {
    const partial = run({
      areas: [
        area("done", "Device"),
        area("done", "Activity"),
        area("done", "Sleep"),
        area("failed", "Workouts", "transport timed out"),
        area("skipped", "Music", NOT_READ),
        area("skipped", "Files", NOT_READ),
      ],
    });

    expect(syncDialogTitle(partial, false)).toBe("Sync finished · 3 of 6 read");
  });

  it("counts only the areas this run requested", () => {
    const scoped = run({
      areas: [
        area("done", "Sleep"),
        area("done", "Music"),
        area("failed", "Files", "transport timed out"),
      ],
    });

    expect(syncDialogTitle(scoped, false)).toBe("Sync finished · 2 of 3 read");
    expect(syncRunSummary(scoped)).toMatchObject({ read: 2, total: 3, failed: 1 });
  });

  it("says the watch did not answer instead of listing failures", () => {
    const unreachable = run({
      unreachable: true,
      note: UNREACHABLE_SYNC_NOTE,
      areas: [
        area("failed", "Device", "transport timed out"),
        area("skipped", "Activity", NOT_READ),
        area("skipped", "Sleep", NOT_READ),
      ],
    });

    expect(syncDialogTitle(unreachable, false)).toBe("The watch did not answer");
  });

  it("says cancelled, never 'failed' for a stopped run", () => {
    const cancelled = run({
      note: CANCELLED_SYNC_NOTE,
      areas: [
        area("done", "Device"),
        area("skipped", "Activity", "Not read: the sync was cancelled."),
      ],
    });

    expect(syncDialogTitle(cancelled, false)).toBe("Sync cancelled");
  });

  it("keeps the live and complete sentences", () => {
    expect(syncDialogTitle(null, false)).toBe("Syncing the watch");
    expect(syncDialogTitle(null, true)).toBe("Cancelling the sync");
    expect(syncDialogTitle(run({ ok: true, areas: [area("done", "Device")] }), false)).toBe(
      "Sync finished",
    );
  });
});

describe("syncAreaStateLabel", () => {
  it("tells 'not read' apart from a capability skip", () => {
    expect(syncAreaStateLabel({ state: "skipped", message: NOT_READ })).toBe("Not read");
    expect(syncAreaStateLabel({ state: "skipped", message: "service 0x25/0x10" })).toBe(
      "Skipped",
    );
    expect(syncAreaStateLabel({ state: "done", message: null })).toBe("Read");
    expect(syncAreaStateLabel({ state: "failed", message: "transport timed out" })).toBe(
      "Failed",
    );
  });
});
