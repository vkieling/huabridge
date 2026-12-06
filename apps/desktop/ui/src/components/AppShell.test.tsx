/**
 * The shell: model-scope notices, the data scope it hands screens, and the sync request it builds.
 */

import { QueryClient, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import { useAppActions } from "../app-context";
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
import AppShell, { startSyncWithRefresh, syncRequestFor } from "./AppShell";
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
    expect(markup).toContain("borrows a verified model");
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

  it("keeps Today active on a historical day and links it back to the undated route", () => {
    const history = renderAt("/?date=2026-11-16");
    const health = groupOf(history, "Health");

    expect(health).toMatch(
      /class="nav-item active"[^>]*href="\/"|href="\/"[^>]*class="nav-item active"/,
    );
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
