/**
 * The staleness rule behind the automatic On watch read.
 *
 * The lifecycle tests prove when the shell is called; these pin the rule itself: which timestamp
 * wins, the exact 15-minute boundary, and the fact that an unreflected write asks for a read
 * whatever the timestamps say.
 */

import { describe, expect, it } from "vitest";

import {
  MUSIC_AUTO_READ_STALE_MS,
  musicReadIsStale,
  newestMusicReadAt,
  shouldAutoReadMusic,
} from "./auto-read";

const NOW = Date.parse("2026-11-22T17:00:00+01:00");
const MINUTE = 60_000;

describe("newestMusicReadAt", () => {
  it("takes the newer of the snapshot write and the last successful area run", () => {
    expect(
      newestMusicReadAt({
        libraryReadAt: "2026-11-22T16:40:00+01:00",
        lastOkAt: "2026-11-22T16:50:00+01:00",
      }),
    ).toBe(Date.parse("2026-11-22T16:50:00+01:00"));
  });

  it("ignores missing and unparseable values", () => {
    expect(newestMusicReadAt({ libraryReadAt: null, lastOkAt: "not a time" })).toBeNull();
    expect(
      newestMusicReadAt({ libraryReadAt: "", lastOkAt: "2026-11-22T16:50:00+01:00" }),
    ).toBe(Date.parse("2026-11-22T16:50:00+01:00"));
  });
});

describe("musicReadIsStale", () => {
  it("treats no successful read as stale", () => {
    expect(musicReadIsStale(NOW, { libraryReadAt: null, lastOkAt: null })).toBe(true);
  });

  it("treats an unreadable clock as stale rather than pretending to be fresh", () => {
    expect(
      musicReadIsStale(Number.NaN, {
        libraryReadAt: "2026-11-22T16:59:00+01:00",
        lastOkAt: null,
      }),
    ).toBe(true);
  });

  it("keeps a read fresh inside the 15-minute window", () => {
    expect(
      musicReadIsStale(NOW, {
        libraryReadAt: "2026-11-22T16:46:00+01:00",
        lastOkAt: "2026-11-22T16:38:00+01:00",
      }),
    ).toBe(false);
  });

  it("does not call exactly 15 minutes old stale", () => {
    expect(MUSIC_AUTO_READ_STALE_MS).toBe(15 * MINUTE);
    expect(
      musicReadIsStale(NOW, {
        libraryReadAt: "2026-11-22T16:45:00+01:00",
        lastOkAt: null,
      }),
    ).toBe(false);
  });

  it("turns stale one millisecond after 15 minutes", () => {
    expect(
      musicReadIsStale(NOW, {
        libraryReadAt: "2026-11-22T16:44:59.999+01:00",
        lastOkAt: null,
      }),
    ).toBe(true);
  });

  it("lets the newer successful evidence keep the snapshot fresh", () => {
    expect(
      musicReadIsStale(NOW, {
        libraryReadAt: "2026-11-22T16:00:00+01:00",
        lastOkAt: "2026-11-22T16:55:00+01:00",
      }),
    ).toBe(false);
  });
});

describe("shouldAutoReadMusic", () => {
  it("reads an unreflected upload or delete even when the timestamps are fresh", () => {
    expect(
      shouldAutoReadMusic({
        nowMs: NOW,
        evidence: {
          libraryReadAt: "2026-11-22T16:59:00+01:00",
          lastOkAt: "2026-11-22T16:59:00+01:00",
        },
        unreflectedWrite: true,
      }),
    ).toBe(true);
  });

  it("does not read a fresh snapshot with no unreflected write", () => {
    expect(
      shouldAutoReadMusic({
        nowMs: NOW,
        evidence: {
          libraryReadAt: "2026-11-22T16:59:00+01:00",
          lastOkAt: null,
        },
        unreflectedWrite: false,
      }),
    ).toBe(false);
  });
});
