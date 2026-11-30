/**
 * The Device screen's explicit states.
 *
 * The capability map arrives from the device area's session (Rust `FetchOptions::capture_capabilities`),
 * so before the first sync the command rejects with `CommandError::NotRead`. That is not a failure
 * and must never render as a skeleton or a raw error; the same rule applies to the advertised
 * services. The Sync log shows the newest five sessions until the user expands it.
 *
 * Rendered to static markup with the queries seeded through the React Query cache, like the other
 * screen tests. A query's error state is seeded with `prefetchQuery`, because `setQueryData` can
 * only hold data.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
import type {
  CapabilityReport,
  ConnectionSnapshot,
  DeviceInfo,
  ServiceInfo,
  SyncRun,
} from "../data/types";
import { keys } from "../lib/keys";
import Device, {
  SYNC_PREVIEW_COUNT,
  SyncSessions,
  deviceReadNote,
  previewSyncRuns,
} from "./Device";

const NOT_READ = "The capabilities read has not been made for this watch.";

const DEVICE: DeviceInfo = {
  deviceId: "dev-fit4-01",
  productModel: "Watch Fit 4",
  firmware: "SIM-1.0.0.1",
  hardware: "SIM-HW-FIT4",
  packageName: "com.huawei.health.watch.fit4",
  region: "Europe",
  serialMasked: "FF:FF:FF:xx:xx:xx",
  batteryPercent: 76,
  charging: false,
  serviceCount: 7,
  watchfaces: [],
  apps: [],
  music: { tracks: 0, playlists: [], availableSpaceMb: 0 },
  contacts: { supported: false, capacity: null },
  alarms: [],
  smartAlarmSupported: false,
  wearStatus: "On the wrist",
  settings: [],
  readAt: "2026-11-22T16:38:00+01:00",
};

const SERVICES: ServiceInfo[] = [
  { id: "0x01", name: "device", commands: 12 },
  { id: "0x07", name: "fitness", commands: 9 },
];

const CAPABILITIES: CapabilityReport = {
  readAt: "2026-11-22T16:38:00+01:00",
  rows: [
    {
      id: "activity",
      label: "Activity",
      gate: "service 0x07",
      status: "supported",
      note: "Per-minute steps.",
    },
    {
      id: "expanded-dictSleepSync",
      label: "Dictionary sleep sync",
      gate: "expanded bit 143",
      status: "not-verified",
      note: "Advertised, but no read of this feature has returned data.",
    },
    {
      id: "expanded-bedTime",
      label: "Bed-time support",
      gate: "expanded bit 199",
      status: "not-verified",
      note: "Advertised, but no read of this feature has returned data.",
    },
  ],
  services: SERVICES,
  expandedBits: [{ bit: 143, name: "dictionary sleep sync", set: true }],
};

const CONNECTION: ConnectionSnapshot = {
  phase: "connected",
  deviceId: "dev-fit4-01",
  deviceName: "Watch Fit 4",
  since: "2026-11-22T16:30:00+01:00",
  detail: "Bluetooth link",
  batteryPercent: 76,
  charging: false,
  pairing: "paired",
  lastSync: null,
};

/** `count` complete sync runs, newest first. */
function runs(count: number): SyncRun[] {
  return Array.from({ length: count }, (_, index) => ({
    id: `sync-${index}`,
    startedAt: `2026-11-22T1${index % 10}:00:00+01:00`,
    finishedAt: `2026-11-22T1${index % 10}:01:00+01:00`,
    ok: true,
    trigger: "manual",
    deviceName: "Watch Fit 4",
    areas: [
      { area: "device", label: "Device", state: "done", records: 1, message: null },
    ],
    records: index + 1,
    durationMs: 61_000,
    note: null,
  }));
}

interface Seed {
  capabilities?: CapabilityReport;
  capabilitiesError?: string;
  /** Replaces the query entirely; used for the pending state. */
  capabilitiesPending?: boolean;
  runs?: SyncRun[];
  busy?: boolean;
  /** Overrides the product info and battery the Link panel reads. */
  device?: DeviceInfo;
  /** Overrides the link snapshot, for the pairing and model facts. */
  connection?: ConnectionSnapshot;
}

