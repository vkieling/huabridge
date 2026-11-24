/**
 * The Music screen: the stored list, the refresh affordance and the three empty states.
 *
 * Rendered to static markup with the query caches pre-filled, like `Settings.test.tsx`, so the
 * assertions are about what the screen offers rather than about the mock's latency.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import type { AreaSyncStatus, ConnectionSnapshot, DemoStatus, MusicLibrary } from "../data/types";
import { keys } from "../lib/keys";
import Music from "./Music";
import { formatSpace } from "./music/MusicLibrary";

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

  it("defaults to the On watch tab and exposes an accessible tablist", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain('role="tablist"');
    expect(markup).toContain('role="tab"');
    expect(markup).toMatch(/id="music-tab-library"[^>]*aria-selected="true"/);
    expect(markup).toMatch(/id="music-tab-add"[^>]*aria-selected="false"/);
    expect(markup).toContain('id="music-panel-library"');
    expect(markup).toContain('role="tabpanel"');
    expect(markup).toContain("On watch");
    expect(markup).toContain("Add music");
    expect(markup).toContain("Glass Harbour");
    expect(markup).toMatch(/id="music-panel-add"[^>]*hidden/);
  });

  it("opens Add music from ?tab=add and lists two available sources and three placeholders", () => {
    const markup = render(LIBRARY, [OK], undefined, "/music?tab=add&source=files");

    expect(markup).toMatch(/id="music-tab-add"[^>]*aria-selected="true"/);
    expect(markup).toContain('id="music-panel-add"');
    expect(markup).toContain("Choose a file");
    expect(markup).toContain("Pocket Casts");
    expect(markup).toContain("Spotify");
    expect(markup).toContain("YouTube Music");
    expect(markup).toContain("Coming later");
    expect(markup).not.toContain("Coming soon");
    expect(markup.match(/aria-disabled="true"/g)?.length).toBe(3);
    expect(markup).toMatch(/id="music-panel-library"[^>]*hidden/);
    expect(markup).not.toMatch(/id="music-panel-add"[^>]*hidden/);
  });

  it("renders a coming-later source from ?source= with its reason", () => {
    const markup = render(LIBRARY, [OK], undefined, "/music?tab=add&source=spotify");

    expect(markup).toMatch(/id="music-tab-add"[^>]*aria-selected="true"/);
    expect(markup).toContain("DRM-protected and the developer terms forbid downloading");
    expect(markup).toContain("cannot put a Spotify track on the watch");
    expect(markup).toContain("Use Files meanwhile");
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

    expect(markup).toContain("Pocket Casts needs network access");
    expect(markup).toContain("api.pocketcasts.com");
    expect(markup).toContain("I understand, enable Pocket Casts");
    expect(markup).not.toContain("Password");
  });

  it("still offers Files before the library has been read and explains the missing checks", () => {
    const empty = {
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

    const markup = render(empty, [], undefined, "/music?tab=add");

    expect(markup).toContain("Choose a file");
    expect(markup).toContain("Sync the watch&#x27;s music before uploading");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("says an unsupported watch cannot accept an upload in Add music", () => {
    const unsupported = {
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

    const markup = render(unsupported, [SKIPPED], undefined, "/music?tab=add");

    expect(markup).toContain("cannot accept music uploads");
    expect(markup).toContain("does not advertise music storage");
  });

  it("blocks adding while the shell's sync is busy", () => {
    const markup = render(LIBRARY, [OK], undefined, "/music?tab=add", true);

    expect(markup).toContain("A sync or a music delete is running");
    expect(markup).toContain("Uploads wait until it finishes");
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

  it("shows the read time and leaves refreshing to the standard Sync now", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain("Read ");
    expect(markup).not.toContain('aria-label="Refresh music"');
    expect(markup).not.toContain("Refresh music");
    expect(markup).not.toContain("Sync music");
    expect(markup).not.toContain("The last music read failed");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("points to the standard Sync now when the music area has not been read", () => {
    const empty = {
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

    const markup = render(empty, []);

    expect(markup).toContain("Music has not been read");
    expect(markup).toContain("including music when Music is selected");
    expect(markup).not.toContain('aria-label="Refresh music"');
    expect(markup).not.toContain("Refresh music");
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
    expect(markup).not.toContain('aria-label="Refresh music"');
    expect(markup).not.toContain("Refresh music");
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
    const unsupported = {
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
    const markup = render(unsupported, [SKIPPED]);

    expect(markup).toContain("Music is not supported on this watch");
    expect(markup).toContain("does not advertise music storage");
    expect(markup).toContain("Repeating Sync now will not change that");
    expect(markup).not.toContain("Music has not been read");
    expect(markup).not.toContain("including music when Music is selected");
    expect(markup).not.toContain('aria-label="Refresh music"');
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
    const markup = render(
      {
        ...LIBRARY,
        tracks: [],
        playlists: [],
        formats: [],
        maxTracks: null,
        availableSpaceMb: null,
        frameCount: 0,
        synced: false,
        readAt: "",
      },
      [FAILED],
    );

    expect(markup).toContain("The music read failed");
    expect(markup).toContain("unknown rather than empty");
    expect(markup).toContain("Use Sync now in the top bar to try again");
    expect(markup).not.toContain('aria-label="Refresh music"');
    expect(markup).not.toContain("Refresh music");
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
