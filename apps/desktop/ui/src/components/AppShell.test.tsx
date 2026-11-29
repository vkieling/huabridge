/**
 * The shell's demo marker: a persistent pill only while the simulator is the data source.
 */

import { QueryClient, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import { DEFAULT_SYNC_AREAS, useAppActions } from "../app-context";
import { dataScopeKey } from "../lib/data-scope";

import type {
  ConnectionSnapshot,
  DemoStatus,
  MusicUploadResult,
  SyncRequest,
  SyncRun,
} from "../data/types";
import { keys } from "../lib/keys";
import { musicQueue, resetMusicQueueForTests } from "../lib/music-queue";
import { getSyncSelection, resetSyncSelectionForTests, setSyncSelection } from "../lib/sync-selection";
import AppShell, { hashTargetId, startSyncWithRefresh, syncRequestFor } from "./AppShell";
import { PageHeader } from "./ui";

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
    expect(markup).not.toContain("Synthetic data from the simulator");
    expect(markup).not.toContain("sidebar-note");
  });

  it("shows no demo pill and no sidebar note when live", () => {
    const markup = render(LIVE);

    expect(markup).not.toContain("Demo data");
    expect(markup).not.toContain("Synthetic data from the simulator");
    expect(markup).not.toContain("sidebar-note");
    expect(markup).not.toContain("music upload is the only write");
  });
});

describe("AppShell model scope", () => {
  const model = {
    id: "unverified",
    displayName: "HONOR MagicWatch 2-C0FF",
    verified: false,
    transactionsEncrypted: false,
    uploadRateBytesPerSecond: null,
    connectionTimeLimitSeconds: null,
    watchfaceScreen: null,
  };
  const VERIFIED = {
    ...model,
    id: "watch-fit-4",
    displayName: "HUAWEI WATCH FIT 4",
    verified: true,
    transactionsEncrypted: true,
    uploadRateBytesPerSecond: 71_680,
    watchfaceScreen: { width: 408, height: 480, hwHdCode: "HWHD13" },
  };

  /** The shell around one page, so the header the notice belongs to is in the markup. */
  function renderPage(connection: ConnectionSnapshot): string {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(keys.connection, connection);
    client.setQueryData(keys.demo, LIVE);
    return renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={["/"]}>
          <Routes>
            <Route element={<AppShell />}>
              <Route
                index
                element={
                  <>
                    <PageHeader title="Device" subtitle="Probe page" />
                    <section className="panel">
                      <div className="panel-body">First panel</div>
                    </section>
                  </>
                }
              />
            </Route>
          </Routes>
        </MemoryRouter>
      </QueryClientProvider>,
    );
  }

  it("shows the friendly product name in the brand subtitle", () => {
    const markup = render(LIVE, {
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
      model: VERIFIED,
    });

    expect(markup).toContain('<div class="brand-scope">Watch Fit 4</div>');
  });

  it("names the connected model instead of a Fit 4 brand scope", () => {
    const markup = render(LIVE, {
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HONOR MagicWatch 2-C0FF",
      model,
    });
    expect(markup).toContain("HONOR MagicWatch 2-C0FF");
    expect(markup).not.toContain("Watch Fit 4");
  });

  it("explains that writes are disabled for an unverified model", () => {
    const markup = renderPage({
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HONOR MagicWatch 2-C0FF",
      model,
    });
    expect(markup).toContain("Unverified model");
    expect(markup).toContain("changes to the watch are disabled");
    expect(markup).toContain('class="notice notice-warning"');
  });

  it("places the notice between the page header and the first panel", () => {
    const markup = renderPage({
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HONOR MagicWatch 2-C0FF",
      model,
    });
    const headerStart = markup.indexOf('class="page-header"');
    const headerEnd = markup.indexOf("</header>", headerStart);
    const notice = markup.indexOf('class="page-notice"');
    const panel = markup.indexOf("First panel");

    expect(headerStart).toBeGreaterThan(-1);
    expect(headerEnd).toBeGreaterThan(headerStart);
    expect(notice).toBeGreaterThan(headerEnd);
    expect(panel).toBeGreaterThan(notice);
    // It is a compact callout now, not a panel titled after the model.
    expect(markup).not.toContain("panel-title");
  });

  it("stays silent for a verified model with no connection limit", () => {
    const markup = renderPage({
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HUAWEI WATCH FIT 4",
      model: VERIFIED,
    });
    expect(markup).not.toContain("page-notice");
    expect(markup).not.toContain("Watch model");
  });

  it("still names a verified model's connection limit", () => {
    const markup = renderPage({
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HUAWEI WATCH FIT 4",
      model: { ...VERIFIED, connectionTimeLimitSeconds: 26 },
    });
    expect(markup).toContain("Watch model.");
    expect(markup).toContain("HUAWEI WATCH FIT 4 is verified with this build.");
    expect(markup).toContain("about 26 seconds");
    expect(markup).toContain('class="page-notice"');
  });

  it("shows the experimental notice with the Fit 4 basis and the runbook path", () => {
    const markup = renderPage({
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HUAWEI WATCH FIT 3-EXAMPLE",
      model: {
        ...VERIFIED,
        id: "huawei-watch-fit-3",
        displayName: "Huawei Watch Fit 3",
        verified: false,
        support: "experimental",
        family: "harmonyFit",
        quirksInheritedFrom: "watch-fit-4",
        uploadRateBytesPerSecond: null,
      },
    });
    expect(markup).toContain("Experimental support.");
    expect(markup).toContain("Huawei Watch Fit 3 hasn");
    expect(markup).toContain("been tested with this app");
    expect(markup).toContain("borrows a verified model's protocol behaviour");
    expect(markup).toContain("docs/devices/verification.md");
    expect(markup).toContain('class="notice notice-warning"');
    expect(markup).not.toContain("Unverified model");
    expect(markup).not.toContain("changes to the watch are disabled");
  });
});

