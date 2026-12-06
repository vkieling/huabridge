import { describe, expect, it } from "vitest";

import type { MusicLibrary } from "../data/types";
import {
  applyMusicMarker,
  forgetMusicUpload,
  musicReadReflected,
  musicScope,
  musicUploadMarker,
  rememberMusicUpload,
  type MusicUploadMarker,
} from "./music-refresh";

const UPLOADED_AT = Date.parse("2026-11-22T16:38:00.500+01:00");
const MARKER: MusicUploadMarker = { uploadedAt: UPLOADED_AT };

const LIBRARY: MusicLibrary = {
  tracks: [
    { index: 1, title: "One", artist: "Artist", file: "one.mp3" },
    { index: 2, title: "Two", artist: "Artist", file: "two.mp3" },
    { index: null, title: "No id", artist: "Artist", file: "no_id.mp3" },
  ],
  playlists: [
    { id: 5, name: "Morning", tracks: 2 },
    { id: null, name: "No id", tracks: 0 },
  ],
  formats: ["mp3"],
  maxTracks: 100,
  availableSpaceMb: 1_000,
  frameCount: 3,
  synced: true,
  readAt: "2026-11-22T16:00:00+01:00",
};

describe("music scope", () => {
  it("keeps the mode and the watch in the scope", () => {
    expect(musicScope(false, "AA:BB:CC:DD:EE:FF")).toBe("watch:AA:BB:CC:DD:EE:FF");
    expect(musicScope(true, "AA:BB:CC:DD:EE:FF")).toBe("sim:AA:BB:CC:DD:EE:FF");
  });

  it("has no scope until a device is selected", () => {
    expect(musicScope(false, null)).toBeNull();
    expect(musicScope(false, "  ")).toBeNull();
  });
});

describe("the upload marker", () => {
  it("survives a screen remount within the same scoped module memory", () => {
    rememberMusicUpload("watch:AA:BB:CC:DD:EE:FF", MARKER);

    // A new screen instance reads the same scope, as ordinary navigation does.
    expect(musicUploadMarker("watch:AA:BB:CC:DD:EE:FF")).toEqual(MARKER);
    expect(musicUploadMarker("sim:AA:BB:CC:DD:EE:FF")).toBeNull();
    expect(musicUploadMarker(null)).toBeNull();
    forgetMusicUpload("watch:AA:BB:CC:DD:EE:FF");
  });

  it("clears on demand", () => {
    rememberMusicUpload("watch:clear-test", MARKER);
    forgetMusicUpload("watch:clear-test");
    expect(musicUploadMarker("watch:clear-test")).toBeNull();
  });

  it("keeps which write changed the snapshot", () => {
    const deletion: MusicUploadMarker = { uploadedAt: UPLOADED_AT, kind: "delete" };
    rememberMusicUpload("watch:delete-test", deletion);
    expect(musicUploadMarker("watch:delete-test")).toEqual(deletion);
    forgetMusicUpload("watch:delete-test");
    // A marker written before the kind existed still reads as an upload.
    rememberMusicUpload("watch:legacy-test", { uploadedAt: UPLOADED_AT });
    expect(musicUploadMarker("watch:legacy-test")?.kind).toBeUndefined();
    forgetMusicUpload("watch:legacy-test");
  });
});

describe("when an upload is reflected by a later read", () => {
  it.each<[string, string, string | null, boolean, boolean]>([
    ["a failed read", "2026-11-22T16:39:00.000+01:00", "2026-11-22T16:39:00+01:00", false, false],
    ["a snapshot time strictly after the upload", "2026-11-22T16:38:00.501+01:00", null, true, true],
    ["the same millisecond", "2026-11-22T16:38:00.500+01:00", null, true, false],
    ["a second-rounded read at the upload second", "2026-11-22T16:38:00.000+01:00", null, true, false],
    ["a finished run strictly after the upload", "", "2026-11-22T16:38:01+01:00", true, true],
    ["an old status row loaded after the upload", "", "2026-11-22T16:00:00+01:00", true, false],
    ["an older baseline row", "", "2026-11-22T16:38:00+01:00", true, false],
  ])("handles %s", (_what, readAt, finishedAt, readOk, expected) => {
    expect(musicReadReflected(MARKER, readAt, finishedAt, readOk)).toBe(expected);
  });
});

describe("a delete marker's local removal", () => {
  const deleteMarker: MusicUploadMarker = {
    uploadedAt: UPLOADED_AT,
    kind: "delete",
    removedTrackIds: [1],
    removedPlaylistIds: [5],
  };

  it("removes the acknowledged rows from the snapshot", () => {
    const shown = applyMusicMarker(LIBRARY, deleteMarker, false);
    expect(shown.tracks.map((track) => track.title)).toEqual(["Two", "No id"]);
    expect(shown.playlists.map((playlist) => playlist.name)).toEqual(["No id"]);
  });

  it("keeps rows without an id, which cannot be addressed by a delete", () => {
    const shown = applyMusicMarker(LIBRARY, deleteMarker, false);
    expect(shown.tracks.some((track) => track.index === null)).toBe(true);
    expect(shown.playlists.some((playlist) => playlist.id === null)).toBe(true);
  });

  it("leaves the list alone after a later read or for an upload marker", () => {
    expect(applyMusicMarker(LIBRARY, deleteMarker, true)).toBe(LIBRARY);
    expect(applyMusicMarker(LIBRARY, MARKER, false)).toBe(LIBRARY);
    expect(applyMusicMarker(LIBRARY, null, false)).toBe(LIBRARY);
  });
});
