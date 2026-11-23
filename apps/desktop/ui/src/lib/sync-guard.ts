/**
 * A synchronous guard for the shell's one sync.
 *
 * `useState` changes are visible on the next render, so two clicks in one tick would both pass a
 * `syncing` check and start two sessions. The ref behind this helper changes in the same tick as
 * the first click; `startSync` claims it before any `await` and releases it only after the final
 * refresh has finished.
 */

export interface SyncStartGuard {
  current: boolean;
}

/** Claims the guard once; false means another sync is already starting or running. */
export function claimSyncStart(guard: SyncStartGuard): boolean {
  if (guard.current) return false;
  guard.current = true;
  return true;
}

/** Releases the guard after teardown, including a failed or cancelled run. */
export function releaseSyncStart(guard: SyncStartGuard): void {
  guard.current = false;
}

/** A monotonically increasing token, so late async callbacks can tell their run is gone. */
export interface SyncRunFence {
  current: number;
}

/** Starts a new run and returns the token its callbacks must carry. */
export function beginSyncRun(fence: SyncRunFence): number {
  fence.current += 1;
  return fence.current;
}

/** Invalidates every callback still holding this run's token. */
export function endSyncRun(fence: SyncRunFence): void {
  fence.current += 1;
}

/** True only while the token still belongs to the run that started it. */
export function isSyncRunCurrent(fence: SyncRunFence, token: number): boolean {
  return fence.current === token && token > 0;
}
