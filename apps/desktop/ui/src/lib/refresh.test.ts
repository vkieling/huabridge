/**
 * The shared refresh path: a read, an upload or a pairing leaves every watch-derived screen stale,
 * and the keys a watch read cannot change stay untouched.
 *
 * A real `QueryClient` is used. The sync tests mount a real `QueryObserver`, because that is the
 * piece that decides whether a screen showing cached data receives the post-save snapshot or
 * reuses a read that started before the save.
 */

import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";

import type { MusicUploadResult, PairOutcome } from "../data/types";
import { keys } from "./keys";
import {
  NOT_WATCH_DATA_KEYS,
  refreshAfterWatchRead,
  refreshEveryQuery,
  startWatchReadSession,
  withWatchWrite,
} from "./refresh";

/** Every key a screen reads, from `grep -rn "queryKey: keys" src/screens`. */
const SCREEN_KEYS = [
  keys.devices,
  keys.connection,
  keys.today("2026-11-22"),
  keys.series("steps", "week"),
  keys.allSeries("month"),
  keys.consistency(14),
  keys.nights(30),
  keys.night("2026-11-21"),
  keys.workouts,
  keys.workout("w-1840"),
  keys.device,
  keys.capabilities,
  keys.music,
  keys.syncLog(8),
  keys.syncStatus,
] as const;

/** A client holding data for every screen key plus the two the watch cannot change. */
function seededClient(): QueryClient {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  for (const key of SCREEN_KEYS) client.setQueryData(key, { seeded: true });
  for (const key of NOT_WATCH_DATA_KEYS) client.setQueryData(key, { seeded: true });
  return client;
}

function invalidated(client: QueryClient, key: readonly unknown[]): boolean {
  return client.getQueryState(key)?.isInvalidated === true;
}

function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  const box: { resolve?: (value: T) => void } = {};
  const promise = new Promise<T>((resolve) => {
    box.resolve = resolve;
  });
  return { promise, resolve: (value) => box.resolve?.(value) };
}

describe("refreshAfterWatchRead", () => {
  it("invalidates every key a screen reads, music and capabilities included", async () => {
    const client = seededClient();
    expect(SCREEN_KEYS.every((key) => !invalidated(client, key))).toBe(true);

    await refreshAfterWatchRead(client);

    for (const key of SCREEN_KEYS) expect(invalidated(client, key)).toBe(true);
  });

  it("leaves the demo switch and the separately streamed trace alone", async () => {
    const client = seededClient();

    await refreshAfterWatchRead(client);

    expect(invalidated(client, keys.demo)).toBe(false);
    expect(invalidated(client, keys.trace)).toBe(false);
  });

  it("refreshes a key no screen has used yet, so a new screen needs no change here", async () => {
    const client = seededClient();
    const fresh = ["a-screen-added-later", "detail"] as const;
    client.setQueryData(fresh, { seeded: true });

    await refreshAfterWatchRead(client);

    expect(invalidated(client, fresh)).toBe(true);
  });

  it("keeps demo-status and trace as the only exclusions", () => {
    expect(NOT_WATCH_DATA_KEYS).toEqual([keys.demo, keys.trace]);
  });
});

describe("refreshEveryQuery", () => {
  it("also invalidates the keys a read cannot change, for a switch of store", async () => {
    const client = seededClient();

    await refreshEveryQuery(client);

    expect(invalidated(client, keys.demo)).toBe(true);
    expect(invalidated(client, keys.trace)).toBe(true);
  });
});

