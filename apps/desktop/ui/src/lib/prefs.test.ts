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
    expect(prefs.zoneMethod).toBe("recorded");
    expect(prefs.maxHeartRateSource).toBe("age");
    expect(prefs.maxHeartRateAge).toBeNull();
    expect(prefs.maxHeartRateManual).toBeNull();
    expect(prefs.restingHeartRateSource).toBe("auto");
    expect(prefs.restingHeartRateManual).toBeNull();
    expect(prefs.zoneThresholds).toEqual({ mhr: null, hrr: null, lthr: null });
  });

  it("starts an old record that never stored a maximum source on the age estimate", async () => {
    const { parsePrefs } = await importPrefs();

    const prefs = parsePrefs(JSON.stringify({ zoneMethod: "hrr", maxHeartRateManual: 188 }));

    expect(prefs.maxHeartRateSource).toBe("age");
    expect(prefs.maxHeartRateAge).toBeNull();
  });

  it("keeps a valid zone setup and its custom thresholds", async () => {
    const { parsePrefs } = await importPrefs();

    const prefs = parsePrefs(
      JSON.stringify({
        zoneMethod: "hrr",
        maxHeartRateSource: "manual",
        maxHeartRateAge: 41,
        maxHeartRateManual: 188,
        restingHeartRateSource: "manual",
        restingHeartRateManual: 52,
        zoneThresholds: {
          mhr: [45, 55, 65, 75, 85],
          hrr: [55, 70, 80, 88, 94],
          lthr: null,
        },
      }),
    );

    expect(prefs.zoneMethod).toBe("hrr");
    expect(prefs.maxHeartRateSource).toBe("manual");
    expect(prefs.maxHeartRateAge).toBe(41);
    expect(prefs.maxHeartRateManual).toBe(188);
    expect(prefs.restingHeartRateSource).toBe("manual");
    expect(prefs.restingHeartRateManual).toBe(52);
    expect(prefs.zoneThresholds).toEqual({
      mhr: [45, 55, 65, 75, 85],
      hrr: [55, 70, 80, 88, 94],
      lthr: null,
    });
  });

  it("falls back to safe zone defaults for damaged values", async () => {
    const { parsePrefs } = await importPrefs();

    const prefs = parsePrefs(
      JSON.stringify({
        zoneMethod: "power",
        maxHeartRateSource: "guess",
        maxHeartRateAge: 500,
        maxHeartRateManual: 20,
        restingHeartRateSource: "guess",
        restingHeartRateManual: 400,
        zoneThresholds: {
          mhr: [50, 60, 50, 80, 90],
          hrr: "nope",
          lthr: [40, 50, 60, 70],
        },
      }),
    );

    expect(prefs.zoneMethod).toBe("recorded");
    expect(prefs.maxHeartRateSource).toBe("age");
    expect(prefs.maxHeartRateAge).toBeNull();
    expect(prefs.maxHeartRateManual).toBeNull();
    expect(prefs.restingHeartRateSource).toBe("auto");
    expect(prefs.restingHeartRateManual).toBeNull();
    expect(prefs.zoneThresholds).toEqual({ mhr: null, hrr: null, lthr: null });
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
