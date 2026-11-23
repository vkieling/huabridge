/**
 * App settings: theme, data source and the map tile opt-in without a watch.
 *
 * The component is rendered to static markup. The screen deliberately has no device query, so a
 * missing or failed watch read must not affect it; that is asserted on the query client as well as
 * in the markup.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { DemoStatus } from "../data/types";
import { keys } from "../lib/keys";
import AppSettings from "./AppSettings";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const DEMO: DemoStatus = {
  enabled: true,
  label: "Simulator · demo data",
  directory: "/tmp/huawei-desktop-demo-example",
};

function render(status?: DemoStatus): { markup: string; client: QueryClient } {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  if (status) client.setQueryData(keys.demo, status);
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <AppSettings />
      </MemoryRouter>
    </QueryClientProvider>,
  );
  return { markup, client };
}

describe("App settings without a watch", () => {
  it("renders every preference without reading the device", () => {
    const { markup, client } = render(LIVE);

    expect(markup).toContain("App settings");
    expect(markup).toContain("These controls work without a watch.");
    expect(markup).toContain("Appearance");
    expect(markup).toContain("Data source");
    expect(markup).toContain('id="maps"');
    expect(client.getQueryState(keys.device)).toBeUndefined();
  });
});

describe("App settings theme", () => {
  it("offers light, dark and system with the current choice pressed", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain("Light");
    expect(markup).toContain("Dark");
    expect(markup).toMatch(/aria-pressed="true"[^>]*>System<\/button>/);
  });
});

describe("App settings data source", () => {
  it("shows the live label and an off switch by default", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain("Current source");
    expect(markup).toContain("Live watch");
    expect(markup).toContain('aria-label="Use demo data (simulator, no Bluetooth)"');
    expect(markup).toContain('role="switch"');
    expect(markup).toContain('aria-checked="false"');
    expect(markup).not.toContain("Mock · lane H");
  });

  it("shows the simulator label and an on switch when demo is enabled", () => {
    const { markup } = render(DEMO);

    expect(markup).toContain("Simulator · demo data");
    expect(markup).toContain("/tmp/huawei-desktop-demo-example");
    expect(markup).toContain('aria-checked="true"');
  });

  it("disables the switch until the current source has been read", () => {
    const { markup } = render(undefined);

    expect(markup).toContain("Reading the source…");
    expect(markup).toContain("disabled");
  });
});

describe("App settings map tiles", () => {
  it("keeps tiles off by default and puts the privacy warning in the maps section", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain('id="maps"');
    expect(markup).toContain("Route map tiles");
    expect(markup).toContain("Turning tiles on shares where you were.");
    expect(markup).toContain("Off by default.");
    expect(markup).toContain("tile.openstreetmap.org");
    expect(markup).toMatch(/role="switch"[^>]*aria-checked="false"[^>]*aria-label="Load map tiles"/);
    expect(markup).not.toContain("No network requests");
    expect(markup).not.toContain("Nothing calls the network");
  });

  it("keeps the tile URL disabled until tiles are opted in", () => {
    const { markup } = render(LIVE);

    expect(markup).toContain('id="tile-url"');
    expect(markup).toMatch(/id="tile-url"[^>]*disabled/);
  });
});
