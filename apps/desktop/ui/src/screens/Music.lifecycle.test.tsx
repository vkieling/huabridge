// @vitest-environment jsdom

/**
 * Music tab plumbing for the Pocket Casts source.
 *
 * The Pocket Casts lifecycle tests drive the panel directly. This one drives the real Music
 * tablist: a never-opened panel requests nothing, the first visit mounts and fetches it, a quick
 * return keeps the mounted rows and selection, and a return after the stale window revalidates only
 * the visible list.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
import { dataSource } from "../data";
import type {
  AreaSyncStatus,
  ConnectionSnapshot,
  DemoStatus,
  MusicLibrary,
  ProviderItem,
  ProviderStatus,
} from "../data/types";
import { keys } from "../lib/keys";
import Music from "./Music";
import { POCKET_CASTS_LIST_STALE_MS } from "./music/PocketCastsSource";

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
  readAt: "2026-11-22T16:38:00+01:00",
};

const OK: AreaSyncStatus = {
  area: "music",
  label: "Music",
  finishedAt: "2026-11-22T16:38:00+01:00",
  outcome: "ok",
  records: 1,
  message: null,
  lastOkAt: "2026-11-22T16:38:00+01:00",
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

const SIGNED_IN: ProviderStatus = {
  provider: "pocket-casts",
  label: "Pocket Casts",
  available: true,
  demo: false,
  consentAccepted: true,
  signedIn: true,
  displayName: null,
  note: null,
};

const EPISODE: ProviderItem = {
  id: "episode-a",
  title: "Episode A",
  artist: "Example Show",
  url: "https://publisher.example/audio/episode-a.mp3",
  durationSeconds: 60,
  sizeBytes: 780_000,
  format: "mp3",
  publishedAt: "2026-11-21T09:00:00Z",
  imageUrl: null,
  podcastId: null,
};

let upNext: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  upNext = vi.spyOn(dataSource, "providerUpNext").mockResolvedValue([EPISODE]);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function makeClient(): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.music, LIBRARY);
  client.setQueryData(keys.syncStatus, [OK]);
  client.setQueryData(keys.connection, LINK);
  client.setQueryData(keys.demo, DEMO_OFF);
  client.setQueryData(keys.providerStatus("pocket-casts"), SIGNED_IN);
  return client;
}

function renderMusic(client: QueryClient, path = "/music?tab=files") {
  return render(
    <QueryClientProvider client={client}>
      <AppActionsContext.Provider
        value={{ openSync: () => {}, syncBusy: false, uploadBusy: false, manageBusy: false }}
      >
        <MemoryRouter initialEntries={[path]}>
          <Music />
        </MemoryRouter>
      </AppActionsContext.Provider>
    </QueryClientProvider>,
  );
}

function upNextQuery(client: QueryClient) {
  return client.getQueryCache().find({
    queryKey: keys.providerList("pocket-casts", "up-next"),
    exact: true,
  });
}

describe("Music tab and Pocket Casts requests", () => {
  it("fetches on first visit, keeps the mounted selection, and revalidates only when stale", async () => {
    const client = makeClient();
    renderMusic(client);

    // The Files tab is open, so the Pocket Casts panel has never mounted.
    expect(screen.getByRole("tab", { name: "Pocket Casts" })).toBeTruthy();
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(upNext).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("tab", { name: "Pocket Casts" }));
    expect(await screen.findByText("Episode A")).toBeTruthy();
    expect(upNext).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByLabelText("Select Episode A"));
    expect((screen.getByLabelText("Select Episode A") as HTMLInputElement).checked).toBe(true);

    fireEvent.click(screen.getByRole("tab", { name: "On watch" }));
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(upNext).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole("tab", { name: "Pocket Casts" }));
    await new Promise((resolve) => setTimeout(resolve, 25));
    expect(upNext).toHaveBeenCalledTimes(1);
    expect((screen.getByLabelText("Select Episode A") as HTMLInputElement).checked).toBe(true);

    upNextQuery(client)?.setState({
      dataUpdatedAt: Date.now() - POCKET_CASTS_LIST_STALE_MS - 1,
    });

    fireEvent.click(screen.getByRole("tab", { name: "On watch" }));
    fireEvent.click(screen.getByRole("tab", { name: "Pocket Casts" }));

    await waitFor(() => expect(upNext).toHaveBeenCalledTimes(2));
    expect((screen.getByLabelText("Select Episode A") as HTMLInputElement).checked).toBe(true);
  });
});
