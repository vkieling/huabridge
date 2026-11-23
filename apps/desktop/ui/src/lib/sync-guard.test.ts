/**
 * The same-tick guard behind the shell's Sync now and every screen's sync action.
 */

import { describe, expect, it } from "vitest";

import {
  beginSyncRun,
  claimSyncStart,
  endSyncRun,
  isSyncRunCurrent,
  releaseSyncStart,
} from "./sync-guard";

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

describe("sync run fence", () => {
  it("ignores a callback from run A after run B has started", () => {
    const fence = { current: 0 };
    const tokenA = beginSyncRun(fence);
    endSyncRun(fence);
    const tokenB = beginSyncRun(fence);

    expect(isSyncRunCurrent(fence, tokenA)).toBe(false);
    expect(isSyncRunCurrent(fence, tokenB)).toBe(true);
  });

  it("ignores a callback from a run that has already ended", () => {
    const fence = { current: 0 };
    const token = beginSyncRun(fence);
    endSyncRun(fence);

    expect(isSyncRunCurrent(fence, token)).toBe(false);
  });
});
