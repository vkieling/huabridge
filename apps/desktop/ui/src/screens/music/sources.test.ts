import { describe, expect, it } from "vitest";

import { MUSIC_SOURCES, findMusicSource } from "./sources";

describe("music source registry", () => {
  it("lists Files first and the four planned providers in order", () => {
    expect(MUSIC_SOURCES.map((source) => source.id)).toEqual([
      "files",
      "pocket-casts",
      "spotify",
      "youtube-music",
      "youtube",
    ]);
  });

  it("keeps only Files available and marks Pocket Casts coming soon", () => {
    expect(MUSIC_SOURCES.filter((source) => source.status === "available")).toHaveLength(1);
    expect(findMusicSource("files").status).toBe("available");

    const pocketCasts = findMusicSource("pocket-casts");
    expect(pocketCasts.status).toBe("coming-later");
    expect(pocketCasts.badge).toBe("Coming soon");
  });

  it("labels Spotify, YouTube Music and YouTube as coming later", () => {
    for (const id of ["spotify", "youtube-music", "youtube"] as const) {
      const source = findMusicSource(id);
      expect(source.status).toBe("coming-later");
      expect(source.badge).toBe("Coming later");
    }
  });

  it("falls back to Files for a missing or unknown source", () => {
    expect(findMusicSource(null).id).toBe("files");
    expect(findMusicSource("nope").id).toBe("files");
  });
});
