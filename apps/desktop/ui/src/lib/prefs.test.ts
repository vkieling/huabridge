// @vitest-environment jsdom
/**
 * The tile preference: on for a new install and for an old record that never recorded an explicit
 * choice, off only when the person actually turned it off, and the tile URL editable either way.
 */

import { beforeEach, describe, expect, it, vi } from "vitest";

import { OSM_TILE_URL } from "./map-tiles";

const STORAGE_KEY = "fit-reader.prefs";

async function importPrefs() {
  vi.resetModules();
  return import("./prefs");
}

function stored(): Record<string, unknown> {
  return JSON.parse(window.localStorage.getItem(STORAGE_KEY) ?? "{}") as Record<string, unknown>;
}

beforeEach(() => {
  window.localStorage.clear();
});

describe("parsePrefs", () => {
  it("defaults a new install to OpenStreetMap tiles", async () => {
    const { parsePrefs } = await importPrefs();

    const prefs = parsePrefs(null);

    expect(prefs.mapTiles).toBe(true);
    expect(prefs.mapTilesChosen).toBe(false);
    expect(prefs.tileUrl).toBe(OSM_TILE_URL);
  });

  it("migrates the old default-off record to tiles on", async () => {
    const { parsePrefs } = await importPrefs();

    // Older builds wrote `mapTiles: false` on every unrelated preference change.
    expect(parsePrefs(JSON.stringify({ mapTiles: false, tileUrl: OSM_TILE_URL })).mapTiles).toBe(true);
  });

  it("keeps an explicit off choice", async () => {
    const { parsePrefs } = await importPrefs();

    const prefs = parsePrefs(JSON.stringify({ mapTiles: false, mapTilesChosen: true }));

    expect(prefs.mapTiles).toBe(false);
    expect(prefs.mapTilesChosen).toBe(true);
  });

  it("keeps an explicit on choice even if the URL was later edited", async () => {
    const { parsePrefs } = await importPrefs();

    const prefs = parsePrefs(
      JSON.stringify({ mapTiles: true, mapTilesChosen: true, tileUrl: "https://tiles.example.test/{z}/{x}/{y}.png" }),
    );

    expect(prefs.mapTiles).toBe(true);
    expect(prefs.tileUrl).toBe("https://tiles.example.test/{z}/{x}/{y}.png");
  });

  it("falls back to the defaults for damaged storage", async () => {
    const { parsePrefs } = await importPrefs();

    expect(parsePrefs("not json").mapTiles).toBe(true);
    expect(parsePrefs("[]").mapTiles).toBe(true);
    expect(parsePrefs("{}").tileUrl).toBe(OSM_TILE_URL);
  });
});

describe("setPrefs", () => {
  it("does not turn the tile default into an explicit choice when the URL is edited", async () => {
    const { setPrefs } = await importPrefs();

    setPrefs({ tileUrl: "https://tiles.example.test/{z}/{x}/{y}.png" });

    const record = stored();
    expect(record.mapTiles).toBe(true);
    expect(record.mapTilesChosen).toBe(false);
    expect(record.tileUrl).toBe("https://tiles.example.test/{z}/{x}/{y}.png");
  });

  it("records an explicit off and reads it back as off", async () => {
    const { setPrefs } = await importPrefs();

    setPrefs({ mapTiles: false });

    expect(stored().mapTilesChosen).toBe(true);
    const { parsePrefs } = await importPrefs();
    expect(parsePrefs(window.localStorage.getItem(STORAGE_KEY)).mapTiles).toBe(false);
  });

  it("records an explicit re-enable and reads it back as on", async () => {
    window.localStorage.setItem(
      STORAGE_KEY,
      JSON.stringify({ mapTiles: false, mapTilesChosen: true, tileUrl: OSM_TILE_URL }),
    );
    const { setPrefs } = await importPrefs();

    setPrefs({ mapTiles: true });

    expect(stored().mapTiles).toBe(true);
    const { parsePrefs } = await importPrefs();
    expect(parsePrefs(window.localStorage.getItem(STORAGE_KEY)).mapTiles).toBe(true);
  });
});