async function render(seed: Seed = {}): Promise<string> {
  const client = new QueryClient({
    // `retryOnMount: false` keeps an errored, data-less query in its error state during the
    // server render; without it React Query reports the optimistic pending result instead.
    defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.device, seed.device ?? DEVICE);
  client.setQueryData(keys.connection, seed.connection ?? CONNECTION);
  client.setQueryData(keys.syncLog(20), seed.runs ?? []);
  if (seed.capabilitiesError) {
    // `prefetchQuery` drops a failed, observer-less query from the cache; `fetchQuery` keeps the
    // error state that the screen renders as `isError`.
    await client
      .fetchQuery({
        queryKey: keys.capabilities,
        queryFn: async () => {
          throw new Error(seed.capabilitiesError);
        },
      })
      .catch(() => undefined);
  } else if (!seed.capabilitiesPending) {
    client.setQueryData(keys.capabilities, seed.capabilities ?? CAPABILITIES);
  }
  const openSync = vi.fn();
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/device"]}>
        <AppActionsContext.Provider value={{ openSync, syncBusy: seed.busy ?? false, uploadBusy: false, manageBusy: false }}>
          <Device />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Device Link panel", () => {
  it("names the model in the header and the saved pairing in the link facts", async () => {
    const markup = await render({
      device: { ...DEVICE, productModel: "HUAWEI WATCH FIT 4" },
      connection: {
        ...CONNECTION,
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
      },
    });

    // The header reads the friendly product name, never the registry's capitals.
    expect(markup).toContain("Watch Fit 4 · firmware SIM-1.0.0.1");
    expect(markup).not.toContain("HUAWEI WATCH FIT 4 · firmware");
    expect(markup).toContain(">Pairing<");
    expect(markup).toContain(">Saved pairing<");
    expect(markup).toContain(">Encryption<");
    expect(markup).toContain(">On<");
    expect(markup).toContain(
      'title="Messages after sign-in are encrypted, as the watch requires."',
    );
    expect(markup).not.toContain("Transaction envelope");
  });

  it("puts the support tier in a semantic pill that matches the model notice", async () => {
    const verified = await render({
      connection: {
        ...CONNECTION,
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
      },
    });
    const experimental = await render({
      connection: {
        ...CONNECTION,
        model: {
          id: "huawei-watch-fit-5",
          displayName: "HUAWEI WATCH FIT 5",
          verified: false,
          support: "experimental",
          family: "harmonyFit",
          quirksInheritedFrom: "watch-fit-4",
          transactionsEncrypted: true,
          uploadRateBytesPerSecond: null,
          connectionTimeLimitSeconds: null,
          watchfaceScreen: null,
        },
      },
    });
    const unverified = await render();

    expect(verified).toContain('<span class="pill pill-positive">Verified</span>');
    expect(experimental).toContain('pill-warning');
    expect(experimental).toContain("Experimental</span>");
    expect(unverified).toContain('pill-neutral');
    expect(unverified).toContain("Unverified</span>");
  });

  it("says Off with the plaintext explanation when transactions are not sealed", async () => {
    const markup = await render({
      connection: {
        ...CONNECTION,
        model: {
          id: "unverified",
          displayName: "HONOR MagicWatch 2-C0FF",
          verified: false,
          transactionsEncrypted: false,
          uploadRateBytesPerSecond: null,
          connectionTimeLimitSeconds: null,
          watchfaceScreen: null,
        },
      },
    });

    expect(markup).toContain(">Off<");
    expect(markup).toContain('title="Messages after sign-in are sent plaintext on this model."');
  });

  it("shows one battery reading: the stat, not a second progress block", async () => {
    const markup = await render();

    expect(markup).not.toContain("Battery level, 0–100");
    expect(markup).not.toContain("progress-track");
    expect(markup).not.toContain("progress-fill");
    expect(markup).toContain("Battery");
    expect(markup).toContain("76");
    expect(markup).toContain("On battery");
  });

  it("leads each stat with an area icon and no wordless meaning", async () => {
    const markup = await render();

    expect(markup.match(/class="stat-area-icon"/g)).toHaveLength(3);
    expect(markup).toContain("--area-color:var(--area-device)");
    expect(markup).toContain(">Since<");
    expect(markup).toContain(">Battery<");
    expect(markup).toContain(">Last sync<");
    // The icons never carry the reading alone.
    expect(markup).not.toMatch(/<svg[^>]*role="img"/);
  });

  it("fills the battery icon in proportion to the level", async () => {
    const markup = await render();
    const fill = /class="battery-fill"[^>]*width="([\d.]+)"/.exec(markup);

    expect(markup).toContain('data-battery-level="76"');
    expect(markup).toContain('data-battery-charging="false"');
    expect(fill?.[1]).toBe("9.1");
  });

  it("draws the outline alone when the level is unknown", async () => {
    const markup = await render({ device: { ...DEVICE, batteryPercent: null } });

    expect(markup).toContain('data-battery-level="unknown"');
    expect(markup).not.toContain("battery-fill");
    expect(markup).toContain(">Battery<");
  });

  it("adds the charging bolt over the fill on a charging watch", async () => {
    const markup = await render({ device: { ...DEVICE, charging: true } });

    expect(markup).toContain('data-battery-charging="true"');
    expect(markup).toMatch(/class="battery-fill"[^>]*opacity="0.3"/);
    expect(markup).toContain("Charging");
  });
});

