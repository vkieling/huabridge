/**
 * App-session flag for a running watch-management write.
 *
 * `uploadBusy` only knows about the transfer queue, so a music delete and a watchface change share
 * this one signal for the shell to disable `Sync now` and for Add music to refuse a queue start
 * while the watch's one connection is busy. The flag lives in this module rather than persistent
 * storage: it is meaningful only while the command is in flight in this webview, and a reload
 * cannot leave it stuck because the Rust lease is released as soon as the command settles.
 *
 * The `kind` only chooses the top-bar wording; the lock is the same for both writes, matching the
 * backend's one `WatchOperationLease` slot.
 */

/** Which watch write owns the current busy flag. */
export type ManageKind = "music" | "watchface";

let busy = false;
let kind: ManageKind = "music";
const listeners = new Set<() => void>();

/** True while a watch-management command is in flight. */
export function musicManageBusy(): boolean {
  return busy;
}

/** Which write owns the flag; meaningful only while `musicManageBusy()` is true. */
export function musicManageKind(): ManageKind {
  return kind;
}

/** Sets the flag and notifies the shell and the screen. */
export function setMusicManageBusy(next: boolean, nextKind: ManageKind = "music"): void {
  if (busy === next && kind === nextKind) return;
  busy = next;
  kind = nextKind;
  for (const listener of listeners) listener();
}

/** Subscribes a component, for `useSyncExternalStore`. */
export function subscribeMusicManage(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
