/**
 * The sidebar identity block: safe names, model-keyed art and the link status.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot } from "../data/types";
import { WatchIdentity } from "./WatchIdentity";

const NOW = "2026-11-23T12:00:00+01:00";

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
    lastSync: { finishedAt: "2026-11-23T11:58:00+01:00", outcome: "ok", failedAreas: 0 },
    ...overrides,
  };
}

function render(snapshot: ConnectionSnapshot | null): string {
  return renderToStaticMarkup(<WatchIdentity link={snapshot} now={NOW} />);
}

describe("WatchIdentity", () => {
  it("draws the Fit 4 illustration for a selected Fit 4", () => {
    const markup = render(link());

    expect(markup).toContain("HUAWEI WATCH FIT 4-EXAMPLE");
    expect(markup).toContain('data-model="watch-fit-4"');
    expect(markup).toContain('data-illustration="watch-fit-4"');
    expect(markup).toContain("Illustration of a HUAWEI WATCH FIT 4");
    expect(markup).toContain("Paired · idle");
    expect(markup).toContain("synced");
  });

  it("uses the theme's current color only", () => {
    const markup = render(link());

    expect(markup).toContain("currentColor");
    expect(markup).not.toMatch(/#[0-9a-f]{3,6}\b/i);
  });

  it("gives a different model the generic mark, not the Fit 4 drawing", () => {
    const markup = render(link({ deviceName: "HUAWEI WATCH FIT 3-EXAMPLE" }));

    expect(markup).toContain("HUAWEI WATCH FIT 3-EXAMPLE");
    expect(markup).toContain('data-model="generic"');
    expect(markup).toContain('data-illustration="generic"');
    expect(markup).not.toContain('data-illustration="watch-fit-4"');
  });

  it("never prints an address-like legacy name or the Bluetooth address", () => {
    const markup = render(link({ deviceName: "AA:BB:CC:xx:xx:xx" }));

    expect(markup).toContain("Huawei watch");
    expect(markup).not.toContain("AA:BB:CC:xx:xx:xx");
    expect(markup).not.toContain("AA:BB:CC:DD:EE:FF");
    expect(markup).toContain('data-model="generic"');
  });

  it("shows No watch only without a selected address", () => {
    const noSelection = render(link({ deviceId: null, deviceName: "No watch" }));

    expect(noSelection).toContain("No watch");
    expect(noSelection).toContain("No watch selected");
    expect(noSelection).toContain('data-model="generic"');
    expect(noSelection).not.toContain('data-model="watch-fit-4"');
  });

  it("keeps an active session's battery and phase words", () => {
    const markup = render(
      link({
        phase: "connected",
        since: "2026-11-23T11:59:00+01:00",
        detail: "Demo mode · in-process simulator",
        batteryPercent: 93,
      }),
    );

    expect(markup).toContain("Connected · 93% ·");
  });
});
