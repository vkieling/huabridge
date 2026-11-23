/**
 * Terminal sync results belong to one watch in one data source.
 */

import { describe, expect, it } from "vitest";

import { sameSyncScope, syncScope, valueForScope } from "./sync-scope";
import type { ScopedValue, SyncScope } from "./sync-scope";

const LIVE: SyncScope = { deviceId: "AA:BB:CC:DD:EE:FF", demo: false };
const OTHER: SyncScope = { deviceId: "11:22:33:44:55:66", demo: false };
const DEMO: SyncScope = { deviceId: "AA:BB:CC:DD:EE:FF", demo: true };

describe("sync scope", () => {
  it("needs a selected device and trims the id", () => {
    expect(syncScope(null, false)).toBeNull();
    expect(syncScope("   ", false)).toBeNull();
    expect(syncScope(" AA:BB:CC:DD:EE:FF ", false)).toEqual({
      deviceId: "AA:BB:CC:DD:EE:FF",
      demo: false,
    });
  });

  it("separates another watch and the other data source", () => {
    expect(sameSyncScope(LIVE, syncScope("AA:BB:CC:DD:EE:FF", false))).toBe(true);
    expect(sameSyncScope(LIVE, OTHER)).toBe(false);
    expect(sameSyncScope(LIVE, DEMO)).toBe(false);
    expect(sameSyncScope(LIVE, null)).toBe(false);
    expect(sameSyncScope(null, null)).toBe(false);
  });

  it("hides a result when the selection changes", () => {
    const run: ScopedValue<string> = { scope: LIVE, value: "synced 12 records" };

    expect(valueForScope(run, LIVE)).toBe("synced 12 records");
    expect(valueForScope(run, OTHER)).toBeNull();
    expect(valueForScope(run, DEMO)).toBeNull();
    expect(valueForScope(run, null)).toBeNull();
    expect(valueForScope(null, LIVE)).toBeNull();
  });
});
