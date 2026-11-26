/**
 * The app's one colour vocabulary.
 *
 * A screen never names a hue: it names a meaning — an area, a measure, a sport, a sleep stage or a
 * heart-rate zone — and this module hands back the CSS custom property that carries it. The values
 * themselves live in `index.css` (light and dark blocks), so the token list stays the only place a
 * colour is defined. SVG can use the returned `var(--…)` string directly; canvas cannot, which is
 * why `readToken` and `resolveColor` exist for uPlot and MapLibre.
 *
 * Rules of the palette: neutral surfaces and ink stay grey. Colour is a small cue — an icon, a
 * chart series, a thin marker, a soft tint behind a selectable or status element. A primary button
 * stays near-black. See `docs/desktop-colour.md`.
 */

import type { MetricId, WorkoutKind } from "../data/types";

/** The app's navigable areas. Settings, App settings, Diagnostics and Connect share `neutral`. */
export type AreaKey =
  | "activity"
  | "calories"
  | "heart"
  | "stress"
  | "spo2"
  | "sleep"
  | "workouts"
  | "device"
  | "watchfaces"
  | "music"
  | "neutral";

export const AREA_KEYS: AreaKey[] = [
  "activity",
  "calories",
  "heart",
  "stress",
  "spo2",
  "sleep",
  "workouts",
  "device",
  "watchfaces",
  "music",
  "neutral",
];

/** A measure the trends or day charts can plot. */
export type MetricKey = MetricId;

/** The six sport families a workout kind collapses into. */
export type SportKey = "run" | "walk" | "cycle" | "strength" | "swim" | "other";

/** Canonical hypnogram stage labels (`Light`, `Deep`, `REM`, `Awake`, `Nap`). */
export type SleepStageKey = "light" | "deep" | "rem" | "awake" | "nap" | "unknown";

export type HrZoneNumber = 1 | 2 | 3 | 4 | 5;

/** `--area-…` without the leading dashes, so callers can compose `var(--area-…)`. */
const AREA_TOKEN: Record<AreaKey, string> = {
  activity: "area-activity",
  calories: "area-calories",
  heart: "area-heart",
  stress: "area-stress",
  spo2: "area-spo2",
  sleep: "area-sleep",
  workouts: "area-workouts",
  device: "area-device",
  watchfaces: "area-watchfaces",
  music: "area-music",
  neutral: "area-neutral",
};

/** Which area a measure belongs to; the day-detail chips and trend rail use this. */
const METRIC_AREA: Record<MetricKey, AreaKey> = {
  steps: "activity",
  calories: "calories",
  distance: "activity",
  heartRate: "heart",
  restingHeartRate: "heart",
  stress: "stress",
  spo2: "spo2",
  sleepScore: "sleep",
};

const SPORT_TOKEN: Record<SportKey, string> = {
  run: "sport-run",
  walk: "sport-walk",
  cycle: "sport-cycle",
  strength: "sport-strength",
  swim: "sport-swim",
  other: "sport-other",
};

const SLEEP_TOKEN: Record<SleepStageKey, string> = {
  light: "sleep-light",
  deep: "sleep-deep",
  rem: "sleep-rem",
  awake: "sleep-awake",
  nap: "sleep-nap",
  unknown: "sleep-unknown",
};

const SPORT_BY_KIND: Record<WorkoutKind, SportKey> = {
  running: "run",
  trailRun: "run",
  indoorRun: "run",
  walking: "walk",
  hiking: "walk",
  cycling: "cycle",
  indoorCycle: "cycle",
  poolSwim: "swim",
  openWaterSwim: "swim",
  strengthTraining: "strength",
  yoga: "other",
  hiit: "strength",
  rowingMachine: "other",
  elliptical: "other",
  unknown: "other",
};

/** Light-theme values, used only when the stylesheet cannot be read (tests, first paint). */
const FALLBACK: Record<string, string> = {
  surface: "#ffffff",
  ink: "#15171a",
  muted: "#5b615d",
  faint: "#646a66",
  grid: "#e7e9e2",
  positive: "#1e7b4f",
  warning: "#92400e",
  negative: "#c4242a",
  "chart-1": "#1b6c80",
  "map-ground": "#e9ece6",
  "map-route": "#d1196a",
  "map-route-casing": "#ffffff",
  "font-sans": '"IBM Plex Sans", ui-sans-serif, system-ui, sans-serif',
  "area-activity": "#17795b",
  "area-calories": "#c2410c",
  "area-heart": "#b02a4a",
  "area-stress": "#96650a",
  "area-spo2": "#1d5fa8",
  "area-sleep": "#4b4ea8",
  "area-workouts": "#8f3f2b",
  "area-device": "#41546e",
  "area-watchfaces": "#6b3fa0",
  "area-music": "#a1289a",
  "area-neutral": "#5c625c",
  "sleep-deep": "#303a8c",
  "sleep-rem": "#6d3f9e",
  "sleep-light": "#3a78a0",
  "sleep-awake": "#a06a12",
  "sleep-nap": "#7b8a97",
  "sleep-unknown": "#6b716b",
  "sport-run": "#1a7d3d",
  "sport-walk": "#5f6b12",
  "sport-cycle": "#1d5fa8",
  "sport-strength": "#b45309",
  "sport-swim": "#0f6f7a",
  "sport-other": "#5c625c",
  "hr-zone-1": "#2563a8",
  "hr-zone-2": "#147a4f",
  "hr-zone-3": "#7d6200",
  "hr-zone-4": "#b45309",
  "hr-zone-5": "#b32636",
  "brand-pocketcasts": "#d92e27",
  "brand-youtube": "#cc0000",
  "brand-spotify": "#12843c",
  "brand-applemusic": "#d81e34",
};

