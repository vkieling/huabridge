/**
 * The shell's sync status: a live read, a finished read and the saved history are one vocabulary,
 * separate from the Bluetooth link. These are the states the pill and the identity block render.
 */

import { describe, expect, it } from "vitest";

import type { AreaProgress, LastSyncStatus, SyncProgress, SyncRun } from "../data/types";
import {
  CANCELLED_SYNC_NOTE,
  UNREACHABLE_SYNC_NOTE,
  syncProgressSummary,
  syncRunOutcome,
  syncRunSummary,
  syncStatusView,
} from "./sync-status";

const NOW = "2026-11-23T12:00:00+01:00";

function area(state: AreaProgress["state"], label = "Activity"): AreaProgress {
  return {
    area: "activity",
    label,
    state,
    records: state === "done" ? 12 : null,
    message: null,
  };
}

function progress(states: AreaProgress["state"][]): SyncProgress {
  return {
    id: "sync-progress",
    startedAt: "2026-11-23T11:58:00+01:00",
    stage: "Reading activity",
    areas: states.map((state, index) => area(state, `Area ${index + 1}`)),
    fraction: 0.4,
  };
}

function run(overrides: Partial<SyncRun> = {}): SyncRun {
  return {
    id: "sync-run",
    startedAt: "2026-11-23T11:58:00+01:00",
    finishedAt: "2026-11-23T11:59:45+01:00",
    ok: true,
    trigger: "manual",
    deviceName: "Watch Fit 4",
    areas: [area("done")],
    records: 12,
    durationMs: 90_000,
    note: null,
    ...overrides,
  };
}

function last(overrides: Partial<LastSyncStatus> = {}): LastSyncStatus {
  return {
    finishedAt: "2026-11-23T11:58:00+01:00",
    outcome: "ok",
    failedAreas: 0,
    readAreas: 6,
    totalAreas: 6,
    ...overrides,
  };
}

function view(overrides: Partial<Parameters<typeof syncStatusView>[0]> = {}) {
  return syncStatusView({
    busy: false,
    cancelling: false,
    progress: null,
    run: null,
    error: null,
    last: null,
    now: NOW,
    ...overrides,
  });
}

describe("syncProgressSummary", () => {
  it("counts the areas that will not change again and keeps the listed total", () => {
    expect(syncProgressSummary(progress(["done", "failed", "running", "pending", "skipped"]))).toEqual({
      done: 3,
      total: 5,
      text: "3 of 5 areas",
    });
  });

  it("is absent before the session lists any area", () => {
    expect(syncProgressSummary(null)).toBeNull();
    expect(syncProgressSummary(progress([]))).toBeNull();
  });

  it("uses the singular for one area", () => {
    expect(syncProgressSummary(progress(["done"]))?.text).toBe("1 of 1 area");
  });
});

