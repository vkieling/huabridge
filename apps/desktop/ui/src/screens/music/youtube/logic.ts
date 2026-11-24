/**
 * The YouTube panel's pure rules: the URL the user pasted, what can be checked, and the library
 * batch that goes to the watch.
 *
 * Nothing here touches React, a command or the watch. The backend validates the URL again and owns
 * the real limits; this copy exists so the panel can say *why* before it starts a process, and so
 * the summary and the confirmation dialog describe the same batch the queue will run.
 */

import type {
  LibraryTrack,
  MusicLibrary,
  MusicUploadProgress,
  MusicUploadResult,
  YoutubeDownloadStage,
  YoutubePlaylist,
  YoutubePlaylistContext,
  YoutubePlaylistItem,
  YoutubeSource,
} from "../../../data/types";
import {
  checkTrackFit,
  estimateTransferSeconds,
  providerFileName,
} from "../../../lib/music-sources";
import type { TrackFit, TrackFitReason } from "../../../lib/music-sources";
import type { TransferJob } from "../../../lib/transfer-queue";

/** The public link the panel can read. A bare video, channel or Shorts link is refused. */
export const INVALID_PLAYLIST_URL = "Paste a public YouTube or YouTube Music playlist link.";

/**
 * Cookie-only playlists. The app never signs in or reads cookies, so it cannot read them; saying
 * so is more useful than the generic refusal.
 */
export const UNSUPPORTED_PLAYLIST_URL =
  "Private and generated playlists are not supported yet. Mix, Watch Later and Liked playlists need a YouTube sign-in, and this app does not read cookies or sign in. Use a public playlist link.";

/** The hosts `docs/desktop-youtube-source.md`, "URL validation", accepts. */
const PLAYLIST_HOSTS = new Set([
  "youtube.com",
  "www.youtube.com",
  "m.youtube.com",
  "music.youtube.com",
  "youtu.be",
]);

/** `[A-Za-z0-9_-]{10,64}`, the playlist id shape the runner can rebuild a URL from. */
const PLAYLIST_ID = /^[A-Za-z0-9_-]{10,64}$/;

export interface PlaylistUrlAccepted {
  ok: true;
  /** The trimmed URL the command receives. */
  url: string;
  source: YoutubeSource;
}

export interface PlaylistUrlRefused {
  ok: false;
  message: string;
}

export type PlaylistUrlCheck = PlaylistUrlAccepted | PlaylistUrlRefused;

/**
 * Checks a pasted link the way lane Y1's `url.rs` does, without starting anything.
 *
 * The playlist id still has to match the full pattern after the cookie-only refusal, so `list=RD`
 * and malformed ids both stop here. This is display validation only: the backend repeats it.
 */
export function checkPlaylistUrl(raw: string): PlaylistUrlCheck {
  const input = raw.trim();
  if (input === "") return { ok: false, message: INVALID_PLAYLIST_URL };

  let parsed: URL;
  try {
    parsed = new URL(input);
  } catch {
    return { ok: false, message: INVALID_PLAYLIST_URL };
  }

  if (parsed.protocol !== "https:") return { ok: false, message: INVALID_PLAYLIST_URL };
  if (parsed.username !== "" || parsed.password !== "") {
    return { ok: false, message: INVALID_PLAYLIST_URL };
  }

  const host = parsed.hostname.toLowerCase();
  if (!PLAYLIST_HOSTS.has(host)) return { ok: false, message: INVALID_PLAYLIST_URL };

  const list = parsed.searchParams.get("list");
  if (list === null || list === "") return { ok: false, message: INVALID_PLAYLIST_URL };

  // Mix/radio (`RD…`), Watch Later (`WL`) and Liked (`LL`) need an account cookie.
  if (list === "WL" || list === "LL" || list.startsWith("RD")) {
    return { ok: false, message: UNSUPPORTED_PLAYLIST_URL };
  }
  if (!PLAYLIST_ID.test(list)) return { ok: false, message: INVALID_PLAYLIST_URL };

  return {
    ok: true,
    url: input,
    source: host === "music.youtube.com" ? "youtubeMusic" : "youtube",
  };
}

