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
