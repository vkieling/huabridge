// @vitest-environment jsdom

/**
 * The automatic music read on the On watch tab.
 *
 * These drive the real Music screen and its query cache: a fresh snapshot stays put, a stale one or
 * an unreflected upload/delete starts exactly one music-only sync, a busy watch defers that one
 * attempt, demo mode is eligible without a live link, a failure leaves the list and its warning
 * without retrying, and only On watch ever triggers the read.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useState } from "react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
import type { AppActions } from "../app-context";
import { dataSource } from "../data";
import type {
  AreaSyncStatus,
  ConnectionSnapshot,
  DemoStatus,
  MusicLibrary,
} from "../data/types";
import { keys } from "../lib/keys";
import { forgetMusicUpload, musicScope, rememberMusicUpload } from "../lib/music-refresh";
import Music from "./Music";

const NOW = "2026-11-22T17:00:00+01:00";
const NOW_MS = Date.parse(NOW);
const FRESH = "2026-11-22T16:50:00+01:00";
const STALE = "2026-11-22T16:40:00+01:00";

const LIBRARY: MusicLibrary = {
  tracks: [
    { index: 0, title: "Glass Harbour", artist: "Neon Ferry", file: "glass_harbour.mp3" },
  ],
  playlists: [],
  formats: ["mp3", "aac"],
  maxTracks: 200,
  availableSpaceMb: 4_096,
  frameCount: 1,
  synced: true,
  readAt: FRESH,
};

const LINK: ConnectionSnapshot = {
  phase: "connected",
  deviceId: "AA:BB:CC:DD:EE:FF",
  deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
  since: "2026-11-22T16:00:00+01:00",
  detail: "",
  batteryPercent: 80,
  charging: false,
  pairing: "paired",
  lastSync: null,
};

const DEMO_OFF: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const DEMO_ON: DemoStatus = {
  enabled: true,
  label: "Simulator · demo data",
  directory: "demo",
};

const SCOPE = musicScope(false, LINK.deviceId);

function library(readAt: string): MusicLibrary {
  return { ...LIBRARY, readAt };
}

function musicStatus(
  lastOkAt: string,
  overrides: Partial<AreaSyncStatus> = {},
): AreaSyncStatus {
  return {
    area: "music",
    label: "Music",
    finishedAt: lastOkAt,
    outcome: "ok",
    records: 1,
    message: null,
    lastOkAt,
    ...overrides,
  };
}

function makeClient(input: {
  library: MusicLibrary;
  status: AreaSyncStatus;
  demo?: DemoStatus;
  connection?: ConnectionSnapshot;
}): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.music, input.library);
  client.setQueryData(keys.syncStatus, [input.status]);
  client.setQueryData(keys.connection, input.connection ?? LINK);
  client.setQueryData(keys.demo, input.demo ?? DEMO_OFF);
  return client;
}

function actions(overrides: Partial<AppActions> = {}): AppActions {
  return {
    openSync: () => {},
    syncBusy: false,
    uploadBusy: false,
    manageBusy: false,
    ...overrides,
  };
}

function tree(client: QueryClient, path: string, appActions: AppActions) {
  return (
    <QueryClientProvider client={client}>
      <AppActionsContext.Provider value={appActions}>
        <MemoryRouter initialEntries={[path]}>
          <Music />
        </MemoryRouter>
      </AppActionsContext.Provider>
    </QueryClientProvider>
  );
}

function renderMusic(client: QueryClient, path = "/music", appActions = actions()) {
  return render(tree(client, path, appActions));
}

async function settle(milliseconds = 30): Promise<void> {
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, milliseconds));
  });
}

beforeEach(() => {
  vi.spyOn(dataSource, "now").mockReturnValue(NOW);
  forgetMusicUpload(SCOPE);
  forgetMusicUpload(musicScope(true, "demo"));
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  forgetMusicUpload(SCOPE);
  forgetMusicUpload(musicScope(true, "demo"));
});

describe("automatic On watch read", () => {
  it("does not read a fresh snapshot", async () => {
    const openSync = vi.fn();
    renderMusic(
      makeClient({ library: library(FRESH), status: musicStatus(FRESH) }),
      "/music",
      actions({ openSync }),
    );

    await settle();
    expect(openSync).not.toHaveBeenCalled();
  });

  it("starts exactly one music-only read for a stale snapshot", async () => {
    const openSync = vi.fn();
    renderMusic(
      makeClient({ library: library(STALE), status: musicStatus(STALE) }),
      "/music",
      actions({ openSync }),
    );

    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));
    expect(openSync).toHaveBeenCalledWith(["music"], { background: true });
    await settle();
    expect(openSync).toHaveBeenCalledTimes(1);
  });

  it("keeps the saved list visible with a small refreshing status while the read runs", async () => {
    const openSync = vi.fn();
    const client = makeClient({ library: library(STALE), status: musicStatus(STALE) });

    function AutoBusyMusic() {
      const [busy, setBusy] = useState(false);
      return tree(
        client,
        "/music",
        actions({
          openSync: (areas, options) => {
            openSync(areas, options);
            setBusy(true);
          },
          syncBusy: busy,
        }),
      );
    }

    render(<AutoBusyMusic />);

    await waitFor(() => expect(openSync).toHaveBeenCalledWith(["music"], { background: true }));
    expect(await screen.findByText("Refreshing from watch…")).toBeTruthy();
    expect(screen.getByText("Glass Harbour")).toBeTruthy();
  });

  it("reads when an upload has not been reflected by a later music read", async () => {
    const openSync = vi.fn();
    rememberMusicUpload(SCOPE, { uploadedAt: NOW_MS - 1_000, kind: "upload" });

    renderMusic(
      makeClient({ library: library(FRESH), status: musicStatus(FRESH) }),
      "/music",
      actions({ openSync }),
    );

    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));
    expect(openSync).toHaveBeenCalledWith(["music"], { background: true });
    expect(screen.getByText("Glass Harbour")).toBeTruthy();
    expect(screen.getByText(/predates the last upload/)).toBeTruthy();
  });

  it("reads when a delete has not been reflected by a later music read", async () => {
    const openSync = vi.fn();
    rememberMusicUpload(SCOPE, {
      uploadedAt: NOW_MS - 1_000,
      kind: "delete",
      removedTrackIds: [0],
      removedPlaylistIds: [],
    });

    renderMusic(
      makeClient({ library: library(FRESH), status: musicStatus(FRESH) }),
      "/music",
      actions({ openSync }),
    );

    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));
    expect(screen.getByText(/reflects your last delete locally/)).toBeTruthy();
  });

  it("waits while the watch is busy and tries once when it is free", async () => {
    const openSync = vi.fn();
    const client = makeClient({ library: library(STALE), status: musicStatus(STALE) });
    const view = renderMusic(client, "/music", actions({ openSync, syncBusy: true }));

    await settle();
    expect(openSync).not.toHaveBeenCalled();

    view.rerender(tree(client, "/music", actions({ openSync, syncBusy: false })));
    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));

    // The operation it waited for is done; a busy render in between must not add another attempt.
    view.rerender(tree(client, "/music", actions({ openSync, syncBusy: true })));
    view.rerender(tree(client, "/music", actions({ openSync, syncBusy: false })));
    await settle();
    expect(openSync).toHaveBeenCalledTimes(1);
  });

  it("is eligible in the simulator without a live paired link", async () => {
    const openSync = vi.fn();
    const client = makeClient({
      library: library(STALE),
      status: musicStatus(STALE),
      demo: DEMO_ON,
      connection: { ...LINK, phase: "disconnected", deviceId: null, pairing: "unpaired" },
    });

    renderMusic(client, "/music", actions({ openSync }));

    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));
    expect(openSync).toHaveBeenCalledWith(["music"], { background: true });
  });

  it("keeps the list and the stale warning after a failure and does not retry", async () => {
    const openSync = vi.fn();
    const client = makeClient({ library: library(STALE), status: musicStatus(STALE) });
    const view = renderMusic(client, "/music", actions({ openSync }));

    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));

    view.rerender(tree(client, "/music", actions({ openSync, syncBusy: true })));
    act(() => {
      client.setQueryData(keys.syncStatus, [
        musicStatus(STALE, {
          outcome: "error",
          finishedAt: NOW,
          message: "the watch closed the connection",
        }),
      ]);
    });
    view.rerender(tree(client, "/music", actions({ openSync, syncBusy: false })));

    await settle();
    expect(openSync).toHaveBeenCalledTimes(1);
    expect(screen.getByText("Glass Harbour")).toBeTruthy();
    expect(screen.getByText("The last music read failed.")).toBeTruthy();
    expect(screen.getByText(/the watch closed the connection/)).toBeTruthy();
  });

  it("does not pile up reads during rapid tab switching while a read runs", async () => {
    const openSync = vi.fn();
    const client = makeClient({ library: library(STALE), status: musicStatus(STALE) });
    const view = renderMusic(client, "/music?tab=files", actions({ openSync }));

    await settle();
    expect(openSync).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("tab", { name: "On watch" }));
    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));

    view.rerender(tree(client, "/music?tab=files", actions({ openSync, syncBusy: true })));
    fireEvent.click(screen.getByRole("tab", { name: "On watch" }));
    fireEvent.click(screen.getByRole("tab", { name: "Files" }));
    fireEvent.click(screen.getByRole("tab", { name: "On watch" }));
    await settle();
    expect(openSync).toHaveBeenCalledTimes(1);

    // The run that made the tab wait finished and refreshed the snapshot: no deferred second read.
    act(() => {
      client.setQueryData(keys.music, library(FRESH));
      client.setQueryData(keys.syncStatus, [musicStatus(FRESH)]);
    });
    view.rerender(tree(client, "/music?tab=files", actions({ openSync, syncBusy: false })));
    fireEvent.click(screen.getByRole("tab", { name: "On watch" }));
    await settle();
    expect(openSync).toHaveBeenCalledTimes(1);
  });

  it("resets the visit when the selected watch changes", async () => {
    const openSync = vi.fn();
    const client = makeClient({ library: library(FRESH), status: musicStatus(FRESH) });
    const view = renderMusic(client, "/music", actions({ openSync }));

    await settle();
    expect(openSync).not.toHaveBeenCalled();

    act(() => {
      client.setQueryData(keys.connection, {
        ...LINK,
        deviceId: "11:22:33:44:55:66",
        deviceName: "HUAWEI WATCH FIT 4-SECOND",
      });
      client.setQueryData(keys.music, library(STALE));
      client.setQueryData(keys.syncStatus, [musicStatus(STALE)]);
    });
    view.rerender(tree(client, "/music", actions({ openSync })));

    await waitFor(() => expect(openSync).toHaveBeenCalledTimes(1));
    expect(openSync).toHaveBeenCalledWith(["music"], { background: true });
  });

  it("never reads automatically on another Music tab", async () => {
    const openSync = vi.fn();
    renderMusic(
      makeClient({ library: library(STALE), status: musicStatus(STALE) }),
      "/music?tab=files",
      actions({ openSync }),
    );

    await settle();
    for (const label of ["YouTube & Music", "Spotify", "Transfers", "Files"]) {
      fireEvent.click(screen.getByRole("tab", { name: label }));
      await settle(5);
    }
    expect(openSync).not.toHaveBeenCalled();
  });

  it("offers a manual music refresh that runs the same music-only read", async () => {
    const openSync = vi.fn();
    renderMusic(
      makeClient({ library: library(FRESH), status: musicStatus(FRESH) }),
      "/music",
      actions({ openSync }),
    );

    await settle();
    expect(openSync).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Refresh music from watch" }));
    expect(openSync).toHaveBeenCalledTimes(1);
    expect(openSync).toHaveBeenCalledWith(["music"]);
  });
});
