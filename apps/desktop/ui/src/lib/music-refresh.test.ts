import { describe, expect, it } from "vitest";

import {
  forgetMusicUpload,
  musicMarkerKey,
  musicReadReflected,
  musicScope,
  readMusicUpload,
  rememberMusicUpload,
  type MusicMarkerStorage,
  type MusicUploadMarker,
} from "./music-refresh";

/** A storage that behaves like `localStorage` for one test. */
class MemoryStorage implements MusicMarkerStorage {
  readonly values = new Map<string, string>();

  getItem(key: string): string | null {
    return this.values.get(key) ?? null;
  }

  setItem(key: string, value: string): void {
    this.values.set(key, value);
  }

  removeItem(key: string): void {
    this.values.delete(key);
  }
}

const MARKER: MusicUploadMarker = {
  uploadedAt: Date.parse("2026-11-22T16:38:00.500+01:00"),
  syncFinishedAt: "2026-11-22T16:00:00+01:00",
};

describe("music scope", () => {
  it("keeps the mode and the watch in the key", () => {
    expect(musicScope(false, "AA:BB:CC:DD:EE:FF")).toBe("watch:AA:BB:CC:DD:EE:FF");
    expect(musicScope(true, "AA:BB:CC:DD:EE:FF")).toBe("sim:AA:BB:CC:DD:EE:FF");
  });

  it("has no scope until a device is selected", () => {
    expect(musicScope(false, null)).toBeNull();
    expect(musicScope(false, "  ")).toBeNull();
  });
});

describe("the upload marker", () => {
  it("survives a remount through the same scoped storage", () => {
    const storage = new MemoryStorage();
    rememberMusicUpload("watch:AA:BB:CC:DD:EE:FF", MARKER, storage);

    // A new screen instance reads the same key, as ordinary navigation does.
    expect(readMusicUpload("watch:AA:BB:CC:DD:EE:FF", storage)).toEqual(MARKER);
    expect(readMusicUpload("sim:AA:BB:CC:DD:EE:FF", storage)).toBeNull();
    expect(readMusicUpload(null, storage)).toBeNull();
  });

  it("ignores malformed values and clears on demand", () => {
    const storage = new MemoryStorage();
    storage.setItem(musicMarkerKey("watch:A"), "{not json");
    expect(readMusicUpload("watch:A", storage)).toBeNull();

    rememberMusicUpload("watch:A", MARKER, storage);
    forgetMusicUpload("watch:A", storage);
    expect(readMusicUpload("watch:A", storage)).toBeNull();
  });
});

describe("when an upload is reflected by a later read", () => {
  it("needs a successful read", () => {
    expect(
      musicReadReflected(MARKER, "2026-11-22T16:39:00.000+01:00", "2026-11-22T16:39:00+01:00", false),
    ).toBe(false);
  });

  it("clears on a newer millisecond snapshot time", () => {
    expect(
      musicReadReflected(MARKER, "2026-11-22T16:38:00.501+01:00", null, true),
    ).toBe(true);
  });

  it("does not clear on the same rounded second", () => {
    // A filesystem that reports whole seconds can hand back exactly the upload second; that is not
    // proof of a newer read, so the warning must stay.
    expect(musicReadReflected(MARKER, "2026-11-22T16:38:00.000+01:00", null, true)).toBe(false);
  });

  it("clears on a finished run newer than the one recorded at upload", () => {
    // The same-second read is ambiguous, but a later successful run is real evidence.
    expect(
      musicReadReflected(MARKER, "2026-11-22T16:38:00.000+01:00", "2026-11-22T16:38:05+01:00", true),
    ).toBe(true);
  });

  it("does not clear on the run that was already recorded at upload time", () => {
    expect(
      musicReadReflected(
        MARKER,
        "2026-11-22T16:38:00.000+01:00",
        "2026-11-22T16:00:00+01:00",
        true,
      ),
    ).toBe(false);
  });

  it("clears on the first recorded run when the upload had none", () => {
    expect(
      musicReadReflected(
        { uploadedAt: MARKER.uploadedAt, syncFinishedAt: null },
        "",
        "2026-11-22T16:38:05+01:00",
        true,
      ),
    ).toBe(true);
  });
});
