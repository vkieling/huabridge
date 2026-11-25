import { describe, expect, it } from "vitest";

import { mockSource } from "./mock";

const PLAYLIST_URL = "https://www.youtube.com/playlist?list=PLdemoPlaylist00000000000000000001";

describe("YouTube mock source", () => {
  it("starts from the ready state: both tools found and the notice accepted", async () => {
    const status = await mockSource.youtubeToolStatus();
    expect(status.ytDlp.found).toBe(true);
    expect(status.ytDlp.version).not.toBeNull();
    expect(status.ffmpeg.found).toBe(true);
    expect(status.noticeAccepted).toBe(true);
  });

  it("resolves the three-item demo playlist and marks what is already downloaded", async () => {
    const playlist = await mockSource.youtubeResolvePlaylist(PLAYLIST_URL);
    expect(playlist.playlistId).toBe("PLdemoPlaylist00000000000000000001");
    expect(playlist.items).toHaveLength(3);
    expect(playlist.items.map((item) => item.videoId)).toEqual([
      "demoTrack01",
      "demoTrack02",
      "demoTrack03",
    ]);
    expect(playlist.items[0].inLibrary).toBe(true);
    expect(playlist.items[2].inLibrary).toBe(false);
    expect(playlist.items.every((item) => item.estimatedBytes !== null)).toBe(true);
  });

  it("accepts a single video link and rejects a non-YouTube link", async () => {
    const video = await mockSource.youtubeResolvePlaylist(
      "https://www.youtube.com/watch?v=demoTrack02",
    );
    expect(video.items).toHaveLength(1);
    expect(video.items[0].videoId).toBe("demoTrack02");
    await expect(mockSource.youtubeResolvePlaylist("https://example.com/video")).rejects.toThrow(
      "Paste a public YouTube or YouTube Music playlist, mix or video link.",
    );
  });

  it("ships a two-track library whose sizes add up", async () => {
    const summary = await mockSource.libraryTracks();
    expect(summary.tracks).toHaveLength(2);
    expect(summary.tracks[0].onWatch).toBe(true);
    expect(summary.totalBytes).toBe(
      summary.tracks.reduce((sum, track) => sum + track.sizeBytes, 0),
    );
  });

  it("reports an unknown video as one failed item rather than failing the batch", async () => {
    const result = await mockSource.youtubeDownload(
      { videoIds: ["notInTheDemoPlaylist"], playlist: null },
      () => {},
    );
    expect(result.cancelled).toBe(false);
    expect(result.items).toHaveLength(1);
    expect(result.items[0].ok).toBe(false);
    expect(result.items[0].error).toContain("demo playlist");
  });

  it("installs a single-video download without a playlist title", async () => {
    const result = await mockSource.youtubeDownload(
      { videoIds: ["demoTrack01"], playlist: null },
      () => {},
    );
    expect(result.items[0].ok).toBe(true);
    expect(result.items[0].track?.playlistTitle).toBeNull();
  });

  it("deletes from the in-memory library only", async () => {
    const summary = await mockSource.libraryDelete(["demoTrack02"]);
    expect(summary.tracks.map((track) => track.id)).toEqual(["demoTrack01"]);
  });
});
