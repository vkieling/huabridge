import { describe, expect, it } from "vitest";

import { MUSIC_SOURCES, findMusicSource, sourceTab } from "./sources";

describe("music source registry", () => {
  it("lists Files first, then Pocket Casts, YouTube, Spotify and Apple Music", () => {
    expect(MUSIC_SOURCES.map((source) => source.id)).toEqual([
      "files",
      "pocket-casts",
      "youtube",
      "spotify",
      "apple-music",
    ]);
  });

  it("keeps every source available", () => {
    expect(MUSIC_SOURCES.filter((source) => source.status === "available")).toHaveLength(5);
    expect(findMusicSource("files").status).toBe("available");
    expect(findMusicSource("pocket-casts").status).toBe("available");
    expect(findMusicSource("youtube").status).toBe("available");
    expect(findMusicSource("youtube").badge).toBeUndefined();
    expect(findMusicSource("spotify").status).toBe("available");
    expect(findMusicSource("spotify").badge).toBeUndefined();
    expect(findMusicSource("apple-music").status).toBe("available");
    expect(findMusicSource("apple-music").badge).toBeUndefined();
  });

  it("describes Spotify as a spotDL-resolved YouTube download", () => {
    const spotify = findMusicSource("spotify");
    expect(spotify.note).toContain("spotDL");
    expect(spotify.note).toContain("YouTube");
  });

  it("describes Apple Music as a yt-dlp search without repeating the DRM limit", () => {
    const apple = findMusicSource("apple-music");
    expect(apple.note).toContain("yt-dlp");
    expect(apple.note).toContain("YouTube");
    // The DRM sentence belongs to the panel's warning notice, not the subtitle and the link help.
    expect(apple.note).not.toContain("DRM-protected");
  });

  it("covers YouTube Music links with the one YouTube entry", () => {
    const youtube = findMusicSource("youtube");
    expect(youtube.note).toContain("YouTube Music");
    expect(MUSIC_SOURCES.some((source) => source.id === ("youtube-music" as string))).toBe(false);
  });

  it("falls back to Files for a missing or unknown source", () => {
    expect(findMusicSource(null).id).toBe("files");
    expect(findMusicSource("nope").id).toBe("files");
  });

  it("maps a downloaded track's origin to the tab whose mark it carries", () => {
    expect(sourceTab("spotify")).toBe("spotify");
    expect(sourceTab("youtube")).toBe("youtube");
    expect(sourceTab("youtubeMusic")).toBe("youtube");
  });
});
