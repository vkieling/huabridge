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

  it.each<[string, string]>([
    ["AA:BB:CC:xx:xx:xx", GENERIC_WATCH_NAME],
    ["AA:BB:CC:DD:EE:FF", GENERIC_WATCH_NAME],
    ["", GENERIC_WATCH_NAME],
    ["No watch", GENERIC_WATCH_NAME],
    ["Huawei watch", GENERIC_WATCH_NAME],
    ["  HUAWEI WATCH FIT 4-EXAMPLE  ", "HUAWEI WATCH FIT 4-EXAMPLE"],
  ])("sanitizes %j", (input, expected) => {
    expect(sanitizeWatchName(input)).toBe(expected);
  });
});

describe("watchDisplayName", () => {
  it.each<[ConnectionSnapshot | null | undefined, string]>([
    [null, NO_WATCH],
    [undefined, NO_WATCH],
    [link({ deviceId: null }), NO_WATCH],
    [link({ deviceId: "   " }), NO_WATCH],
    [link(), "HUAWEI WATCH FIT 4-EXAMPLE"],
    [link({ deviceName: "AA:BB:CC:xx:xx:xx" }), GENERIC_WATCH_NAME],
    [link({ deviceName: "" }), GENERIC_WATCH_NAME],
    [link({ deviceName: "No watch" }), GENERIC_WATCH_NAME],
  ])("names snapshot %#", (snapshot, expected) => {
    expect(watchDisplayName(snapshot)).toBe(expected);
  });
});
