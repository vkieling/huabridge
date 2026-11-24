/**
 * App-session flag for a running music delete.
 *
 * `uploadBusy` only knows about the transfer queue, so a delete needs its own signal for the shell
 * to disable `Sync now` and for Add music to refuse a queue start while the watch's one connection
 * is busy. The flag lives in this module rather than persistent storage: it is meaningful only
 * while the command is in flight in this webview, and a reload cannot leave it stuck because the
 * Rust lease is released as soon as the command settles.
 */

let busy = false;
const listeners = new Set<() => void>();

/** True while the delete command is in flight. */
export function musicManageBusy(): boolean {
  return busy;
}

/** Sets the flag and notifies the shell and the screen. */
export function setMusicManageBusy(next: boolean): void {
  if (busy === next) return;
  busy = next;
  for (const listener of listeners) listener();
}

/** Subscribes a component, for `useSyncExternalStore`. */
export function subscribeMusicManage(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}
