/**
 * The local, model-keyed artwork catalog for the watch identity block.
 *
 * Only the Watch Fit 4 has a specific illustration. Every other model — including the Fit 4 Pro,
 * which shares the registry coordinator but is a different case — gets the generic watch mark.
 * The catalog is a cosmetic keyed lookup, not a support claim: a generic mark is shown for any
 * model this build has not been verified against, and no artwork is downloaded at runtime.
 *
 * The Fit 4 entry is a hand-drawn vector silhouette (see `WatchArt.tsx`), not a product photograph.
 * It is an illustration, intentionally theme-neutral and redistributable with this repository.
 */

import { watchDisplayName } from "./identity";
import type { ConnectionSnapshot } from "../data/types";

/** The artwork keys the sidebar knows. */
export type WatchModelKey = "watch-fit-4" | "generic";

/** One catalog row. */
export interface WatchArtwork {
  /** Stable key, also rendered as `data-model` for tests and styles. */
  key: WatchModelKey;
  /** What the drawing depicts. */
  label: string;
  /** True only for a model-specific drawing; the generic mark is a plain watch outline. */
  illustrated: boolean;
}

/** The local catalog. Adding a row is a deliberate, verified-model decision. */
export const WATCH_ARTWORK: Record<WatchModelKey, WatchArtwork> = {
  "watch-fit-4": {
    key: "watch-fit-4",
    label: "Illustration of a HUAWEI WATCH FIT 4",
    illustrated: true,
  },
  generic: {
    key: "generic",
    label: "Generic watch mark",
    illustrated: false,
  },
};

function normalized(name: string | null | undefined): string {
  return name?.replace(/\s+/g, " ").trim().toLowerCase() ?? "";
}

/**
 * The catalog key for a recognized model name.
 *
 * A name is matched against the displayed identities this build can receive: the advertised
 * Bluetooth name (`HUAWEI WATCH FIT 4-EXAMPLE`), the registry label (`HUAWEI WATCH FIT 4`), the
 * demo name (`SIM Fit 4 (demo)`) and the documented product model alias (`SYA-B19`). The Fit 4 Pro
 * is excluded on purpose because its case is a different model.
 */
export function watchModelKey(...names: Array<string | null | undefined>): WatchModelKey {
  for (const name of names) {
    const value = normalized(name);
    if (!value) continue;
    if (value.includes("sya-b19")) return "watch-fit-4";
    if (!/watch\s*fit\s*4/.test(value) && !/sim\s*fit\s*4/.test(value)) continue;
    if (/fit\s*4\s*pro/.test(value)) return "generic";
    return "watch-fit-4";
  }
  return "generic";
}

/**
 * The catalog row for a link snapshot.
 *
 * The connected model id is the authoritative key; the display-name matching stays as a fallback
 * for older snapshots and mock data that predate the `model` field. A model without an
 * illustration still gets the generic mark, never the Fit 4 drawing.
 */
export function watchArtwork(link: ConnectionSnapshot | null | undefined): WatchArtwork {
  if (link?.model?.id === "watch-fit-4") return WATCH_ARTWORK["watch-fit-4"];
  return WATCH_ARTWORK[watchModelKey(watchDisplayName(link), link?.model?.displayName)];
}
