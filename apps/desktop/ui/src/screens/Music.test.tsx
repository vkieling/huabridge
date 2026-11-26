/**
 * The Music screen: the stored list, the refresh affordance, the source tabs and their states.
 *
 * Rendered to static markup with the query caches pre-filled, like `Settings.test.tsx`, so the
 * assertions are about what the screen offers rather than about the mock's latency.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import type {
  AreaSyncStatus,
  ConnectionSnapshot,
  DemoStatus,
  MusicLibrary,
  MusicUploadResult,
  SpotifyToolStatus,
  YoutubeToolStatus,
} from "../data/types";
import { keys } from "../lib/keys";
import { musicQueue, resetMusicQueueForTests } from "../lib/music-queue";
import type { TransferItem } from "../lib/transfer-queue";
import Music from "./Music";
import { formatSpace } from "./music/MusicLibrary";
import { MusicTabs } from "./music/Tabs";
import UploadStatus from "./music/UploadStatus";

const LIBRARY: MusicLibrary = {
  tracks: [
    { index: 0, title: "Glass Harbour", artist: "Neon Ferry", file: "glass_harbour.mp3" },
    { index: 1, title: "Low Tide", artist: "Neon Ferry", file: "low_tide.mp3" },
  ],
  playlists: [{ id: 1, name: "Morning", tracks: 2 }],
  formats: ["mp3", "wav", "aac", "sbc"],
  maxTracks: 200,
  availableSpaceMb: 4_198,
  frameCount: 2,
  synced: true,
  readAt: "2026-11-22T16:38:00+01:00",
};

const EMPTY_LIBRARY: MusicLibrary = {
  ...LIBRARY,
  tracks: [],
  playlists: [],
  formats: [],
  maxTracks: null,
  availableSpaceMb: null,
  frameCount: 0,
  synced: false,
  readAt: "",
};

const OK: AreaSyncStatus = {
  area: "music",
  label: "Music",
  finishedAt: "2026-11-22T16:38:00+01:00",
  outcome: "ok",
  records: 2,
  message: null,
  lastOkAt: "2026-11-22T16:38:00+01:00",
};

const FAILED: AreaSyncStatus = {
  ...OK,
  outcome: "error",
  records: 0,
  message: "the watch closed the connection",
};

const SKIPPED: AreaSyncStatus = {
  ...OK,
  outcome: "skipped",
  records: 0,
  message: "service 0x25/0x10",
};

/** A dead link or a cancelled run: skipped without attempting the area. */
const NOT_READ: AreaSyncStatus = {
  ...OK,
  outcome: "skipped",
  records: 0,
  message: "Not read: the watch did not accept a connection.",
  notRead: true,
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

const SPOTIFY_TOOLS: SpotifyToolStatus = {
  spotdl: { found: true, path: "/opt/homebrew/bin/spotdl", version: "4.2.11", problem: null },
  ytDlp: { found: true, path: "/opt/homebrew/bin/yt-dlp", version: "2026.11.23", problem: null },
  ffmpeg: { found: true, path: "/opt/homebrew/bin/ffmpeg", version: "8.0.1", problem: null },
  noticeAccepted: true,
};

function withSpotifyTools(client: QueryClient) {
  client.setQueryData(keys.spotifyToolStatus, SPOTIFY_TOOLS);
}

const APPLE_MUSIC_TOOLS: YoutubeToolStatus = {
  ytDlp: { found: true, path: "/opt/homebrew/bin/yt-dlp", version: "2026.11.23", problem: null },
  ffmpeg: { found: true, path: "/opt/homebrew/bin/ffmpeg", version: "8.0.1", problem: null },
  noticeAccepted: true,
};

function withAppleMusicTools(client: QueryClient) {
  client.setQueryData(keys.appleMusicToolStatus, APPLE_MUSIC_TOOLS);
}

const UPLOAD_RESULT: MusicUploadResult = {
  fileName: "demo.mp3",
  title: "Demo",
  artist: "Example",
  fileId: 1,
  songIndex: 1,
  metadataSent: true,
  watchFileName: null,
  bytesSent: 100,
};

function render(
  library: MusicLibrary,
  status: AreaSyncStatus[] = [OK],
  prepare?: (client: QueryClient) => void,
  path = "/music",
  syncBusy = false,
): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.music, library);
  client.setQueryData(keys.syncStatus, status);
  client.setQueryData(keys.connection, LINK);
  client.setQueryData(keys.demo, DEMO_OFF);
  prepare?.(client);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <AppActionsContext.Provider value={{ openSync: () => {}, syncBusy, uploadBusy: false, manageBusy: false }}>
        <MemoryRouter initialEntries={[path]}>
          <Music />
        </MemoryRouter>
      </AppActionsContext.Provider>
    </QueryClientProvider>,
  );
}