describe("Device capabilities", () => {
  it("shows not-read empty states instead of a skeleton or a raw error", async () => {
    const markup = await render({ capabilitiesError: NOT_READ });

    expect(markup).not.toContain("aria-busy");
    expect(markup).not.toContain("skeleton");
    expect(markup).not.toContain("This read failed");
    expect(markup).toContain("Capabilities have not been read yet");
    expect(markup).toContain("Services have not been read yet");
    expect(markup).toContain("Not read yet. A sync reads the watch");
    expect(markup).toMatch(/<button[^>]*>Sync the device area<\/button>/);
    expect(markup).not.toContain("0 services advertised");
    expect(markup).toContain("capabilities not read yet");
  });

  it("disables the sync action while the shell's sync is running", async () => {
    const markup = await render({ capabilitiesError: NOT_READ, busy: true });

    expect(markup).toMatch(/<button[^>]*disabled[^>]*>Sync the device area<\/button>/);
  });

  it("keeps a real read failure an error with a retry", async () => {
    const markup = await render({
      capabilitiesError: "The capability map could not be read: the helper timed out.",
    });

    expect(markup).toContain("The capability map could not be read");
    expect(markup).toContain("The services could not be read");
    expect(markup).toContain("Retry");
    expect(markup).not.toContain("Capabilities have not been read yet");
    expect(markup).not.toContain("skeleton");
  });

  it("loads only while the query is pending", async () => {
    const markup = await render({ capabilitiesPending: true });

    expect(markup).toContain('aria-busy="true"');
    expect(markup).not.toContain("Capabilities have not been read yet");
  });

  it("drops the separate Expanded capabilities panel and lists its bits as rows", async () => {
    const markup = await render();

    expect(markup).not.toContain("Expanded capabilities");
    expect(markup).toContain("Dictionary sleep sync");
    expect(markup).toContain("Bed-time support");
    expect(markup).toContain("expanded bit 143");
    expect(markup).toContain("expanded bit 199");
  });

  it("names the services the watch reported", async () => {
    const markup = await render();

    expect(markup).toContain("device · 12 commands");
    expect(markup).toContain("fitness · 9 commands");
    expect(markup).not.toContain("The watch reported no services.");
  });

  it("says so when the watch reported no services", async () => {
    const markup = await render({ capabilities: { ...CAPABILITIES, services: [] } });

    expect(markup).toContain("The watch reported no services.");
  });
});

