import { describe, expect, it } from "vitest";

import type { MusicLibrary } from "../data/types";
import {
  MUSIC_NOT_READ,
  musicUploadProblem,
  uploadRateKbPerSecond,
  uploadSizeWarning,
} from "./music";

function library(): MusicLibrary {
  return {
    tracks: [],
    playlists: [],
    formats: ["mp3", "wav", "aac"],
    maxTracks: 100,
    availableSpaceMb: 4_096,
    frameCount: 0,
    synced: true,
    readAt: "2026-11-22T16:38:00+01:00",
  };
}

describe("musicUploadProblem", () => {
  it("names the supported formats when the extension is not one of them", () => {
    expect(musicUploadProblem("track.ogg", 1_000, library())).toBe(
      "This watch does not accept ogg files (supported: mp3, wav, aac)",
    );
  });

  it("rejects a name without an extension and accepts any case", () => {
    expect(musicUploadProblem("track", 1_000, library())).toBe(
      "This watch does not accept files without an extension (supported: mp3, wav, aac)",
    );
    expect(musicUploadProblem("track.MP3", 1_000, library())).toBeNull();
  });

  it("rejects a file larger than the reported free space", () => {
    const full = { ...library(), availableSpaceMb: 0 };
    expect(musicUploadProblem("track.mp3", 1_025, full)).toBe(
      "This file is 2 KB, larger than the watch's 0 MB of free space.",
    );
  });

  it("compares the file against megabytes, not kilobytes", () => {
    // The watch reports its free space in MB; a 4-digit value is gigabytes, not kilobytes.
    const roomy = { ...library(), availableSpaceMb: 4_198 };
    expect(musicUploadProblem("track.mp3", 860 * 1024, roomy)).toBeNull();

    const tight = { ...library(), availableSpaceMb: 1 };
    expect(musicUploadProblem("track.mp3", 1_024 * 1_024, tight)).toBeNull();
    expect(musicUploadProblem("track.mp3", 1_024 * 1_024 + 1, tight)).toBe(
      "This file is 1025 KB, larger than the watch's 1 MB of free space.",
    );
  });

  it("rejects a full track list", () => {
    const full = {
      ...library(),
      maxTracks: 1,
      tracks: [{ index: 0, title: "Track", artist: "Artist", file: "track.mp3" }],
    };
    expect(musicUploadProblem("track.mp3", 1_000, full)).toBe(
      "This watch already stores its maximum of 1 tracks.",
    );
  });

  it("asks for a music sync before the capabilities are known", () => {
    expect(musicUploadProblem("track.mp3", 1_000, { ...library(), synced: false })).toBe(
      MUSIC_NOT_READ,
    );
  });
});

describe("uploadRateKbPerSecond", () => {
  it("converts the bytes and elapsed milliseconds into KB/s", () => {
    // 212,992 bytes in 10 s is 20.8 KB/s.
    expect(uploadRateKbPerSecond(212_992, 10_000)).toBeCloseTo(20.8, 1);
    expect(uploadRateKbPerSecond(1_024, 1_000)).toBeCloseTo(1, 5);
  });

  it("reports no rate before any time has passed", () => {
    expect(uploadRateKbPerSecond(0, 0)).toBe(0);
    expect(uploadRateKbPerSecond(4_096, 0)).toBe(0);
    expect(uploadRateKbPerSecond(4_096, -1)).toBe(0);
  });
});

describe("uploadSizeWarning", () => {
  it("stays quiet at or below the one-connection estimate", () => {
    expect(uploadSizeWarning(0)).toBeNull();
    expect(uploadSizeWarning(450 * 1024)).toBeNull();
  });

  it("warns, but never refuses, above it", () => {
    const warning = uploadSizeWarning(451 * 1024);
    expect(warning).toContain("This file is 451 KB.");
    expect(warning).toContain("about 450 KB in one connection");
    expect(warning).toContain("probably not finish");
    expect(warning).toContain("A shorter or lower-bitrate file is more likely to succeed.");
  });

  it("rounds the file size up like the other size texts", () => {
    expect(uploadSizeWarning(451 * 1024 + 1)).toContain("This file is 452 KB.");
  });
});
