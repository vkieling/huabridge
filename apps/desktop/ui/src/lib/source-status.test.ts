/**
 * The source-status labels are the contract between the durable row and the screens: an empty
 * window stays distinct from an unsupported, unrecognized or failed read, and a failed attempt
 * keeps pointing at the last success.
 */

import { describe, expect, it } from "vitest";

import type { SourceStatus } from "../data/types";
import {
  findSourceStatus,
  sourceShortStatus,
  sourceStateLabel,
  sourceStateTone,
  sourceStatusReason,
  sourceWindow,
} from "./source-status";

const NOW = "2026-11-22T18:00:00+01:00";

function status(state: SourceStatus["state"], overrides: Partial<SourceStatus> = {}): SourceStatus {
  return {
    source: "files-sleep",
    label: "Detailed sleep",
    state,
    detail: null,
    origin: null,
    windowSince: "2026-10-23T16:32:04+01:00",
    windowUntil: NOW,
    attemptedAt: NOW,
    lastSuccessAt: NOW,
    lastSuccessOrigin: "TruSleep dictionary",
    lastSuccessWindowSince: "2026-10-23T16:32:04+01:00",
    lastSuccessWindowUntil: NOW,
    ...overrides,
  };
}

describe("source status display", () => {
  it("uses distinct labels and tones for every state", () => {
    const states: SourceStatus["state"][] = [
      "ok",
      "empty",
      "stale",
      "unsupported",
      "unrecognized",
      "failed",
      "notSynced",
    ];
    expect(states.map(sourceStateLabel)).toEqual([
      "Read",
      "No data",
      "Old data",
      "Not supported",
      "Format not recognized",
      "Failed",
      "Not synced",
    ]);
    expect(states.map(sourceStateTone)).toEqual([
      "positive",
      "neutral",
      "warning",
      "neutral",
      "warning",
      "negative",
      "neutral",
    ]);
  });

  it("describes an empty window as an answer, not a zero", () => {
    const empty = status("empty", { detail: "No detailed sleep records in this window." });
    expect(sourceShortStatus(empty, NOW)).toBe("Read just now");
    expect(sourceStatusReason(empty, NOW)).toContain("had no records");
    expect(sourceStatusReason(empty, NOW)).not.toContain("zero");
  });

  it("names old-only records without calling them a read of this window", () => {
    const stale = status("stale", {
      detail: "The watch returned only detailed sleep records older than this window.",
    });
    expect(sourceShortStatus(stale, NOW)).toBe("Only older records");
    expect(sourceStatusReason(stale, NOW)).toContain("older than");
    expect(sourceStatusReason(stale, NOW)).not.toContain("Read successfully");
  });

  it("keeps the last success visible after a failed attempt", () => {
    const failed = status("failed", {
      detail: "the connection was cut",
      lastSuccessAt: "2026-11-20T08:00:00+01:00",
    });
    expect(sourceShortStatus(failed, NOW)).toBe("Last success 2 days ago");
    expect(sourceStatusReason(failed, NOW)).toContain("last successful read");
  });

  it("does not claim a success for an unrecognized file", () => {
    const unrecognized = status("unrecognized", {
      detail: "only version 3 is parsed",
      lastSuccessAt: null,
      lastSuccessOrigin: null,
    });
    expect(sourceShortStatus(unrecognized, NOW)).toBe("Never read successfully");
    expect(sourceStatusReason(unrecognized, NOW)).toContain("does not decode");
  });

  it("prints the successful window from either the last success or the latest attempt", () => {
    expect(sourceWindow(status("ok"))).toBe("23 Oct 2026 – 22 Nov 2026");
    expect(
      sourceWindow(
        status("failed", {
          lastSuccessWindowSince: "2026-06-01T00:00:00+02:00",
          lastSuccessWindowUntil: "2026-06-30T00:00:00+02:00",
        }),
      ),
    ).toBe("1 Jun 2026 – 30 Jun 2026");
  });

  it("finds the right row and returns undefined while the read is pending", () => {
    const rows = [status("ok", { source: "sleep-basic", label: "Basic sleep" })];
    expect(findSourceStatus(rows, "sleep-basic")?.label).toBe("Basic sleep");
    expect(findSourceStatus(rows, "stress")).toBeUndefined();
    expect(findSourceStatus(undefined, "stress")).toBeUndefined();
  });
});
