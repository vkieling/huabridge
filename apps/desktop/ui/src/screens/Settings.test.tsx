/**
 * The Settings screen: the read-only watch values and the "Data source" panel.
 *
 * The component is rendered to static markup: the assertions are about what the screen offers, and
 * the switch's click path is covered by `switchDemoMode`'s test in `lib/demo.test.ts`.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { DemoStatus, DeviceInfo } from "../data/types";
import { keys } from "../lib/keys";
import Settings from "./Settings";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const DEMO: DemoStatus = {
  enabled: true,
  label: "Simulator · demo data",
  directory: "/tmp/huawei-desktop-demo-example",
};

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

const DEVICE_WITH_CONNECTION: DeviceInfo = {
  ...DEVICE,
  settings: [
    {
      id: "connection",
      title: "Connection",
      description: "Read from the watch; writes are not supported for this model.",
      rows: [{ label: "Product model", value: "Watch Fit 4" }],
    },
  ],
};

const DEVICE_WITH_SWITCH: DeviceInfo = {
  ...DEVICE,
  settings: [
    {
      id: "alarms",
      title: "Alarms",
      description: "What the watch reports.",
      rows: [{ label: "Morning alarm", value: "On", hint: "07:30" }],
    },
  ],
};

function render(status?: DemoStatus, device?: DeviceInfo): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  if (status) client.setQueryData(keys.demo, status);
  if (device) client.setQueryData(keys.device, device);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <Settings />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Settings watch values", () => {
  it("scopes the read-only notice and links to the confirmed music upload", () => {
    const markup = render(LIVE, DEVICE);

    expect(markup).toContain("Read-only snapshots");
    expect(markup).toContain("not to every watch write");
    expect(markup).toContain("uploading one audio file");
    expect(markup).toContain('href="/music"');
    expect(markup).toContain("Open Music");
    expect(markup).not.toContain("Writes not yet supported for this model");
  });

  it("keeps the group copy scoped instead of repeating the model-wide wording", () => {
    const markup = render(LIVE, DEVICE_WITH_CONNECTION);

    expect(markup).toContain("this screen does not write these values");
    expect(markup).not.toContain("writes are not supported for this model");
  });

  it("keeps each watch control disabled and labels the entries read-only", () => {
    const markup = render(LIVE, DEVICE_WITH_SWITCH);

    expect(markup).toContain("Morning alarm");
    expect(markup).toMatch(/aria-label="Morning alarm \(read-only\)"[^>]*disabled/);
    expect(markup).toContain('aria-checked="true"');
    expect(markup).toContain("Read-only on this screen.");
    expect(markup).toContain("(read-only)");
  });
});

describe("Settings data source panel", () => {
  it("shows the live label and an off switch by default", () => {
    const markup = render(LIVE);

    expect(markup).toContain("Data source");
    expect(markup).toContain("Current source");
    expect(markup).toContain("Live watch");
    expect(markup).toContain('aria-label="Use demo data (simulator, no Bluetooth)"');
    expect(markup).toContain('role="switch"');
    expect(markup).toContain('aria-checked="false"');
    expect(markup).not.toContain("Mock · lane H");
  });

  it("shows the simulator label and an on switch when demo is enabled", () => {
    const markup = render(DEMO);

    expect(markup).toContain("Simulator · demo data");
    expect(markup).toContain("/tmp/huawei-desktop-demo-example");
    expect(markup).toContain('aria-checked="true"');
  });

  it("disables the switch until the current source has been read", () => {
    const markup = render(undefined);

    expect(markup).toContain("Reading the source…");
    expect(markup).toContain("disabled");
  });

  it("leaves music out of the watch settings and links to its screen", () => {
    const markup = render(LIVE, DEVICE);

    expect(markup).toContain("Apps and contacts");
    expect(markup).toContain('href="/music"');
    expect(markup).not.toContain("Music and apps");
    expect(markup).not.toContain("Music space");
  });
});