describe("syncStatusView", () => {
  it("describes a running read with the stable area count, not the link phase", () => {
    const status = view({ busy: true, progress: progress(["done", "running", "pending"]) });

    expect(status).toMatchObject({
      label: "Syncing",
      tone: "busy",
      busy: true,
      source: "live",
      context: "1 of 3 areas",
    });
    expect(status.progress?.done).toBe(1);
    expect(status.detail).toContain("Reading activity");
    expect(status.detail).toContain("1 of 3 areas");
  });

  it("reports a failed cancel without stopping the read's own status", () => {
    const status = view({ busy: true, progress: progress(["done", "running"]), cancelError: "link closed" });

    expect(status.label).toBe("Syncing");
    expect(status.detail).toContain("Cancel failed: link closed");
  });

  it("says cancelling while the session is still closing", () => {
    const status = view({
      busy: true,
      cancelling: true,
      progress: progress(["done", "running"]),
    });

    expect(status.label).toBe("Cancelling");
    expect(status.tone).toBe("busy");
    expect(status.busy).toBe(true);
    expect(status.context).toBe("1 of 2 areas");
    expect(status.detail).toContain("Stopping the sync");
    expect(status.detail).toContain("previously saved data is unchanged");
    expect(status.detail).not.toContain("read stay saved");
  });

  it("keeps the final success after the dialog closes", () => {
    const status = view({ run: run() });

    expect(status.label).toBe("Synced");
    expect(status.tone).toBe("ok");
    expect(status.busy).toBe(false);
    expect(status.source).toBe("result");
    expect(status.context).toBe("just now");
    expect(status.detail).toContain("12 records");
  });

  it("names a partial run and a run in which nothing answered differently", () => {
    const partial = view({
      run: run({
        ok: false,
        areas: [area("done"), area("failed")],
        records: 4,
      }),
    });
    const failed = view({
      run: run({
        ok: false,
        areas: [area("failed"), area("failed")],
        records: 0,
      }),
    });

    expect(partial.label).toBe("Partial · 1 of 2 read");
    expect(partial.tone).toBe("warning");
    expect(partial.detail).toContain("1 of 2 areas read");
    expect(failed.label).toBe("Sync failed");
    expect(failed.tone).toBe("error");
  });

  it("counts read areas over the whole run, not only the failed ones", () => {
    const areas = [
      area("done"),
      area("done"),
      area("done"),
      area("failed"),
      area("skipped"),
      area("skipped"),
    ];
    const status = view({ run: run({ ok: false, areas }) });

    expect(status.label).toBe("Partial · 3 of 6 read");
    expect(status.detail).toContain("3 of 6 areas read");
    expect(status.detail).toContain("1 failed");
  });

  it("calls a link that never opened unreachable, not partially synced", () => {
    const areas = [
      area("failed"),
      area("skipped"),
      area("skipped"),
      area("skipped"),
    ];
    const status = view({
      run: run({ ok: false, unreachable: true, areas, note: UNREACHABLE_SYNC_NOTE }),
    });

    expect(status.label).toBe("Watch unreachable");
    expect(status.tone).toBe("error");
    expect(status.detail).toContain("Huawei Health");
    expect(status.detail).toContain("may be holding the link");
    expect(status.detail).not.toContain("none");
  });

  it("recognises the Rust app's cancellation note instead of calling it a failure", () => {
    const cancelled = run({
      ok: false,
      note: CANCELLED_SYNC_NOTE,
      areas: [area("done"), area("failed")],
      records: 4,
    });
    const status = view({ run: cancelled });

    expect(syncRunOutcome(cancelled)).toBe("cancelled");
    expect(status).toMatchObject({
      label: "Sync cancelled",
      tone: "warning",
      source: "result",
    });
    expect(status.detail).toContain("before the areas were saved");
    expect(status.detail).toContain("previously saved data is unchanged");
    expect(status.detail).not.toContain("4 records");
  });

  it("shows a thrown session error when no run came back", () => {
    const status = view({ error: "The watch stopped answering after 3 blocks" });

    expect(status.label).toBe("Sync failed");
    expect(status.tone).toBe("error");
    expect(status.detail).toBe("The watch stopped answering after 3 blocks");
  });

  it("prefers the run that came back over a later history refresh", () => {
    const status = view({ run: run({ records: 12 }), last: last({ outcome: "failed" }) });

    expect(status.label).toBe("Synced");
    expect(status.detail).toContain("12 records");
  });

  it("falls back to the saved last sync before the first run of this session", () => {
    expect(view({ last: last() })).toMatchObject({
      label: "Synced",
      context: "2 min ago",
      source: "history",
    });
    expect(
      view({ last: last({ outcome: "partial", failedAreas: 2, readAreas: 4, totalAreas: 6 }) }),
    ).toMatchObject({
      label: "Partial · 4 of 6 read",
      tone: "warning",
    });
    expect(view({ last: last({ outcome: "failed", failedAreas: 5 }) })).toMatchObject({
      label: "Sync failed",
      tone: "error",
    });
    expect(view({ last: last({ outcome: "cancelled" }) })).toMatchObject({
      label: "Sync cancelled",
      tone: "warning",
    });
    expect(view({ last: last({ outcome: "storeFailed" }) })).toMatchObject({
      label: "Sync not saved",
      tone: "warning",
    });
  });

  it("says no history without inventing a failed sync", () => {
    const status = view();

    expect(status).toMatchObject({
      label: "Not synced",
      tone: "idle",
      source: "none",
      detail: "No sync history on this computer yet.",
    });
  });

  it("carries 'watch unreachable' into the history fallback", () => {
    const status = view({
      last: last({
        outcome: "failed",
        failedAreas: 1,
        readAreas: 0,
        totalAreas: 6,
        unreachable: true,
      }),
    });

    expect(status.label).toBe("Watch unreachable");
    expect(status.tone).toBe("error");
    expect(status.detail).toContain("watch did not answer");
  });
});

describe("syncRunSummary", () => {
  it("summarizes the areas the run read, failed and never started", () => {
    const areas = [
      area("done"),
      area("done"),
      area("done"),
      area("failed"),
      { ...area("skipped"), message: "Not read: the watch did not accept a connection." },
      { ...area("skipped"), message: "Not read: the watch did not accept a connection." },
    ];
    const summary = syncRunSummary(run({ ok: false, unreachable: true, areas, records: 24 }));

    expect(summary).toMatchObject({
      kind: "partial",
      label: "Partial · 3 of 6 read",
      tone: "warning",
      read: 3,
      total: 6,
      failed: 1,
      skipped: 2,
      unreachable: true,
    });
    // The typed stop explains a partial run too, as a possibility rather than a fact.
    expect(summary.detail).toContain("Huawei Health");
  });

  it("never counts a cancelled run as read or failed", () => {
    const summary = syncRunSummary(
      run({ note: CANCELLED_SYNC_NOTE, areas: [area("done"), area("failed"), area("skipped")] }),
    );

    expect(summary.kind).toBe("cancelled");
    expect(summary.label).toBe("Sync cancelled");
    expect(summary.detail).toContain("previously saved data is unchanged");
  });

  it("shows the Huawei-Health hint only when an area's link never opened", () => {
    const ordinary = view({
      run: run({ ok: false, areas: [area("done"), area("failed")] }),
    });
    expect(ordinary.label).toBe("Partial · 1 of 2 read");
    expect(ordinary.detail).not.toContain("Huawei Health");

    // One dead open that the run rode out still points at the phone: sleep failed and workouts,
    // the next area, arrived.
    const intermittent = view({
      run: run({
        ok: false,
        unreachable: true,
        areas: [
          area("done"),
          area("done"),
          area("failed"),
          area("done"),
          area("failed"),
          area("failed"),
        ],
      }),
    });
    expect(intermittent.label).toBe("Partial · 3 of 6 read");
    expect(intermittent.detail).toContain("Huawei Health");
    expect(intermittent.detail).toContain("may be holding the link");
  });
});
