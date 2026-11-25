/**
 * The data seam between a music provider and the watch.
 *
 * A provider connector (Pocket Casts, and later anything else) signs in, lists items and downloads
 * audio. The watch still receives one `28/02`–`28/08` upload at a time, through the existing
 * `dataSource.uploadMusic` command, so this module only describes the provider side and the checks
 * that must pass before an item enters the transfer queue.
 *
 * The UI registry that names the panels lives in `screens/music/sources.tsx`; this module stays free
 * of React so the checks can be tested on their own.
 */

import type { IsoInstant, MusicLibrary, MusicUploadProgress, ProviderDownloadProgress } from "../data/types";
import { MUSIC_NOT_READ } from "./music";

/** Signed-in state of one provider. A token is never part of this shape. */
export interface ProviderAccount {
  signedIn: boolean;
  /** Account label the provider returned, e.g. a display name or e-mail; never a token. */
  displayName?: string;
}

/** One episode, track or video a provider can hand to the watch. */
export interface ProviderItem {
  /** Stable provider ID, used as the transfer job ID and to de-duplicate a download. */
  id: string;
  title: string;
  /** Artist, show or channel. The watch stores this as the track artist. */
  artist: string;
  durationSeconds?: number;
  /** Encoded audio size. Missing when the provider lists metadata before the file is fetched. */
  sizeBytes?: number;
  /** Lower-case file extension of the audio, e.g. `mp3`; missing when the provider cannot say. */
  format?: string;
  publishedAt?: IsoInstant;
}

/**
 * The verified Fit 4's planning rate, rounded down from the 71.0 KiB/s seen in live desktop
 * progress after the helper stopped polling. It is only the fallback: a connected watch's
 * `connection.model.uploadRateBytesPerSecond` is the value estimates use, and a model without a
 * measured rate falls back here only so a demo/offline screen can still show a number.
 */
export const MUSIC_UPLOAD_BYTES_PER_SECOND = 70 * 1024;

/**
 * The connected model's transfer rate, or `null` when it has no measured rate.
 *
 * Set once per link change by the shell from the device/connection DTO. It is module state because
 * providers and dialogs estimate before they have a link snapshot of their own, and every caller
 * goes through `estimateTransferSeconds`.
 */
let connectedUploadRate: number | null = null;

/** Records the connected model's rate; `null` means the model has none. */
export function setMusicUploadRate(bytesPerSecond: number | null | undefined): void {
  connectedUploadRate =
    typeof bytesPerSecond === "number" &&
    Number.isFinite(bytesPerSecond) &&
    bytesPerSecond > 0
      ? bytesPerSecond
      : null;
}

/** True when the connected model supplied the rate, so copy can name it instead of a fallback. */
export function musicUploadRateIsModel(): boolean {
  return connectedUploadRate !== null;
}

/** The rate an estimate should use: explicit, then the connected model, then the Fit 4 fallback. */
export function musicUploadRate(bytesPerSecond?: number | null): number {
  if (typeof bytesPerSecond === "number" && Number.isFinite(bytesPerSecond) && bytesPerSecond > 0) {
    return bytesPerSecond;
  }
  return connectedUploadRate ?? MUSIC_UPLOAD_BYTES_PER_SECOND;
}

/**
 * Estimated transfer seconds at the supplied, connected or default rate.
 *
 * A positive file always predicts at least one second, and an empty or invalid size predicts none.
 * Fractional seconds are rounded up.
 */
export function estimateTransferSeconds(bytes: number, bytesPerSecond?: number): number {
  if (!Number.isFinite(bytes) || bytes <= 0) return 0;
  return Math.max(1, Math.ceil(bytes / musicUploadRate(bytesPerSecond)));
}

/** Lower-case extension of a file name, or `""` when it has none. */
export function extensionOf(fileName: string): string {
  const dot = fileName.lastIndexOf(".");
  if (dot < 0) return "";
  return fileName.slice(dot + 1).toLowerCase();
}

export type TrackFitReasonCode =
  | "not-synced"
  | "unknown-format"
  | "format-not-advertised"
  | "unknown-size"
  | "too-large"
  | "library-full";

