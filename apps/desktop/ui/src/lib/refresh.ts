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
 * `onTraceEvent`, so nothing is gained by refetching its first page. Provider lists come from
 * Pocket Casts rather than the watch, so a watch read cannot change them either; a new episode is
 * found by the provider's own refresh, not by a sync.
 *
 * The YouTube and Spotify tool statuses and resolved lists are local/network state, not watch state;
 * only the shared `youtube/library` depends on the watch, because its `onWatch` is matched against
 * the cached music snapshot. A prefix match keeps the library in the refresh path while the other
 * keys stay put.
 */
export const NOT_WATCH_DATA_KEYS: readonly (readonly unknown[])[] = [
  keys.demo,
  keys.trace,
  keys.providers,
  keys.youtubeToolStatus,
  keys.youtubePlaylist,
  keys.spotifyToolStatus,
  keys.spotifyResolve,
];

function keyStartsWith(queryKey: readonly unknown[], prefix: readonly unknown[]): boolean {
  return (
    prefix.length <= queryKey.length &&
    prefix.every((part, index) => part === queryKey[index])
  );
}

/** True when the query's data comes from the watch's store, and so may have changed after a read. */
export function isWatchDataQuery(queryKey: readonly unknown[]): boolean {
  return !NOT_WATCH_DATA_KEYS.some((excluded) => keyStartsWith(queryKey, excluded));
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
 * refusal, such as a pair the watch declined, where nothing on this computer needs refetching.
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
