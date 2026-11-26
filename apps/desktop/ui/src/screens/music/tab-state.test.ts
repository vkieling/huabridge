import { describe, expect, it } from "vitest";

import {
  legacyMusicSearch,
  legacySourceTab,
  musicTabFromSearch,
  MUSIC_TAB_OPTIONS,
  nextMusicTab,
  searchWithTab,
  tabIndexForKey,
} from "./tab-state";

function search(query: string): URLSearchParams {
  return new URLSearchParams(query);
}

describe("music tab URL state", () => {
  it("defaults to On watch and accepts every tab id plus its aliases", () => {
    expect(musicTabFromSearch(search(""))).toBe("library");
    expect(musicTabFromSearch(search("tab="))).toBe("library");
    expect(musicTabFromSearch(search("tab=library"))).toBe("library");
    expect(musicTabFromSearch(search("tab=watch"))).toBe("library");
    for (const tab of ["files", "pocket-casts", "youtube", "spotify", "apple-music", "transfers"]) {
      expect(musicTabFromSearch(search(`tab=${tab}`))).toBe(tab);
    }
    expect(musicTabFromSearch(search("tab=something-else"))).toBe("library");
  });

  it("maps the removed Add music parameters to the source tab", () => {
    expect(legacySourceTab("files")).toBe("files");
    expect(legacySourceTab("pocket-casts")).toBe("pocket-casts");
    expect(legacySourceTab("youtube")).toBe("youtube");
    expect(legacySourceTab("spotify")).toBe("spotify");
    expect(legacySourceTab("apple-music")).toBe("apple-music");
    expect(legacySourceTab(null)).toBe("files");
    expect(legacySourceTab("youtube-music")).toBe("files");

    expect(musicTabFromSearch(search("tab=add&source=pocket-casts"))).toBe("pocket-casts");
    expect(musicTabFromSearch(search("tab=add"))).toBe("files");
    expect(musicTabFromSearch(search("tab=add&source=nope"))).toBe("files");
  });

  it("sends the mock screenshot states to the tab that owns them", () => {
    expect(musicTabFromSearch(search("youtube=send"))).toBe("transfers");
    expect(musicTabFromSearch(search("youtube=playlist"))).toBe("youtube");
    expect(musicTabFromSearch(search("youtube=notice"))).toBe("youtube");
    expect(musicTabFromSearch(search("apple=resolved"))).toBe("apple-music");
    expect(musicTabFromSearch(search("apple=library"))).toBe("transfers");
    // An explicit tab wins over a stale screenshot parameter.
    expect(musicTabFromSearch(search("tab=files&youtube=send"))).toBe("files");
  });

  it("writes the tab, removes the default parameter and drops the removed source", () => {
    const files = searchWithTab(search("source=spotify&mock=normal"), "files");
    expect(files.get("tab")).toBe("files");
    expect(files.has("source")).toBe(false);
    expect(files.get("mock")).toBe("normal");

    const library = searchWithTab(files, "library");
    expect(library.has("tab")).toBe(false);
  });

  it("cleans a legacy Add music URL for a replace navigation", () => {
    expect(legacyMusicSearch(search("tab=add&source=youtube"))?.toString()).toBe("tab=youtube");
    expect(legacyMusicSearch(search("tab=add"))?.toString()).toBe("tab=files");
    expect(legacyMusicSearch(search("tab=files"))).toBeNull();
    expect(legacyMusicSearch(search("source=files"))).toBeNull();
  });
});

describe("tablist options", () => {
  it("keeps Spotify visible and selectable", () => {
    const spotify = MUSIC_TAB_OPTIONS.find((option) => option.value === "spotify");
    expect(spotify?.disabled).toBeUndefined();
    expect(MUSIC_TAB_OPTIONS.map((option) => option.value)).toEqual([
      "library",
      "files",
      "pocket-casts",
      "youtube",
      "spotify",
      "apple-music",
      "transfers",
    ]);
  });

  it("wraps with the arrows and jumps to the ends", () => {
    expect(tabIndexForKey("ArrowRight", 0, 2)).toBe(1);
    expect(tabIndexForKey("ArrowRight", 1, 2)).toBe(0);
    expect(tabIndexForKey("ArrowLeft", 0, 2)).toBe(1);
    expect(tabIndexForKey("ArrowLeft", 1, 2)).toBe(0);
    expect(tabIndexForKey("Home", 1, 2)).toBe(0);
    expect(tabIndexForKey("End", 0, 2)).toBe(1);
  });

  it("leaves other keys to the browser", () => {
    expect(tabIndexForKey("Tab", 0, 2)).toBeNull();
    expect(tabIndexForKey("Enter", 0, 2)).toBeNull();
    expect(tabIndexForKey("ArrowRight", 0, 0)).toBeNull();
  });

  it("arrow movement walks through every tab", () => {
    expect(nextMusicTab("youtube", "ArrowRight")).toBe("spotify");
    expect(nextMusicTab("spotify", "ArrowRight")).toBe("apple-music");
    expect(nextMusicTab("apple-music", "ArrowRight")).toBe("transfers");
    expect(nextMusicTab("transfers", "ArrowRight")).toBe("library");
    expect(nextMusicTab("transfers", "ArrowLeft")).toBe("apple-music");
    expect(nextMusicTab("youtube", "ArrowLeft")).toBe("pocket-casts");
    expect(nextMusicTab("library", "End")).toBe("transfers");
    expect(nextMusicTab("transfers", "Home")).toBe("library");
    expect(nextMusicTab("youtube", "Tab")).toBeNull();
  });

  it("moves from Spotify and Apple Music like any other tab", () => {
    expect(nextMusicTab("spotify", "ArrowRight")).toBe("apple-music");
    expect(nextMusicTab("spotify", "ArrowLeft")).toBe("youtube");
    expect(nextMusicTab("spotify", "Home")).toBe("library");
    expect(nextMusicTab("spotify", "End")).toBe("transfers");
    expect(nextMusicTab("spotify", "Tab")).toBeNull();
    expect(nextMusicTab("apple-music", "ArrowLeft")).toBe("spotify");
    expect(nextMusicTab("apple-music", "Home")).toBe("library");
    expect(nextMusicTab("apple-music", "End")).toBe("transfers");
  });
});
