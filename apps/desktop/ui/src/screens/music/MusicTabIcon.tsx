/**
 * One decorative symbol per Music tab.
 *
 * Files, On watch and Transfers use Tabler outline geometry (MIT, see `TABLER_ICONS_LICENSE.md`);
 * the three services use their brand glyphs, which are single-colour and inlined so the tab bar has
 * no network or package dependency. YouTube and Spotify are Tabler brand outlines; Pocket Casts is
 * the Simple Icons mark (CC0 1.0), because the Tabler outline set has no Pocket Casts glyph. The
 * fill-only Simple Icons path is rendered with `fill="currentColor"`, the Tabler paths keep their
 * stroke.
 *
 * The icon is decorative: `aria-hidden` and the label stays beside it, so nothing depends on the
 * shape alone.
 *
 * Brand icon paths: Tabler Icons (https://tabler.io/icons), MIT License, Copyright (c) 2020-2026
 * Paweł Kuna; Pocket Casts path: Simple Icons (https://simpleicons.org), CC0 1.0 Universal. Only
 * the `<path>` geometry was copied; the SVG wrapper is local.
 */

import type { ReactNode } from "react";

import type { MusicTab } from "./tab-state";

interface TablerIcon {
  kind: "outline";
  paths: ReactNode;
}

interface SimpleIcon {
  kind: "filled";
  path: string;
}

const ICONS: Record<MusicTab, TablerIcon | SimpleIcon> = {
  // tabler: device-watch
  library: {
    kind: "outline",
    paths: (
      <>
        <path d="M6 9a3 3 0 0 1 3 -3h6a3 3 0 0 1 3 3v6a3 3 0 0 1 -3 3h-6a3 3 0 0 1 -3 -3v-6" />
        <path d="M9 18v3h6v-3" />
        <path d="M9 6v-3h6v3" />
      </>
    ),
  },
  // tabler: folder
  files: {
    kind: "outline",
    paths: (
      <path d="M5 4h4l3 3h7a2 2 0 0 1 2 2v8a2 2 0 0 1 -2 2h-14a2 2 0 0 1 -2 -2v-11a2 2 0 0 1 2 -2" />
    ),
  },
  // simple-icons: pocketcasts
  "pocket-casts": {
    kind: "filled",
    path: "M12,0C5.372,0,0,5.372,0,12c0,6.628,5.372,12,12,12c6.628,0,12-5.372,12-12 C24,5.372,18.628,0,12,0z M15.564,12c0-1.968-1.596-3.564-3.564-3.564c-1.968,0-3.564,1.595-3.564,3.564 c0,1.968,1.595,3.564,3.564,3.564V17.6c-3.093,0-5.6-2.507-5.6-5.6c0-3.093,2.507-5.6,5.6-5.6c3.093,0,5.6,2.507,5.6,5.6H15.564z M19,12c0-3.866-3.134-7-7-7c-3.866,0-7,3.134-7,7c0,3.866,3.134,7,7,7v2.333c-5.155,0-9.333-4.179-9.333-9.333 c0-5.155,4.179-9.333,9.333-9.333c5.155,0,9.333,4.179,9.333,9.333H19z",
  },
  // tabler: brand-youtube
  youtube: {
    kind: "outline",
    paths: (
      <>
        <path d="M2 8a4 4 0 0 1 4 -4h12a4 4 0 0 1 4 4v8a4 4 0 0 1 -4 4h-12a4 4 0 0 1 -4 -4v-8" />
        <path d="M10 9l5 3l-5 3l0 -6" />
      </>
    ),
  },
  // tabler: brand-spotify
  spotify: {
    kind: "outline",
    paths: (
      <>
        <path d="M3 12a9 9 0 1 0 18 0a9 9 0 1 0 -18 0" />
        <path d="M8 11.973c2.5 -1.473 5.5 -.973 7.5 .527" />
        <path d="M9 15c1.5 -1 4 -1 5 .5" />
        <path d="M7 9c2 -1 6 -2 10 .5" />
      </>
    ),
  },
  // tabler: arrows-exchange
  transfers: {
    kind: "outline",
    paths: (
      <>
        <path d="M7 10h14l-4 -4" />
        <path d="M17 14h-14l4 4" />
      </>
    ),
  },
};

export function MusicTabIcon({ tab, size = 16 }: { tab: MusicTab; size?: number }) {
  const icon = ICONS[tab];
  if (icon.kind === "filled") {
    return (
      <svg
        className="tab-icon"
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="currentColor"
        aria-hidden="true"
        focusable="false"
        data-icon={tab}
      >
        <path d={icon.path} />
      </svg>
    );
  }
  return (
    <svg
      className="tab-icon"
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth={1.75}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      data-icon={tab}
    >
      {icon.paths}
    </svg>
  );
}
