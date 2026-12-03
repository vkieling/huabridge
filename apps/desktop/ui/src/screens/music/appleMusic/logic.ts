/**
 * The Apple Music panel's pure rules: the link the user pasted, the read status, what can be
 * checked, the estimated size and the batch sent to the existing download runner.
 *
 * Nothing here touches React, a command or the watch. The Rust side validates the link again, owns
 * the real limits and downloads the matched YouTube video; this copy lets the panel say *why*
 * before it starts anything.
 */

import type {
  AppleMusicDownloadRequest,
  AppleMusicDownloadResult,
  AppleMusicDownloadTrack,
  AppleMusicResolveProgress,
  AppleMusicResolveResult,
  AppleMusicTrack,
  LibraryTrack,
  MusicLibrary,
  YoutubeDownloadResult,
  YoutubePlaylistItem,
} from "../../../data/types";
import {
  checkTrackFit,
  estimateTransferSeconds,
  providerFileName,
} from "../../../lib/music-sources";
import type { TrackFit, TrackFitReason } from "../../../lib/music-sources";
import { formatReadElapsed } from "../spotify/logic";

export { formatReadElapsed };

/** The short reminder shown beside the panel, out of the one-time gate. */
export const APPLE_MUSIC_NOTICE =
  "Your own yt-dlp searches YouTube for each Apple Music track; the audio comes from YouTube, not Apple Music, and matches can be wrong. Subscription downloads are DRM-protected and not supported. Download only what you have the right to keep.";

/** The public link the panel can read. */
export const INVALID_APPLE_MUSIC_URL = "Paste a public Apple Music playlist or album link.";

/** A library link needs an Apple Music account, which this app never uses. */
export const LIBRARY_APPLE_MUSIC_URL =
  "Apple Music library links need your account. Paste a public playlist or album link.";

/** Always beside the read status: a long list is slow, not stuck. */
export const APPLE_MUSIC_READ_HINT = "Matching a long playlist can take a few minutes.";

const READ_STATUS = "Reading the playlist from Apple Music…";

export interface AppleMusicReadStatus {
  /** The sentence beside the spinner. */
  message: string;
  /** 0–1 when the counts are known; `null` keeps the bar indeterminate. */
  fraction: number | null;
}

/** The status line for a read. Missing counts never look frozen. */
export function appleMusicReadStatus(
  progress: AppleMusicResolveProgress | null,
): AppleMusicReadStatus {
  if (progress === null) return { message: READ_STATUS, fraction: null };
  switch (progress.stage) {
    case "starting":
    case "readingList":
      return { message: READ_STATUS, fraction: null };
    case "matching": {
      const { completed, total } = progress;
      if (completed === null || total === null || total <= 0) {
        return { message: "Matching tracks on YouTube…", fraction: null };
      }
      return {
        message: `Matching tracks on YouTube: ${completed} of ${total}`,
        fraction: Math.min(1, completed / total),
      };
    }
    case "done":
      return { message: "Checking the YouTube matches…", fraction: null };
  }
}

const APPLE_MUSIC_HOST = "music.apple.com";
const STOREFRONT = /^[A-Za-z]{2}$/;
const PLAYLIST_ID = /^pl\.[A-Za-z0-9._-]{2,120}$/;
const ALBUM_ID = /^\d{1,20}$/;
const SLUG = /^[A-Za-z0-9._~%-]{1,200}$/;

export interface AppleMusicUrlAccepted {
  ok: true;
  /** The trimmed URL the command receives. */
  url: string;
}

export interface AppleMusicUrlRefused {
  ok: false;
  message: string;
}

export type AppleMusicUrlCheck = AppleMusicUrlAccepted | AppleMusicUrlRefused;

/** Checks a pasted link the way the Rust parser does, without starting anything. */
export function checkAppleMusicUrl(raw: string): AppleMusicUrlCheck {
  const input = raw.trim();
  if (input === "" || /\s/.test(input)) {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }

  let parsed: URL;
  try {
    parsed = new URL(input);
  } catch {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }

  if (parsed.protocol !== "https:") return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  if (parsed.username !== "" || parsed.password !== "" || parsed.port !== "") {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }
  if (parsed.hostname.toLowerCase() !== APPLE_MUSIC_HOST) {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }
  if (parsed.pathname.endsWith("/")) return { ok: false, message: INVALID_APPLE_MUSIC_URL };

  const segments = parsed.pathname.split("/").filter((segment) => segment !== "");
  if (segments.slice(0, 2).includes("library")) {
    return { ok: false, message: LIBRARY_APPLE_MUSIC_URL };
  }
  if (segments.length !== 4) return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  const [storefront, kind, slug, id] = segments;
  if (!STOREFRONT.test(storefront)) return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  if (kind !== "playlist" && kind !== "album") {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }
  if (slug === "." || slug === ".." || !SLUG.test(slug)) {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }
  if (kind === "playlist" && !PLAYLIST_ID.test(id)) {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }
  if (kind === "album" && !ALBUM_ID.test(id)) {
    return { ok: false, message: INVALID_APPLE_MUSIC_URL };
  }

  return { ok: true, url: input };
}

