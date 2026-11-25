import { createContext, useContext } from "react";

import type { AreaId } from "./data/types";
import type { DataScope } from "./lib/data-scope";
import { STANDARD_SYNC_AREAS } from "./lib/sync-selection";

/** Options for a shell-started sync. */
export interface OpenSyncOptions {
  /**
   * Run the same sync without opening the progress dialog. The top bar still shows the pill and a
   * Cancel control, and the operation lock, progress events, history and final refresh are
   * unchanged; a failed area still reaches the same sync status the screen already reads. Screens
   * use this for automatic reads that must not cover their content.
   */
  background?: boolean;
}

/** Actions and shared state the shell owns but a screen's controls may need. */
export interface AppActions {
  /**
   * The watch and store this screen's reads belong to. The shell sets it from the connection and
   * the demo switch; an isolated screen test may omit it and reads stay in the unscoped key space.
   */
  scope?: DataScope;
  /**
   * Starts one sync. Without areas it uses the saved selection; an explicit list wins. A
   * `background` run keeps the dialog closed, but shares the one-operation lock, progress events,
   * history and top-bar cancel control with a normal run.
   */
  openSync: (areas?: AreaId[], options?: OpenSyncOptions) => void;
  /**
   * True from the accepted start of one sync through cancellation teardown and the final refresh.
   * Screens disable their sync controls on it; it says nothing about the Bluetooth link.
   */
  syncBusy: boolean;
  /**
   * True while the one startup authentication check owns the watch. It is read-only and closes the
   * link, but it is still the watch's one operation, so every manual watch action waits. Optional
   * because a screen's isolated test provider predates the startup check; the shell always sets it.
   */
  startupBusy?: boolean;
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
 * The areas a full run reads: the six standard areas, and the post-pairing first sync.
 *
 * The top bar's `Sync now` uses the user's saved selection (`lib/sync-selection.ts`), which starts
 * as this list. An explicit caller list — this constant, or `openSync(["music"])` — bypasses the
 * saved selection and reads exactly what it names.
 */
export const DEFAULT_SYNC_AREAS: AreaId[] = [...STANDARD_SYNC_AREAS];

export const AppActionsContext = createContext<AppActions>({
  openSync: () => {},
  syncBusy: false,
  startupBusy: false,
  uploadBusy: false,
  manageBusy: false,
});

export function useAppActions(): AppActions {
  return useContext(AppActionsContext);
}