describe("AppShell navigation", () => {
  /** Render the shell at a path without touching the shared helper module. */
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

  it("keeps Today active on a historical day and links it back to the undated route", () => {
    const history = renderAt("/?date=2026-11-16");
    const health = groupOf(history, "Health");

    expect(health).toMatch(
      /class="nav-item active"[^>]*href="\/"|href="\/"[^>]*class="nav-item active"/,
    );
  });

  it("translates a router hash into the element id to reveal", () => {
    expect(hashTargetId("#maps")).toBe("maps");
    expect(hashTargetId("")).toBeNull();
    expect(hashTargetId("#")).toBeNull();
  });
});

function ScopeProbe() {
  const { scope } = useAppActions();
  return <span data-scope={dataScopeKey(scope)} />;
}

function renderScope(connection: ConnectionSnapshot, demo: DemoStatus): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.connection, connection);
  client.setQueryData(keys.demo, demo);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/"]}>
        <Routes>
          <Route element={<AppShell />}>
            <Route index element={<ScopeProbe />} />
          </Route>
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("AppShell data scope", () => {
  it("passes the current device and source to screens through the shell context", () => {
    const a = renderScope({ ...CONNECTION, deviceId: "AA:BB:CC:DD:EE:FF" }, LIVE);
    const b = renderScope({ ...CONNECTION, deviceId: "FF:FF:FF:xx:xx:xx" }, LIVE);
    const none = renderScope(CONNECTION, LIVE);

    // Vitest runs on the browser mock source, so its scope is stable even when the demo label is off.
    expect(a).toContain('data-scope="mock:AA:BB:CC:DD:EE:FF"');
    expect(b).toContain('data-scope="mock:FF:FF:FF:xx:xx:xx"');
    expect(none).toContain('data-scope="mock:none"');
    expect(a).not.toContain("FF:FF:FF:xx:xx:xx");
  });
});