describe("withWatchWrite", () => {
  it("refreshes music after the watch confirms an upload", async () => {
    const client = seededClient();
    const upload = vi.fn(
      async (): Promise<MusicUploadResult> => ({
        fileName: "glass_harbour.mp3",
        title: "Glass Harbour",
        artist: "Neon Ferry",
        fileId: 1,
        songIndex: 1,
        metadataSent: true,
        watchFileName: "glass_harbour.mp3",
        bytesSent: 4_096,
      }),
    );

    const result = await withWatchWrite(client, upload);

    expect(result.fileName).toBe("glass_harbour.mp3");
    expect(invalidated(client, keys.music)).toBe(true);
    expect(invalidated(client, keys.device)).toBe(true);
    expect(invalidated(client, keys.demo)).toBe(false);
  });

  it("refreshes every screen after the watch accepts a pair", async () => {
    const client = seededClient();
    const pair = vi.fn(async (): Promise<PairOutcome> => ({ ok: true, deviceName: "Watch Fit 4", message: null }));

    const outcome = await withWatchWrite(client, pair, (result) => result.ok);

    expect(outcome.ok).toBe(true);
    for (const key of SCREEN_KEYS) expect(invalidated(client, key)).toBe(true);
    expect(invalidated(client, keys.demo)).toBe(false);
  });

  it("leaves the store alone when the watch refuses the pair", async () => {
    const client = seededClient();
    const pair = vi.fn(
      async (): Promise<PairOutcome> => ({ ok: false, deviceName: null, message: "The watch declined" }),
    );

    await withWatchWrite(client, pair, (result) => result.ok);

    expect(pair).toHaveBeenCalledTimes(1);
    expect(SCREEN_KEYS.some((key) => invalidated(client, key))).toBe(false);
  });

  it("refreshes nothing when the write itself failed", async () => {
    const client = seededClient();

    await expect(
      withWatchWrite(client, async () => {
        throw new Error("The watch stopped answering");
      }),
    ).rejects.toThrow("The watch stopped answering");
    expect(SCREEN_KEYS.some((key) => invalidated(client, key))).toBe(false);
  });
});

describe("startWatchReadSession", () => {
  it("marks inactive watch queries stale and leaves the demo switch alone", async () => {
    const client = seededClient();
    const session = startWatchReadSession(client);

    await session.finish();

    expect(invalidated(client, keys.music)).toBe(true);
    expect(invalidated(client, keys.workouts)).toBe(true);
    expect(invalidated(client, keys.demo)).toBe(false);
  });

  it("does not reuse a read that started before the sync saved its report", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    const oldSnapshot = { tracks: ["old"] };
    client.setQueryData(keys.music, oldSnapshot);
    const pending = deferred<{ tracks: string[] }>();
    let reads = 0;
    const queryFn = () => {
      reads += 1;
      return reads === 1 ? pending.promise : Promise.resolve({ tracks: ["new"] });
    };
    const observer = new QueryObserver(client, {
      queryKey: keys.music,
      queryFn,
      staleTime: Infinity,
    });
    const unsubscribe = observer.subscribe(() => {});

    const query = client.getQueryCache().find({ queryKey: keys.music, exact: true });
    expect(query).toBeDefined();
    // An ordinary refetch that is already running when the sync command resolves: React Query
    // would hand the next fetch this promise instead of reading the store again.
    const beforeSave = query?.fetch(undefined, { cancelRefetch: false });
    await Promise.resolve();
    expect(reads).toBe(1);

    const finished = startWatchReadSession(client).finish();
    pending.resolve(oldSnapshot);
    await Promise.allSettled([beforeSave, finished]);

    expect(reads).toBe(2);
    expect(observer.getCurrentResult().data).toEqual({ tracks: ["new"] });
    unsubscribe();
  });

  it("keeps the last snapshot when the post-sync music read fails", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    const oldSnapshot = { tracks: ["old"] };
    client.setQueryData(keys.music, oldSnapshot);
    const queryFn = () => Promise.reject(new Error("the watch closed the connection"));
    const observer = new QueryObserver(client, {
      queryKey: keys.music,
      queryFn,
      staleTime: Infinity,
    });
    const unsubscribe = observer.subscribe(() => {});

    await startWatchReadSession(client).finish();

    const result = observer.getCurrentResult();
    expect(result.isError).toBe(true);
    expect(result.data).toEqual(oldSnapshot);
    unsubscribe();
  });

  it("refreshes on finish even when no area ever finished", async () => {
    const client = seededClient();
    const invalidate = vi.spyOn(client, "invalidateQueries");
    const session = startWatchReadSession(client);

    await session.finish();

    expect(invalidate).toHaveBeenCalledTimes(1);
    expect(invalidated(client, keys.music)).toBe(true);
  });
});
