// @vitest-environment jsdom

/**
 * Dropping a link on the real Music screen.
 *
 * The screen routes the link, mounts the target panel on first visit, prefills and focuses its field
 * without reading anything, and preserves a loaded result. A drop while that panel is reading is
 * refused at that moment and never replayed, so the old result cannot sit beside a new URL.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
import { dataSource } from "../data";
import type {
  AreaSyncStatus,
  ConnectionSnapshot,
  DemoStatus,
  MusicLibrary,
  SpotifyResolveResult,
  SpotifyToolStatus,
  SpotifyTrack,
  YoutubeToolStatus,
} from "../data/types";
import { keys } from "../lib/keys";
import Music from "./Music";
import { DROP_BUSY_MESSAGE, DROP_UNSUPPORTED_MESSAGE } from "./music/link-drop";

const NOW = "2026-11-22T17:00:00+01:00";

const SPOTIFY_URL = "https://open.spotify.com/playlist/4uLU6hMCjMI75M1A2tKUQC";
const SPOTIFY_OTHER_URL =
  "https://open.spotify.com/playlist/5uLU6hMCjMI75M1A2tKUQD";
const YOUTUBE_URL = "https://www.youtube.com/playlist?list=PLdemoPlaylist00000000000000000001";
const APPLE_MUSIC_URL =
  "https://music.apple.com/us/playlist/example-apple-music-playlist/pl.demoAppleMusic0000000000000001";

const LIBRARY: MusicLibrary = {
  tracks: [],
  playlists: [],
  formats: ["mp3", "aac"],
  maxTracks: 200,
  availableSpaceMb: 4_096,
  frameCount: 0,
  synced: true,
  readAt: NOW,
};

const MUSIC_STATUS: AreaSyncStatus = {
  area: "music",
  label: "Music",
  finishedAt: NOW,
  outcome: "ok",
  records: 0,
  message: null,
  lastOkAt: NOW,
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

function tool(path: string, version: string) {
  return { found: true, path, version, problem: null };
}

const SPOTIFY_TOOLS: SpotifyToolStatus = {
  spotdl: tool("/opt/homebrew/bin/spotdl", "4.2.11"),
  ytDlp: tool("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
  ffmpeg: tool("/opt/homebrew/bin/ffmpeg", "8.0.1"),
  noticeAccepted: true,
};

const YOUTUBE_TOOLS: YoutubeToolStatus = {
  ytDlp: tool("/opt/homebrew/bin/yt-dlp", "2026.11.23"),
  ffmpeg: tool("/opt/homebrew/bin/ffmpeg", "8.0.1"),
  noticeAccepted: true,
};

const SPOTIFY_TRACK: SpotifyTrack = {
  spotifyId: "demoSpotifyTrack000001",
  title: "Existing Song",
  artists: ["Demo Artist"],
  durationSeconds: 200,
  album: "Example Album",
  match: {
    videoId: "demoTrack01",
    title: "Existing Song",
    durationSeconds: 200,
  },
  durationMismatch: false,
  inLibrary: false,
  imageUrl: null,
};

const RESOLVED: SpotifyResolveResult = {
  kind: "playlist",
  spotifyId: "demoSpotifyPlaylist001",
  title: "Existing Spotify Playlist",
  items: [SPOTIFY_TRACK],
  unmatchedCount: 0,
};

function transfer(uri: string): {
  types: string[];
  files: { length: number };
  getData: (type: string) => string;
} {
  return {
    types: ["text/uri-list"],
    files: { length: 0 },
    getData: (type) => (type === "text/uri-list" ? uri : ""),
  };
}

function LocationProbe() {
  const location = useLocation();
  return <output data-testid="location">{location.search}</output>;
}

function makeClient(prepare?: (client: QueryClient) => void): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.music, LIBRARY);
  client.setQueryData(keys.syncStatus, [MUSIC_STATUS]);
  client.setQueryData(keys.connection, LINK);
  client.setQueryData(keys.demo, DEMO_OFF);
  client.setQueryData(keys.youtubeToolStatus, YOUTUBE_TOOLS);
  client.setQueryData(keys.spotifyToolStatus, SPOTIFY_TOOLS);
  client.setQueryData(keys.appleMusicToolStatus, YOUTUBE_TOOLS);
  prepare?.(client);
  return client;
}

function renderMusic(client: QueryClient, path = "/music") {
  return render(
    <QueryClientProvider client={client}>
      <AppActionsContext.Provider
        value={{ openSync: () => {}, syncBusy: false, uploadBusy: false, manageBusy: false }}
      >
        <MemoryRouter initialEntries={[path]}>
          <Music />
          <LocationProbe />
        </MemoryRouter>
      </AppActionsContext.Provider>
    </QueryClientProvider>,
  );
}

function selectedTab(): string | null {
  return screen.getByRole("tab", { selected: true }).getAttribute("id");
}

beforeEach(() => {
  vi.spyOn(dataSource, "now").mockReturnValue(NOW);
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Music link drops", () => {
  it("prefills, focuses and activates Spotify without reading or losing query state", async () => {
    const resolve = vi.spyOn(dataSource, "spotifyResolve");
    const openSync = vi.fn();
    const client = makeClient();
    render(
      <QueryClientProvider client={client}>
        <AppActionsContext.Provider
          value={{ openSync, syncBusy: false, uploadBusy: false, manageBusy: false }}
        >
          <MemoryRouter initialEntries={["/music?tab=library&keep=yes"]}>
            <Music />
            <LocationProbe />
          </MemoryRouter>
        </AppActionsContext.Provider>
      </QueryClientProvider>,
    );

    fireEvent.drop(screen.getByTestId("music-link-drop"), {
      dataTransfer: transfer(SPOTIFY_URL),
    });

    const input = (await screen.findByLabelText(
      "Spotify playlist, album or track link",
    )) as HTMLInputElement;
    expect(selectedTab()).toBe("music-tab-spotify");
    expect(input.value).toBe(SPOTIFY_URL);
    expect(document.activeElement).toBe(input);
    expect(screen.getByText(/Spotify link ready/)).toBeTruthy();
    expect(screen.getByTestId("location").textContent).toContain("tab=spotify");
    expect(screen.getByTestId("location").textContent).toContain("keep=yes");
    expect(resolve).not.toHaveBeenCalled();
    expect(openSync).not.toHaveBeenCalled();

    // Ordinary typing still reaches the field; the drop did not install a global paste/key guard.
    fireEvent.change(input, { target: { value: SPOTIFY_OTHER_URL } });
    expect(input.value).toBe(SPOTIFY_OTHER_URL);
    expect(selectedTab()).toBe("music-tab-spotify");
  });

  it.each([
    {
      tab: "music-tab-youtube",
      label: "Playlist or video link",
      url: YOUTUBE_URL,
    },
    {
      tab: "music-tab-apple-music",
      label: "Apple Music playlist or album link",
      url: APPLE_MUSIC_URL,
    },
  ])("routes and focuses the $tab field", async ({ tab, label, url }) => {
    renderMusic(makeClient());

    fireEvent.drop(screen.getByTestId("music-link-drop"), {
      dataTransfer: transfer(url),
    });

    const input = (await screen.findByLabelText(label)) as HTMLInputElement;
    expect(selectedTab()).toBe(tab);
    expect(input.value).toBe(url);
    expect(document.activeElement).toBe(input);
  });

  it("refuses an unsupported drop without changing tabs or reading", async () => {
    const resolve = vi.spyOn(dataSource, "spotifyResolve");
    renderMusic(makeClient(), "/music?tab=library&keep=yes");

    fireEvent.drop(screen.getByTestId("music-link-drop"), {
      dataTransfer: transfer("https://example.com/not-a-music-link"),
    });

    expect(screen.getByRole("alert").textContent).toContain(DROP_UNSUPPORTED_MESSAGE);
    expect(selectedTab()).toBe("music-tab-library");
    expect(screen.getByTestId("location").textContent).toContain("tab=library");
    expect(screen.getByTestId("location").textContent).toContain("keep=yes");
    expect(resolve).not.toHaveBeenCalled();
  });

  it("clears stale validation but keeps the already loaded result", async () => {
    const resolve = vi.spyOn(dataSource, "spotifyResolve");
    renderMusic(
      makeClient((client) => client.setQueryData(keys.spotifyResolve, RESOLVED)),
      "/music?tab=spotify",
    );

    const input = screen.getByLabelText(
      "Spotify playlist, album or track link",
    ) as HTMLInputElement;
    expect(screen.getByText("Existing Spotify Playlist")).toBeTruthy();

    fireEvent.change(input, { target: { value: "not a link" } });
    fireEvent.click(screen.getByRole("button", { name: "Load" }));
    expect(screen.getByRole("alert").textContent).toContain(
      "Paste a public Spotify playlist, album or track link.",
    );

    fireEvent.drop(screen.getByTestId("music-link-drop"), {
      dataTransfer: transfer(SPOTIFY_URL),
    });

    expect(input.value).toBe(SPOTIFY_URL);
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText("Existing Spotify Playlist")).toBeTruthy();
    expect(resolve).not.toHaveBeenCalled();
  });

  it("does not replace the URL of a read already in progress or replay the drop", async () => {
    let finishRead: ((value: SpotifyResolveResult) => void) | null = null;
    const resolve = vi.spyOn(dataSource, "spotifyResolve").mockReturnValue(
      new Promise((done) => {
        finishRead = done;
      }),
    );
    renderMusic(makeClient(), "/music?tab=spotify");

    const input = screen.getByLabelText(
      "Spotify playlist, album or track link",
    ) as HTMLInputElement;
    fireEvent.change(input, { target: { value: SPOTIFY_URL } });
    fireEvent.click(screen.getByRole("button", { name: "Load" }));
    await screen.findByRole("button", { name: "Cancel the Spotify read" });
    expect(resolve).toHaveBeenCalledWith(SPOTIFY_URL, expect.any(Function));

    fireEvent.drop(screen.getByTestId("music-link-drop"), {
      dataTransfer: transfer(SPOTIFY_OTHER_URL),
    });

    expect(input.value).toBe(SPOTIFY_URL);
    expect(screen.getByRole("alert").textContent).toContain(DROP_BUSY_MESSAGE);

    await act(async () => {
      finishRead?.(RESOLVED);
    });

    await waitFor(() => expect(screen.getByText("Existing Spotify Playlist")).toBeTruthy());
    expect(input.value).toBe(SPOTIFY_URL);
    expect(input.value).not.toBe(SPOTIFY_OTHER_URL);
  });
});
