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
 */

import type { QueryClient } from "@tanstack/react-query";

import type { AreaId, SyncProgress } from "../data/types";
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
 */
export function refreshAfterWatchRead(queryClient: QueryClient): Promise<void> {
  return queryClient.invalidateQueries({ predicate: (query) => isWatchDataQuery(query.queryKey) });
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

/** What one sync reports as it runs; `finish` closes the session whatever the outcome. */
export interface WatchReadSession {
  /** Feeds one `SyncProgress`; refreshes when an area turns `done`, at most once per interval. */
  observe(progress: SyncProgress): void;
  /** Refreshes every screen now. Always runs, so a failed or cancelled sync still shows what it read. */
  finish(): Promise<void>;
}

/** The throttle, and a clock, passed in so a test can drive them without waiting. */
export interface WatchReadSessionOptions {
  /** Milliseconds between two progress-driven refreshes. */
  intervalMs?: number;
  now?: () => number;
}

/**
 * A sync session that refreshes the screens while it runs, not only when it ends.
 *
 * A long sync finishes one area every few seconds; without this the screen for that area keeps the
 * data it had when the sync started. The throttle is leading-edge: the first finished area refreshes
 * at once, and areas that finish within the interval share that refresh, because `finish` refreshes
 * again at the end of the run either way.
 */
export function startWatchReadSession(
  queryClient: QueryClient,
  options: WatchReadSessionOptions = {},
): WatchReadSession {
  const intervalMs = options.intervalMs ?? 1_000;
  const now = options.now ?? (() => Date.now());
  const finished = new Set<AreaId>();
  let lastRefresh = Number.NEGATIVE_INFINITY;

  return {
    observe(progress) {
      let turnedDone = false;
      for (const area of progress.areas) {
        if (area.state !== "done" || finished.has(area.area)) continue;
        finished.add(area.area);
        turnedDone = true;
      }
      if (!turnedDone) return;
      const at = now();
      if (at - lastRefresh < intervalMs) return;
      lastRefresh = at;
      void refreshAfterWatchRead(queryClient);
    },
    finish() {
      return refreshAfterWatchRead(queryClient);
    },
  };
}