describe("Device sync log", () => {
  it("shows the newest five and offers the full twenty", async () => {
    const markup = await render({ runs: runs(8) });

    expect(markup).toContain("The latest 5 sessions, newest first.");
    expect(markup.match(/class="sync-card"/g)).toHaveLength(SYNC_PREVIEW_COUNT);
    expect(markup).toContain("Show all (8)");
    expect(markup).toContain('aria-expanded="false"');
    expect(markup).not.toContain("Show fewer");
  });

  it("renders every session once expanded, in both layouts", () => {
    const all = runs(8);
    expect(previewSyncRuns(all, false)).toHaveLength(SYNC_PREVIEW_COUNT);
    expect(previewSyncRuns(all, true)).toHaveLength(8);

    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <SyncSessions runs={previewSyncRuns(all, true)} />
      </MemoryRouter>,
    );

    expect(markup.match(/class="sync-card"/g)).toHaveLength(8);
    // The table renders one body row per session too.
    expect(markup.match(/<tbody>([\s\S]*?)<\/tbody>/)?.[1].match(/<tr>/g)).toHaveLength(8);
  });

  it("labels a partial run by the areas it read, not by the failures", () => {
    const partial: SyncRun = {
      ...runs(1)[0],
      ok: false,
      records: 42,
      areas: [
        { area: "device", label: "Device", state: "done", records: 1, message: null },
        { area: "activity", label: "Activity", state: "done", records: 1, message: null },
        { area: "sleep", label: "Sleep", state: "done", records: 1, message: null },
        {
          area: "workouts",
          label: "Workouts",
          state: "failed",
          records: null,
          message: "transport timed out",
        },
        {
          area: "music",
          label: "Music",
          state: "skipped",
          records: null,
          message: "Not read: the watch did not accept a connection.",
        },
        {
          area: "files",
          label: "Files",
          state: "skipped",
          records: null,
          message: "Not read: the watch did not accept a connection.",
        },
      ],
    };
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <SyncSessions runs={[partial]} />
      </MemoryRouter>,
    );

    expect(markup).toContain("Partial · 3 of 6 read");
    expect(markup).not.toContain("1 failed");
    expect(markup).toContain("2 not read");
    expect(markup).toContain("Workouts: transport timed out");
    expect(markup).not.toContain("Huawei Health");
  });

  it("shows an unreachable watch without calling the run a partial sync", () => {
    const unreachable: SyncRun = {
      ...runs(1)[0],
      ok: false,
      records: 0,
      unreachable: true,
      note:
        "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then sync again.",
      areas: [
        {
          area: "device",
          label: "Device",
          state: "failed",
          records: null,
          message: "transport timed out",
        },
        {
          area: "activity",
          label: "Activity",
          state: "skipped",
          records: null,
          message: "Not read: the watch did not accept a connection.",
        },
      ],
    };
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <SyncSessions runs={[unreachable]} />
      </MemoryRouter>,
    );

    expect(markup).toContain("Watch unreachable");
    expect(markup).not.toContain("Partial");
    expect(markup).not.toContain("2 failed");
    expect(markup).toContain("Huawei Health");
  });

  it("shows a cancelled run as cancelled with the skipped areas, never as failures", () => {
    const cancelled: SyncRun = {
      ...runs(1)[0],
      ok: false,
      records: 0,
      note: "The sync was cancelled between areas.",
      areas: [
        { area: "device", label: "Device", state: "done", records: 1, message: null },
        {
          area: "activity",
          label: "Activity",
          state: "skipped",
          records: null,
          message: "Not read: the sync was cancelled.",
        },
      ],
    };
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <SyncSessions runs={[cancelled]} />
      </MemoryRouter>,
    );

    expect(markup).toContain("Sync cancelled");
    expect(markup).toContain("Activity not read");
    expect(markup).not.toContain("failed");
  });
});

describe("Device capability copy", () => {
  const MODEL = {
    id: "watch-fit-4",
    displayName: "HUAWEI WATCH FIT 4",
    verified: true,
    transactionsEncrypted: true,
    uploadRateBytesPerSecond: 70 * 1024,
    connectionTimeLimitSeconds: null,
    watchfaceScreen: null,
  };

  it("uses the model's transaction setting instead of the Fit 4 default", () => {
    expect(deviceReadNote({ ...MODEL, transactionsEncrypted: true })).toBe(
      "01/07 and 01/08 are sealed in the transaction envelope.",
    );
    expect(deviceReadNote({ ...MODEL, transactionsEncrypted: false })).toBe(
      "Device reads are sent plaintext, like this model's other transactions.",
    );
    expect(deviceReadNote(null)).toBe(
      "Device reads follow the model's transaction envelope.",
    );
  });

  it("names the inherited quirks separately from the encryption setting", () => {
    expect(
      deviceReadNote({
        ...MODEL,
        id: "huawei-watch-fit-3",
        displayName: "Huawei Watch Fit 3",
        verified: false,
        support: "experimental",
        family: "harmonyFit",
        quirksInheritedFrom: "watch-fit-4",
        transactionsEncrypted: true,
      }),
    ).toBe("01/07 and 01/08 are sealed in the transaction envelope.");
  });
});
