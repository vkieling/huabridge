/**
 * Local app preferences. Only the route-map tile toggle exists, and it is off by default because
 * loading tiles tells a third-party server where the watch recorded a route.
 *
 * Settings and the route panel both read and write this same `mapTiles` value, so turning tiles
 * on at one workout is the preference the rest of the app sees. `tileUrl` names who receives the
 * request; the default is OpenStreetMap's official raster host.
 */

import { useSyncExternalStore } from "react";

import { OSM_TILE_URL } from "./map-tiles";

export interface Prefs {
  mapTiles: boolean;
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
  mapTiles: false,
  tileUrl: OSM_TILE_URL,
  demoModel: "watch-fit-4",
};

function read(): Prefs {
  if (typeof window === "undefined") return DEFAULT_PREFS;
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return DEFAULT_PREFS;
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return DEFAULT_PREFS;
    const record = parsed as Record<string, unknown>;
    return {
      mapTiles: record.mapTiles === true,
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

let prefs: Prefs = read();

function persist(): void {
  if (typeof window !== "undefined") window.localStorage.setItem(STORAGE_KEY, JSON.stringify(prefs));
  for (const listener of listeners) listener();
}

export function setPrefs(patch: Partial<Prefs>): void {
  prefs = { ...prefs, ...patch };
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
