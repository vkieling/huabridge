/**
 * App-session memory of the last music write, scoped to the mode and watch.
 *
 * The Music screen's list is a cached snapshot, and neither an upload nor a delete opens a second
 * connection to re-read it. Until a later music read actually succeeds, the screen must keep
 * saying that the list predates the write. A screen-local flag loses that warning on ordinary
 * navigation, so the marker lives in this module's memory, keyed by the mode (watch or simulator)
 * and the device (or demo workspace). It deliberately does not survive a reload: keeping it in the
 * webview's persistent storage would require writing a Bluetooth address to disk for a cosmetic
 * warning.
 *
 * The marker is cleared only by [`musicReadReflected`] becoming true, which requires a *successful*
 * music read with evidence strictly after the write.
 */

import type { MusicLibrary } from "../data/types";

/** What one music write recorded so a later read can prove it came afterwards. */
export interface MusicUploadMarker {
  /** Wall-clock milliseconds when the write finished, from the webview clock. */
  uploadedAt: number;
  /**
   * Which write left the snapshot behind: an upload (the list lacks the new track) or a delete
   * (the list was already updated locally). Older markers have no kind and read as uploads.
   */
  kind?: "upload" | "delete";
  /**
   * Rows the delete acknowledged, kept in this memory so a refetch of the unchanged cache still
   * shows the list without them until a later successful music read replaces the snapshot.
   */
  removedTrackIds?: number[];
  removedPlaylistIds?: number[];
}

const markers = new Map<string, MusicUploadMarker>();
const listeners = new Set<() => void>();

/**
 * The scope for the current mode and watch, or null when no device is selected.
 *
 * Keeping the device in the scope means a stale upload notice cannot follow the user to another
 * watch, and keeping the mode in it separates the simulator from the real device.
 */
export function musicScope(demo: boolean, deviceId: string | null | undefined): string | null {
  const device = deviceId?.trim();
  if (!device) return null;
  return `${demo ? "sim" : "watch"}:${device}`;
}

/** The upload marker for `scope`, if an upload has not been reflected by a later read yet. */
export function musicUploadMarker(scope: string | null): MusicUploadMarker | null {
  if (!scope) return null;
  return markers.get(scope) ?? null;
}

/** Records that an upload finished at `marker.uploadedAt`. */
export function rememberMusicUpload(scope: string | null, marker: MusicUploadMarker): void {
  if (!scope) return;
  markers.set(scope, marker);
  notify();
}

/** Removes the marker once a later successful read has been observed. */
export function forgetMusicUpload(scope: string | null): void {
  if (!scope) return;
  if (markers.delete(scope)) notify();
}

/** Subscribes a component to upload-marker changes, for `useSyncExternalStore`. */
export function subscribeMusicUpload(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * The snapshot as the screen should show it while a delete marker is unreflected.
 *
 * The query cache still holds the pre-delete document until the next real read, so the marker's
 * acknowledged ids are removed again on every render. Without this a refetch of the unchanged
 * cache would bring the deleted rows back while the marker is still active. Upload markers and
 * reflected markers leave the list untouched.
 */
export function applyMusicMarker(
  library: MusicLibrary,
  marker: MusicUploadMarker | null,
  reflected: boolean,
): MusicLibrary {
  if (marker === null || reflected || marker.kind !== "delete") return library;
  const removedTracks = marker.removedTrackIds ?? [];
  const removedPlaylists = marker.removedPlaylistIds ?? [];
  if (removedTracks.length === 0 && removedPlaylists.length === 0) return library;
  return {
    ...library,
    tracks: library.tracks.filter(
      (track) => track.index === null || !removedTracks.includes(track.index),
    ),
    playlists: library.playlists.filter(
      (playlist) => playlist.id === null || !removedPlaylists.includes(playlist.id),
    ),
  };
}

function notify(): void {
  for (const listener of listeners) listener();
}

/**
 * True when a successful music read happened strictly after the upload.
 *
 * Two signals count, and both must be after `uploadedAt`:
 *
 * - the snapshot's millisecond write time;
 * - the music area's finished run, which covers filesystems that report only whole-second times.
 *
 * A failed run never counts. A timestamp equal to the upload is not proof, which keeps a
 * second-rounded read or an old status row loaded after the upload from clearing the warning.
 */
export function musicReadReflected(
  marker: MusicUploadMarker,
  readAt: string,
  syncFinishedAt: string | null,
  readOk: boolean,
): boolean {
  if (!readOk) return false;
  const readMillis = Date.parse(readAt);
  if (Number.isFinite(readMillis) && readMillis > marker.uploadedAt) return true;
  if (syncFinishedAt === null) return false;
  const finishedMillis = Date.parse(syncFinishedAt);
  return Number.isFinite(finishedMillis) && finishedMillis > marker.uploadedAt;
}
