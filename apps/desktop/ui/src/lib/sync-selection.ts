/**
 * What the top bar's `Sync now` reads.
 *
 * The standard areas are the six the desktop app has always read; they are selected by default, so
 * an untouched install behaves exactly like the old `DEFAULT_SYNC_AREAS` run. The Watch settings
 * screen also renders alarms, watchfaces and apps, but those come from separate watch areas that no
 * default sync used to request, so they are offered as "also read" options and stay off until the
 * user asks for them. `p2p` is deliberately absent: no screen in this app renders its dictionary.
 *
 * A scoped caller (`openSync(["files"])`, Connect's first sync) passes its own list and never reads
 * this saved selection; only a sync started without areas uses it.
 *
 * The selection is local to this computer and survives a reload. The key carries the version, so a
 * future shape can be read without guessing, and every read validates: an unreadable value, an
 * unknown id, a duplicated id or an empty list falls back to the standard six.
 */

import { useSyncExternalStore } from "react";

import type { AreaId } from "../data/types";

/** One checkbox in the sync menu: a watch area, the screen it feeds, and whether it is standard. */
export interface SyncAreaOption {
  id: AreaId;
  label: string;
  description: string;
  /** True for the six areas every sync read before the selection existed; false for off-by-default extras. */
  standard: boolean;
}

/** The six areas a default sync reads, in the order the session lists them. */
export const STANDARD_SYNC_AREAS: AreaId[] = [
  "device",
  "activity",
  "sleep",
  "workouts",
  "music",
  "files",
];

/**
 * Areas that only the Watch settings screen consumes.
 *
 * They are real watch areas, not part of the old standard run, and each costs one short connection,
 * so they are opt-in. `p2p` has no consumer here and is not offered.
 */
export const OPTIONAL_SYNC_AREAS: AreaId[] = ["alarms", "watchfaces", "apps"];

/** Every area the menu offers; "Select all" picks all of them. */
export const ALL_SYNC_AREAS: AreaId[] = [...STANDARD_SYNC_AREAS, ...OPTIONAL_SYNC_AREAS];

/** The selection an untouched install uses: every standard area, no extras. */
export const DEFAULT_SYNC_SELECTION: AreaId[] = [...STANDARD_SYNC_AREAS];

export const SYNC_AREA_OPTIONS: SyncAreaOption[] = [
  {
    id: "device",
    label: "Device",
    description: "Battery, firmware and storage; Device also refreshes the capability list.",
    standard: true,
  },
  {
    id: "activity",
    label: "Activity",
    description: "Today's steps, heart rate and stress.",
    standard: true,
  },
  {
    id: "sleep",
    label: "Sleep",
    description: "The night list, stages and score.",
    standard: true,
  },
  {
    id: "workouts",
    label: "Workouts",
    description: "The workout list, samples and maps.",
    standard: true,
  },
  {
    id: "music",
    label: "Music",
    description: "The tracks and playlists stored on the watch.",
    standard: true,
  },
  {
    id: "files",
    label: "Files",
    description: "Detailed sleep (the TruSleep dictionary) and GPS routes for workouts.",
    standard: true,
  },
  {
    id: "alarms",
    label: "Alarms",
    description: "Alarm times shown on Watch settings.",
    standard: false,
  },
  {
    id: "watchfaces",
    label: "Watchfaces",
    description: "The installed faces and the current one, shown on Watch settings.",
    standard: false,
  },
  {
    id: "apps",
    label: "Apps",
    description: "Installed watch apps, shown on Watch settings.",
    standard: false,
  },
];

const KNOWN_AREAS: ReadonlySet<string> = new Set(SYNC_AREA_OPTIONS.map((option) => option.id));

/** The localStorage key. The suffix is the payload version and changes with its shape. */
export const SYNC_SELECTION_STORAGE_KEY = "fit-reader.sync-selection.v1";

const STORAGE_VERSION = 1;

/** Filter, dedupe and order a selection; an empty or all-unknown list means the standard six. */
export function normalizeSyncSelection(areas: readonly string[]): AreaId[] {
  const wanted = new Set(areas.filter((area) => KNOWN_AREAS.has(area)));
  const ordered = SYNC_AREA_OPTIONS.map((option) => option.id).filter((id) => wanted.has(id));
  return ordered.length > 0 ? ordered : [...DEFAULT_SYNC_SELECTION];
}

/** Parse the stored JSON. Anything unreadable or from another version falls back to the default. */
export function parseSyncSelection(raw: string | null): AreaId[] {
  if (!raw) return [...DEFAULT_SYNC_SELECTION];
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
      return [...DEFAULT_SYNC_SELECTION];
    }
    const record = parsed as Record<string, unknown>;
    if (record.version !== STORAGE_VERSION || !Array.isArray(record.areas)) {
      return [...DEFAULT_SYNC_SELECTION];
    }
    return normalizeSyncSelection(
      record.areas.filter((area): area is string => typeof area === "string"),
    );
  } catch {
    return [...DEFAULT_SYNC_SELECTION];
  }
}

