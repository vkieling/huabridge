/**
 * Average upload rate in KB/s, from the bytes the watch accepted and the elapsed milliseconds.
 *
 * The unit is the same 1024-byte kilobyte the refusal text uses, so a rate and a size read alike.
 */
export function uploadRateKbPerSecond(sent: number, elapsedMs: number): number {
  if (elapsedMs <= 0) return 0;
  return sent / 1024 / (elapsedMs / 1000);
}

/** Bytes one connection carried at the observed upload speed (live traces 2026-11-22/23). */
export const ONE_CONNECTION_ESTIMATE_KB = 450;

/**
 * The soft warning for a file that probably cannot finish in one connection.
 *
 * The Fit 4 starts an upload over on every reconnect, so the file has to finish inside one
 * connection. This is not a refusal; the upload still starts. Keep the wording identical to
 * `upload_size_warning` in `huawei-session` so the screen and the CLI agree.
 */
export function uploadSizeWarning(fileSize: number): string | null {
  if (fileSize <= ONE_CONNECTION_ESTIMATE_KB * 1024) return null;
  const fileKb = Math.ceil(fileSize / 1024);
  return `This file is ${fileKb} KB. The watch carried about ${ONE_CONNECTION_ESTIMATE_KB} KB in one connection at the observed speed and starts an upload over on every reconnect, so this file will probably not finish. A shorter or lower-bitrate file is more likely to succeed.`;
}

/**
 * The Music screen's copy of the pre-upload check.
 *
 * It mirrors `music_upload_problem` in `apps/desktop/src-tauri/src/lib.rs`, which runs before the
 * command opens a watch session. Gadgetbridge does the same check in
 * `HuaweiInstallHandler.checkMediaCompatibility`: the extension must be in the `25/04` format list,
 * the file must fit the reported space (the watch reports megabytes, not bytes) and the watch must
 * have a free track slot.
 */

import type { MusicLibrary } from "../data/types";

/** Message when the music area has not been read, so the local check has no capabilities. */
export const MUSIC_NOT_READ =
  "Sync the watch's music before uploading so its formats and free space are known.";

/**
 * Returns the text to disable the upload with, or null when the file passes.
 *
 * Keep the wording identical to the Rust command so the button and the command agree.
 */
export function musicUploadProblem(
  fileName: string,
  fileSize: number,
  library: MusicLibrary,
): string | null {
  if (!library.synced) return MUSIC_NOT_READ;

  const supported = library.formats.join(", ");
  const dot = fileName.lastIndexOf(".");
  const extension = dot < 0 ? "" : fileName.slice(dot + 1).toLowerCase();
  if (extension === "" || extension.includes("/") || extension.includes("\\")) {
    return `This watch does not accept files without an extension (supported: ${supported})`;
  }
  if (!library.formats.some((format) => format.toLowerCase() === extension)) {
    return `This watch does not accept ${extension} files (supported: ${supported})`;
  }

  if (library.availableSpaceMb !== null && fileSize > library.availableSpaceMb * 1024 * 1024) {
    const fileKb = Math.ceil(fileSize / 1024);
    return `This file is ${fileKb} KB, larger than the watch's ${library.availableSpaceMb} MB of free space.`;
  }

  if (library.maxTracks !== null && library.tracks.length >= library.maxTracks) {
    return `This watch already stores its maximum of ${library.maxTracks} tracks.`;
  }

  return null;
}
