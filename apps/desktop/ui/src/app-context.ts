import { createContext, useContext } from "react";

import type { AreaId } from "./data/types";

/** Actions the shell owns but a screen's empty state may need. */
export interface AppActions {
  openSync: (areas?: AreaId[]) => void;
}

/**
 * The areas the top bar's `Sync now` and the post-pairing first sync read.
 *
 * Music is included so the Music screen is read by the ordinary sync rather than by a scoped
 * refresh; a caller that asks for specific areas (for example `openSync(["music"])`) still gets
 * exactly those areas, not this list.
 */
export const DEFAULT_SYNC_AREAS: AreaId[] = [
  "device",
  "activity",
  "sleep",
  "workouts",
  "music",
  "files",
];

export const AppActionsContext = createContext<AppActions>({
  openSync: () => {},
});

export function useAppActions(): AppActions {
  return useContext(AppActionsContext);
}
