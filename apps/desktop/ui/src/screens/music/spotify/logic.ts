/**
 * The Spotify panel's pure rules: the link the user pasted, what can be checked, the estimated
 * size and the batch sent to the existing download runner.
 *
 * Nothing here touches React, a command or the watch. The Rust side validates the link again, owns
 * the real limits and downloads the matched YouTube video; this copy lets the panel say *why*
 * before it starts anything.
 */

import type {
  LibraryTrack,
  MusicLibrary,
  SpotifyDownloadRequest,
  SpotifyDownloadResult,
  SpotifyDownloadTrack,
  SpotifyResolveProgress,
  SpotifyResolveResult,
  SpotifyTrack,
  YoutubeDownloadResult,
  YoutubePlaylistItem,
} from "../../../data/types";
import {
  checkTrackFit,
  estimateTransferSeconds,
  providerFileName,
} from "../../../lib/music-sources";
import type { TrackFit, TrackFitReason } from "../../../lib/music-sources";

/** The short reminder shown beside the panel, out of the one-time gate. */
export const SPOTIFY_NOTICE =
  "spotDL reads the Spotify list and finds each song on YouTube; the audio comes from YouTube, not Spotify, and matches can be wrong. Download only what you have the right to keep.";

/** The public link the panel can read. */
export const INVALID_SPOTIFY_URL = "Paste a public Spotify playlist, album or track link.";

/** A `spotify.link` short link needs a network round trip to resolve, which this app does not make. */
export const SHORT_SPOTIFY_URL =
  "Short Spotify links are not supported. Open the link and paste the full open.spotify.com address.";

/** Saved songs and a user's own collection need a Spotify account, which this app never uses. */
export const LIBRARY_SPOTIFY_URL =
  "Spotify user-library and collection links are not supported. Paste a public playlist, album or track link.";

/** Always beside the read status: a long list is slow, not stuck. */
export const SPOTIFY_READ_HINT = "Long playlists can take a few minutes.";

const READ_STATUS = "Reading the playlist from Spotify…";

export interface SpotifyReadStatus {
  /** The sentence beside the spinner. */
  message: string;
  /** 0–1 when the counts are known; `null` keeps the bar indeterminate. */
  fraction: number | null;
}

/**
 * The status line for a read. A missing event or missing counts never looks frozen: the bar stays
 * indeterminate and the message says what the app is waiting for.
 */
export function spotifyReadStatus(progress: SpotifyResolveProgress | null): SpotifyReadStatus {
  if (progress === null) return { message: READ_STATUS, fraction: null };
  switch (progress.stage) {
    case "starting":
    case "readingList":
      return { message: READ_STATUS, fraction: null };
    case "matching": {
      const { completed, total } = progress;
      if (completed === null || total === null || total <= 0) {
        return { message: "Matching songs on YouTube Music…", fraction: null };
      }
      return {
        message: `Matching songs on YouTube Music: ${completed} of ${total}`,
        fraction: Math.min(1, completed / total),
      };
    }
    case "done":
      return { message: "Checking the YouTube matches…", fraction: null };
  }
}

/** `8 s`, or `2 min 05 s` after a minute, for the read's elapsed time. */
export function formatReadElapsed(milliseconds: number): string {
  const seconds = Math.max(0, Math.floor(milliseconds / 1000));
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.floor(seconds / 60);
  return `${minutes} min ${String(seconds % 60).padStart(2, "0")} s`;
}

const SPOTIFY_HOST = "open.spotify.com";
const SHORT_LINK_HOST = "spotify.link";
const SPOTIFY_ID = /^[A-Za-z0-9]{22}$/;
const LOCALE = /^intl-[A-Za-z-]{2,10}$/;

export interface SpotifyUrlAccepted {
  ok: true;
  /** The trimmed URL the command receives. */
  url: string;
}

export interface SpotifyUrlRefused {
  ok: false;
  message: string;
}

export type SpotifyUrlCheck = SpotifyUrlAccepted | SpotifyUrlRefused;

/** Checks a pasted link the way the Rust parser does, without starting anything. */
export function checkSpotifyUrl(raw: string): SpotifyUrlCheck {
  const input = raw.trim();
  if (input === "") return { ok: false, message: INVALID_SPOTIFY_URL };

  let parsed: URL;
  try {
    parsed = new URL(input);
  } catch {
    return { ok: false, message: INVALID_SPOTIFY_URL };
  }

  if (parsed.protocol !== "https:") return { ok: false, message: INVALID_SPOTIFY_URL };
  if (parsed.username !== "" || parsed.password !== "") {
    return { ok: false, message: INVALID_SPOTIFY_URL };
  }

  const host = parsed.hostname.toLowerCase();
  if (host === SHORT_LINK_HOST) return { ok: false, message: SHORT_SPOTIFY_URL };
  if (host !== SPOTIFY_HOST) return { ok: false, message: INVALID_SPOTIFY_URL };

  const segments = parsed.pathname.split("/").filter((segment) => segment !== "");
  if (segments.length > 0 && LOCALE.test(segments[0])) segments.shift();
  if (segments.length > 0 && ["collection", "user", "saved", "liked"].includes(segments[0])) {
    return { ok: false, message: LIBRARY_SPOTIFY_URL };
  }
  if (segments.length !== 2) return { ok: false, message: INVALID_SPOTIFY_URL };
  const [kind, id] = segments;
  if (!["playlist", "album", "track"].includes(kind)) {
    return { ok: false, message: INVALID_SPOTIFY_URL };
  }
  if (!SPOTIFY_ID.test(id)) return { ok: false, message: INVALID_SPOTIFY_URL };

  return { ok: true, url: input };
}