describe("Music screen", () => {
  afterEach(async () => {
    await musicQueue.whenIdle();
    resetMusicQueueForTests();
  });

  it("lists the playlists, tracks and accepted formats", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain("Morning");
    expect(markup).toContain("Glass Harbour");
    expect(markup).toContain("Neon Ferry");
    expect(markup).toContain("glass_harbour.mp3");
    expect(markup).toContain("MP3");
    expect(markup).toContain("2 tracks");
    expect(markup).toContain("4.1 GB");
  });

  it("summarises the snapshot with the useful stats and a short subtitle", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain("Music stored on your watch");
    expect(markup).toContain("Tracks");
    expect(markup).toContain("of 200 accepted");
    expect(markup).toContain("Playlists");
    expect(markup).toContain("Stored lists");
    expect(markup).toContain("Free space");
    expect(markup).toContain("Reported by the watch");
    expect(markup).toContain("Accepted formats");
  });

  it("defaults to the On watch tab and exposes every source as an accessible tab", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain('role="tablist"');
    expect(markup).toMatch(/id="music-tab-library"[^>]*aria-selected="true"/);
    for (const tab of ["files", "pocket-casts", "youtube", "spotify", "apple-music", "transfers"]) {
      expect(markup).toMatch(new RegExp(`id="music-tab-${tab}"[^>]*aria-selected="false"`));
    }
    for (const tab of ["library", "files", "pocket-casts", "youtube", "spotify", "apple-music", "transfers"]) {
      expect(markup).toContain(`id="music-panel-${tab}"`);
      expect(markup).toContain(`data-icon="${tab}"`);
    }
    expect(markup).toContain("On watch");
    expect(markup).toContain("Files");
    expect(markup).toContain("Pocket Casts");
    expect(markup).toContain("YouTube &amp; Music");
    expect(markup).toContain("Apple Music");
    expect(markup).toContain("Transfers");
    expect(markup).not.toContain("Add music");
    expect(markup).not.toContain("Music sources");
    expect(markup).toContain("Glass Harbour");
    expect(markup).toMatch(/id="music-panel-files"[^>]*hidden/);
    expect(markup.match(/class="music-tab-panel"/g)?.length).toBe(7);
  });

  it("keeps every tab icon decorative and the labels as text", () => {
    const markup = render(LIBRARY);

    expect(markup.match(/class="tab-icon"[^>]*aria-hidden="true"/g)?.length).toBe(7);
    expect(markup).not.toMatch(/class="tab-icon"[^>]*aria-label/);
    expect(markup).toContain(">On watch</span>");
    expect(markup).toContain(">Files</span>");
    expect(markup).toContain(">Pocket Casts</span>");
    expect(markup).toContain(">YouTube &amp; Music</span>");
    expect(markup).toContain(">Spotify</span>");
    expect(markup).toContain(">Apple Music</span>");
    expect(markup).toContain(">Transfers</span>");
  });

  it("opens Spotify as an available source tab", () => {
    const defaultMarkup = render(LIBRARY);
    expect(defaultMarkup).not.toMatch(/id="music-tab-spotify"[^>]*aria-disabled="true"/);
    expect(defaultMarkup).not.toMatch(/id="music-tab-spotify"[^>]*title="Coming later"/);

    const viaUrl = render(LIBRARY, [OK], withSpotifyTools, "/music?tab=spotify");
    expect(viaUrl).toMatch(/id="music-tab-spotify"[^>]*aria-selected="true"/);
    expect(viaUrl).toContain("Spotify playlist, album or track link");
    expect(viaUrl).toContain("spotDL");
  });

  it("opens Apple Music as an available source tab", () => {
    const defaultMarkup = render(LIBRARY);
    expect(defaultMarkup).not.toMatch(/id="music-tab-apple-music"[^>]*aria-disabled="true"/);
    expect(defaultMarkup).not.toMatch(/id="music-tab-apple-music"[^>]*title="Coming later"/);

    const viaUrl = render(LIBRARY, [OK], withAppleMusicTools, "/music?tab=apple-music");
    expect(viaUrl).toMatch(/id="music-tab-apple-music"[^>]*aria-selected="true"/);
    expect(viaUrl).toContain("Apple Music playlist or album link");
    expect(viaUrl).toContain("DRM-protected");
  });

  it("opens Files directly and no longer renders the Add music source rail", () => {
    const markup = render(LIBRARY, [OK], undefined, "/music?tab=files");

    expect(markup).toMatch(/id="music-tab-files"[^>]*aria-selected="true"/);
    expect(markup).not.toMatch(/id="music-panel-files"[^>]*hidden/);
    expect(markup).toContain("An audio file already on this Mac.");
    expect(markup).toContain("Choose a file");
    expect(markup).not.toContain("Music sources");
    expect(markup).not.toContain('class="rail-item source-item"');
  });

  it("maps legacy ?tab=add links to the source tab", () => {
    const files = render(LIBRARY, [OK], undefined, "/music?tab=add&source=files");
    expect(files).toMatch(/id="music-tab-files"[^>]*aria-selected="true"/);
    expect(files).toContain("Choose a file");

    const defaulted = render(LIBRARY, [OK], undefined, "/music?tab=add");
    expect(defaulted).toMatch(/id="music-tab-files"[^>]*aria-selected="true"/);

    const youtube = render(LIBRARY, [OK], undefined, "/music?tab=add&source=youtube");
    expect(youtube).toMatch(/id="music-tab-youtube"[^>]*aria-selected="true"/);

    const spotify = render(LIBRARY, [OK], withSpotifyTools, "/music?tab=add&source=spotify");
    expect(spotify).toMatch(/id="music-tab-spotify"[^>]*aria-selected="true"/);
    expect(spotify).toContain("Spotify playlist, album or track link");
  });

  it("opens Pocket Casts on its one-time network notice", () => {
    const markup = render(
      LIBRARY,
      [OK],
      (client) =>
        client.setQueryData(keys.providerStatus("pocket-casts"), {
          provider: "pocket-casts",
          label: "Pocket Casts",
          available: true,
          demo: false,
          consentAccepted: false,
          signedIn: false,
          displayName: null,
          note: null,
        }),
      "/music?tab=add&source=pocket-casts",
    );

    expect(markup).toMatch(/id="music-tab-pocket-casts"[^>]*aria-selected="true"/);
    expect(markup).toContain("Pocket Casts needs network access");
    expect(markup).toContain("api.pocketcasts.com");
    expect(markup).toContain("I understand, enable Pocket Casts");
    expect(markup).not.toContain("Password");
  });

  it("shows the active count and a one-line upload status that links to Transfers", async () => {
    musicQueue.enqueue([
      {
        id: "music-status-test",
        label: "demo.mp3",
        bytes: 100,
        scope: "live:AA:BB:CC:DD:EE:FF",
        run: async () => UPLOAD_RESULT,
      },
    ]);

    const markup = render(LIBRARY);

    expect(markup).toContain("Transfers · 1");
    expect(markup).toContain("Sending 1 of 1");
    expect(markup).toContain('aria-live="polite"');
    expect(markup).toContain('href="/music?tab=transfers"');
    expect(markup).toContain("View Transfers");
  });

  it("does not repeat the status line on Transfers, where the queue shows progress", async () => {
    musicQueue.enqueue([
      {
        id: "music-transfers-status-test",
        label: "demo.mp3",
        bytes: 100,
        scope: "live:AA:BB:CC:DD:EE:FF",
        run: async () => UPLOAD_RESULT,
      },
    ]);

    const markup = render(LIBRARY, [OK], undefined, "/music?tab=transfers");

    expect(markup).toMatch(/id="music-tab-transfers"[^>]*aria-selected="true"/);
    expect(markup).toContain("Transfers · 1");
    expect(markup).toContain("Transfer queue");
    expect(markup).not.toContain("View Transfers");
    expect(markup).not.toContain("Sending 1 of 1");
  });

  it("still offers Files before the library has been read and explains the missing checks", () => {
    const markup = render(EMPTY_LIBRARY, [], undefined, "/music?tab=files");

    expect(markup).toContain("Choose a file");
    expect(markup).toContain("Sync the watch&#x27;s music before uploading");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("says an unsupported watch cannot accept an upload in Files", () => {
    const markup = render(EMPTY_LIBRARY, [SKIPPED], undefined, "/music?tab=files");

    expect(markup).toContain("cannot accept music uploads");
    expect(markup).toContain("does not advertise music storage");
  });

  it("blocks adding while the shell's sync is busy", () => {
    const markup = render(LIBRARY, [OK], undefined, "/music?tab=files", true);

    expect(markup).toContain("A sync or another watch operation is running");
    expect(markup).toContain("Uploads wait until it finishes");
  });

  it("points the YouTube download states at their tab", () => {
    const markup = render(LIBRARY, [OK], undefined, "/music?youtube=notice");

    expect(markup).toMatch(/id="music-tab-youtube"[^>]*aria-selected="true"/);
    expect(markup).not.toMatch(/id="music-panel-youtube"[^>]*hidden/);
  });

  it("does not display the protocol page count or the phone-library footer", () => {
    const markup = render({ ...LIBRARY, frameCount: 7 });

    expect(markup).not.toContain("This is the watch");
    expect(markup).not.toContain("never read");
    expect(markup).not.toContain("Track pages");
    expect(markup).not.toContain("Announced frame count");
    expect(markup).not.toContain("pages announced");
    expect(markup).not.toContain(">7<");
  });

  it("shows the read time and a manual refresh control for music", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain("Read ");
    expect(markup).toContain('aria-label="Refresh music from watch"');
    expect(markup).toContain(">Refresh</button>");
    expect(markup).not.toContain("The last music read failed");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("points to the standard Sync now when the music area has not been read", () => {
    const markup = render(EMPTY_LIBRARY, []);

    expect(markup).toContain("Music has not been read");
    expect(markup).toContain("including music when Music is selected");
    expect(markup).toContain('aria-label="Refresh music from watch"');
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("says the watch is empty only when a successful read returned no tracks", () => {
    const empty = { ...LIBRARY, tracks: [], playlists: [], frameCount: 0 };
    const markup = render(empty, [OK]);

    expect(markup).toContain("No tracks on the watch");
    expect(markup).toContain("No playlists");
    expect(markup).not.toContain("Music has not been read");
    expect(markup).not.toContain("No tracks in the snapshot");
  });

  it("calls a cached empty list a snapshot, not a confirmed empty watch", () => {
    const empty = { ...LIBRARY, tracks: [], playlists: [], frameCount: 0 };
    const markup = render(empty, []);

    expect(markup).toContain("No tracks in this snapshot");
    expect(markup).toContain("No successful music read is recorded");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("keeps the prior snapshot and calls it stale when the last read failed", () => {
    const markup = render(LIBRARY, [FAILED]);

    expect(markup).toContain("The last music read failed");
    expect(markup).toContain("the watch closed the connection");
    expect(markup).toContain("Glass Harbour");
    expect(markup).toContain("Use Sync now in the top bar to try again");
    expect(markup).toContain('aria-label="Refresh music from watch"');
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("keeps the snapshot when a background music refetch failed", () => {
    const markup = render(LIBRARY, [OK], (client) => {
      const query = client.getQueryCache().find({ queryKey: keys.music, exact: true });
      query?.setState({
        status: "error",
        error: new Error("the watch closed the connection"),
      });
    });

    expect(markup).toContain("The saved music list could not be reloaded");
    expect(markup).toContain("the watch closed the connection");
    expect(markup).toContain("last read succeeded and only reloading");
    expect(markup).toContain("Glass Harbour");
    expect(markup).toContain("Read ");
    expect(markup).not.toContain("The last music read failed");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("calls skipped music unsupported instead of asking for another sync", () => {
    const markup = render(EMPTY_LIBRARY, [SKIPPED]);

    expect(markup).toContain("Music is not supported on this watch");
    expect(markup).toContain("does not advertise music storage");
    expect(markup).toContain("Repeating Sync now will not change that");
    expect(markup).not.toContain("Music has not been read");
    expect(markup).not.toContain("including music when Music is selected");
    expect(markup).toContain('aria-label="Refresh music from watch"');
    expect(markup).toMatch(/aria-label="Refresh music from watch"[^>]*disabled=""/);
  });

  it("keeps a saved snapshot when the last sync skipped music", () => {
    const markup = render(LIBRARY, [SKIPPED]);

    expect(markup).toContain("Music is not supported on this watch");
    expect(markup).toContain("Showing the saved snapshot from");
    expect(markup).toContain("Glass Harbour");
    expect(markup).not.toContain("The last music read failed");
    expect(markup).not.toContain("Use Sync now in the top bar to try again");
  });

  it("does not call an area the dead link skipped unsupported", () => {
    const markup = render(LIBRARY, [NOT_READ]);

    // The saved list from an earlier successful read is still shown.
    expect(markup).toContain("Glass Harbour");
    expect(markup).not.toContain("Music is not supported on this watch");
    expect(markup).not.toContain("Repeating Sync now will not change that");
    // A dead link is worth retrying, unlike a missing capability.
    expect(markup).toContain("Not read: the watch did not accept a connection.");
  });

  it("does not call a failed first read an empty watch", () => {
    const markup = render(EMPTY_LIBRARY, [FAILED]);

    expect(markup).toContain("The music read failed");
    expect(markup).toContain("unknown rather than empty");
    expect(markup).toContain("Use Sync now in the top bar to try again");
    expect(markup).toContain('aria-label="Refresh music from watch"');
    expect(markup).not.toContain("Music has not been read");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("says a capped track list is part of the library without quoting protocol caps", () => {
    const markup = render({ ...LIBRARY, tracks: [], playlists: [], incomplete: true }, [OK]);

    expect(markup).toContain("Showing part of the library");
    expect(markup).not.toContain("250");
    expect(markup).not.toContain("2000");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("offers a checkbox per row and a delete action after a successful read", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain('aria-label="Select all tracks"');
    expect(markup).toContain('aria-label="Select all playlists"');
    expect(markup).toContain('aria-label="Select track Glass Harbour"');
    expect(markup).toContain('aria-label="Select playlist Morning"');
    expect(markup).toContain("Delete selected…");
    expect(markup).toContain("Select tracks or playlists to delete.");
  });

  it("does not let a partial or failed snapshot be selected for deletion", () => {
    const partial = render({ ...LIBRARY, incomplete: true }, [OK]);
    expect(partial).toContain("Selection is unavailable until");
    expect(partial).toMatch(/disabled=""[^>]*aria-label="Select all tracks"/);

    const failed = render(LIBRARY, [FAILED]);
    expect(failed).toContain("Selection is unavailable until");
    expect(failed).toMatch(/disabled=""[^>]*aria-label="Select all tracks"/);
    expect(failed).toMatch(/class="btn btn-danger btn-sm"[^>]*disabled=""/);
  });
});

describe("music upload status", () => {
  function item(overrides: Partial<TransferItem>): TransferItem {
    return {
      id: "a",
      label: "sample.mp3",
      bytes: 100,
      scope: "live:AA:BB:CC:DD:EE:FF",
      status: "running" as const,
      progress: null,
      result: null,
      error: null,
      cancelReason: null,
      stalePairing: false,
      startedAt: 0,
      finishedAt: null,
      ...overrides,
    };
  }

  it("adds the running-plus-waiting count to the Transfers tab label", () => {
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <MusicTabs value="files" onChange={() => {}} activeCount={2} />
      </MemoryRouter>,
    );

    expect(markup).toContain(">Transfers · 2</span>");
  });

  it("renders a polite one-line status with the transfer position and percentage", () => {
    const markup = renderToStaticMarkup(
      <MemoryRouter>
        <UploadStatus
          active={[
            item({
              progress: {
                stage: "transferring",
                sent: 40,
                total: 100,
                elapsedMs: 1_000,
                connection: 1,
                maxConnections: 1,
                fraction: 0.4,
              },
            }),
            item({ id: "b", status: "pending" }),
          ]}
          to="/music?tab=transfers"
        />
      </MemoryRouter>,
    );

    expect(markup).toContain("Sending 1 of 2 · 40%");
    expect(markup).toContain('aria-live="polite"');
    expect(markup).toContain('href="/music?tab=transfers"');
  });
});

describe("formatSpace", () => {
  it("formats megabytes as MB below a gigabyte and as GB above it", () => {
    expect(formatSpace(820)).toBe("820 MB");
    expect(formatSpace(1_434)).toBe("1.4 GB");
    expect(formatSpace(4_198)).toBe("4.1 GB");
    expect(formatSpace(1_024)).toBe("1.0 GB");
  });

  it("says so when the watch did not report free space", () => {
    expect(formatSpace(null)).toBe("Not reported");
  });
});
