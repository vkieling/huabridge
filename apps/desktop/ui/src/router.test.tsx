/**
 * The real route table, mounted with a memory history.
 *
 * This is the closest offline check to the built app: it proves `/app-settings#maps` resolves to
 * App settings, keeps the hash, renders the maps section and selects the new App settings nav
 * item, while `/settings` and `/diagnostics` keep their own screens.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { createMemoryRouter, RouterProvider } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot, DemoStatus } from "./data/types";
import { keys } from "./lib/keys";
import { routes } from "./router";

const DEMO: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const CONNECTION: ConnectionSnapshot = {
  phase: "disconnected",
  deviceId: null,
  deviceName: "No watch",
  since: "2026-11-22T16:38:00+01:00",
  detail: "No watch selected",
  batteryPercent: null,
  charging: false,
  pairing: "unpaired",
  lastSync: null,
};

function renderAt(entry: string): {
  markup: string;
  pathname: string;
  hash: string;
} {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.connection, CONNECTION);
  client.setQueryData(keys.demo, DEMO);
  const router = createMemoryRouter(routes, { initialEntries: [entry] });
  const markup = renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <RouterProvider router={router} />
    </QueryClientProvider>,
  );
  return { markup, pathname: router.state.location.pathname, hash: router.state.location.hash };
}

describe("app routes", () => {
  it("serves App settings at /app-settings and keeps the #maps hash", () => {
    const { markup, pathname, hash } = renderAt("/app-settings#maps");

    expect(pathname).toBe("/app-settings");
    expect(hash).toBe("#maps");
    expect(markup).toContain("App settings");
    expect(markup).toContain('id="maps"');
    expect(markup).toContain("Route map tiles");
    expect(markup).toMatch(/class="nav-item active"[^>]*href="\/app-settings"|href="\/app-settings"[^>]*class="nav-item active"/);
  });

  it("keeps Watch settings at /settings without the map section", () => {
    const { markup, pathname } = renderAt("/settings");

    expect(pathname).toBe("/settings");
    expect(markup).toContain("Watch settings");
    expect(markup).not.toContain('id="maps"');
    expect(markup).toMatch(/class="nav-item active"[^>]*href="\/settings"|href="\/settings"[^>]*class="nav-item active"/);
  });

  it("serves the Huawei account help at /help/huawei-account without a sidebar item", () => {
    const { markup, pathname } = renderAt("/help/huawei-account");

    expect(pathname).toBe("/help/huawei-account");
    expect(markup).toContain("What the ID is");
    expect(markup).toContain("Why this app needs it");
    expect(markup).toContain("Where to find it");
    expect(markup).not.toMatch(/gadgetbridge/i);
    expect(markup).toContain("Privacy");
    expect(markup).not.toContain('class="nav-item active"');
  });

  it("serves Day details under Today and keeps Today highlighted", () => {
    const { markup, pathname } = renderAt("/today/detail?date=2026-11-16");

    expect(pathname).toBe("/today/detail");
    expect(markup).toContain("Day details");
    expect(markup).toMatch(/class="nav-item active"[^>]*href="\/"|href="\/"[^>]*class="nav-item active"/);
  });

  it("keeps Diagnostics at /diagnostics under App", () => {
    const { markup, pathname } = renderAt("/diagnostics");

    expect(pathname).toBe("/diagnostics");
    expect(markup).toContain("Diagnostics");
    expect(markup).toMatch(
      /class="nav-item active"[^>]*href="\/diagnostics"|href="\/diagnostics"[^>]*class="nav-item active"/,
    );
  });
});
