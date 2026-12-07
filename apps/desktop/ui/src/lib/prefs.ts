/**
 * Local app preferences: the route-map tile choice, the simulator demo model and the heart-rate
 * zone settings.
 *
 * Tiles are on by default so a workout route opens with its OpenStreetMap basemap. Opening a route
 * map therefore contacts the tile host with the visible map area, which is why App settings and the
 * route panel both carry the privacy note and an off switch. A person's explicit off choice is
 * remembered and wins over the default; a stored record without a choice (including the older
 * `mapTiles: false` default written by every unrelated preference change) migrates to on.
 *
 * `tileUrl` names who receives the request; the default is OpenStreetMap's official raster host.
 *
 * Heart-rate zones default to the workout's own recorded method (falling back to percent of maximum
 * heart rate), Huawei's `220 − age` maximum, the observed 30-day maximum when no age is entered and
 * the session's own minimum as resting. Every stored value is validated on read: an unknown method,
 * source, age, bpm or custom threshold list falls back to its safe default instead of producing a
 * broken zone. A stored record that predates `maxHeartRateSource` therefore starts on the age
 * estimate, while an explicit choice, including `observed`, is kept.
 */

import { useSyncExternalStore } from "react";

import type {
  HrMaxSource,
  HrZoneMethod,
  HrZoneMethodChoice,
  HrZoneThresholds,
  RestingHrSource,
} from "../data/types";
import { OSM_TILE_URL } from "./map-tiles";

/** Custom lower-bound percentages per method; `null` keeps the Huawei defaults. */
export interface ZoneThresholdPrefs {
  mhr: HrZoneThresholds | null;
  hrr: HrZoneThresholds | null;
  lthr: HrZoneThresholds | null;
}

export interface Prefs {
  mapTiles: boolean;
  /** True once the person explicitly turned tiles on or off; absent means "never chosen". */
  mapTilesChosen?: boolean;
  tileUrl: string;
  /** Simulator model demo mode uses; `watch-fit-4` unless the user chose another. */
  demoModel?: string;
  /** `recorded` uses the workout's own method and falls back to `mhr`. */
  zoneMethod: HrZoneMethodChoice;
  maxHeartRateSource: HrMaxSource;
  /** Age used when `maxHeartRateSource` is `age`; 220 − age, absent until entered. */
  maxHeartRateAge: number | null;
  /** Manual maximum in bpm when `maxHeartRateSource` is `manual`. */
  maxHeartRateManual: number | null;
  restingHeartRateSource: RestingHrSource;
  /** Manual resting heart rate in bpm when `restingHeartRateSource` is `manual`. */
  restingHeartRateManual: number | null;
  /** Optional lower-bound percentages for Z1..Z5, per method. */
  zoneThresholds: ZoneThresholdPrefs;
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

const ZONE_METHODS: HrZoneMethod[] = ["mhr", "hrr", "lthr"];
const ZONE_METHOD_CHOICES = new Set<HrZoneMethodChoice>(["recorded", ...ZONE_METHODS]);
const MAX_HR_SOURCES = new Set<HrMaxSource>(["observed", "age", "manual"]);
const RESTING_HR_SOURCES = new Set<RestingHrSource>(["auto", "manual"]);

const DEFAULT_THRESHOLDS: ZoneThresholdPrefs = { mhr: null, hrr: null, lthr: null };

const DEFAULT_PREFS: Prefs = {
  mapTiles: true,
  mapTilesChosen: false,
  tileUrl: OSM_TILE_URL,
  demoModel: "watch-fit-4",
  zoneMethod: "recorded",
  maxHeartRateSource: "age",
  maxHeartRateAge: null,
  maxHeartRateManual: null,
  restingHeartRateSource: "auto",
  restingHeartRateManual: null,
  zoneThresholds: DEFAULT_THRESHOLDS,
};

/** A finite integer inside the plausible range, or null. */
function boundedInteger(value: unknown, min: number, max: number): number | null {
  if (typeof value !== "number" || !Number.isFinite(value)) return null;
  const rounded = Math.round(value);
  return rounded >= min && rounded <= max ? rounded : null;
}

function parseMethodChoice(value: unknown): HrZoneMethodChoice {
  return typeof value === "string" && ZONE_METHOD_CHOICES.has(value as HrZoneMethodChoice)
    ? (value as HrZoneMethodChoice)
    : DEFAULT_PREFS.zoneMethod;
}

function parseMaxSource(value: unknown): HrMaxSource {
  return typeof value === "string" && MAX_HR_SOURCES.has(value as HrMaxSource)
    ? (value as HrMaxSource)
    : DEFAULT_PREFS.maxHeartRateSource;
}

function parseRestingSource(value: unknown): RestingHrSource {
  return typeof value === "string" && RESTING_HR_SOURCES.has(value as RestingHrSource)
    ? (value as RestingHrSource)
    : DEFAULT_PREFS.restingHeartRateSource;
}

function parseThreshold(value: unknown): HrZoneThresholds | null {
  if (!Array.isArray(value) || value.length !== 5) return null;
  const numbers = value.map((part) => (typeof part === "number" && Number.isFinite(part) ? part : NaN));
  if (!numbers.every((part) => Number.isFinite(part) && part > 0 && part <= 200)) return null;
  if (!numbers.every((part, index) => index === 0 || part > numbers[index - 1])) return null;
  return numbers as HrZoneThresholds;
}

function parseThresholds(value: unknown): ZoneThresholdPrefs {
  if (typeof value !== "object" || value === null) return DEFAULT_THRESHOLDS;
  const record = value as Record<string, unknown>;
  return {
    mhr: parseThreshold(record.mhr),
    hrr: parseThreshold(record.hrr),
    lthr: parseThreshold(record.lthr),
  };
}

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
      zoneMethod: parseMethodChoice(record.zoneMethod),
      maxHeartRateSource: parseMaxSource(record.maxHeartRateSource),
      maxHeartRateAge: boundedInteger(record.maxHeartRateAge, 10, 100) ?? DEFAULT_PREFS.maxHeartRateAge,
      maxHeartRateManual: boundedInteger(record.maxHeartRateManual, 60, 250),
      restingHeartRateSource: parseRestingSource(record.restingHeartRateSource),
      restingHeartRateManual: boundedInteger(record.restingHeartRateManual, 25, 150),
      zoneThresholds: parseThresholds(record.zoneThresholds),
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

/** The current preferences, for the data layer's pure reads. */
export function getPrefs(): Prefs {
  return prefs;
}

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
