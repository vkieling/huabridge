import { afterEach, describe, expect, it } from "vitest";

import type { MusicLibrary } from "../data/types";
import {
  MUSIC_UPLOAD_BYTES_PER_SECOND,
  checkTrackFit,
  downloadAsUploadProgress,
  estimateTransferSeconds,
  extensionOf,
  musicUploadRateIsModel,
  providerFileName,
  setMusicUploadRate,
} from "./music-sources";

afterEach(() => setMusicUploadRate(null));

function library(overrides: Partial<MusicLibrary> = {}): MusicLibrary {
  return {
    tracks: [],
    playlists: [],
    formats: ["mp3", "wav", "aac"],
    maxTracks: 200,
    availableSpaceMb: 4_096,
    frameCount: 0,
    synced: true,
    readAt: "2026-11-22T16:38:00+01:00",
    ...overrides,
  };
}

describe("checkTrackFit", () => {
  it("accepts a track whose format is advertised and whose size fits", () => {
    expect(checkTrackFit({ sizeBytes: 860 * 1_024, format: "mp3" }, library())).toEqual({
      ok: true,
      reasons: [],
    });
  });

  it("normalises a leading dot and upper case", () => {
    expect(checkTrackFit({ sizeBytes: 1_000, format: ".MP3" }, library()).ok).toBe(true);
  });

  it("names the advertised formats when the track's format is not one of them", () => {
    const fit = checkTrackFit({ sizeBytes: 1_000, format: "ogg" }, library());

    expect(fit.ok).toBe(false);
    expect(fit.reasons.map((reason) => reason.code)).toEqual(["format-not-advertised"]);
    expect(fit.reasons[0].message).toBe(
      "This watch does not accept ogg files (supported: mp3, wav, aac).",
    );
  });

  it("asks for a real extension when the provider cannot name one", () => {
    const fit = checkTrackFit({ sizeBytes: 1_000 }, library());

    expect(fit.reasons.map((reason) => reason.code)).toEqual(["unknown-format"]);
    expect(fit.reasons[0].message).toContain("does not name a file format");
  });

  it("refuses a track larger than the watch's free space", () => {
    const fit = checkTrackFit({ sizeBytes: 2_048, format: "mp3" }, library({ availableSpaceMb: 0 }));

    expect(fit.reasons.map((reason) => reason.code)).toEqual(["too-large"]);
    expect(fit.reasons[0].message).toBe(
      "This track is 2 KB, larger than the watch's 0 MB of free space.",
    );
  });

  it("refuses an unknown size rather than guessing it fits", () => {
    const fit = checkTrackFit({ format: "mp3" }, library());

    expect(fit.reasons.map((reason) => reason.code)).toEqual(["unknown-size"]);
    expect(fit.reasons[0].message).toContain("size is not known");
  });

  it("refuses a full track list", () => {
    const fit = checkTrackFit(
      { sizeBytes: 1_000, format: "mp3" },
      library({
        maxTracks: 1,
        tracks: [{ index: 0, title: "Track", artist: "Artist", file: "track.mp3" }],
      }),
    );

    expect(fit.reasons.map((reason) => reason.code)).toEqual(["library-full"]);
    expect(fit.reasons[0].message).toBe("This watch already stores its maximum of 1 tracks.");
  });

  it("reports every applicable reason instead of the first one", () => {
    const fit = checkTrackFit(
      { sizeBytes: 2_048, format: "ogg" },
      library({
        availableSpaceMb: 0,
        maxTracks: 0,
      }),
    );

    expect(fit.reasons.map((reason) => reason.code)).toEqual([
      "format-not-advertised",
      "too-large",
      "library-full",
    ]);
  });

  it("asks for the music sync before the capabilities are known", () => {
    expect(checkTrackFit({ sizeBytes: 1_000, format: "mp3" }, library({ synced: false }))).toEqual({
      ok: false,
      reasons: [
        {
          code: "not-synced",
          message: "Sync the watch's music before uploading so its formats and free space are known.",
        },
      ],
    });
  });

  it("does not refuse a full song on size alone", () => {
    expect(checkTrackFit({ sizeBytes: 880_266, format: "mp3" }, library()).ok).toBe(true);
    expect(checkTrackFit({ sizeBytes: 3 * 1024 * 1024, format: "mp3" }, library()).ok).toBe(true);
  });
});