/** The display context a download carries; never the pasted URL. */
export function playlistContext(playlist: YoutubePlaylist): YoutubePlaylistContext {
  return {
    playlistId: playlist.playlistId,
    title: playlist.title,
    source: playlist.source,
  };
}

/** The fit of one playlist row at the fixed MP3 128 kbps estimate. */
export function playlistItemFit(item: YoutubePlaylistItem, library: MusicLibrary): TrackFit {
  return checkTrackFit(
    {
      sizeBytes: item.estimatedBytes ?? undefined,
      format: "mp3",
    },
    library,
  );
}

/**
 * Whether a row can be downloaded for the watch.
 *
 * Unavailable entries are not offered, an entry already in the library is not downloaded twice, and
 * a row whose estimate cannot be checked (unknown duration, missing music read, format or space)
 * stays unselectable with its reasons shown.
 */
export function isPlaylistItemSelectable(
  item: YoutubePlaylistItem,
  library: MusicLibrary,
): boolean {
  return item.available && !item.inLibrary && playlistItemFit(item, library).ok;
}

export interface PlaylistSelectionSummary {
  count: number;
  totalEstimatedBytes: number;
  /** Seconds at the watch's observed upload rate, from the estimated bytes. */
  transferSeconds: number;
  /** Selected rows that still fail the watch check, with their reasons. */
  blocked: { item: YoutubePlaylistItem; reasons: TrackFitReason[] }[];
}

/** The selected count, the total estimate and any selected row that cannot fit. */
export function summarizePlaylistSelection(
  items: YoutubePlaylistItem[],
  selectedIds: readonly string[],
  library: MusicLibrary,
): PlaylistSelectionSummary {
  const selected = items.filter((item) => selectedIds.includes(item.videoId));
  const totalEstimatedBytes = selected.reduce(
    (sum, item) => sum + (item.estimatedBytes ?? 0),
    0,
  );
  const blocked: PlaylistSelectionSummary["blocked"] = [];
  for (const item of selected) {
    const fit = playlistItemFit(item, library);
    if (!fit.ok) blocked.push({ item, reasons: fit.reasons });
  }
  return {
    count: selected.length,
    totalEstimatedBytes,
    transferSeconds: estimateTransferSeconds(totalEstimatedBytes),
    blocked,
  };
}

/** The fit of one downloaded track, checked against the same four watch limits as a playlist row. */
export function libraryTrackFit(track: LibraryTrack, library: MusicLibrary): TrackFit {
  return checkTrackFit({ sizeBytes: track.sizeBytes, format: track.format }, library);
}

/** The file name the confirmation dialog and the queue row show. The backend owns the real name. */
export function libraryTrackFileName(track: LibraryTrack): string {
  return providerFileName(track.artist, track.title, track.format);
}

/** The queue id prefix that marks one of this panel's library uploads. */
export const YOUTUBE_LIBRARY_JOB_PREFIX = "youtube-library";

let nextLibraryJob = 0;

/**
 * Builds one confirmed queue job per selected library track.
 *
 * Only the confirmation dialog calls this, so every job passes `confirmed: true`. The counter in the
 * id lets the same track be sent again after a finished batch without the queue's duplicate-id rule
 * silently dropping it.
 */
export function buildYoutubeLibraryJobs(
  tracks: LibraryTrack[],
  upload: (
    id: string,
    confirmed: boolean,
    onProgress: (progress: MusicUploadProgress) => void,
  ) => Promise<MusicUploadResult>,
): TransferJob[] {
  return tracks.map((track) => {
    nextLibraryJob += 1;
    return {
      id: `${YOUTUBE_LIBRARY_JOB_PREFIX}-${track.id}-${nextLibraryJob}`,
      label: libraryTrackFileName(track),
      detail: `${track.title} · ${track.artist}`,
      bytes: track.sizeBytes,
      run: (onProgress) => upload(track.id, true, onProgress),
    };
  });
}

/** The row label for one download stage. */
export function downloadStageLabel(stage: YoutubeDownloadStage): string {
  switch (stage) {
    case "downloading":
      return "Downloading";
    case "converting":
      return "Converting to MP3";
    case "done":
      return "Downloaded";
    case "failed":
      return "Failed";
  }
}