describe("AppShell sync selection", () => {
  afterEach(() => resetSyncSelectionForTests());

  it("shows the saved selection on the split Sync now button", () => {
    setSyncSelection(["device", "activity", "sleep", "workouts"]);

    const markup = render(LIVE, { ...CONNECTION, deviceId: "AA:BB:CC:DD:EE:FF" });

    expect(markup).toContain("Sync now · 4 of 6");
    expect(markup).toContain('data-partial="true"');
    expect(markup).toContain('aria-label="Choose which areas Sync now reads"');
  });

  it("keeps the plain button when the saved selection is the default", () => {
    const markup = render(LIVE);

    expect(markup).toContain("Sync now");
    expect(markup).not.toContain("data-partial");
    expect(markup).toContain("Reads Device, Activity, Sleep, Workouts, Music, Files.");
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
      readAreas: 6,
      totalAreas: 6,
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

describe("AppShell music queue status", () => {
  afterEach(async () => {
    musicQueue.cancelPending();
    await musicQueue.whenIdle();
    resetMusicQueueForTests();
  });

  it("shows Uploading music and disables Sync now while a queued upload runs", async () => {
    let release: () => void = () => {};
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const result: MusicUploadResult = {
      fileName: "episode.mp3",
      title: "Episode",
      artist: "Show",
      fileId: 1,
      songIndex: 1,
      metadataSent: true,
      watchFileName: "episode.mp3",
      bytesSent: 1_024,
    };
    const paired = {
      ...CONNECTION,
      deviceId: "AA:BB:CC:DD:EE:FF",
      deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
      pairing: "paired" as const,
    };

    musicQueue.enqueue([
      {
        id: "shell-upload",
        label: "episode.mp3",
        bytes: 1_024,
        scope: "live:AA:BB:CC:DD:EE:FF",
        run: async () => {
          await gate;
          return result;
        },
      },
    ]);

    try {
      const markup = render(LIVE, paired);

      expect(markup).toContain("Uploading music");
      expect(markup).toContain(
        "A music upload is running; wait for it to finish before syncing",
      );
      expect(markup).toContain('disabled=""');
      expect(markup).toContain("A music upload is running over the watch");
    } finally {
      release();
      await musicQueue.whenIdle();
    }
  });
});

describe("AppShell sync request", () => {
  afterEach(() => resetSyncSelectionForTests());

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

  it("includes music in the standard sync but keeps an explicit scoped request scoped", () => {
    const live: ConnectionSnapshot = { ...CONNECTION, deviceId: "AA:BB:CC:DD:EE:FF" };

    expect(DEFAULT_SYNC_AREAS).toContain("music");
    expect(syncRequestFor(live, DEFAULT_SYNC_AREAS)?.areas).toEqual(DEFAULT_SYNC_AREAS);
    expect(syncRequestFor(live, ["music"])?.areas).toEqual(["music"]);
  });

  it("starts a plain openSync with the saved selection, not the full default", () => {
    const live: ConnectionSnapshot = { ...CONNECTION, deviceId: "AA:BB:CC:DD:EE:FF" };
    setSyncSelection(["sleep", "music"]);

    expect(getSyncSelection()).toEqual(["sleep", "music"]);
    expect(syncRequestFor(live, getSyncSelection())?.areas).toEqual(["sleep", "music"]);
  });
});

const REQUEST: SyncRequest = {
  deviceId: "AA:BB:CC:DD:EE:FF",
  areas: ["activity", "music"],
  sinceDays: 7,
  fullResync: false,
};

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

function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  const box: { resolve?: (value: T) => void } = {};
  const promise = new Promise<T>((resolve) => {
    box.resolve = resolve;
  });
  return { promise, resolve: (value) => box.resolve?.(value) };
}

/** A client holding the screens this bug left stale: Music and Device among them. */
function syncClient(): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  for (const key of [keys.music, keys.capabilities, keys.device, keys.connection, keys.workouts()]) {
    client.setQueryData(key, { seeded: true });
  }
  client.setQueryData(keys.demo, DEMO);
  return client;
}

describe("startSyncWithRefresh", () => {
  it("refreshes every screen after a sync that resolved", async () => {
    const client = syncClient();

    const result = await startSyncWithRefresh(REQUEST, {
      queryClient: client,
      start: async () => RUN,
    });

    expect(result).toEqual(RUN);
    for (const key of [keys.music, keys.capabilities, keys.device, keys.connection, keys.workouts()]) {
      expect(client.getQueryState(key)?.isInvalidated).toBe(true);
    }
    expect(client.getQueryState(keys.demo)?.isInvalidated).toBe(false);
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

  it("does not reuse a read that started before the sync saved its report", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    const oldSnapshot = { tracks: ["old"] };
    client.setQueryData(keys.music, oldSnapshot);
    const pending = deferred<{ tracks: string[] }>();
    let reads = 0;
    const queryFn = () => {
      reads += 1;
      return reads === 1 ? pending.promise : Promise.resolve({ tracks: ["new"] });
    };
    const observer = new QueryObserver(client, {
      queryKey: keys.music,
      queryFn,
      staleTime: Infinity,
    });
    const unsubscribe = observer.subscribe(() => {});

    const query = client.getQueryCache().find({ queryKey: keys.music, exact: true });
    expect(query).toBeDefined();
    // An ordinary refetch that is already running when the sync command resolves: React Query
    // would hand the next fetch this promise instead of reading the store again.
    const beforeSave = query?.fetch(undefined, { cancelRefetch: false });
    await Promise.resolve();
    expect(reads).toBe(1);

    const sync = startSyncWithRefresh(REQUEST, {
      queryClient: client,
      start: async () => RUN,
    });
    pending.resolve(oldSnapshot);
    await Promise.allSettled([beforeSave, sync]);

    expect(reads).toBe(2);
    expect(observer.getCurrentResult().data).toEqual({ tracks: ["new"] });
    unsubscribe();
  });

  it("keeps the old music snapshot when the post-sync read fails", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    const oldSnapshot = { tracks: ["old"] };
    client.setQueryData(keys.music, oldSnapshot);
    const queryFn = () => Promise.reject(new Error("the watch closed the connection"));
    const observer = new QueryObserver(client, {
      queryKey: keys.music,
      queryFn,
      staleTime: Infinity,
    });
    const unsubscribe = observer.subscribe(() => {});

    await startSyncWithRefresh(REQUEST, {
      queryClient: client,
      start: async () => RUN,
    });

    const result = observer.getCurrentResult();
    expect(result.isError).toBe(true);
    expect(result.data).toEqual(oldSnapshot);
    unsubscribe();
  });
});
