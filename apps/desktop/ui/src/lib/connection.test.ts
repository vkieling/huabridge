import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot } from "../data/types";
import {
  batteryTone,
  connectionLinkDetail,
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
    lastSync: {
      finishedAt: "2026-11-23T11:58:00+01:00",
      outcome: "ok",
      failedAreas: 0,
      readAreas: 6,
      totalAreas: 6,
    },
    ...overrides,
  };
}

describe("connection status words", () => {
  it("calls a closed RFCOMM link Paired · idle", () => {
    expect(connectionStatusLabel(link())).toBe("Paired · idle");
    expect(connectionStatusDetail(link(), NOW)).toContain("synced");
    expect(connectionLinkDetail(link())).toBe("Paired · idle");
    expect(connectionLinkDetail(link())).not.toContain("synced");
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
      lastSync: {
        finishedAt: "2026-11-23T11:58:00+01:00",
        outcome: "failed",
        failedAreas: 2,
        readAreas: 0,
        totalAreas: 2,
      },
    });
    const partial = link({
      lastSync: {
        finishedAt: "2026-11-23T11:58:00+01:00",
        outcome: "partial",
        failedAreas: 1,
        readAreas: 2,
        totalAreas: 3,
      },
    });

    expect(connectionStatusLabel(transport)).toBe("Session failed");
    expect(connectionStatusLabel(partial)).toBe("Paired · idle");
    expect(lastSyncText(partial.lastSync, NOW)).toContain("2 of 3 areas read");
    expect(lastSyncText(transport.lastSync, NOW)).toContain("failed");
  });

  it("does not call a missing sync record 'never synced'", () => {
    expect(lastSyncText(null, NOW)).toBe("no sync history");
    expect(lastSyncText(undefined, NOW)).not.toContain("never");
  });

  it("keeps cancellation and storage failure out of the synced wording", () => {
    const cancelled = link({
      lastSync: {
        finishedAt: "2026-11-23T11:58:00+01:00",
        outcome: "cancelled",
        failedAreas: 0,
        readAreas: 1,
        totalAreas: 3,
      },
    });
    const storeFailed = link({
      lastSync: {
        finishedAt: "2026-11-23T11:58:00+01:00",
        outcome: "storeFailed",
        failedAreas: 0,
        readAreas: 3,
        totalAreas: 3,
      },
    });

    expect(lastSyncText(cancelled.lastSync, NOW)).toContain("cancelled");
    expect(lastSyncText(storeFailed.lastSync, NOW)).toContain("not saved");
    expect(lastSyncText(storeFailed.lastSync, NOW)).not.toContain("0 areas failed");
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

describe("batteryTone", () => {
  it("warns at 20% and turns negative at 10%", () => {
    expect(batteryTone(21)).toBe("ok");
    expect(batteryTone(20)).toBe("warning");
    expect(batteryTone(11)).toBe("warning");
    expect(batteryTone(10)).toBe("negative");
    expect(batteryTone(0)).toBe("negative");
  });

  it("keeps an unknown level calm", () => {
    expect(batteryTone(null)).toBe("ok");
    expect(batteryTone(undefined)).toBe("ok");
    expect(batteryTone(Number.NaN)).toBe("ok");
  });
});
