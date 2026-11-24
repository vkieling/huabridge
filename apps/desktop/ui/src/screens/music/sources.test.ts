import { describe, expect, it } from "vitest";

import { MUSIC_SOURCES, findMusicSource } from "./sources";

describe("music source registry", () => {
  it("lists Files first, then Pocket Casts, YouTube and the Spotify placeholder", () => {
    expect(MUSIC_SOURCES.map((source) => source.id)).toEqual([
      "files",
      "pocket-casts",
      "youtube",
      "spotify",
    ]);
  });

  it("keeps Files, Pocket Casts and YouTube available", () => {
    expect(MUSIC_SOURCES.filter((source) => source.status === "available")).toHaveLength(3);
    expect(findMusicSource("files").status).toBe("available");
    expect(findMusicSource("pocket-casts").status).toBe("available");
    expect(findMusicSource("youtube").status).toBe("available");
    expect(findMusicSource("youtube").badge).toBeUndefined();
  });

  it("labels Spotify as coming later", () => {
    const spotify = findMusicSource("spotify");
    expect(spotify.status).toBe("coming-later");
    expect(spotify.badge).toBe("Coming later");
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
});
