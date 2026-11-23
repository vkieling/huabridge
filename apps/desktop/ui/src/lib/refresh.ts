/**
 * One refresh path for every screen that reads the watch.
 *
 * The list below is an *exclusion* list on purpose: every query key that a read, an upload or a
 * pairing can change is refreshed by default, so a screen that adds a key needs no change here.
 * Only a query the watch cannot affect is named, and that list sits next to `keys.ts`.
 *
 * `main.tsx` sets a 20-second `staleTime`, so a screen that is left stale keeps its old data until
 * the user navigates away and back. That is why every write path calls this module instead of
 * invalidating a hand-picked set of keys.
 *
 * A refresh must also outrank a read that was already running when the watch stored the new data.
 * React Query hands a second fetch of the same key the first fetch's promise when the query has no
 * data yet, so invalidating alone can leave a screen showing what the store held *before* the save.
 * [`refreshAfterWatchRead`] cancels those reads first; the following invalidation then starts a
 * read that is guaranteed to see the persisted state.
 */

import type { Query, QueryClient } from "@tanstack/react-query";

import { keys } from "./keys";

/**
 * The query keys a watch read cannot change.
 *
 * `demo-status` is the app's own switch (the data-source screen invalidates everything separately,
 * because switching store does change it), and `trace` streams its own events through
 * `onTraceEvent`, so nothing is gained by refetching its first page.
 */
export const NOT_WATCH_DATA_KEYS: readonly (readonly unknown[])[] = [keys.demo, keys.trace];

/** True when the query's data comes from the watch's store, and so may have changed after a read. */
export function isWatchDataQuery(queryKey: readonly unknown[]): boolean {
  return !NOT_WATCH_DATA_KEYS.some((excluded) => excluded[0] === queryKey[0]);
}

/**
 * Invalidates every query derived from watch data: activity, sleep, workouts, device,
 * capabilities, music, the sync log and status, the connection and the paired devices.
 *
 * In-flight watch reads are cancelled first. A read that started before the watch saved may carry
 * the old snapshot, and React Query would otherwise deduplicate the new read onto it. Inactive
 * queries are only marked stale; their next mount performs the read.
 */
export async function refreshAfterWatchRead(queryClient: QueryClient): Promise<void> {
  const predicate = (query: Query) => isWatchDataQuery(query.queryKey);
  await queryClient.cancelQueries({ predicate });
  await queryClient.invalidateQueries({ predicate });
}

/**
 * Invalidates every query, including `demo-status` and `trace`.
 *
 * Only a change of store needs this: switching between the watch and the simulator, where even the
 * source label and the trace belong to the other side.
 */
export function refreshEveryQuery(queryClient: QueryClient): Promise<void> {
  return queryClient.invalidateQueries({ predicate: () => true });
}

/**
 * Runs one write against the watch and refreshes every screen once it is done.
 *
 * Every write path goes through here so a screen cannot forget: a music upload stores a track, and
 * pairing stores a credential and reads the capability list. `changed` is for a call that reports a
 * refusal, such as a pair the watch declined, where nothing on this Mac needs refetching.
 */
export async function withWatchWrite<T>(
  queryClient: QueryClient,
  write: () => Promise<T>,
  changed: (result: T) => boolean = () => true,
): Promise<T> {
  const result = await write();
  if (changed(result)) await refreshAfterWatchRead(queryClient);
  return result;
}

/**
 * What one sync reports as it runs; `finish` closes the session whatever the outcome.
 *
 * The backend publishes an area's `done` progress event as soon as the reader finishes it, but it
 * writes every area to the store only after the whole read returns (`sync.rs` persists the report
 * after `fetch_areas`). Refreshing on a progress event would therefore read the store before the
 * save, throw that result away, and can leave an in-flight pre-save read in place when the run ends.
 * The session intentionally refreshes only from [`WatchReadSession.finish`], which runs after the
 * sync command has resolved and the store has been written, including after a partial, failed or
 * cancelled run.
 */
export interface WatchReadSession {
  /** Refreshes every screen now. Always runs, so a failed or cancelled sync still shows what it read. */
  finish(): Promise<void>;
}

/** Starts the post-sync refresh session for one run. */
export function startWatchReadSession(queryClient: QueryClient): WatchReadSession {
  return {
    finish() {
      return refreshAfterWatchRead(queryClient);
    },
  };
}
