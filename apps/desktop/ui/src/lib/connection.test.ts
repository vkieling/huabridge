import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot } from "../data/types";
import {
  connectionStatusDetail,
  connectionStatusLabel,
  lastSyncText,
} from "./connection";

const NOW = "2026-11-23T12:00:00+01:00";

function link(overrides: Partial<ConnectionSnapshot> = {}): ConnectionSnapshot {
  return {
    phase: "disconnected",
    deviceId: "AA:BB:CC:DD:EE:FF",
    deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
    since: "2026-11-23T11:00:00+01:00",
    detail: "No Bluetooth link; the saved pairing stays available",
    batteryPercent: null,
    charging: false,
    pairing: "paired",
    lastSync: { finishedAt: "2026-11-23T11:58:00+01:00", outcome: "ok", failedAreas: 0 },
    ...overrides,
  };
}

describe("connection status words", () => {
  it("calls a closed RFCOMM link Paired · idle", () => {
    expect(connectionStatusLabel(link())).toBe("Paired · idle");
    expect(connectionStatusDetail(link(), NOW)).toContain("synced");
  });

  it("keeps never paired apart from idle", () => {
    const never = link({ pairing: "unpaired", lastSync: null });

    expect(connectionStatusLabel(never)).toBe("Disconnected");
    expect(connectionStatusDetail(never, NOW)).toBe("Not paired · pair to read the watch");
    expect(connectionStatusLabel(never)).not.toBe(connectionStatusLabel(link()));
  });

  it("says pairing needs attention after a stored-credential rejection", () => {
    const rejected = link({ phase: "failed", pairing: "attention" });

    expect(connectionStatusLabel(rejected)).toBe("Pairing needs attention");
    expect(connectionStatusDetail(rejected, NOW)).toContain("rejected");
  });

  it("keeps a transport failure distinct from a partial sync", () => {
    const transport = link({
      phase: "failed",
      lastSync: { finishedAt: "2026-11-23T11:58:00+01:00", outcome: "failed", failedAreas: 2 },
    });
    const partial = link({
      lastSync: { finishedAt: "2026-11-23T11:58:00+01:00", outcome: "partial", failedAreas: 1 },
    });

    expect(connectionStatusLabel(transport)).toBe("Session failed");
    expect(connectionStatusLabel(partial)).toBe("Paired · idle");
    expect(lastSyncText(partial.lastSync, NOW)).toContain("1 area failed");
    expect(lastSyncText(transport.lastSync, NOW)).toContain("failed");
  });

  it("shows a pending bind as incomplete rather than idle or failed", () => {
    const pending = link({ pairing: "pending", lastSync: null });

    expect(connectionStatusLabel(pending)).toBe("Pairing incomplete");
    expect(connectionStatusDetail(pending, NOW)).toContain("pair again");
  });

  it("reports no watch when none is selected", () => {
    expect(connectionStatusDetail(link({ deviceId: null, deviceName: "No watch" }), NOW)).toBe(
      "No watch selected",
    );
  });
});
