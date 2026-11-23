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

import type { AreaSyncStatus, MusicLibrary } from "../data/types";
import { keys } from "../lib/keys";
import Music, { formatSpace } from "./Music";

const LIBRARY: MusicLibrary = {
  tracks: [
    { index: 0, title: "Glass Harbour", artist: "Neon Ferry", file: "glass_harbour.mp3" },
    { index: 1, title: "Low Tide", artist: "Neon Ferry", file: "low_tide.mp3" },
  ],
  playlists: [{ name: "Morning", tracks: 2 }],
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
};

const FAILED: AreaSyncStatus = {
  ...OK,
  outcome: "error",
  records: 0,
  message: "the watch closed the connection",
};

function render(library: MusicLibrary, status: AreaSyncStatus[] = [OK]): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.music, library);
  client.setQueryData(keys.syncStatus, status);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <Music />
      </MemoryRouter>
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

  it("offers a real music refresh even when the snapshot has data", () => {
    const markup = render(LIBRARY);

    expect(markup).toContain("Refresh this screen");
    expect(markup).not.toContain("The last music refresh failed");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("offers a sync when the music area has not been read", () => {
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
      [],
    );

    expect(markup).toContain("Music has not been read");
    expect(markup).toContain("Sync music");
    expect(markup).toContain("Sync the watch&#x27;s music before uploading");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("says the watch is empty when a successful read returned no tracks", () => {
    const markup = render(
      {
        ...LIBRARY,
        tracks: [],
        playlists: [],
        frameCount: 0,
      },
      [OK],
    );

    expect(markup).toContain("No tracks on the watch");
    expect(markup).toContain("No playlists");
    expect(markup).not.toContain("Music has not been read");
    expect(markup).not.toContain("No tracks in the saved snapshot");
  });

  it("keeps the prior snapshot and calls it stale when the last refresh failed", () => {
    const markup = render(LIBRARY, [FAILED]);

    expect(markup).toContain("The last music refresh failed");
    expect(markup).toContain("the watch closed the connection");
    expect(markup).toContain("Glass Harbour");
    expect(markup).toContain("Sync music");
    expect(markup).not.toContain("No tracks on the watch");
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
    expect(markup).toContain("Try again");
    expect(markup).not.toContain("Music has not been read");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("says a capped track list is a prefix, not the whole library", () => {
    const markup = render({ ...LIBRARY, tracks: [], playlists: [], incomplete: true }, [OK]);

    expect(markup).toContain("This list may be incomplete");
    expect(markup).toContain("The track list is incomplete");
    expect(markup).not.toContain("No tracks on the watch");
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
