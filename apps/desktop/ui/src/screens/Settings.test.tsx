/**
 * The Watch settings screen: the read-only values from the last sync.
 *
 * Every control is disabled and announces that itself, so the screen carries no visible read-only
 * notice. The app's own preferences moved to App settings, so this test also keeps them off this
 * screen. The component is rendered to static markup; the screens' state paths are covered by their
 * own modules and the router test mounts the real route table.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot, DemoStatus, DeviceInfo } from "../data/types";
import { keys } from "../lib/keys";
import Settings from "./Settings";

const DEVICE: DeviceInfo = {
  deviceId: "dev-fit4-01",
  productModel: "Watch Fit 4",
  firmware: "20.0.0.58(C00M01)",
  hardware: "FT4-A",
  packageName: "com.huawei.health.watch.fit4",
  region: "Europe",
  serialMasked: "FF:FF:FF:xx:xx:xx",
  batteryPercent: 93,
  charging: false,
  serviceCount: 27,
  watchfaces: [],
  apps: [{ name: "Calendar", version: "1.0.4", sizeKb: 212 }],
  music: { tracks: 0, playlists: [], availableSpaceMb: 0 },
  contacts: { supported: false, capacity: null },
  alarms: [],
  smartAlarmSupported: false,
  wearStatus: "On the wrist",
  settings: [
    {
      id: "apps",
      title: "Apps and contacts",
      description: "On-watch storage, not the phone's library. Music has its own screen.",
      rows: [{ label: "Apps", value: "1 installed" }],
    },
  ],
  readAt: "2026-11-22T16:38:00+01:00",
};

const DEVICE_WITH_SWITCH: DeviceInfo = {
  ...DEVICE,
  alarms: [
    {
      index: 0,
      enabled: true,
      hour: 6,
      minute: 45,
      repeatDays: [1, 2, 3, 4, 5],
      name: "Morning alarm",
    },
  ],
  settings: [
    {
      id: "alarms",
      title: "Alarms",
      description: "What the watch reports.",
      rows: [{ label: "Morning alarm", value: "On", hint: "06:45, weekdays" }],
    },
  ],
};

const CONNECTION: ConnectionSnapshot = {
  phase: "connected",
  deviceId: "dev-fit4-01",
  deviceName: "Watch Fit 4",
  since: "2026-11-22T16:30:00+01:00",
  detail: "Bluetooth link",
  batteryPercent: 93,
  charging: false,
  pairing: "paired",
  lastSync: null,
  model: {
    id: "watch-fit-4",
    displayName: "HUAWEI WATCH FIT 4",
    verified: true,
    support: "verified",
    family: "harmonyFit",
    quirksInheritedFrom: null,
    transactionsEncrypted: true,
    uploadRateBytesPerSecond: 70 * 1024,
    connectionTimeLimitSeconds: null,
    watchfaceScreen: null,
  },
};

const DEMO: DemoStatus = {
  enabled: true,
  label: "Simulator · demo data",
  directory: "/tmp/huabridge-demo",
  model: "watch-fit-4",
};

function render(
  device?: DeviceInfo,
  options: { demo?: DemoStatus; connection?: ConnectionSnapshot } = {},
): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  if (device) client.setQueryData(keys.device, device);
  if (options.demo) client.setQueryData(keys.demo, options.demo);
  if (options.connection) client.setQueryData(keys.connection, options.connection);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <Settings />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Watch settings", () => {
  it("keeps the subtitle and no read-only notice", () => {
    const markup = render(DEVICE);

    expect(markup).toContain("View the settings from your last sync.");
    expect(markup).not.toContain("These settings are read-only.");
    expect(markup).not.toContain("settings-note");
    expect(markup).not.toContain('href="/music"');
  });

  it("prints no read-only copy since every control already says it is unavailable", () => {
    const markup = render(DEVICE_WITH_SWITCH);

    expect(markup).not.toMatch(/read-only/i);
    expect(markup).not.toContain("(read-only)");
    expect(markup).not.toContain("settings-write-note");
  });

  it("keeps each watch control disabled without a per-field read-only suffix", () => {
    const markup = render(DEVICE_WITH_SWITCH);

    expect(markup).toContain("Morning alarm");
    expect(markup).toContain("06:45 · weekdays");
    expect(markup).toMatch(/aria-label="Morning alarm enabled"[^>]*disabled/);
    expect(markup).toContain('aria-checked="true"');
    // Editing needs the verified Fit 4 connection; this fixture has no connection snapshot.
    expect(markup).toMatch(/<button[^>]*disabled[^>]*>Edit<\/button>/);
  });

  it("shows the repeat-aware next alarm instead of assuming tomorrow", () => {
    const markup = render(DEVICE_WITH_SWITCH);

    expect(markup).toContain("Next alarm");
    expect(markup).toContain("06:45");
    expect(markup).toContain("Mon 23 Nov");
  });

  it("says live alarm editing is pending hardware verification and keeps Edit disabled", () => {
    const markup = render(DEVICE_WITH_SWITCH, {
      connection: CONNECTION,
      demo: { ...DEMO, enabled: false, label: "Live watch", directory: "", model: undefined },
    });

    expect(markup).toContain(
      "Live alarm editing is disabled until the Watch Fit 4 write path has been verified on real hardware",
    );
    expect(markup).toMatch(/<button[^>]*disabled[^>]*>Edit<\/button>/);
  });

  it("keeps the simulator edit available in demo mode", () => {
    const markup = render(DEVICE_WITH_SWITCH, { connection: CONNECTION, demo: DEMO });

    expect(markup).not.toContain("Live alarm editing is disabled");
    expect(markup).toContain("Every other alarm is kept as read");
    expect(markup).not.toMatch(/<button[^>]*disabled[^>]*>Edit<\/button>/);
  });

  it("shows an empty state when the last read returned no groups", () => {
    const markup = render({ ...DEVICE, settings: [] });

    expect(markup).toContain("No settings were readable");
  });

  it("leaves app preferences on App settings", () => {
    const markup = render(DEVICE);

    expect(markup).not.toContain("Data source");
    expect(markup).not.toContain("Use demo data");
    expect(markup).not.toContain("Load map tiles");
    expect(markup).not.toContain("Tile URL template");
    expect(markup).not.toContain('id="maps"');
    expect(markup).not.toContain("Theme");
  });
});
