/**
 * The app's one music transfer queue.
 *
 * The queue lives here, not in the Music screen, because a music upload is a watch operation: leaving
 * the screen must not drop the pending batch or hide the progress while the Rust command keeps its
 * Bluetooth connection. The shell subscribes to this instance for its busy state and every Music
 * mount renders the same rows. A module singleton is enough because the desktop app has one window
 * and one selected watch; `resetMusicQueueForTests` keeps the tests independent.
 *
 * Items are scoped the way sync results are (`lib/sync-scope.ts`): a job records the selected watch
 * and data source. The Music screen shows only its current scope's rows. If the selection changes
 * while items are waiting, the shell cancels those waiting items with an explicit reason so a queued
 * job cannot upload to the newly selected watch. A running item keeps the watch it started with and
 * finishes there; its result is not shown as the new selection's upload.
 */

import { useSyncExternalStore } from "react";

import { TransferQueue } from "./transfer-queue";
import type { TransferQueueState } from "./transfer-queue";

/** The one queue for the app window. */
export const musicQueue = new TransferQueue();

/** Why a wait item was dropped when the selection changed. */
export const SCOPE_CHANGED_CANCELLED =
  "The selected watch changed before this upload started, so it was cancelled.";

/**
 * A stable key for one watch in one data source, or `""` before a watch is selected.
 *
 * The Bluetooth address and the demo flag are enough: the demo workspace is a single throwaway store
 * per app session, so its synthetic device id does not need the directory.
 */
export function musicUploadScope(
  deviceId: string | null | undefined,
  demo: boolean,
): string {
  const id = deviceId?.trim();
  return id ? `${demo ? "demo" : "live"}:${id}` : "";
}

/** React binding for the singleton. Callers must filter by their own scope before rendering. */
export function useMusicQueue(): TransferQueueState {
  return useSyncExternalStore(
    musicQueue.subscribe,
    musicQueue.getSnapshot,
    musicQueue.getSnapshot,
  );
}

/** Empties the singleton between tests. It refuses while an upload is in flight. */
export function resetMusicQueueForTests(): void {
  musicQueue.reset();
}
