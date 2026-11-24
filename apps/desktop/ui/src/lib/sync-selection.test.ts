/**
 * The saved sync selection: the standard six by default, validated on every read, and never empty.
 */

import { afterEach, describe, expect, it } from "vitest";

import type { AreaId } from "../data/types";
import {
  ALL_SYNC_AREAS,
  DEFAULT_SYNC_SELECTION,
  STANDARD_SYNC_AREAS,
  SYNC_AREA_OPTIONS,
  getSyncSelection,
  isDefaultSelection,
  normalizeSyncSelection,
  parseSyncSelection,
  resetSyncSelectionForTests,
  resolveSyncAreas,
  selectionIncludes,
  setSyncSelection,
  syncNowAriaLabel,
  syncNowLabel,
  withSyncArea,
} from "./sync-selection";

afterEach(() => resetSyncSelectionForTests());

describe("sync selection defaults", () => {
  it("selects every standard area and no optional extras on a fresh install", () => {
    expect(parseSyncSelection(null)).toEqual([
      "device",
      "activity",
      "sleep",
      "workouts",
      "music",
      "files",
    ]);
    expect(parseSyncSelection(null)).toEqual(DEFAULT_SYNC_SELECTION);
    expect(DEFAULT_SYNC_SELECTION).toEqual(STANDARD_SYNC_AREAS);
    expect(ALL_SYNC_AREAS).toEqual([...STANDARD_SYNC_AREAS, "alarms", "watchfaces", "apps"]);
  });

  it("offers no p2p area because no screen renders its dictionary", () => {
    expect(SYNC_AREA_OPTIONS.some((option) => option.id === ("p2p" as never))).toBe(false);
    expect(SYNC_AREA_OPTIONS).toHaveLength(9);
  });
});

describe("sync selection storage", () => {
  it("falls back to all standard areas for unreadable or foreign values", () => {
    for (const raw of [
      "",
      "{not json",
      "[]",
      "null",
      '{"version":2,"areas":["sleep"]}',
      '{"version":1}',
      '{"version":1,"areas":"sleep"}',
    ]) {
      expect(parseSyncSelection(raw)).toEqual(DEFAULT_SYNC_SELECTION);
    }
  });

  it("drops unknown ids, duplicates and keeps the menu's order", () => {
    const parsed = parseSyncSelection(
      '{"version":1,"areas":["workouts","p2p","sleep","workouts","contacts","music"]}',
    );

    expect(parsed).toEqual(["sleep", "workouts", "music"]);
  });

  it("refuses an empty saved selection and falls back to all standard areas", () => {
    expect(parseSyncSelection('{"version":1,"areas":[]}')).toEqual(DEFAULT_SYNC_SELECTION);
    expect(normalizeSyncSelection(["nope"])).toEqual(DEFAULT_SYNC_SELECTION);
  });

  it("keeps a chosen subset and never lets the last area be removed", () => {
    setSyncSelection(["music"]);
    expect(getSyncSelection()).toEqual(["music"]);

    setSyncSelection([]);
    expect(getSyncSelection()).toEqual(DEFAULT_SYNC_SELECTION);

    expect(withSyncArea(["music"], "music", false)).toEqual(["music"]);
    expect(withSyncArea(["music"], "sleep", true)).toEqual(["sleep", "music"]);
    expect(withSyncArea(DEFAULT_SYNC_SELECTION, "alarms", true)).toEqual([
      ...STANDARD_SYNC_AREAS,
      "alarms",
    ]);
    expect(withSyncArea(DEFAULT_SYNC_SELECTION, "device", false)).toEqual([
      "activity",
      "sleep",
      "workouts",
      "music",
      "files",
    ]);
  });
});

describe("sync selection semantics", () => {
  it("lets an explicit screen list bypass the saved selection", () => {
    const saved: AreaId[] = ["sleep", "music"];

    expect(resolveSyncAreas(undefined, saved)).toEqual(saved);
    expect(resolveSyncAreas([], saved)).toEqual([]);
    expect(resolveSyncAreas(["files"], saved)).toEqual(["files"]);
    expect(selectionIncludes(saved, "music")).toBe(true);
    expect(selectionIncludes(saved, "workouts")).toBe(false);
  });

  it("keeps the plain label for the default and counts any other choice", () => {
    expect(isDefaultSelection(DEFAULT_SYNC_SELECTION)).toBe(true);
    expect(syncNowLabel(DEFAULT_SYNC_SELECTION)).toBe("Sync now");

    expect(syncNowLabel(["device", "activity", "sleep", "workouts"])).toBe("Sync now · 4 of 6");
    expect(syncNowLabel(["activity", "sleep"])).toBe("Sync now · 2 of 6");
    expect(syncNowLabel([...STANDARD_SYNC_AREAS, "alarms"])).toBe("Sync now · 6 of 6 + 1");
    expect(syncNowLabel([...ALL_SYNC_AREAS])).toBe("Sync now · all areas");
  });

  it("names the areas in the accessible label", () => {
    expect(syncNowAriaLabel(["music", "files"])).toBe(
      "Sync now · 2 of 6. Reads Music, Files.",
    );
    expect(syncNowAriaLabel(DEFAULT_SYNC_SELECTION)).toContain(
      "Reads Device, Activity, Sleep, Workouts, Music, Files.",
    );
  });
});