/** The fixed 128 kbps MP3 estimate: 16,000 bytes per second. */
export function estimatedBytes(track: AppleMusicTrack): number | null {
  return track.durationSeconds === null ? null : track.durationSeconds * 16_000;
}

/** The fit of one row at the fixed MP3 128 kbps estimate. */
export function appleMusicTrackFit(track: AppleMusicTrack, library: MusicLibrary): TrackFit {
  return checkTrackFit(
    { sizeBytes: estimatedBytes(track) ?? undefined, format: "mp3" },
    library,
  );
}

/**
 * Whether a row can be downloaded: it needs a match, must not already be on this computer, and must fit
 * the watch. A low-confidence match stays selectable after a deliberate click.
 */
export function isAppleMusicTrackSelectable(
  track: AppleMusicTrack,
  library: MusicLibrary,
): boolean {
  return track.match !== null && !track.inLibrary && appleMusicTrackFit(track, library).ok;
}

/** The rows selected when a list first resolves: high confidence, no warning, fits the watch. */
export function defaultAppleMusicSelection(
  result: AppleMusicResolveResult,
  library: MusicLibrary,
): string[] {
  return result.items
    .filter(
      (track) =>
        isAppleMusicTrackSelectable(track, library) &&
        track.match?.confidence === "high" &&
        !track.durationMismatch,
    )
    .map((track) => track.appleMusicId);
}

export interface AppleMusicSelectionSummary {
  count: number;
  totalEstimatedBytes: number;
  transferSeconds: number;
  blocked: { track: AppleMusicTrack; reasons: TrackFitReason[] }[];
}

export function summarizeAppleMusicSelection(
  items: AppleMusicTrack[],
  selectedIds: readonly string[],
  library: MusicLibrary,
): AppleMusicSelectionSummary {
  const selected = items.filter((track) => selectedIds.includes(track.appleMusicId));
  const totalEstimatedBytes = selected.reduce(
    (sum, track) => sum + (estimatedBytes(track) ?? 0),
    0,
  );
  const blocked: AppleMusicSelectionSummary["blocked"] = [];
  for (const track of selected) {
    const fit = appleMusicTrackFit(track, library);
    if (!fit.ok) blocked.push({ track, reasons: fit.reasons });
  }
  return {
    count: selected.length,
    totalEstimatedBytes,
    transferSeconds: estimateTransferSeconds(totalEstimatedBytes),
    blocked,
  };
}

/** The request one checked batch sends. Unmatched rows are never part of it. */
export function buildAppleMusicRequest(
  result: AppleMusicResolveResult,
  selectedIds: readonly string[],
): AppleMusicDownloadRequest | null {
  const items: AppleMusicDownloadTrack[] = [];
  for (const track of result.items) {
    if (!selectedIds.includes(track.appleMusicId) || track.match === null) continue;
    items.push({
      appleMusicId: track.appleMusicId,
      videoId: track.match.videoId,
      title: track.title,
      artist: track.artist,
      durationSeconds: track.durationSeconds,
    });
  }
  if (items.length === 0) return null;
  return {
    items,
    collection: {
      kind: result.kind,
      appleMusicId: result.appleMusicId,
      title: result.title,
    },
  };
}

/**
 * The existing `DownloadStatus` renders a batch by YouTube video id. An Apple Music batch is the
 * same shape once each row carries its matched video id, so the panel reuses that component.
 */
export function downloadStatusItems(
  tracks: AppleMusicTrack[],
  selectedIds: readonly string[],
): YoutubePlaylistItem[] {
  return tracks
    .filter((track) => selectedIds.includes(track.appleMusicId) && track.match !== null)
    .map((track) => ({
      videoId: track.match?.videoId ?? "",
      title: track.title,
      artist: track.artist,
      durationSeconds: track.durationSeconds,
      estimatedBytes: estimatedBytes(track),
      inLibrary: track.inLibrary,
      available: true,
      imageUrl: null,
    }));
}

/** The Apple Music result in the shape the shared status component understands. */
export function downloadStatusResult(
  result: AppleMusicDownloadResult | null,
): YoutubeDownloadResult | null {
  if (result === null) return null;
  return {
    items: result.items.map((item) => ({
      videoId: item.videoId,
      ok: item.ok,
      track: item.track,
      error: item.error,
    })),
    cancelled: result.cancelled,
  };
}

/** The file name the Transfers row will show for a downloaded Apple Music row. */
export function appleMusicLibraryFileName(track: LibraryTrack): string {
  return providerFileName(track.artist, track.title, track.format);
}

/** The defensive truncation notice. Apple's public page currently lists the whole list. */
export function truncationMessage(result: AppleMusicResolveResult): string | null {
  if (!result.truncated) return null;
  return `Apple Music lists only the first ${result.items.length} tracks on its public page.`;
}
