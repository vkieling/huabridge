/**
 * The demo/live helpers: the switch's call order and the "registry knows this watch" rule.
 */

import { describe, expect, it, vi } from "vitest";

import type { DemoStatus, DeviceSummary } from "../data/types";
import { hasKnownWatch, isKnownWatch, switchDemoMode, UNKNOWN_MODEL } from "./demo";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const DEMO: DemoStatus = {
  enabled: true,
  label: "Simulator · demo data",
  directory: "/tmp/huabridge-desktop-demo-example",
};

function watch(model: string): DeviceSummary {
  return {
    id: "AA:BB:CC:DD:EE:FF",
    name: "HUAWEI WATCH FIT 4-EXAMPLE",
    model,
    firmware: "",
    addressMasked: "AA:BB:CC:DD:EE:FF",
    pairing: "paired",
    lastSeen: null,
  };
}

describe("switchDemoMode", () => {
  it("sets the mode and then refreshes every query", async () => {
    const calls: string[] = [];
    const setDemoMode = vi.fn(async (enabled: boolean) => {
      calls.push(`set:${enabled}`);
      return enabled ? DEMO : LIVE;
    });
    const invalidate = vi.fn(async () => {
      calls.push("invalidate");
    });

    const status = await switchDemoMode(true, { setDemoMode, invalidate });

    expect(status).toEqual(DEMO);
    expect(setDemoMode).toHaveBeenCalledTimes(1);
    expect(setDemoMode).toHaveBeenCalledWith(true, undefined);
    expect(invalidate).toHaveBeenCalledTimes(1);
    expect(calls).toEqual(["set:true", "invalidate"]);
  });

  it("leaves the cached screens alone when the switch is refused", async () => {
    const setDemoMode = vi.fn(async () => {
      throw new Error("The credential file could not be opened");
    });
    const invalidate = vi.fn(async () => {});

    await expect(switchDemoMode(false, { setDemoMode, invalidate })).rejects.toThrow(
      "The credential file could not be opened",
    );
    expect(invalidate).not.toHaveBeenCalled();
  });
});

describe("hasKnownWatch", () => {
  it("accepts a model the registry resolved", () => {
    expect(isKnownWatch(watch("HUAWEI WATCH FIT 4"))).toBe(true);
  });

  it("rejects the backend's placeholder and an empty model", () => {
    expect(isKnownWatch(watch(UNKNOWN_MODEL))).toBe(false);
    expect(isKnownWatch(watch(""))).toBe(false);
    expect(isKnownWatch(watch("   "))).toBe(false);
  });

  it("is false for an empty or missing list and true when one entry is known", () => {
    expect(hasKnownWatch([])).toBe(false);
    expect(hasKnownWatch(undefined)).toBe(false);
    expect(hasKnownWatch([watch(UNKNOWN_MODEL), watch("")])).toBe(false);
    expect(hasKnownWatch([watch(UNKNOWN_MODEL), watch("HUAWEI WATCH FIT 4")])).toBe(true);
  });
});
