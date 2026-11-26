/**
 * One decorative symbol per Music tab.
 *
 * Files, On watch and Transfers use Tabler outline geometry (MIT, see `TABLER_ICONS_LICENSE.md`);
 * the four services use their brand glyphs, which are single-colour and inlined so the tab bar has
 * no network or package dependency. YouTube and Spotify are Tabler brand outlines; Pocket Casts and
 * Apple Music are the Simple Icons marks (CC0 1.0), because the Tabler outline set has no Pocket
 * Casts glyph. The fill-only Simple Icons paths are rendered with `fill="currentColor"`, the Tabler
 * paths keep their stroke.
 *
 * The icon is decorative: `aria-hidden` and the label stays beside it, so nothing depends on the
 * shape alone.
 *
 * Brand icon paths: Tabler Icons (https://tabler.io/icons), MIT License, Copyright (c) 2020-2026
 * Paweł Kuna; Pocket Casts and Apple Music paths: Simple Icons (https://simpleicons.org), CC0 1.0
 * Universal. Only the `<path>` geometry was copied; the SVG wrapper is local.
 */

import type { ReactNode } from "react";

import { brandColor } from "../../lib/palette";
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
  // simple-icons: applemusic
  "apple-music": {
    kind: "filled",
    path: "M23.994 6.124a9.23 9.23 0 00-.24-2.19c-.317-1.31-1.062-2.31-2.18-3.043a5.022 5.022 0 00-1.877-.726 10.496 10.496 0 00-1.564-.15c-.04-.003-.083-.01-.124-.013H5.986c-.152.01-.303.017-.455.026-.747.043-1.49.123-2.193.4-1.336.53-2.3 1.452-2.865 2.78-.192.448-.292.925-.363 1.408-.056.392-.088.785-.1 1.18 0 .032-.007.062-.01.093v12.223c.01.14.017.283.027.424.05.815.154 1.624.497 2.373.65 1.42 1.738 2.353 3.234 2.801.42.127.856.187 1.293.228.555.053 1.11.06 1.667.06h11.03a12.5 12.5 0 001.57-.1c.822-.106 1.596-.35 2.295-.81a5.046 5.046 0 001.88-2.207c.186-.42.293-.87.37-1.324.113-.675.138-1.358.137-2.04-.002-3.8 0-7.595-.003-11.393zm-6.423 3.99v5.712c0 .417-.058.827-.244 1.206-.29.59-.76.962-1.388 1.14-.35.1-.706.157-1.07.173-.95.045-1.773-.6-1.943-1.536a1.88 1.88 0 011.038-2.022c.323-.16.67-.25 1.018-.324.378-.082.758-.153 1.134-.24.274-.063.457-.23.51-.516a.904.904 0 00.02-.193c0-1.815 0-3.63-.002-5.443a.725.725 0 00-.026-.185c-.04-.15-.15-.243-.304-.234-.16.01-.318.035-.475.066-.76.15-1.52.303-2.28.456l-2.325.47-1.374.278c-.016.003-.032.01-.048.013-.277.077-.377.203-.39.49-.002.042 0 .086 0 .13-.002 2.602 0 5.204-.003 7.805 0 .42-.047.836-.215 1.227-.278.64-.77 1.04-1.434 1.233-.35.1-.71.16-1.075.172-.96.036-1.755-.6-1.92-1.544-.14-.812.23-1.685 1.154-2.075.357-.15.73-.232 1.108-.31.287-.06.575-.116.86-.177.383-.083.583-.323.6-.714v-.15c0-2.96 0-5.922.002-8.882 0-.123.013-.25.042-.37.07-.285.273-.448.546-.518.255-.066.515-.112.774-.165.733-.15 1.466-.296 2.2-.444l2.27-.46c.67-.134 1.34-.27 2.01-.403.22-.043.442-.088.663-.106.31-.025.523.17.554.482.008.073.012.148.012.223.002 1.91.002 3.822 0 5.732z",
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

/** Brand marks keep their service's colour; the neutral tabs inherit the surrounding text. */
const BRAND: Partial<Record<MusicTab, "pocketcasts" | "youtube" | "spotify" | "applemusic">> = {
  "pocket-casts": "pocketcasts",
  youtube: "youtube",
  spotify: "spotify",
  "apple-music": "applemusic",
};

export function MusicTabIcon({ tab, size = 16 }: { tab: MusicTab; size?: number }) {
  const icon = ICONS[tab];
  const brand = BRAND[tab];
  const style = brand ? { color: brandColor(brand) } : undefined;
  if (icon.kind === "filled") {
    return (
      <svg
        className="tab-icon"
        width={size}
        height={size}
        viewBox="0 0 24 24"
        fill="currentColor"
        style={style}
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
      style={style}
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
