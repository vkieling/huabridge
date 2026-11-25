import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot } from "../data/types";
import { WATCH_ARTWORK, watchArtwork, watchModelKey } from "./watch-art";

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
  it("starts with the verified Fit 4 and a generic fallback", () => {
    expect(Object.keys(WATCH_ARTWORK)).toEqual(["watch-fit-4", "generic"]);
    expect(WATCH_ARTWORK["watch-fit-4"].illustrated).toBe(true);
    expect(WATCH_ARTWORK.generic.illustrated).toBe(false);
    expect(WATCH_ARTWORK["watch-fit-4"].label).toMatch(/illustration/i);
  });

  it("keys the Fit 4 from every identity this build can show", () => {
    expect(watchModelKey("HUAWEI WATCH FIT 4-EXAMPLE")).toBe("watch-fit-4");
    expect(watchModelKey("HUAWEI WATCH FIT 4")).toBe("watch-fit-4");
    expect(watchModelKey("huawei watch fit 4-1A2B")).toBe("watch-fit-4");
    expect(watchModelKey("SIM Fit 4 (demo)")).toBe("watch-fit-4");
    expect(watchModelKey("Watch Fit 4 SIM")).toBe("watch-fit-4");
    expect(watchModelKey("SYA-B19")).toBe("watch-fit-4");
  });

  it("keeps every other model on the generic mark", () => {
    expect(watchModelKey("HUAWEI WATCH FIT 4 PRO-EXAMPLE")).toBe("generic");
    expect(watchModelKey("HUAWEI WATCH FIT 3-EXAMPLE")).toBe("generic");
    expect(watchModelKey("HUAWEI WATCH GT 5-EXAMPLE")).toBe("generic");
    expect(watchModelKey("Huawei watch")).toBe("generic");
    expect(watchModelKey(undefined, null, "")).toBe("generic");
  });

  it("does not give an unknown watch Fit 4 artwork", () => {
    expect(watchArtwork(link({ deviceName: "AA:BB:CC:xx:xx:xx" })).key).toBe("generic");
    expect(watchArtwork(link({ deviceName: "HUAWEI WATCH FIT 3-EXAMPLE" })).key).toBe("generic");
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
    // An unverified model never inherits the Fit 4 drawing.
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
