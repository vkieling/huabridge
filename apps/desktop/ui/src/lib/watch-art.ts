/**
 * The local, model-keyed artwork catalog for the watch identity block.
 *
 * Every watch in the Fit family has its own simple illustration: the verified Watch Fit 4 and the
 * experimental Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro. A Fit family id this build has no drawing
 * for falls back to the family outline, and everything else keeps the generic watch mark. The
 * catalog is a cosmetic keyed lookup, not a support claim: a drawing never means the model is
 * verified.
 *
 * The drawings are hand-drawn vector silhouettes (see `WatchArt.tsx`), not product photographs.
 * They are intentionally theme-neutral and redistributable with this repository.
 */

import { sanitizeWatchName, watchDisplayName } from "./identity";
import type { ConnectionSnapshot } from "../data/types";

/** The artwork keys the sidebar knows. */
export type WatchModelKey =
  | "watch-fit-3"
  | "watch-fit-4"
  | "watch-fit-4-pro"
  | "watch-fit-5"
  | "watch-fit-5-pro"
  | "fit-family"
  | "generic";

/** One catalog row. */
export interface WatchArtwork {
  /** Stable key, also rendered as `data-model` for tests and styles. */
  key: WatchModelKey;
  /** What the drawing depicts. */
  label: string;
  /** True only for a model-specific drawing; the generic marks are plain watch outlines. */
  illustrated: boolean;
}

/** The local catalog. Adding a model-specific row is a deliberate design decision. */
export const WATCH_ARTWORK: Record<WatchModelKey, WatchArtwork> = {
  "watch-fit-3": {
    key: "watch-fit-3",
    label: "Illustration of a Huawei Watch Fit 3",
    illustrated: true,
  },
  "watch-fit-4": {
    key: "watch-fit-4",
    label: "Illustration of a Huawei Watch Fit 4",
    illustrated: true,
  },
  "watch-fit-4-pro": {
    key: "watch-fit-4-pro",
    label: "Illustration of a Huawei Watch Fit 4 Pro",
    illustrated: true,
  },
  "watch-fit-5": {
    key: "watch-fit-5",
    label: "Illustration of a Huawei Watch Fit 5",
    illustrated: true,
  },
  "watch-fit-5-pro": {
    key: "watch-fit-5-pro",
    label: "Illustration of a Huawei Watch Fit 5 Pro",
    illustrated: true,
  },
  "fit-family": {
    key: "fit-family",
    label: "Fit family watch outline",
    illustrated: false,
  },
  generic: {
    key: "generic",
    label: "Generic watch mark",
    illustrated: false,
  },
};

/**
 * The friendly product name for each illustrated model.
 *
 * The registry and the watch's own product info carry a full model name
 * (`Huawei Watch Fit 4`); the shell's subtitle reads better as the short product name. The family
 * and generic marks have no row here: those fall back to the name the snapshot carries.
 */
const MODEL_NAMES: Partial<Record<WatchModelKey, string>> = {
  "watch-fit-3": "Watch Fit 3",
  "watch-fit-4": "Watch Fit 4",
  "watch-fit-4-pro": "Watch Fit 4 Pro",
  "watch-fit-5": "Watch Fit 5",
  "watch-fit-5-pro": "Watch Fit 5 Pro",
};

/**
 * The model ids the catalog keys directly.
 *
 * These are the registry ids the app can receive in `ConnectionSnapshot.model.id`; the demo and
 * older snapshots also use the shorter `watch-fit-4` spelling.
 */
const MODEL_IDS: Record<string, WatchModelKey> = {
  "huawei-watch-fit-3": "watch-fit-3",
  "huawei-watch-fit-4": "watch-fit-4",
  "huawei-watch-fit-4-pro": "watch-fit-4-pro",
  "huawei-watch-fit-5": "watch-fit-5",
  "huawei-watch-fit-5-pro": "watch-fit-5-pro",
  "watch-fit-3": "watch-fit-3",
  "watch-fit-4": "watch-fit-4",
  "watch-fit-4-pro": "watch-fit-4-pro",
  "watch-fit-5": "watch-fit-5",
  "watch-fit-5-pro": "watch-fit-5-pro",
};

function normalized(name: string | null | undefined): string {
  return name?.replace(/\s+/g, " ").trim().toLowerCase() ?? "";
}

/**
 * The catalog key for a recognized model name.
 *
 * A name is matched against the displayed identities this build can receive: the advertised
 * Bluetooth name (`HUAWEI WATCH FIT 3-EXAMPLE`), the registry label (`Huawei Watch Fit 4`), the
 * demo name (`SIM Fit 4 (demo)`) and the documented product model alias (`SYA-B19`, the Fit 4).
 * A Fit family name without its own entry keeps the family outline; every other watch keeps the
 * generic mark.
 */
export function watchModelKey(...names: Array<string | null | undefined>): WatchModelKey {
  for (const name of names) {
    const value = normalized(name);
    if (!value) continue;
    if (value.includes("sya-b19")) return "watch-fit-4";
    if (/fit\s*4\s*pro/.test(value)) return "watch-fit-4-pro";
    if (/fit\s*5\s*pro/.test(value)) return "watch-fit-5-pro";
    if (/fit\s*3/.test(value)) return "watch-fit-3";
    if (/fit\s*5/.test(value)) return "watch-fit-5";
    if (/fit\s*4/.test(value)) return "watch-fit-4";
    if (/watch\s*fit|sim\s*fit/.test(value)) return "fit-family";
  }
  return "generic";
}

/**
 * The catalog row for a link snapshot.
 *
 * The connected model id is the authoritative key; the display-name matching stays as a fallback
 * for older snapshots and mock data that predate the `model` field. A model without an
 * illustration still gets the family or generic mark, never another model's drawing.
 */
export function watchArtwork(link: ConnectionSnapshot | null | undefined): WatchArtwork {
  const id = link?.model?.id;
  if (id) {
    if (id in MODEL_IDS) return WATCH_ARTWORK[MODEL_IDS[id]];
    // A Fit family row this build has no drawing for keeps the family outline.
    if (id.startsWith("huawei-watch-fit-") || id.startsWith("watch-fit-")) {
      return WATCH_ARTWORK["fit-family"];
    }
  }
  return WATCH_ARTWORK[watchModelKey(watchDisplayName(link), link?.model?.displayName)];
}

/**
 * The friendly product name for a link, such as `Watch Fit 4`.
 *
 * Only the illustrated rows have a friendly spelling; an unknown Fit or any other watch keeps the
 * name the snapshot carries (the registry's display name, then the advertised Bluetooth name).
 * Both candidates pass through `sanitizeWatchName`, so a legacy address-like value never reaches
 * the shell — it becomes the neutral `Huawei watch` instead.
 */
export function watchFriendlyName(
  link: ConnectionSnapshot | null | undefined,
  fallback?: string | null,
): string {
  const advertised =
    fallback?.trim() || link?.model?.displayName?.trim() || link?.deviceName;
  return MODEL_NAMES[watchArtwork(link).key] ?? sanitizeWatchName(advertised);
}
