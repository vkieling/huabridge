/**
 * Average upload rate in KB/s, from the bytes the watch accepted and the elapsed milliseconds.
 *
 * The unit is the same 1024-byte kilobyte the refusal text uses, so a rate and a size read alike.
 */
export function uploadRateKbPerSecond(sent: number, elapsedMs: number): number {
  if (elapsedMs <= 0) return 0;
  return sent / 1024 / (elapsedMs / 1000);
}

/**
 * The Music screen's copy of the pre-upload check.
 *
 * It mirrors `music_upload_problem` in `apps/desktop/src-tauri/src/lib.rs`, which runs before the
 * command opens a watch session: the extension must be in the `25/04` format list,
 * the file must fit the reported space (the watch reports megabytes, not bytes) and the watch must
 * have a free track slot.
 */

/** Message when the music area has not been read, so the local check has no capabilities. */
export const MUSIC_NOT_READ =
  "Sync the watch's music before uploading so its formats and free space are known.";

/**
 * Message when the last sync skipped music: the watch does not advertise `25` with command `04`,
 * so no upload can be accepted and repeating Sync now will not change that.
 */
export const MUSIC_UNSUPPORTED =
  "This watch does not advertise music storage, so it cannot accept music uploads.";
