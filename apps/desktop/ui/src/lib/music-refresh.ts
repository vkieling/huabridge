/**
 * Device- and mode-scoped memory of the last music upload.
 *
 * The Music screen's list is a cached snapshot, and an upload does not open a second connection to
 * re-read it. Until a later music read actually succeeds, the screen must keep saying that the list
 * predates the upload. A screen-local flag loses that warning on ordinary navigation, so the marker
 * lives in `localStorage` under a key built from the mode (watch or simulator) and the device id.
 *
 * The marker is not a permanent guarantee: clearing the webview's storage clears it. It is cleared
 * only by [`musicReadReflected`] becoming true, which requires a *successful* music read whose
 * snapshot time (milliseconds) or finished run is newer than the upload.
 */

/** What one upload recorded so a later read can prove it came afterwards. */
export interface MusicUploadMarker {
  /** Wall-clock milliseconds when the upload finished, from the webview clock. */
  uploadedAt: number;
  /** The music area's last finished run at upload time, when one was recorded. */
  syncFinishedAt: string | null;
}

/** The subset of `Storage` this module needs; tests pass a memory implementation. */
export interface MusicMarkerStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

const PREFIX = "huawei-fit.music-upload.";

/**
 * The key scope for the current mode and watch, or null when no device is selected.
 *
 * Keeping the device in the key means a stale upload notice cannot follow the user to another
 * watch, and keeping the mode in it separates the simulator from the real device.
 */
export function musicScope(demo: boolean, deviceId: string | null | undefined): string | null {
  const device = deviceId?.trim();
  if (!device) return null;
  return `${demo ? "sim" : "watch"}:${device}`;
}

/** The storage key for one scope. */
export function musicMarkerKey(scope: string): string {
  return `${PREFIX}${scope}`;
}

/** Reads the marker for `scope`, ignoring malformed or foreign values. */
export function readMusicUpload(
  scope: string | null,
  storage: MusicMarkerStorage | null = browserStorage(),
): MusicUploadMarker | null {
  return parseMusicUpload(readMusicUploadRaw(scope, storage));
}

/**
 * The raw stored value for `scope`, suitable for `useSyncExternalStore`.
 *
 * Returning the raw string keeps the snapshot stable for React; callers parse it with
 * [`parseMusicUpload`].
 */
export function readMusicUploadRaw(
  scope: string | null,
  storage: MusicMarkerStorage | null = browserStorage(),
): string | null {
  if (!scope || !storage) return null;
  try {
    return storage.getItem(musicMarkerKey(scope));
  } catch {
    return null;
  }
}

/** Parses one stored value; malformed or foreign values are ignored. */
export function parseMusicUpload(raw: string | null): MusicUploadMarker | null {
  if (!raw) return null;
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) return null;
    const marker = parsed as Partial<MusicUploadMarker>;
    if (typeof marker.uploadedAt !== "number" || !Number.isFinite(marker.uploadedAt)) return null;
    if (marker.syncFinishedAt !== null && typeof marker.syncFinishedAt !== "string") return null;
    return { uploadedAt: marker.uploadedAt, syncFinishedAt: marker.syncFinishedAt };
  } catch {
    return null;
  }
}

/** Records that an upload finished at `marker.uploadedAt`. */
export function rememberMusicUpload(
  scope: string | null,
  marker: MusicUploadMarker,
  storage: MusicMarkerStorage | null = browserStorage(),
): void {
  if (!scope || !storage) return;
  try {
    storage.setItem(musicMarkerKey(scope), JSON.stringify(marker));
    notify();
  } catch {
    // Quota or a disabled storage must not break the upload result.
  }
}

/** Removes the marker once a later successful read has been observed. */
export function forgetMusicUpload(
  scope: string | null,
  storage: MusicMarkerStorage | null = browserStorage(),
): void {
  if (!scope || !storage) return;
  try {
    storage.removeItem(musicMarkerKey(scope));
    notify();
  } catch {
    // Nothing to do: a failed clear only keeps the warning.
  }
}

const listeners = new Set<() => void>();

/** Subscribes a component to upload-marker changes, for `useSyncExternalStore`. */
export function subscribeMusicUpload(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function notify(): void {
  for (const listener of listeners) listener();
}

/**
 * True when a successful music read happened after the upload.
 *
 * The primary signal is the snapshot's millisecond write time. The fallback is the music area's
 * finished run, which covers filesystems that report only whole-second modification times: a run
 * that finished later than the one recorded at upload time is still a real read. A failed run never
 * counts, and a read exactly at the upload millisecond is not proof (so the warning stays rather
 * than clearing on a rounded timestamp).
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
  if (!Number.isFinite(finishedMillis)) return false;
  const recordedMillis = marker.syncFinishedAt === null ? Number.NaN : Date.parse(marker.syncFinishedAt);
  return !Number.isFinite(recordedMillis) || finishedMillis > recordedMillis;
}

/** The webview's localStorage, or null where it is unavailable (server render, disabled storage). */
function browserStorage(): MusicMarkerStorage | null {
  if (typeof window === "undefined") return null;
  try {
    return window.localStorage;
  } catch {
    return null;
  }
}
