import { describe, expect, it } from "vitest";

import type { SpotifyResolveProgress } from "./types";
import { mockSource } from "./mock";

const PLAYLIST_URL = "https://open.spotify.com/playlist/demoSpotifyPlaylist001";

describe("Spotify mock source", () => {
  it("starts ready with all three tools and the notice accepted", async () => {
    const status = await mockSource.spotifyToolStatus();
    expect(status.spotdl.found).toBe(true);
    expect(status.spotdl.version).not.toBeNull();
    expect(status.ytDlp.found).toBe(true);
    expect(status.ffmpeg.found).toBe(true);
    expect(status.noticeAccepted).toBe(true);
  });

  it("resolves the three-row demo list with a mismatch and a no-match row", async () => {
    const resolved = await mockSource.spotifyResolve(PLAYLIST_URL, () => {});
    expect(resolved.kind).toBe("playlist");
    expect(resolved.items).toHaveLength(3);
    expect(resolved.items[0].match?.videoId).toBe("demoTrack03");
    expect(resolved.items[1].durationMismatch).toBe(true);
    expect(resolved.items[2].match).toBeNull();
    expect(resolved.unmatchedCount).toBe(1);
  });

  it("reports staged progress while reading the list", async () => {
    const events: SpotifyResolveProgress[] = [];
    await mockSource.spotifyResolve(PLAYLIST_URL, (event) => events.push(event));
    expect(events.map((event) => event.stage)).toEqual([
      "starting",
      "readingList",
      "matching",
      "matching",
      "matching",
      "done",
    ]);
    expect(
      events.some(
        (event) =>
          event.stage === "matching" && event.completed === 23 && event.total === 80,
      ),
    ).toBe(true);
    expect(events.at(-1)).toEqual({ stage: "done", completed: 80, total: 80 });
  });

  it("rejects a link that is not a Spotify page", async () => {
    await expect(
      mockSource.spotifyResolve("https://www.youtube.com/playlist?list=example", () => {}),
    ).rejects.toThrow("Paste a public Spotify playlist, album or track link.");
  });

  it("downloads Spotify metadata into the one library on this computer", async () => {
    const progress: string[] = [];
    const result = await mockSource.spotifyDownload(
      {
        items: [
          {
            spotifyId: "demoSpotifyTrack000002",
            videoId: "demoTrack04",
            title: "Example Session Three (Live)",
            artist: "Demo Artist",
            durationSeconds: 232,
          },
        ],
        collection: {
          kind: "playlist",
          spotifyId: "demoSpotifyPlaylist001",
          title: "Example Spotify Playlist",
        },
      },
      (event) => progress.push(event.stage),
    );

    expect(result.items[0].ok).toBe(true);
    expect(result.items[0].track?.source).toBe("spotify");
    expect(result.items[0].track?.title).toBe("Example Session Three (Live)");
    expect(result.items[0].track?.artist).toBe("Demo Artist");
    expect(progress).toContain("done");

    const summary = await mockSource.libraryTracks();
    const row = summary.tracks.find((track) => track.id === "demoTrack04");
    expect(row?.source).toBe("spotify");
    expect(row?.playlistTitle).toBe("Example Spotify Playlist");
  });
});
