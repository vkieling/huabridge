/**
 * One small sport symbol per workout kind. The geometry is vendored from Tabler Icons v3.52.0
 * (outline set, MIT — see TABLER_ICONS_LICENSE.md) and rendered in the same outline style as the
 * rest of the icon set. The symbol comes from the typed `kind`, never from a device label, and is
 * decorative: the kind label stays beside it, so the shape is a cue rather than the only carrier of
 * meaning. Anything unrecognised gets the neutral activity trace so an unexpected kind never
 * renders an empty slot.
 *
 * Icon paths: Tabler Icons (https://tabler.io/icons), MIT License, Copyright (c) 2020-2026 Paweł
 * Kuna. Only the <path> geometry was copied; the SVG wrapper is local.
 */

import type { ReactNode } from "react";

import type { WorkoutKind } from "../data/types";

export type SportSymbol =
  | "run"
  | "trail"
  | "treadmill"
  | "walk"
  | "hike"
  | "cycle"
  | "indoor-cycle"
  | "swim"
  | "open-water-swim"
  | "strength"
  | "yoga"
  | "hiit"
  | "row"
  | "elliptical"
  | "generic";

const SYMBOL_BY_KIND: Record<WorkoutKind, SportSymbol> = {
  running: "run",
  trailRun: "trail",
  indoorRun: "treadmill",
  walking: "walk",
  hiking: "hike",
  cycling: "cycle",
  indoorCycle: "indoor-cycle",
  poolSwim: "swim",
  openWaterSwim: "open-water-swim",
  strengthTraining: "strength",
  yoga: "yoga",
  hiit: "hiit",
  rowingMachine: "row",
  elliptical: "elliptical",
  unknown: "generic",
};

function isWorkoutKind(kind: string): kind is WorkoutKind {
  return Object.prototype.hasOwnProperty.call(SYMBOL_BY_KIND, kind);
}

export function sportSymbolFor(kind: string | null | undefined): SportSymbol {
  if (kind === null || kind === undefined || !isWorkoutKind(kind)) return "generic";
  return SYMBOL_BY_KIND[kind];
}

/**
 * Tabler geometry per symbol. `cycle` and `indoor-cycle` deliberately share the bike drawing: the
 * outline set has no indoor-bike variant, and the label carries the distinction.
 */
