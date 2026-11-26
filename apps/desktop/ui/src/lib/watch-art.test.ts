import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot, DeviceModel } from "../data/types";
import { WATCH_ARTWORK, watchArtwork, watchFriendlyName, watchModelKey } from "./watch-art";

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
    lastSync: null,
    ...overrides,
  };
}

describe("watch artwork catalog", () => {
  it("has a drawing for every Fit family model and two outlines", () => {
    expect(Object.keys(WATCH_ARTWORK)).toEqual([
      "watch-fit-3",
      "watch-fit-4",
      "watch-fit-4-pro",
      "watch-fit-5",
      "watch-fit-5-pro",
      "fit-family",
      "generic",
    ]);
    for (const key of [
      "watch-fit-3",
      "watch-fit-4",
      "watch-fit-4-pro",
      "watch-fit-5",
      "watch-fit-5-pro",
    ] as const) {
      expect(WATCH_ARTWORK[key].illustrated).toBe(true);
      expect(WATCH_ARTWORK[key].label).toMatch(/illustration/i);
    }
    expect(WATCH_ARTWORK["fit-family"].illustrated).toBe(false);
    expect(WATCH_ARTWORK.generic.illustrated).toBe(false);
  });

  it("keys every Fit family model from the names this build can show", () => {
    expect(watchModelKey("HUAWEI WATCH FIT 4-EXAMPLE")).toBe("watch-fit-4");
    expect(watchModelKey("HUAWEI WATCH FIT 4")).toBe("watch-fit-4");
    expect(watchModelKey("huawei watch fit 4-1A2B")).toBe("watch-fit-4");
    expect(watchModelKey("SIM Fit 4 (demo)")).toBe("watch-fit-4");
    expect(watchModelKey("Watch Fit 4 SIM")).toBe("watch-fit-4");
    expect(watchModelKey("SYA-B19")).toBe("watch-fit-4");

    expect(watchModelKey("HUAWEI WATCH FIT 4 PRO-EXAMPLE")).toBe("watch-fit-4-pro");
    expect(watchModelKey("SIM Fit 4 Pro (demo)")).toBe("watch-fit-4-pro");
    expect(watchModelKey("HUAWEI WATCH FIT 3-EXAMPLE")).toBe("watch-fit-3");
    expect(watchModelKey("SIM Fit 3 (demo)")).toBe("watch-fit-3");
    expect(watchModelKey("HUAWEI WATCH FIT 5-EXAMPLE")).toBe("watch-fit-5");
    expect(watchModelKey("HUAWEI WATCH FIT 5 PRO-EXAMPLE")).toBe("watch-fit-5-pro");
    expect(watchModelKey("SIM Fit 5 Pro (demo)")).toBe("watch-fit-5-pro");
  });

  it("keeps an unknown Fit on the family outline and everything else generic", () => {
    expect(watchModelKey("HUAWEI WATCH FIT 6-EXAMPLE")).toBe("fit-family");
    expect(watchModelKey("HUAWEI WATCH GT 5-EXAMPLE")).toBe("generic");
    expect(watchModelKey("Huawei watch")).toBe("generic");
    expect(watchModelKey(undefined, null, "")).toBe("generic");
  });

  it("does not give an unknown watch another model's artwork", () => {
    expect(watchArtwork(link({ deviceName: "AA:BB:CC:xx:xx:xx" })).key).toBe("generic");
    expect(watchArtwork(link({ deviceName: "HUAWEI WATCH FIT 3-EXAMPLE" })).key).toBe(
      "watch-fit-3",
    );
    expect(watchArtwork(link()).key).toBe("watch-fit-4");
    expect(watchArtwork(null).key).toBe("generic");
  });

  it("keys the drawing from the connected model id first", () => {
    const model = {
      id: "watch-fit-4",
      displayName: "HUAWEI WATCH FIT 4",
      verified: true,
      transactionsEncrypted: true,
      uploadRateBytesPerSecond: 70 * 1024,
      connectionTimeLimitSeconds: null,
      watchfaceScreen: null,
    };
    // A generic-looking name still gets the drawing when the resolved model says Fit 4.
    expect(watchArtwork(link({ deviceName: "My watch", model })).key).toBe("watch-fit-4");
    // The experimental ids are keyed directly, even though their rows are unverified.
    expect(
      watchArtwork(
        link({
          deviceName: "HUAWEI WATCH FIT 5 Pro-ABC",
          model: { ...model, id: "huawei-watch-fit-5-pro", verified: false },
        }),
      ).key,
    ).toBe("watch-fit-5-pro");
    // A Fit family id without its own drawing falls back to the family outline.
    expect(
      watchArtwork(
        link({
          deviceName: "HUAWEI WATCH FIT 6-ABC",
          model: { ...model, id: "huawei-watch-fit-6", verified: false },
        }),
      ).key,
    ).toBe("fit-family");
    // An unverified model outside the family never inherits a Fit drawing.
    expect(
      watchArtwork(
        link({
          deviceName: "HONOR MagicWatch 2-C0FF",
          model: {
            ...model,
            id: "unverified",
            displayName: "HONOR MagicWatch 2-C0FF",
            verified: false,
          },
        }),
      ).key,
    ).toBe("generic");
  });
});

describe("watch friendly name", () => {
  const fit4: DeviceModel = {
    id: "watch-fit-4",
    displayName: "HUAWEI WATCH FIT 4",
    verified: true,
    transactionsEncrypted: true,
    uploadRateBytesPerSecond: 70 * 1024,
    connectionTimeLimitSeconds: null,
    watchfaceScreen: null,
  };

  it("prefers the friendly product name over the advertised capitals", () => {
    expect(watchFriendlyName(link({ model: fit4 }))).toBe("Watch Fit 4");
    expect(
      watchFriendlyName(
        link({ model: { ...fit4, id: "huawei-watch-fit-5-pro", displayName: "HUAWEI WATCH FIT 5 Pro" } }),
      ),
    ).toBe("Watch Fit 5 Pro");
  });

  it("falls back to the advertised name for a model this build has no row for", () => {
    expect(watchFriendlyName(link({ deviceName: "HONOR MagicWatch 2-C0FF" }))).toBe(
      "HONOR MagicWatch 2-C0FF",
    );
    expect(
      watchFriendlyName(
        link({
          deviceName: "HUAWEI WATCH FIT 6-ABC",
          model: { ...fit4, id: "huawei-watch-fit-6", displayName: "HUAWEI WATCH FIT 6" },
        }),
      ),
    ).toBe("HUAWEI WATCH FIT 6");
    // A product model from the device read is preferred for the Device header's fallback.
    expect(watchFriendlyName(link({ deviceName: "Watch", model: null }), "Watch Fit 6")).toBe(
      "Watch Fit 6",
    );
  });

  it("never turns a Bluetooth address into a name", () => {
    expect(watchFriendlyName(link({ deviceName: "AA:BB:CC:DD:EE:FF" }))).toBe("Huawei watch");
    expect(watchFriendlyName(null)).toBe("Huawei watch");
  });
});
