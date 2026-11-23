/**
 * One small sport symbol per workout kind, drawn in the same outline style as the rest of the icon
 * set. The symbol comes from the typed `kind`, never from a device label, and is decorative: the
 * kind label stays beside it, so the shape is a cue rather than the only carrier of meaning.
 * Anything unrecognised gets the neutral spark so an unexpected kind never renders an empty slot.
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

const SHAPES: Record<SportSymbol, ReactNode> = {
  run: (
    <>
      <circle cx="14.6" cy="4.9" r="1.9" />
      <path d="M13.5 8.2 10.9 12.1" />
      <path d="M13.5 8.2 17 9.6M13.5 8.2l-3.4.9" />
      <path d="M10.9 12.1 14 14.4l-1.4 5.4 1.6.2M10.9 12.1l-3.3 2.7 1.6 4.6" />
    </>
  ),
  trail: (
    <>
      <path d="M3 19.5 9.5 7.8l3.4 6.2 1.9-2.9 6.2 8.4Z" />
      <path d="M7.7 14.5c1.5 1.1 2.3.2 3.4-1" strokeDasharray="1 2.8" />
    </>
  ),
  treadmill: (
    <>
      <path d="M3 20h18" />
      <path d="M5.2 20 13.6 11.4M7.4 20l7.5-7.6" />
      <path d="M13.6 11.4V6.2H18M16.6 6.2v3.4" />
    </>
  ),
  walk: (
    <>
      <circle cx="12" cy="4.7" r="1.9" />
      <path d="M12 7.5v5" />
      <path d="M12 8.9 9.4 10.2M12 8.9l2.6 1.5" />
      <path d="M12 12.5 9.9 16.8l-1.5 3.3M12 12.5l2.2 4.2 1.3 3.4" />
    </>
  ),
  hike: (
    <>
      <circle cx="11.8" cy="4.7" r="1.8" />
      <path d="M11.8 7.4v4.9" />
      <rect x="7.4" y="7.9" width="2.4" height="3.8" rx="1" fill="currentColor" fillOpacity="0.2" />
      <path d="M11.8 8.7l-2.6 1.4M11.8 8.7l2.4 1.2" />
      <path d="M11.8 12.3 9.6 16.4l-1.1 3.5M11.8 12.3l2.1 4.1 1.1 3.5" />
      <path d="M18.6 5.8v13.7M18.6 5.8h-1.8" />
    </>
  ),
  cycle: (
    <>
      <circle cx="18.5" cy="17.5" r="3.3" />
      <circle cx="5.5" cy="17.5" r="3.3" />
      <circle cx="15" cy="5" r="1" />
      <path d="M12 17.5V14l-3-3 4-3 2 3h2" />
    </>
  ),
  "indoor-cycle": (
    <>
      <circle cx="17.6" cy="15.8" r="3" />
      <circle cx="6.4" cy="15.8" r="3" />
      <path d="M6.4 15.8 10 9.2h4l3.6 6.6" />
      <path d="M10 9.2 15.4 15.8M12.1 9.2h1.9" />
      <path d="M3.2 20.4h17.6M6.4 18.8v1.6" />
    </>
  ),
  swim: (
    <>
      <circle cx="7.8" cy="9.4" r="2" />
      <path d="M9.8 11.4 15.2 13h4M10.6 12.6l3.8-3.4" />
      <path d="M3 18.6c1.5-1.5 3-1.5 4.5 0s3 1.5 4.5 0 3-1.5 4.5 0 2.7 1.4 3.5.6" />
    </>
  ),
  "open-water-swim": (
    <>
      <circle cx="7.8" cy="9.4" r="2" />
      <path d="M9.8 11.4 15.2 13h4M10.6 12.6l3.8-3.4" />
      <path d="M3 17.4c1.5-1.5 3-1.5 4.5 0s3 1.5 4.5 0 3-1.5 4.5 0 2.7 1.4 3.5.6" />
      <path d="M3 21c1.5-1.5 3-1.5 4.5 0s3 1.5 4.5 0 3-1.5 4.5 0 2.7 1.4 3.5.6" />
      <circle cx="19" cy="5" r="2" />
    </>
  ),
  strength: (
    <>
      <rect x="7.2" y="8.6" width="3" height="6.8" rx="1" />
      <rect x="13.8" y="8.6" width="3" height="6.8" rx="1" />
      <path d="M10.2 12h3.6M4.8 10.4v3.2M19.2 10.4v3.2" />
    </>
  ),
  yoga: (
    <>
      <circle cx="12" cy="5.2" r="1.9" />
      <path d="M12 7.8v3.4" />
      <path d="M12 9.4 8.6 12M12 9.4l3.4 2.6" />
      <path d="M5.6 16.4c0-2.4 2.9-4 6.4-4s6.4 1.6 6.4 4" />
      <path d="M4.4 18.6h15.2" />
    </>
  ),
  hiit: (
    <>
      <circle cx="12" cy="4.6" r="1.9" />
      <path d="M12 7.2v4.6" />
      <path d="M12 8.4 8.4 6.6M12 8.4l3.6-1.8" />
      <path d="M12 11.8 9 15.6v4M12 11.8l3 3.8v4" />
    </>
  ),
  row: (
    <>
      <path d="M3.4 17.8c1.4 1.3 2.8 1.3 4.2 0s2.8-1.3 4.2 0 2.8 1.3 4.2 0 2.5-1.2 3.2-.5" />
      <path d="M5.2 14.4h13.6l-2 2.6H7.2l-2-2.6Z" />
      <circle cx="9.8" cy="8.4" r="1.8" />
      <path d="M9.8 10.4v2.2M11.4 11.6l3.6 2M14.6 6.4l2.4 6" />
    </>
  ),
  elliptical: (
    <>
      <path d="M4 20.5h16" />
      <path d="M8.2 20.5V11M15.8 20.5V11" />
      <path d="M8.2 11 4.8 5.4M15.8 11l3.4-5.6" />
      <path d="M8.2 14.4h7.6M9.2 20.5 11 16.8M14.8 20.5 13 16.8" />
    </>
  ),
  generic: (
    <path d="M12 3.6c.6 4.4 2.8 6.6 7.2 7.2-4.4.6-6.6 2.8-7.2 7.2-.6-4.4-2.8-6.6-7.2-7.2 4.4-.6 6.6-2.8 7.2-7.2Z" />
  ),
};

interface WorkoutKindIconProps {
  kind: string | null | undefined;
  size?: number;
}

export function WorkoutKindIcon({ kind, size = 18 }: WorkoutKindIconProps) {
  const symbol = sportSymbolFor(kind);
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.8}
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
