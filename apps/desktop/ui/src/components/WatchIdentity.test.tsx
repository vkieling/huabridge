/**
 * The sidebar identity block: safe names, model-keyed art and the link status.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot } from "../data/types";
import { syncStatusView } from "../lib/sync-status";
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

function render(snapshot: ConnectionSnapshot | null): string {
  return renderToStaticMarkup(<WatchIdentity link={snapshot} now={NOW} />);
}

function sync(
  overrides: Partial<Parameters<typeof syncStatusView>[0]> = {},
) {
  return syncStatusView({
    busy: false,
    cancelling: false,
    progress: null,
    run: null,
    error: null,
    last: null,
    now: NOW,
    ...overrides,
  });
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
    // The saved sync is already in the link line; no second line repeats it.
    expect(markup).not.toContain("device-sync");
  });

  it("clamps the name at two lines and keeps the full name in the title", () => {
    const longName = "HUAWEI WATCH FIT 4-EXAMPLE WITH A VERY LONG SYNTHETIC NAME";
    const markup = render(link({ deviceName: longName }));

    expect(markup).toContain('class="device-name device-name-clamp"');
    expect(markup).toContain(`title="${longName}"`);
    // The clamp applies to the name only; the meta line keeps its single-line ellipsis.
    expect(markup).toContain('class="device-meta"');
  });

  it("keeps the thumbnail crisp at its enlarged size", () => {
    const markup = render(link());

    expect(markup).toMatch(/<svg width="35" height="42"/);
  });

  it("uses the theme's current color only", () => {
    const markup = render(link());

    expect(markup).toContain("currentColor");
    expect(markup).not.toMatch(/#[0-9a-f]{3,6}\b/i);
  });

  it("draws the Fit 3 illustration, not the Fit 4 drawing", () => {
    const markup = render(link({ deviceName: "HUAWEI WATCH FIT 3-EXAMPLE" }));

    expect(markup).toContain("HUAWEI WATCH FIT 3-EXAMPLE");
    expect(markup).toContain('data-model="watch-fit-3"');
    expect(markup).toContain('data-illustration="watch-fit-3"');
    expect(markup).not.toContain('data-illustration="watch-fit-4"');
  });

  it("keeps a non-Fit model on the generic mark", () => {
    const markup = render(link({ deviceName: "HUAWEI WATCH GT 5-EXAMPLE" }));

    expect(markup).toContain('data-model="generic"');
    expect(markup).toContain('data-illustration="generic"');
  });

  it("falls back to the Fit family outline for an unknown Fit id", () => {
    const markup = render(
      link({
        deviceName: "HUAWEI WATCH FIT 6-EXAMPLE",
        model: {
          id: "huawei-watch-fit-6",
          displayName: "HUAWEI WATCH FIT 6",
          verified: false,
          transactionsEncrypted: true,
          uploadRateBytesPerSecond: null,
          connectionTimeLimitSeconds: null,
          watchfaceScreen: null,
        },
      }),
    );

    expect(markup).toContain('data-model="fit-family"');
    expect(markup).toContain('data-illustration="fit-family"');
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
    expect(noSelection).not.toContain("Not synced");
    expect(noSelection).not.toContain("device-sync");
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

    expect(markup).toContain("Connected");
    expect(markup).toContain("device-battery");
    expect(markup).toContain("93%");
    expect(markup).toContain('data-battery-tone="ok"');
    expect(markup).toContain("1 min ago");
  });

  it("marks a low or critical battery with the state tokens", () => {
    const low = render(link({ phase: "connected", batteryPercent: 15 }));
    const critical = render(link({ phase: "connected", batteryPercent: 8 }));

    expect(low).toContain('data-battery-tone="warning"');
    expect(critical).toContain('data-battery-tone="negative"');
  });

  it("keeps the link line and the sync line separate", () => {
    const markup = renderToStaticMarkup(
      <WatchIdentity
        link={link()}
        now={NOW}
        sync={sync({
          busy: true,
          progress: {
            id: "sync-progress",
            startedAt: "2026-11-23T11:58:00+01:00",
            stage: "Reading activity",
            areas: [
              { area: "activity", label: "Activity", state: "done", records: 12, message: null },
              { area: "sleep", label: "Sleep", state: "running", records: null, message: null },
            ],
            fraction: 0.5,
          },
        })}
      />,
    );

    expect(markup).toContain("Paired · idle");
    expect(markup).toContain('data-sync-state="busy"');
    expect(markup).toContain("Syncing");
    expect(markup).toContain("1 of 2 areas");
  });

  it("retains the final read status after the dialog is gone", () => {
    const markup = renderToStaticMarkup(
      <WatchIdentity
        link={link()}
        now={NOW}
        sync={sync({
          run: {
            id: "sync-run",
            startedAt: "2026-11-23T11:58:00+01:00",
            finishedAt: "2026-11-23T11:59:30+01:00",
            ok: false,
            trigger: "manual",
            deviceName: "Watch Fit 4",
            areas: [
              { area: "activity", label: "Activity", state: "done", records: 12, message: null },
              { area: "sleep", label: "Sleep", state: "failed", records: null, message: "timeout" },
            ],
            records: 12,
            durationMs: 90_000,
            note: null,
          },
        })}
      />,
    );

    expect(markup).toContain("Partial · 1 of 2 read");
    expect(markup).toContain('data-sync-state="warning"');
    expect(markup).toContain("Paired · idle");
  });
});