/** One reason an item cannot go to the watch. */
export interface TrackFitReason {
  code: TrackFitReasonCode;
  /** Ready to show in the Files panel or a provider's episode row. */
  message: string;
}

export interface TrackFit {
  ok: boolean;
  reasons: TrackFitReason[];
}

/**
 * Checks an item against what the watch advertised in `25/04`.
 *
 * The four watch limits are the format list, the free space in MB, `maxMusicCount` and, when the
 * provider cannot report a size or format, the fact that the check cannot be made. An unread music
 * area is its own reason: the watch may well accept the file, but this build cannot know.
 */
export function checkTrackFit(
  item: Pick<ProviderItem, "sizeBytes" | "format">,
  library: MusicLibrary,
): TrackFit {  if (!library.synced) {
    return { ok: false, reasons: [{ code: "not-synced", message: MUSIC_NOT_READ }] };
  }

  const reasons: TrackFitReason[] = [];
  const supported = library.formats.join(", ");
  const format = (item.format ?? "").trim().replace(/^\./, "").toLowerCase();

  if (format === "" || format.includes("/") || format.includes("\\")) {
    reasons.push({
      code: "unknown-format",
      message: `This track does not name a file format the watch can check (supported: ${supported}).`,
    });
  } else if (!library.formats.some((known) => known.toLowerCase() === format)) {
    reasons.push({
      code: "format-not-advertised",
      message: `This watch does not accept ${format} files (supported: ${supported}).`,
    });
  }

  if (typeof item.sizeBytes !== "number" || !Number.isFinite(item.sizeBytes)) {
    reasons.push({
      code: "unknown-size",
      message:
        "This track's size is not known, so it cannot be checked against the watch's free space.",
    });
  } else if (
    library.availableSpaceMb !== null &&
    item.sizeBytes > library.availableSpaceMb * 1024 * 1024
  ) {
    reasons.push({
      code: "too-large",
      message: `This track is ${Math.ceil(item.sizeBytes / 1024)} KB, larger than the watch's ${library.availableSpaceMb} MB of free space.`,
    });
  }

  if (library.maxTracks !== null && library.tracks.length >= library.maxTracks) {
    reasons.push({
      code: "library-full",
      message: `This watch already stores its maximum of ${library.maxTracks} tracks.`,
    });
  }

  return { ok: reasons.length === 0, reasons };
}

/**
 * A dialog label for `<show> - <episode>.<ext>`, mirroring the Rust `episode_file_name`.
 *
 * The backend recomputes and owns the name it announces to the watch; this copy is only for the
 * confirmation dialog and the queue row. It folds accents, turns other punctuation into spaces,
 * collapses runs and caps the stem, so the label the user confirms is the name they will see.
 */
export function providerFileName(show: string, episode: string, format: string): string {
  const part = (value: string) =>
    value
      .normalize("NFD")
      .replace(/[\u0300-\u036f]/g, "")
      .replace(/[^A-Za-z0-9]+/g, " ")
      .trim()
      .slice(0, 60)
      .trim();
  const showPart = part(show);
  const episodePart = part(episode);
  const stem = [showPart, episodePart].filter(Boolean).join(" - ") || "episode";
  const extension = format.replace(/[^A-Za-z0-9]/g, "").slice(0, 8).toLowerCase() || "audio";
  return `${stem.slice(0, 120).trimEnd()}.${extension}`;
}

/**
 * The transfer queue's running-row view of a publisher download.
 *
 * The download is local network work, not a watch transfer: the row says "Downloading" and does
 * not use the watch transfer estimate for it. Once the watch connection opens the backend emits
 * the ordinary upload stages instead.
 */
export function downloadAsUploadProgress(
  progress: ProviderDownloadProgress,
  elapsedMs: number,
): MusicUploadProgress {
  const total = progress.total ?? progress.received;
  return {
    stage: "downloading",
    sent: progress.received,
    total,
    elapsedMs,
    connection: 1,
    maxConnections: 1,
    fraction:
      progress.total !== null && progress.total > 0
        ? progress.received / progress.total
        : progress.received > 0
          ? 1
          : 0,
  };
}
