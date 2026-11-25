/**
 * The shared refresh path: a read, an upload or a pairing leaves every watch-derived screen stale,
 * and the keys a watch read cannot change stay untouched.
 *
 * A real `QueryClient` is used with seeded queries (no observers, so an invalidation only marks the
 * data stale), exactly like the screens would hold them. The sync entry's mounted-read behavior is
 * tested next to `startSyncWithRefresh` in `AppShell.test.tsx`.
 */

import { QueryClient } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";

import type { MusicUploadResult, PairOutcome } from "../data/types";
import { keys } from "./keys";
import {
  NOT_WATCH_DATA_KEYS,
  refreshAfterWatchRead,
  refreshEveryQuery,
  withWatchWrite,
} from "./refresh";

/** Every key a screen reads, from `grep -rn "queryKey: keys" src/screens`. */
const SCREEN_KEYS = [
  keys.devices,
  keys.connection,
  keys.today("2026-11-22"),
  keys.today("2026-10-15"),
  keys.today("2026-11-22", "live:AA:BB:CC:DD:EE:FF"),
  keys.series("steps", "week"),
  keys.dailyMetrics("2026-10-24", "2026-11-22"),
  keys.dailyMetrics("2026-09-16", "2026-10-15"),
  keys.dailyMetrics("2026-10-24", "2026-11-22", "live:AA:BB:CC:DD:EE:FF"),
  keys.consistency(14),
  keys.nights(30),
  keys.night("2026-11-21"),
  keys.workouts(),
  keys.workouts("live:AA:BB:CC:DD:EE:FF"),
  keys.workout("w-1840"),
  keys.device,
  keys.capabilities,
  keys.music,
  keys.youtubeLibrary,
  keys.syncLog(20),
  keys.syncStatus,
] as const;

/** Local YouTube state: a watch read cannot change the tools or the resolved playlist. */
const YOUTUBE_LOCAL_KEYS = [
  keys.youtubeToolStatus,
  keys.youtubePlaylist,
  keys.spotifyToolStatus,
  keys.spotifyResolve,
] as const;

/** Provider keys: Pocket Casts data, not watch data, so a watch read leaves them alone. */
const PROVIDER_KEYS = [
  keys.providerStatus("pocket-casts"),
  keys.providerList("pocket-casts", "up-next"),
  keys.providerEpisodes("pocket-casts", "show-example"),
] as const;

/** A client holding data for every screen key plus the two the watch cannot change. */
function seededClient(): QueryClient {
  const client = new QueryClient({ defaultOptions: { queries: { staleTime: Infinity, retry: false } } });
  for (const key of SCREEN_KEYS) client.setQueryData(key, { seeded: true });
  for (const key of PROVIDER_KEYS) client.setQueryData(key, { seeded: true });
  for (const key of YOUTUBE_LOCAL_KEYS) client.setQueryData(key, { seeded: true });
  for (const key of NOT_WATCH_DATA_KEYS) client.setQueryData(key, { seeded: true });
  return client;
}

function invalidated(client: QueryClient, key: readonly unknown[]): boolean {
  return client.getQueryState(key)?.isInvalidated === true;
}

describe("refreshAfterWatchRead", () => {
  it("invalidates every key a screen reads, music and capabilities included", async () => {
    const client = seededClient();
    expect(SCREEN_KEYS.every((key) => !invalidated(client, key))).toBe(true);

    await refreshAfterWatchRead(client);

    for (const key of SCREEN_KEYS) expect(invalidated(client, key)).toBe(true);
  });

  it("leaves the demo switch, the separately streamed trace and provider lists alone", async () => {
    const client = seededClient();

    await refreshAfterWatchRead(client);

    expect(invalidated(client, keys.demo)).toBe(false);
    expect(invalidated(client, keys.trace)).toBe(false);
    for (const key of PROVIDER_KEYS) {
      expect(invalidated(client, key), `provider key ${key.join("/")}`).toBe(false);
    }
  });

  it("invalidates the YouTube library but not the tool status or the resolved playlist", async () => {
    const client = seededClient();

    await refreshAfterWatchRead(client);

    expect(invalidated(client, keys.youtubeLibrary)).toBe(true);
    expect(invalidated(client, keys.youtubeToolStatus)).toBe(false);
    expect(invalidated(client, keys.youtubePlaylist)).toBe(false);
  });

  it("refreshes a key no screen has used yet, so a new screen needs no change here", async () => {
    const client = seededClient();
    const fresh = ["a-screen-added-later", "detail"] as const;
    client.setQueryData(fresh, { seeded: true });

    await refreshAfterWatchRead(client);

    expect(invalidated(client, fresh)).toBe(true);
  });

  it("keeps demo-status, trace, the provider namespace and the local source keys as the only exclusions", () => {
    expect(NOT_WATCH_DATA_KEYS).toEqual([
      keys.demo,
      keys.trace,
      keys.providers,
      keys.youtubeToolStatus,
      keys.youtubePlaylist,
      keys.spotifyToolStatus,
      keys.spotifyResolve,
    ]);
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
