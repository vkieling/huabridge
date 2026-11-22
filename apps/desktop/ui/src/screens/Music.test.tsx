/**
 * The Music screen: the stored list, and the two empty states.
 *
 * Rendered to static markup with the query cache pre-filled, like `Settings.test.tsx`, so the
 * assertions are about what the screen offers rather than about the mock's latency.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { MusicLibrary } from "../data/types";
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

function render(library: MusicLibrary): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.music, library);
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

  it("offers a sync when the music area has not been read", () => {
    const markup = render({
      ...LIBRARY,
      tracks: [],
      playlists: [],
      formats: [],
      maxTracks: null,
      availableSpaceMb: null,
      frameCount: 0,
      synced: false,
    });

    expect(markup).toContain("Music has not been read");
    expect(markup).toContain("Sync music");
    expect(markup).toContain("Sync the watch&#x27;s music before uploading");
    expect(markup).not.toContain("No tracks on the watch");
  });

  it("says the watch is empty when a read returned no tracks", () => {
    const markup = render({
      ...LIBRARY,
      tracks: [],
      playlists: [],
      frameCount: 0,
    });

    expect(markup).toContain("No tracks on the watch");
    expect(markup).toContain("No playlists");
    expect(markup).not.toContain("Music has not been read");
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