function readSelection(): AreaId[] {
  if (typeof window === "undefined") return [...DEFAULT_SYNC_SELECTION];
  try {
    return parseSyncSelection(window.localStorage.getItem(SYNC_SELECTION_STORAGE_KEY));
  } catch {
    return [...DEFAULT_SYNC_SELECTION];
  }
}

let selection: AreaId[] = readSelection();
const listeners = new Set<() => void>();

function sameSelection(left: AreaId[], right: AreaId[]): boolean {
  return left.length === right.length && left.every((area, index) => area === right[index]);
}

function persist(next: AreaId[]): void {
  if (typeof window === "undefined") return;
  try {
    window.localStorage.setItem(
      SYNC_SELECTION_STORAGE_KEY,
      JSON.stringify({ version: STORAGE_VERSION, areas: next }),
    );
  } catch {
    // A full or disabled store must not break the shell; the in-memory choice still applies.
  }
}

/** The current selection. Exported for the shell and for tests. */
export function getSyncSelection(): AreaId[] {
  return selection;
}

/** Replace the selection. An empty list is not allowed and becomes the standard six. */
export function setSyncSelection(next: readonly AreaId[]): void {
  const normalized = normalizeSyncSelection(next);
  if (sameSelection(selection, normalized)) return;
  selection = normalized;
  persist(selection);
  for (const listener of listeners) listener();
}

/** Add or remove one area. Removing the last selected area is refused, never an empty sync. */
export function withSyncArea(areas: readonly AreaId[], area: AreaId, selected: boolean): AreaId[] {
  if (!KNOWN_AREAS.has(area)) return normalizeSyncSelection(areas);
  if (selected) {
    if (areas.includes(area)) return normalizeSyncSelection(areas);
    return normalizeSyncSelection([...areas, area]);
  }
  if (areas.length <= 1) return normalizeSyncSelection(areas);
  return normalizeSyncSelection(areas.filter((current) => current !== area));
}

/** True when the area is part of the saved selection (a scoped caller may still override it). */
export function selectionIncludes(areas: readonly AreaId[], area: AreaId): boolean {
  return areas.includes(area);
}

/** True when the selection is exactly the untouched default. */
export function isDefaultSelection(areas: readonly AreaId[]): boolean {
  return sameSelection(normalizeSyncSelection(areas), DEFAULT_SYNC_SELECTION);
}

/** The areas a run uses: an explicit caller list wins, otherwise the saved selection. */
export function resolveSyncAreas(
  explicit: readonly AreaId[] | undefined,
  saved: readonly AreaId[],
): AreaId[] {
  return explicit ? [...explicit] : [...saved];
}

/**
 * The main button's word. The default selection keeps the plain `Sync now`; any other choice adds
 * the count, so a button that reads fewer areas never looks like the ordinary full run.
 */
export function syncNowLabel(areas: readonly AreaId[]): string {
  const normalized = normalizeSyncSelection(areas);
  if (sameSelection(normalized, DEFAULT_SYNC_SELECTION)) return "Sync now";
  if (sameSelection(normalized, ALL_SYNC_AREAS)) return "Sync now · all areas";
  const standard = normalized.filter((area) => STANDARD_SYNC_AREAS.includes(area)).length;
  const optional = normalized.length - standard;
  const base = `${standard} of ${STANDARD_SYNC_AREAS.length}`;
  return optional > 0 ? `Sync now · ${base} + ${optional}` : `Sync now · ${base}`;
}

/** The button's accessible name: the visible word plus the areas the run will read. */
export function syncNowAriaLabel(areas: readonly AreaId[]): string {
  const normalized = normalizeSyncSelection(areas);
  const names = SYNC_AREA_OPTIONS.filter((option) => normalized.includes(option.id)).map(
    (option) => option.label,
  );
  return `${syncNowLabel(normalized)}. Reads ${names.join(", ")}.`;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

/** The saved selection, reactive across the shell and the screens that describe omitted areas. */
export function useSyncSelection(): [AreaId[], (next: readonly AreaId[]) => void] {
  const areas = useSyncExternalStore(subscribe, getSyncSelection, getSyncSelection);
  return [areas, setSyncSelection];
}

/** Restore the untouched default without touching a browser store; tests only. */
export function resetSyncSelectionForTests(): void {
  selection = [...DEFAULT_SYNC_SELECTION];
  for (const listener of listeners) listener();
}
