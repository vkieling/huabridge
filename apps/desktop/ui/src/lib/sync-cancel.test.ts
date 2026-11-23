/**
 * Cancel is only offered while the backend can still act on it: after the first progress line
 * (slot claimed) and before the command settles or every area finishes.
 */

import { describe, expect, it } from "vitest";

import type { SyncProgress } from "../data/types";
import { allAreasSettled, canCancelSync, cancelControl, syncAccepted } from "./sync-cancel";

function progress(states: SyncProgress["areas"][number]["state"][]): SyncProgress {
  return {
    id: "sync-progress",
    startedAt: "2026-11-23T11:58:00+01:00",
    stage: "Reading activity",
    areas: states.map((state, index) => ({
      area: "activity",
      label: `Area ${index + 1}`,
      state,
      records: null,
      message: null,
    })),
    fraction: 0.5,
  };
}

function gate(overrides: Partial<Parameters<typeof canCancelSync>[0]> = {}) {
  return {
    busy: true,
    accepted: true,
    commandSettled: false,
    cancelling: false,
    cancelCommandSettled: false,
    allAreasSettled: false,
    ...overrides,
  };
}

describe("cancel gate", () => {
  it("does not treat the opening snapshot as the backend having started an area", () => {
    expect(syncAccepted(progress(["pending", "pending"]))).toBe(false);
    expect(syncAccepted(progress(["running", "pending"]))).toBe(true);
    expect(syncAccepted(progress(["done", "pending"]))).toBe(true);
    expect(syncAccepted(null)).toBe(false);
  });

  it("is closed before the first progress event proves the backend claimed the run", () => {
    expect(canCancelSync(gate({ accepted: false }))).toBe(false);
    expect(cancelControl(gate({ accepted: false }))).toMatchObject({
      enabled: false,
      label: "Cancel sync",
    });
    expect(cancelControl(gate({ accepted: false })).hint).toContain("starts reading");
  });

  it("opens after the first progress event and closes once the command settles", () => {
    expect(canCancelSync(gate())).toBe(true);
    expect(cancelControl(gate())).toEqual({ enabled: true, label: "Cancel sync", hint: null });

    // The command returned, but the final cache refresh is still busy.
    expect(canCancelSync(gate({ commandSettled: true }))).toBe(false);
    expect(cancelControl(gate({ commandSettled: true }))).toMatchObject({
      enabled: false,
      label: "Finishing…",
    });
  });

  it("closes when every area is terminal, even before the command settles", () => {
    const done = allAreasSettled(progress(["done", "failed", "skipped"]));

    expect(done).toBe(true);
    expect(canCancelSync(gate({ allAreasSettled: done }))).toBe(false);
    expect(allAreasSettled(progress(["done", "running"]))).toBe(false);
  });

  it("stays closed while a cancel is in flight and after the cancel command returns", () => {
    expect(cancelControl(gate({ cancelling: true }))).toMatchObject({
      enabled: false,
      label: "Cancelling…",
    });
    expect(canCancelSync(gate({ cancelCommandSettled: true }))).toBe(false);
  });

  it("reopens after a failed cancel releases the in-flight state, and not before", () => {
    expect(canCancelSync(gate({ cancelling: true }))).toBe(false);
    expect(canCancelSync(gate({ cancelling: false }))).toBe(true);
  });
});
