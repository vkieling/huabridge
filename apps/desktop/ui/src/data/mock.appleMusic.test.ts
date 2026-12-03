import { describe, expect, it } from "vitest";

import type { AppleMusicResolveProgress } from "./types";
import { mockSource } from "./mock";

const PLAYLIST_URL =
  "https://music.apple.com/us/playlist/example-apple-music-playlist/pl.demoAppleMusic0000000000000001";

describe("Apple Music mock source", () => {
  it("starts ready with both tools and the notice accepted", async () => {
    const status = await mockSource.appleMusicToolStatus();
    expect(status.ytDlp.found).toBe(true);
    expect(status.ytDlp.version).not.toBeNull();
    expect(status.ffmpeg.found).toBe(true);
    expect(status.noticeAccepted).toBe(true);
  });

  it("resolves the three-row demo list with a low-confidence match and a no-match row", async () => {
    const resolved = await mockSource.appleMusicResolve(PLAYLIST_URL, () => {});
    expect(resolved.kind).toBe("playlist");
    expect(resolved.items).toHaveLength(3);
    expect(resolved.items[0].match?.videoId).toBe("demoTopic01");
    expect(resolved.items[0].match?.confidence).toBe("high");
    expect(resolved.items[1].match?.confidence).toBe("low");
    expect(resolved.items[1].durationMismatch).toBe(true);
    expect(resolved.items[2].match).toBeNull();
    expect(resolved.unmatchedCount).toBe(1);
    expect(resolved.truncated).toBe(false);
  });

  it("reports staged progress while reading and matching", async () => {
    const events: AppleMusicResolveProgress[] = [];
    await mockSource.appleMusicResolve(PLAYLIST_URL, (event) => events.push(event));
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
  });

  it("rejects a link that is not an Apple Music page", async () => {
    await expect(
      mockSource.appleMusicResolve("https://open.spotify.com/playlist/example", () => {}),
    ).rejects.toThrow("Paste a public Apple Music playlist or album link.");
  });

  it("downloads Apple Music metadata into the one library on this computer", async () => {
    const progress: string[] = [];
    const result = await mockSource.appleMusicDownload(
      {
        items: [
          {
            appleMusicId: "2222222222",
            videoId: "demoLive03",
            title: "Example Session Three",
            artist: "Demo Artist",
            durationSeconds: 245,
          },
        ],
        collection: {
          kind: "playlist",
          appleMusicId: "pl.demoAppleMusic0000000000000001",
          title: "Example Apple Music Playlist",
        },
      },
      (event) => progress.push(event.stage),
    );

    expect(result.items[0].ok).toBe(true);
    expect(result.items[0].track?.title).toBe("Example Session Three");
    expect(result.items[0].track?.artist).toBe("Demo Artist");
    expect(progress).toContain("done");

    const summary = await mockSource.libraryTracks();
    const row = summary.tracks.find((track) => track.id === "demoLive03");
    expect(row?.playlistTitle).toBe("Example Apple Music Playlist");
  });
});
