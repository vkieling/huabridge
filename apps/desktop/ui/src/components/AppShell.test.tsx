/**
 * The shell's demo marker: a persistent pill only while the simulator is the data source.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { ConnectionSnapshot, DemoStatus, SyncRequest, SyncRun } from "../data/types";
import { keys } from "../lib/keys";
import type { WatchReadSession } from "../lib/refresh";
import AppShell, { hashTargetId, startSyncWithRefresh, syncRequestFor } from "./AppShell";

const DEMO: DemoStatus = { enabled: true, label: "Simulator · demo data", directory: "/tmp/demo" };
const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };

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

function render(status: DemoStatus, connection: ConnectionSnapshot = CONNECTION): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.connection, connection);
  client.setQueryData(keys.demo, status);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/"]}>
        <AppShell />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("AppShell demo indicator", () => {
  it("shows the demo pill and links it to App settings while demo is on", () => {
    const markup = render(DEMO);

    expect(markup).toContain("Demo data");
    expect(markup).toContain('href="/app-settings"');
    expect(markup).toContain("open App settings to switch back");
    expect(markup).toContain("Synthetic data from the simulator");
  });

  it("shows no demo pill when live", () => {
    const markup = render(LIVE);

    expect(markup).not.toContain("Demo data");
    expect(markup).not.toContain("Synthetic data from the simulator");
    expect(markup).toContain(
      "Live watch · reads data; music upload is the only write, and it always asks first.",
    );
  });
});

describe("AppShell navigation", () => {
  /** Render the shell at a path without touching the shared helper lane 1 owns. */
  function renderAt(path: string): string {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(keys.connection, CONNECTION);
    client.setQueryData(keys.demo, LIVE);
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={[path]}>
          <AppShell />
        </MemoryRouter>
      </QueryClientProvider>,
    );
  }

  /** One sidebar group's markup, from its label up to the next group. */
  function groupOf(markup: string, name: string): string {
    const start = markup.indexOf(`class="nav-group">${name}<`);
    expect(start).toBeGreaterThan(-1);
    const next = markup.indexOf('class="nav-group"', start + 1);
    return markup.slice(start, next === -1 ? undefined : next);
  }

  it("lists Settings in the Watch group and Connect a watch in the App group", () => {
    const markup = renderAt("/");
    const watch = groupOf(markup, "Watch");
    const app = groupOf(markup, "App");

    expect(watch).toContain('href="/device"');
    expect(watch).toContain('href="/music"');
    expect(watch).toContain('href="/settings"');
    expect(watch).toContain("Settings</a>");
    expect(watch).not.toContain('href="/connect"');

    expect(app).toContain('href="/app-settings"');
    expect(app).toContain('href="/diagnostics"');
    expect(app).toContain('href="/connect"');
    expect(app).not.toContain('href="/settings"');
  });

  it("marks Settings active at /settings and Connect a watch active at /connect", () => {
    const settings = renderAt("/settings");
    const connect = renderAt("/connect");

    expect(settings).toMatch(
      /class="nav-item active"[^>]*href="\/settings"|href="\/settings"[^>]*class="nav-item active"/,
    );
    expect(connect).toMatch(
      /class="nav-item active"[^>]*href="\/connect"|href="\/connect"[^>]*class="nav-item active"/,
    );
  });

  it("gives Settings a settings icon instead of repeating Device's watch icon", () => {
    const markup = renderAt("/");
    const device = markup.slice(markup.indexOf('href="/device"'), markup.indexOf('href="/device"') + 400);
    const watchSettings = markup.slice(markup.indexOf('href="/settings"'), markup.indexOf('href="/settings"') + 400);

    expect(device).toContain('<rect x="7" y="6"');
    expect(watchSettings).toContain("M5 6h14M5 12h14M5 18h14");
    expect(watchSettings).not.toContain('<rect x="7" y="6"');
  });

  it("translates a router hash into the element id to reveal", () => {
    expect(hashTargetId("#maps")).toBe("maps");
    expect(hashTargetId("")).toBeNull();
    expect(hashTargetId("#")).toBeNull();
  });
});