const SHAPES: Record<SportSymbol, ReactNode> = {
  // tabler: run
  run: (
    <>
      <path d="M11.007 5a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />
      <path d="M4 17l5 1l.75 -1.5" />
      <path d="M15 21v-4l-4 -3l1 -6" />
      <path d="M7 12v-3l5 -1l3 3l3 1" />
    </>
  ),
  // tabler: mountain
  trail: (
    <>
      <path d="M3 20h18l-6.921 -14.612a2.3 2.3 0 0 0 -4.158 0l-6.921 14.612" />
      <path d="M7.5 11l2 2.5l2.5 -2.5l2 3l2.5 -2" />
    </>
  ),
  // tabler: treadmill
  treadmill: (
    <>
      <path d="M10 3a1 1 0 1 0 2 0a1 1 0 0 0 -2 0" />
      <path d="M3 14l4 1l.5 -.5" />
      <path d="M12 18v-3l-3 -2.923l.75 -5.077" />
      <path d="M6 10v-2l4 -1l2.5 2.5l2.5 .5" />
      <path d="M21 22a1 1 0 0 0 -1 -1h-16a1 1 0 0 0 -1 1" />
      <path d="M18 21l1 -11l2 -1" />
    </>
  ),
  // tabler: walk
  walk: (
    <>
      <path d="M12 4a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />
      <path d="M7 21l3 -4" />
      <path d="M16 21l-2 -4l-3 -3l1 -6" />
      <path d="M6 12l2 -3l4 -1l3 3l3 1" />
    </>
  ),
  // tabler: trekking
  hike: (
    <>
      <path d="M11 4a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />
      <path d="M7 21l2 -4" />
      <path d="M13 21v-4l-3 -3l1 -6l3 4l3 2" />
      <path d="M10 14l-1.827 -1.218a2 2 0 0 1 -.831 -2.15l.28 -1.117a2 2 0 0 1 1.939 -1.515h1.439l4 1l3 -2" />
      <path d="M17 12v9" />
      <path d="M16 20h2" />
    </>
  ),
  // tabler: bike
  cycle: (
    <>
      <path d="M2 18a3 3 0 1 0 6 0a3 3 0 0 0 -6 0" />
      <path d="M16 18a3 3 0 1 0 6 0a3 3 0 0 0 -6 0" />
      <path d="M12 19v-4l-3 -3l5 -4l2 3h3" />
      <path d="M13.007 5a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />
    </>
  ),
  // tabler: bike (shared with cycle)
  "indoor-cycle": (
    <>
      <path d="M2 18a3 3 0 1 0 6 0a3 3 0 0 0 -6 0" />
      <path d="M16 18a3 3 0 1 0 6 0a3 3 0 0 0 -6 0" />
      <path d="M12 19v-4l-3 -3l5 -4l2 3h3" />
      <path d="M13.007 5a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />
    </>
  ),
  // tabler: pool
  swim: (
    <>
      <path d="M2 20a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 2 -1a2.4 2.4 0 0 1 2 -1a2.4 2.4 0 0 1 2 1a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 2 -1a2.4 2.4 0 0 1 2 -1a2.4 2.4 0 0 1 2 1a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 2 -1" />
      <path d="M2 16a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 2 -1a2.4 2.4 0 0 1 2 -1a2.4 2.4 0 0 1 2 1a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 2 -1a2.4 2.4 0 0 1 2 -1a2.4 2.4 0 0 1 2 1a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 2 -1" />
      <path d="M15 12v-7.5a1.5 1.5 0 0 1 3 0" />
      <path d="M9 12v-7.5a1.5 1.5 0 0 0 -3 0" />
      <path d="M15 5l-6 0" />
      <path d="M9 10l6 0" />
    </>
  ),
  // tabler: swimming
  "open-water-swim": (
    <>
      <path d="M15 9a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />
      <path d="M6 11l4 -2l3.5 3l-1.5 2" />
      <path d="M3 16.75a2.4 2.4 0 0 0 1 .25a2.4 2.4 0 0 0 2 -1a2.4 2.4 0 0 1 2 -1a2.4 2.4 0 0 1 2 1a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 2 -1a2.4 2.4 0 0 1 2 -1a2.4 2.4 0 0 1 2 1a2.4 2.4 0 0 0 2 1a2.4 2.4 0 0 0 1 -.25" />
    </>
  ),
  // tabler: barbell
  strength: (
    <>
      <path d="M2 12h1" />
      <path d="M6 8h-2a1 1 0 0 0 -1 1v6a1 1 0 0 0 1 1h2" />
      <path d="M6 7v10a1 1 0 0 0 1 1h1a1 1 0 0 0 1 -1v-10a1 1 0 0 0 -1 -1h-1a1 1 0 0 0 -1 1" />
      <path d="M9 12h6" />
      <path d="M15 7v10a1 1 0 0 0 1 1h1a1 1 0 0 0 1 -1v-10a1 1 0 0 0 -1 -1h-1a1 1 0 0 0 -1 1" />
      <path d="M18 8h2a1 1 0 0 1 1 1v6a1 1 0 0 1 -1 1h-2" />
      <path d="M22 12h-1" />
    </>
  ),
  // tabler: pray (seated with hands together; distinct from the striding run/walk outlines)
  yoga: (
    <>
      <path d="M11 5a1 1 0 1 0 2 0a1 1 0 1 0 -2 0" />
      <path d="M7 20h8l-4 -4v-7l4 3l2 -2" />
    </>
  ),
  // tabler: flame
  hiit: (
    <path d="M12 10.941c2.333 -3.308 .167 -7.823 -1 -8.941c0 3.395 -2.235 5.299 -3.667 6.706c-1.43 1.408 -2.333 3.294 -2.333 5.588c0 3.704 3.134 6.706 7 6.706c3.866 0 7 -3.002 7 -6.706c0 -1.712 -1.232 -4.403 -2.333 -5.588c-2.084 3.353 -3.257 3.353 -4.667 2.235" />
  ),
  // tabler: kayak
  row: (
    <>
      <path d="M6.414 6.414a2 2 0 0 0 0 -2.828l-1.414 -1.414l-2.828 2.828l1.414 1.414a2 2 0 0 0 2.828 0" />
      <path d="M17.586 17.586a2 2 0 0 0 0 2.828l1.414 1.414l2.828 -2.828l-1.414 -1.414a2 2 0 0 0 -2.828 0" />
      <path d="M6.5 6.5l11 11" />
      <path d="M22 2.5c-9.983 2.601 -17.627 7.952 -20 19.5c9.983 -2.601 17.627 -7.952 20 -19.5" />
      <path d="M6.5 12.5l5 5" />
      <path d="M12.5 6.5l5 5" />
    </>
  ),
  // tabler: stretching-2
  elliptical: (
    <>
      <path d="M6.5 21l3.5 -5" />
      <path d="M5 11l7 -2" />
      <path d="M16 21l-4 -7v-5l7 -4" />
      <path d="M9.007 6a2 2 0 1 0 4 0a2 2 0 1 0 -4 0" />
    </>
  ),
  // tabler: activity
  generic: <path d="M3 12h4l3 8l4 -16l3 8h4" />,
};

interface WorkoutKindIconProps {
  kind: string | null | undefined;
  size?: number;
  /** The sport hue for the mark; omit to inherit the neutral label colour. */
  color?: string;
}

export function WorkoutKindIcon({ kind, size = 18, color }: WorkoutKindIconProps) {
  const symbol = sportSymbolFor(kind);
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      style={color ? { color } : undefined}
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      data-sport={symbol}
    >
      {SHAPES[symbol]}
    </svg>
  );
}
