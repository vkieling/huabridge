/**
 * The same-tick guard behind the shell's Sync now and every screen's sync action.
 */

import { describe, expect, it } from "vitest";

import { claimSyncStart, releaseSyncStart } from "./sync-guard";

describe("sync start guard", () => {
  it("lets exactly one of two calls in the same tick through", () => {
    const guard = { current: false };

    expect(claimSyncStart(guard)).toBe(true);
    expect(claimSyncStart(guard)).toBe(false);
    expect(claimSyncStart(guard)).toBe(false);
  });

  it("accepts a new sync only after the first run released the guard", () => {
    const guard = { current: false };

    expect(claimSyncStart(guard)).toBe(true);
    releaseSyncStart(guard);
    expect(claimSyncStart(guard)).toBe(true);
    expect(guard.current).toBe(true);
  });
});
