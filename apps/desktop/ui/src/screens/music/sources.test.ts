import { describe, expect, it } from "vitest";

import { MUSIC_SOURCES, findMusicSource, sourceTab } from "./sources";

describe("music source registry", () => {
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
