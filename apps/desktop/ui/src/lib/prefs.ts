/**
 * Local app preferences: the route-map tile choice and the simulator demo model.
 *
 * Tiles are on by default so a workout route opens with its OpenStreetMap basemap. Opening a route
 * map therefore contacts the tile host with the visible map area, which is why App settings and the
 * route panel both carry the privacy note and an off switch. A person's explicit off choice is
 * remembered and wins over the default; a stored record without a choice (including the older
 * `mapTiles: false` default written by every unrelated preference change) migrates to on.
 *
 * `tileUrl` names who receives the request; the default is OpenStreetMap's official raster host.
 */

import { useSyncExternalStore } from "react";

import { OSM_TILE_URL } from "./map-tiles";

export interface Prefs {
  mapTiles: boolean;
  /** True once the person explicitly turned tiles on or off; absent means "never chosen". */
  mapTilesChosen?: boolean;
  tileUrl: string;
  /** Simulator model demo mode uses; `watch-fit-4` unless the user chose another. */
  demoModel?: string;
}

const STORAGE_KEY = "fit-reader.prefs";
const listeners = new Set<() => void>();

/** Simulator models the demo setting can persist. */
const DEMO_MODELS = new Set([
  "watch-fit-4",
  "fit3",
  "fit4pro",
  "fit5",
  "fit5pro",
  "magicwatch2",
]);

const DEFAULT_PREFS: Prefs = {
  mapTiles: true,
  mapTilesChosen: false,
  tileUrl: OSM_TILE_URL,
  demoModel: "watch-fit-4",
};

/**
 * Read one stored record.
 *
 * `mapTiles` was `false` by default before tiles became an always-on map, and `persist()` writes
 * every preference, so an old `false` cannot prove the person chose it. Only a record that says
 * the choice was explicit keeps tiles off; everything else starts on.
 */
export function parsePrefs(raw: string | null | undefined): Prefs {
  if (!raw) return DEFAULT_PREFS;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return DEFAULT_PREFS;
    const record = parsed as Record<string, unknown>;
    const mapTilesChosen = record.mapTilesChosen === true;
    return {
      mapTiles: mapTilesChosen ? record.mapTiles === true : true,
      mapTilesChosen,
      tileUrl: typeof record.tileUrl === "string" && record.tileUrl.length > 0 ? record.tileUrl : DEFAULT_PREFS.tileUrl,
      demoModel:
        typeof record.demoModel === "string" && DEMO_MODELS.has(record.demoModel)
          ? record.demoModel
          : DEFAULT_PREFS.demoModel,
    };
  } catch {
    return DEFAULT_PREFS;
  }
}

function read(): Prefs {
  if (typeof window === "undefined") return DEFAULT_PREFS;
  try {
    return parsePrefs(window.localStorage.getItem(STORAGE_KEY));
  } catch {
    return DEFAULT_PREFS;
  }
}

let prefs: Prefs = read();

function persist(): void {
  if (typeof window !== "undefined") window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  for (const listener of listeners) listener();
}

export function setPrefs(patch: Partial<Prefs>): void {
  const next = { ...prefs, ...patch };
  // Any write of the toggle is a person's choice, even when it happens through the route panel.
  if (typeof patch.mapTiles === "boolean") next.mapTilesChosen = true;
  prefs = next;
  persist();
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function usePrefs(): [Prefs, (patch: Partial<Prefs>) => void] {
  const current = useSyncExternalStore(subscribe, () => prefs, () => DEFAULT_PREFS);
  return [current, setPrefs];
}