function token(name: string): string {
  return `var(--${name})`;
}

/** The base hue for an area, for text, icons and marks. */
export function areaColor(area: AreaKey): string {
  return token(AREA_TOKEN[area]);
}

/** The tinted background that goes with an area (badges, active nav rows, checked chips). */
export function areaSoft(area: AreaKey): string {
  return token(`${AREA_TOKEN[area]}-soft`);
}

/**
 * A mid-tone of an area's hue for the secondary bars and bands in a chart. It follows the theme
 * because `color-mix` refers to `--surface`; use it where `-soft` would be too faint as a mark.
 */
export function areaTint(area: AreaKey, percent = 70): string {
  return `color-mix(in srgb, ${areaColor(area)} ${percent}%, var(--surface))`;
}

export function areaToken(area: AreaKey): string {
  return `--${AREA_TOKEN[area]}`;
}

export function areaSoftToken(area: AreaKey): string {
  return `--${AREA_TOKEN[area]}-soft`;
}

/** The area a measure belongs to; used to tint a chip or a metric tile. */
export function metricArea(metric: MetricKey): AreaKey {
  return METRIC_AREA[metric] ?? "neutral";
}

/** The base hue for a metric. */
export function metricColor(metric: MetricKey): string {
  return areaColor(metricArea(metric));
}

/** Sport families collapse many watch kinds into six chart hues. */
export function sportForKind(kind: WorkoutKind | null | undefined): SportKey {
  return kind && kind in SPORT_BY_KIND ? SPORT_BY_KIND[kind] : "other";
}

export function sportColor(kind: WorkoutKind | null | undefined): string {
  return token(SPORT_TOKEN[sportForKind(kind)]);
}

export function sportSoftColor(kind: WorkoutKind | null | undefined): string {
  return token(`${SPORT_TOKEN[sportForKind(kind)]}-soft`);
}

/** Map a hypnogram label (basic and TruSleep names) to its stage key. */
export function sleepStageFor(label: string): SleepStageKey {
  switch (label) {
    case "Light":
      return "light";
    case "Deep":
      return "deep";
    case "REM":
      return "rem";
    case "Awake":
      return "awake";
    case "Nap":
      return "nap";
    default:
      return "unknown";
  }
}

export function sleepStageColor(label: string): string {
  return token(SLEEP_TOKEN[sleepStageFor(label)]);
}

export function sleepStageSoftColor(label: string): string {
  return token(`${SLEEP_TOKEN[sleepStageFor(label)]}-soft`);
}

/** Zone 1 is the easiest effort (blue) and zone 5 the hardest (red). */
export function hrZoneColor(zone: HrZoneNumber | number): string {
  const clamped = Math.min(5, Math.max(1, Math.round(zone))) as HrZoneNumber;
  return token(`hr-zone-${clamped}`);
}

export function hrZoneSoftColor(zone: HrZoneNumber | number): string {
  const clamped = Math.min(5, Math.max(1, Math.round(zone))) as HrZoneNumber;
  return token(`hr-zone-${clamped}-soft`);
}

/** Brand marks keep their identity; the icon wrapper decides size and state. */
export function brandColor(
  brand: "pocketcasts" | "youtube" | "spotify" | "applemusic",
): string {
  return token(`brand-${brand}`);
}

/** Read a token from the document, falling back to the light value when there is no DOM. */
export function readToken(name: string): string {
  const key = name.replace(/^--/, "");
  if (typeof window === "undefined" || typeof document === "undefined") {
    return FALLBACK[key] ?? "currentColor";
  }
  const value = getComputedStyle(document.documentElement).getPropertyValue(`--${key}`).trim();
  return value.length > 0 ? value : (FALLBACK[key] ?? "currentColor");
}

function hexChannels(hex: string): [number, number, number] | null {
  const match = /^#([0-9a-f]{6})$/i.exec(hex.trim());
  if (!match) return null;
  return [
    Number.parseInt(match[1].slice(0, 2), 16),
    Number.parseInt(match[1].slice(2, 4), 16),
    Number.parseInt(match[1].slice(4, 6), 16),
  ];
}

/**
 * Resolve a `var(--token)` or the `color-mix` that `areaTint` builds to the canvas-visible colour
 * it names. Canvas cannot read either expression, so the theme's own values are mixed here. Any
 * other string (a literal, a gradient) passes through untouched.
 */
export function resolveColor(value: string): string {
  const trimmed = value.trim();
  const tokenMatch = /^var\((--[\w-]+)\)$/.exec(trimmed);
  if (tokenMatch) return readToken(tokenMatch[1]);
  const mixMatch =
    /^color-mix\(in srgb,\s*var\((--[\w-]+)\)\s+([\d.]+)%,\s*var\((--[\w-]+)\)\s*\)$/.exec(trimmed);
  if (!mixMatch) return value;
  const foreground = hexChannels(readToken(mixMatch[1]));
  const background = hexChannels(readToken(mixMatch[3]));
  if (!foreground || !background) return value;
  const weight = Math.min(100, Math.max(0, Number(mixMatch[2]))) / 100;
  const mixed = foreground.map((channel, index) =>
    Math.round(channel * weight + background[index] * (1 - weight)),
  );
  return `#${mixed.map((channel) => channel.toString(16).padStart(2, "0")).join("")}`;
}

/** WCAG relative luminance of a `#rrggbb` colour. */
export function relativeLuminance(hex: string): number {
  const channels = [1, 3, 5].map((index) => {
    const value = Number.parseInt(hex.slice(index, index + 2), 16) / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
}

/** WCAG contrast ratio between two `#rrggbb` colours, from 1 (none) to 21 (black on white). */
export function contrastRatio(first: string, second: string): number {
  const a = relativeLuminance(first);
  const b = relativeLuminance(second);
  return (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
}
