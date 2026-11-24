import { describe, expect, it } from "vitest";

import {
  musicTabFromParam,
  searchWithSource,
  searchWithTab,
  tabIndexForKey,
} from "./tab-state";

describe("music tab URL state", () => {
  it("defaults to On watch and only accepts add", () => {
    expect(musicTabFromParam(null)).toBe("library");
    expect(musicTabFromParam("")).toBe("library");
    expect(musicTabFromParam("library")).toBe("library");
    expect(musicTabFromParam("add")).toBe("add");
    expect(musicTabFromParam("something-else")).toBe("library");
  });

  it("writes add and removes the parameter for the default tab", () => {
    const add = searchWithTab(new URLSearchParams(), "add");
    expect(add.get("tab")).toBe("add");

    const library = searchWithTab(add, "library");
    expect(library.has("tab")).toBe(false);
  });

  it("preserves unrelated parameters", () => {
    const search = new URLSearchParams("source=spotify");
    expect(searchWithTab(search, "add").toString()).toBe("source=spotify&tab=add");
    expect(searchWithSource(search, "files").toString()).toBe("source=files&tab=add");
    expect(searchWithSource(new URLSearchParams(), "pocket-casts").get("tab")).toBe("add");
  });
});

describe("tabIndexForKey", () => {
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
});