describe("AppShell connection status", () => {
  const PAIRED = {
    ...CONNECTION,
    deviceId: "AA:BB:CC:DD:EE:FF",
    deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
    pairing: "paired" as const,
    lastSync: {
      finishedAt: "2026-11-22T16:38:00+01:00",
      outcome: "ok" as const,
      failedAreas: 0,
    },
  };

  it("shows a closed sync link as Paired · idle, not as an unpaired watch", () => {
    const markup = render(LIVE, PAIRED);

    expect(markup).toContain("Paired · idle");
    expect(markup).toContain("synced");
    expect(markup).not.toContain("connect a watch to read it");
  });

  it("shows a stored-credential rejection as Pairing needs attention", () => {
    const markup = render(LIVE, {
      ...PAIRED,
      phase: "failed",
      pairing: "attention",
    });

    expect(markup).toContain("Pairing needs attention");
    expect(markup).not.toContain("Paired · idle");
  });

  it("keeps a transport failure distinct from a partial sync", () => {
    const markup = render(LIVE, {
      ...PAIRED,
      phase: "failed",
      lastSync: { ...PAIRED.lastSync, outcome: "failed", failedAreas: 2 },
    });

    expect(markup).toContain("Session failed");
    expect(markup).not.toContain("Paired · idle");
  });

  it("shows never paired and an idle pairing as different states", () => {
    const never = render(LIVE, { ...CONNECTION, deviceId: "AA:BB:CC:DD:EE:FF" });
    const idle = render(LIVE, PAIRED);

    expect(never).toContain("Not paired");
    expect(idle).toContain("Paired · idle");
    expect(never).not.toContain("Paired · idle");
  });
});

describe("AppShell sync request", () => {
  it("refuses to build a request without a selected watch", () => {
    expect(syncRequestFor(undefined, ["activity"])).toBeNull();
    expect(syncRequestFor({ ...CONNECTION, deviceId: null }, ["activity"])).toBeNull();
    expect(syncRequestFor({ ...CONNECTION, deviceId: "   " }, ["activity"])).toBeNull();
  });

  it("sends the live address and never a fixture id", () => {
    const live: ConnectionSnapshot = { ...CONNECTION, deviceId: "AA:BB:CC:DD:EE:FF" };

    const request = syncRequestFor(live, ["activity", "sleep"]);

    expect(request).not.toBeNull();
    expect(request?.deviceId).toBe("AA:BB:CC:DD:EE:FF");
    expect(request?.deviceId).not.toBe("dev-fit4-01");
    expect(request?.areas).toEqual(["activity", "sleep"]);
    expect(request?.sinceDays).toBe(7);
  });
});

const REQUEST: SyncRequest = { deviceId: "AA:BB:CC:DD:EE:FF", areas: ["activity", "music"], sinceDays: 7 };

const RUN: SyncRun = {
  id: "sync-test",
  startedAt: "2026-11-22T16:38:00+01:00",
  finishedAt: "2026-11-22T16:39:02+01:00",
  ok: true,
  trigger: "manual",
  deviceName: "Watch Fit 4",
  areas: [{ area: "activity", label: "Activity", state: "done", records: 147, message: null }],
  records: 147,
  durationMs: 62_000,
  note: null,
};

/** A client holding the screens this bug left stale: Music and Device among them. */
function syncClient(): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  for (const key of [keys.music, keys.capabilities, keys.device, keys.connection, keys.workouts]) {
    client.setQueryData(key, { seeded: true });
  }
  client.setQueryData(keys.demo, DEMO);
  return client;
}

describe("startSyncWithRefresh", () => {
  it("refreshes every screen after a sync that resolved", async () => {
    const client = syncClient();
    const sessions: (WatchReadSession | null)[] = [];

    const result = await startSyncWithRefresh(REQUEST, {
      queryClient: client,
      start: async () => RUN,
      onSession: (session) => sessions.push(session),
    });

    expect(result).toEqual(RUN);
    for (const key of [keys.music, keys.capabilities, keys.device, keys.connection, keys.workouts]) {
      expect(client.getQueryState(key)?.isInvalidated).toBe(true);
    }
    expect(client.getQueryState(keys.demo)?.isInvalidated).toBe(false);
    // The shell gets the session before the sync runs and loses it when the run ends.
    expect(sessions[0]).not.toBeNull();
    expect(sessions.at(-1)).toBeNull();
  });

  it("refreshes every screen after a sync that rejected", async () => {
    const client = syncClient();

    await expect(
      startSyncWithRefresh(REQUEST, {
        queryClient: client,
        start: async () => {
          throw new Error("The watch stopped answering after 3 blocks");
        },
      }),
    ).rejects.toThrow("The watch stopped answering after 3 blocks");

    expect(client.getQueryState(keys.music)?.isInvalidated).toBe(true);
    expect(client.getQueryState(keys.capabilities)?.isInvalidated).toBe(true);
    expect(client.getQueryState(keys.demo)?.isInvalidated).toBe(false);
  });
});
