/**
 * The pair panel's mapping from a watch's pairing state.
 *
 * The failure this catches: a nearby search result is treated as a settled saved pairing (or the
 * reverse, a saved pairing loses its settled panel), so a watch this computer has never paired has
 * no way into the pair flow.
 */

import { describe, expect, it } from "vitest";

import type { PairingStatus } from "../data/types";
import { isNearbyWatch, pairPanelFor } from "./nearby";

describe("pair panel for a listed watch", () => {
  it("settles only an accepted saved pairing and pairs every other state", () => {
    const cases: [PairingStatus, "settled" | "pair"][] = [
      ["paired", "settled"],
      ["unpaired", "pair"],
      ["pending", "pair"],
      ["attention", "pair"],
      ["nearby", "pair"],
    ];

    for (const [pairing, expected] of cases) {
      expect(pairPanelFor(pairing)).toBe(expected);
    }
  });

  it("marks only the nearby search's result as nearby", () => {
    expect(isNearbyWatch("nearby")).toBe(true);
    for (const other of ["paired", "unpaired", "pending", "attention"] as PairingStatus[]) {
      expect(isNearbyWatch(other)).toBe(false);
    }
  });
});
