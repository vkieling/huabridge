/**
 * The shared refresh path: a read, an upload or a pairing leaves every watch-derived screen stale,
 * and the keys a watch read cannot change stay untouched.
 *
 * A real `QueryClient` is used with seeded queries (no observers, so an invalidation only marks the
 * data stale), exactly like the screens would hold them.
 */

import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";

import type {
  AreaId,
  AreaProgress,
  AreaState,
  MusicUploadResult,
  PairOutcome,
  SyncProgress,
} from "../data/types";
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

function area(id: AreaId, state: AreaState): AreaProgress {
  return { area: id, label: id, state, records: state === "done" ? 1 : null, message: null };
}

function progress(areas: AreaProgress[]): SyncProgress {
  return {
    id: "sync-test",
    startedAt: "2026-11-22T16:38:00+01:00",
    stage: "Reading",
    areas,
    fraction: 0.5,
  };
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
  it("does not refresh while an area is still reading", () => {
    const client = seededClient();
    const invalidate = vi.spyOn(client, "invalidateQueries");
    const clock = 1_000;
    const session = startWatchReadSession(client, { intervalMs: 1_000, now: () => clock });

    session.observe(progress([area("activity", "running")]));
    session.observe(progress([area("activity", "pending")]));

    expect(invalidate).not.toHaveBeenCalled();
  });

  it("refreshes once for a burst of finished areas and again on finish", async () => {
    const client = seededClient();
    const invalidate = vi.spyOn(client, "invalidateQueries");
    let clock = 1_000;
    const session = startWatchReadSession(client, { intervalMs: 1_000, now: () => clock });

    session.observe(progress([area("activity", "running")]));
    session.observe(progress([area("activity", "done")]));
    clock += 120;
    session.observe(progress([area("activity", "done"), area("sleep", "running")]));
    session.observe(progress([area("activity", "done"), area("sleep", "done")]));
    clock += 200;
    session.observe(progress([area("activity", "done"), area("sleep", "done"), area("music", "done")]));

    expect(invalidate).toHaveBeenCalledTimes(1);

    clock += 1_000;
    session.observe(
      progress([
        area("activity", "done"),
        area("sleep", "done"),
        area("music", "done"),
        area("workouts", "done"),
      ]),
    );
    expect(invalidate).toHaveBeenCalledTimes(2);

    await session.finish();
    expect(invalidate).toHaveBeenCalledTimes(3);
  });

  it("refreshes on finish even when no area ever finished", async () => {
    const client = seededClient();
    const invalidate = vi.spyOn(client, "invalidateQueries");
    const session = startWatchReadSession(client);

    session.observe(progress([area("activity", "failed")]));
    await session.finish();

    expect(invalidate).toHaveBeenCalledTimes(1);
    expect(invalidated(client, keys.music)).toBe(true);
  });
});
