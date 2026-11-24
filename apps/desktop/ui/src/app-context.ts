import { createContext, useContext } from "react";

import type { AreaId } from "./data/types";

/** Actions and shared state the shell owns but a screen's controls may need. */
export interface AppActions {
  openSync: (areas?: AreaId[]) => void;
  /**
   * True from the accepted start of one sync through cancellation teardown and the final refresh.
   * Screens disable their sync controls on it; it says nothing about the Bluetooth link.
   */
  syncBusy: boolean;
  /**
   * True while the app's music queue is uploading or has confirmed items waiting.
   *
   * The watch accepts one operation at a time, so a sync control must be disabled while this is set
   * just as an upload is disabled while `syncBusy` is set. The shell's `openSync` refuses in either
   * direction even if a caller misses the flag.
   */
  uploadBusy: boolean;
  /**
   * True while a music delete owns the watch's connection.
   *
   * It is a watch write like an upload: sync controls and the upload queue must wait, and the
   * Music screen's own delete button is disabled on it. The shell's `openSync` and the transfer
   * queue also refuse while it is set.
   */
  manageBusy: boolean;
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
  syncBusy: false,
  uploadBusy: false,
  manageBusy: false,
});

export function useAppActions(): AppActions {
  return useContext(AppActionsContext);
}
