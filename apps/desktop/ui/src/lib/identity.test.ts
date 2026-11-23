import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot } from "../data/types";
import {
  GENERIC_WATCH_NAME,
  NO_WATCH,
  isAddressLike,
  sanitizeWatchName,
  watchDisplayName,
} from "./identity";

function link(overrides: Partial<ConnectionSnapshot> = {}): ConnectionSnapshot {
  return {
    phase: "disconnected",
    deviceId: "AA:BB:CC:DD:EE:FF",
    deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
    since: "2026-11-23T11:00:00+01:00",
    detail: "No Bluetooth link; the saved pairing stays available",
    batteryPercent: 71,
    charging: false,
    pairing: "paired",
    lastSync: null,
    ...overrides,
  };
}

describe("address-like legacy names", () => {
  it("recognizes raw, masked and unseparated Bluetooth addresses", () => {
    for (const value of [
      "AA:BB:CC:DD:EE:FF",
      "AA:BB:CC:xx:xx:xx",
      "FF:FF:FF:xx:xx:xx",
      "AA:BB:CC:**:**:**",
      "AA-BB-CC-DD-EE-FF",
      "AABBCCDDEEFF",
    ]) {
      expect(isAddressLike(value), value).toBe(true);
    }
    expect(isAddressLike("HUAWEI WATCH FIT 4-EXAMPLE")).toBe(false);
    expect(isAddressLike("My Fit 4")).toBe(false);
    expect(isAddressLike("")).toBe(false);
  });

  it("never turns a legacy address into a displayed name", () => {
    expect(sanitizeWatchName("AA:BB:CC:xx:xx:xx")).toBe(GENERIC_WATCH_NAME);
    expect(sanitizeWatchName("AA:BB:CC:DD:EE:FF")).toBe(GENERIC_WATCH_NAME);
    expect(sanitizeWatchName("")).toBe(GENERIC_WATCH_NAME);
    expect(sanitizeWatchName("No watch")).toBe(GENERIC_WATCH_NAME);
    expect(sanitizeWatchName("Huawei watch")).toBe(GENERIC_WATCH_NAME);
    expect(sanitizeWatchName("  HUAWEI WATCH FIT 4-EXAMPLE  ")).toBe("HUAWEI WATCH FIT 4-EXAMPLE");
  });
});

describe("watchDisplayName", () => {
  it("shows No watch only when no selection exists", () => {
    expect(watchDisplayName(null)).toBe(NO_WATCH);
    expect(watchDisplayName(undefined)).toBe(NO_WATCH);
    expect(watchDisplayName(link({ deviceId: null }))).toBe(NO_WATCH);
    expect(watchDisplayName(link({ deviceId: "   " }))).toBe(NO_WATCH);
  });

  it("keeps a real name for the selected watch", () => {
    expect(watchDisplayName(link())).toBe("HUAWEI WATCH FIT 4-EXAMPLE");
  });

  it("replaces a selected watch's address-like name with the neutral label", () => {
    expect(watchDisplayName(link({ deviceName: "AA:BB:CC:xx:xx:xx" }))).toBe(GENERIC_WATCH_NAME);
    expect(watchDisplayName(link({ deviceName: "" }))).toBe(GENERIC_WATCH_NAME);
    expect(watchDisplayName(link({ deviceName: "No watch" }))).toBe(GENERIC_WATCH_NAME);
  });
});