describe("estimateTransferSeconds", () => {
  it("uses 70 KiB/s as the default watch transfer estimate", () => {
    expect(MUSIC_UPLOAD_BYTES_PER_SECOND).toBe(70 * 1024);
    expect(estimateTransferSeconds(880_266)).toBe(13);
    expect(estimateTransferSeconds(3_400_000)).toBe(48);
  });

  it("always predicts at least one second for a non-empty file", () => {
    expect(estimateTransferSeconds(1)).toBe(1);
    expect(estimateTransferSeconds(MUSIC_UPLOAD_BYTES_PER_SECOND)).toBe(1);
    expect(estimateTransferSeconds(MUSIC_UPLOAD_BYTES_PER_SECOND + 1)).toBe(2);
  });

  it("predicts nothing for an empty or invalid size", () => {
    expect(estimateTransferSeconds(0)).toBe(0);
    expect(estimateTransferSeconds(-10)).toBe(0);
    expect(estimateTransferSeconds(Number.NaN)).toBe(0);
    expect(estimateTransferSeconds(Number.POSITIVE_INFINITY)).toBe(0);
  });

  it("accepts another measured rate and falls back from an unusable one", () => {
    expect(estimateTransferSeconds(2_000, 1_000)).toBe(2);
    expect(estimateTransferSeconds(2_000, 0)).toBe(estimateTransferSeconds(2_000));
  });

  it("uses the connected model's rate and marks a model without one as generic", () => {
    expect(musicUploadRateIsModel()).toBe(false);
    setMusicUploadRate(140 * 1024);
    expect(musicUploadRateIsModel()).toBe(true);
    expect(estimateTransferSeconds(880_266)).toBe(7);
    // An explicit rate still wins over the connected model.
    expect(estimateTransferSeconds(2_000, 1_000)).toBe(2);
    // A missing or invalid model rate is the generic fallback, not a Fit 4 claim.
    setMusicUploadRate(null);
    expect(musicUploadRateIsModel()).toBe(false);
    expect(estimateTransferSeconds(880_266)).toBe(13);
    setMusicUploadRate(0);
    expect(musicUploadRateIsModel()).toBe(false);
  });
});

describe("extensionOf", () => {
  it("returns the lower-case extension or an empty string", () => {
    expect(extensionOf("show-42.MP3")).toBe("mp3");
    expect(extensionOf("archive.tar.gz")).toBe("gz");
    expect(extensionOf("no-extension")).toBe("");
  });
});

describe("providerFileName", () => {
  it("builds an ASCII show - episode name with the format", () => {
    expect(providerFileName("The Synthetic Signal", "A one-second silence", "mp3")).toBe(
      "The Synthetic Signal - A one second silence.mp3",
    );
    expect(providerFileName("Über Café", "Episödé №5", "m4a")).toBe("Uber Cafe - Episode 5.m4a");
  });

  it("falls back to a usable name when the fields are empty", () => {
    expect(providerFileName("", "", "")).toBe("episode.audio");
  });
});

describe("downloadAsUploadProgress", () => {
  it("describes a publisher download without borrowing the watch estimate", () => {
    expect(
      downloadAsUploadProgress(
        {
          provider: "pocket-casts",
          episodeId: "episode-example",
          received: 500,
          total: 1_000,
          fraction: 0.5,
        },
        2_000,
      ),
    ).toEqual({
      stage: "downloading",
      sent: 500,
      total: 1_000,
      elapsedMs: 2_000,
      connection: 1,
      maxConnections: 1,
      fraction: 0.5,
    });
  });

  it("handles an unknown total", () => {
    const progress = downloadAsUploadProgress(
      {
        provider: "pocket-casts",
        episodeId: "episode-example",
        received: 500,
        total: null,
        fraction: 0,
      },
      10,
    );
    expect(progress.total).toBe(500);
    expect(progress.fraction).toBe(1);
  });
});