/** `Demo Artist` or `Demo Artist, Guest Artist`; the watch stores one artist string. */
export function artistsLabel(track: SpotifyTrack): string {
  return track.artists.length === 0 ? "Unknown artist" : track.artists.join(", ");
}

/** The fixed 128 kbps MP3 estimate: 16,000 bytes per second. */
export function estimatedBytes(track: SpotifyTrack): number | null {
  return track.durationSeconds === null ? null : track.durationSeconds * 16_000;
}

/** The fit of one row at the fixed MP3 128 kbps estimate. */
export function spotifyTrackFit(track: SpotifyTrack, library: MusicLibrary): TrackFit {
  return checkTrackFit(
    { sizeBytes: estimatedBytes(track) ?? undefined, format: "mp3" },
    library,
  );
}

/**
 * Whether a row can be downloaded: it needs a match, must not already be on this computer, and must fit
 * the watch. A duration mismatch stays selectable — the warning is the user's decision — but it is
 * not selected by default.
 */
export function isSpotifyTrackSelectable(track: SpotifyTrack, library: MusicLibrary): boolean {
  return (
    track.match !== null &&
    !track.inLibrary &&
    spotifyTrackFit(track, library).ok
  );
}

/** The rows selected when a list first resolves: matched, no warning, not already here, fit. */
export function defaultSpotifySelection(
  result: SpotifyResolveResult,
  library: MusicLibrary,
): string[] {
  return result.items
    .filter(
      (track) =>
        isSpotifyTrackSelectable(track, library) && !track.durationMismatch,
    )
    .map((track) => track.spotifyId);
}

export interface SpotifySelectionSummary {
  count: number;
  totalEstimatedBytes: number;
  transferSeconds: number;
  blocked: { track: SpotifyTrack; reasons: TrackFitReason[] }[];
}

export function summarizeSpotifySelection(
  items: SpotifyTrack[],
  selectedIds: readonly string[],
  library: MusicLibrary,
): SpotifySelectionSummary {
  const selected = items.filter((track) => selectedIds.includes(track.spotifyId));
  const totalEstimatedBytes = selected.reduce(
    (sum, track) => sum + (estimatedBytes(track) ?? 0),
    0,
  );
  const blocked: SpotifySelectionSummary["blocked"] = [];
  for (const track of selected) {
    const fit = spotifyTrackFit(track, library);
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
export function buildSpotifyRequest(
  result: SpotifyResolveResult,
  selectedIds: readonly string[],
): SpotifyDownloadRequest | null {
  const items: SpotifyDownloadTrack[] = [];
  for (const track of result.items) {
    if (!selectedIds.includes(track.spotifyId) || track.match === null) continue;
    items.push({
      spotifyId: track.spotifyId,
      videoId: track.match.videoId,
      title: track.title,
      artist: artistsLabel(track),
      durationSeconds: track.durationSeconds,
    });
  }
  if (items.length === 0) return null;
  return {
    items,
    collection: {
      kind: result.kind,
      spotifyId: result.spotifyId,
      title: result.title,
    },
  };
}

/**
 * The existing `DownloadStatus` renders a batch by YouTube video id. A Spotify batch is the same
 * shape once each row carries its matched video id, so the panel reuses that component.
 */
export function downloadStatusItems(
  tracks: SpotifyTrack[],
  selectedIds: readonly string[],
): YoutubePlaylistItem[] {
  return tracks
    .filter((track) => selectedIds.includes(track.spotifyId) && track.match !== null)
    .map((track) => ({
      videoId: track.match?.videoId ?? "",
      title: track.title,
      artist: artistsLabel(track),
      durationSeconds: track.durationSeconds,
      estimatedBytes: estimatedBytes(track),
      inLibrary: track.inLibrary,
      available: true,
      imageUrl: track.imageUrl,
    }));
}

/** The Spotify result in the shape the shared status component understands. */
export function downloadStatusResult(
  result: SpotifyDownloadResult | null,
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

/** The file name the Transfers row will show for a downloaded Spotify row. */
export function spotifyLibraryFileName(track: LibraryTrack): string {
  return providerFileName(track.artist, track.title, track.format);
}
