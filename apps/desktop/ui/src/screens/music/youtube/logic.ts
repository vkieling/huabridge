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

/** The public link the panel can read. A channel or a malformed path is refused. */
export const INVALID_PLAYLIST_URL =
  "Paste a public YouTube or YouTube Music playlist, mix or video link.";

/**
 * Account-only lists (`WL`, `LL`, `LM`, personal `RDMM…`). The app never signs in or reads cookies,
 * so it cannot read them; saying so is more useful than the generic refusal. The sentence matches
 * `url.rs`'s `NEEDS_SIGN_IN_MESSAGE`.
 */
export const UNSUPPORTED_PLAYLIST_URL =
  "This list needs your YouTube sign-in, which isn't supported yet.";

/** What the pasted link names, exactly as `url.rs` classifies it. */
export type YoutubeLinkKind = "playlist" | "mix" | "video";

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

/** `[A-Za-z0-9_-]{1,64}`, the video id shape the runner can use as a file stem. */
const VIDEO_ID = /^[A-Za-z0-9_-]{1,64}$/;

export interface PlaylistUrlAccepted {
  ok: true;
  /** The trimmed URL the command receives. */
  url: string;
  source: YoutubeSource;
  /** A playlist, an `RD…` mix, or one video. */
  kind: YoutubeLinkKind;
  /** A `v=` beside a real playlist: select this row after the read. */
  preselectVideoId: string | null;
}

export interface PlaylistUrlRefused {
  ok: false;
  message: string;
}

export type PlaylistUrlCheck = PlaylistUrlAccepted | PlaylistUrlRefused;

function refused(message = INVALID_PLAYLIST_URL): PlaylistUrlRefused {
  return { ok: false, message };
}

/** A duplicate query parameter must agree, like `url.rs`'s `query_value`. */
function queryValue(query: string, key: string): string | null | "conflict" {
  let found: string | null = null;
  for (const pair of query.split("&")) {
    const separator = pair.indexOf("=");
    if (separator < 0) continue;
    const name = pair.slice(0, separator);
    if (name !== key) continue;
    const value = pair.slice(separator + 1);
    if (found !== null && found !== value) return "conflict";
    found = value;
  }
  return found;
}

function needsSignIn(list: string): boolean {
  return list === "WL" || list === "LL" || list === "LM" || list.startsWith("RDMM");
}

function isMix(list: string): boolean {
  return list.startsWith("RD") && !list.startsWith("RDMM");
}

/**
 * Checks a pasted link the way lane Y1's `url.rs` does, without starting anything.
 *
 * The same host, path, id and account-list rules are mirrored here so the panel can say why before
 * it starts a process; the backend repeats every one. The query is read raw, not percent-decoded,
 * so `list=PL…%41…` is refused here exactly as it is in Rust. This is display validation only.
 */
export function checkPlaylistUrl(raw: string): PlaylistUrlCheck {
  const input = raw.trim();
  const hasControl = [...input].some((character) => {
    const code = character.charCodeAt(0);
    return code < 0x20 || code === 0x7f;
  });
  if (input === "" || /\s/.test(input) || hasControl) {
    return refused();
  }

  const scheme = /^([A-Za-z][A-Za-z0-9+.-]*):\/\//.exec(input);
  if (scheme === null || scheme[1].toLowerCase() !== "https") return refused();

  const rest = input.slice(scheme[0].length).split("#", 1)[0];
  const authorityEnd = rest.search(/[/?]/);
  const end = authorityEnd < 0 ? rest.length : authorityEnd;
  const authority = rest.slice(0, end);
  const tail = rest.slice(end);
  if (authority === "" || /[@:\\]/.test(authority)) return refused();

  const host = authority.toLowerCase();
  if (!PLAYLIST_HOSTS.has(host)) return refused();

  const queryStart = tail.indexOf("?");
  const path = queryStart < 0 ? tail : tail.slice(0, queryStart);
  const query = queryStart < 0 ? "" : tail.slice(queryStart + 1);
  const segments = path.split("/").filter((part) => part !== "");
  const source: YoutubeSource = host === "music.youtube.com" ? "youtubeMusic" : "youtube";

  function accepted(
    kind: YoutubeLinkKind,
    preselectVideoId: string | null = null,
  ): PlaylistUrlAccepted {
    return { ok: true, url: input, source, kind, preselectVideoId };
  }

  function playlistFromList(list: string, seed: string | null = null): PlaylistUrlCheck {
    if (needsSignIn(list)) return refused(UNSUPPORTED_PLAYLIST_URL);
    if (!PLAYLIST_ID.test(list)) return refused();
    if (seed !== null && !VIDEO_ID.test(seed)) return refused();
    if (isMix(list)) return accepted("mix", null);
    return accepted("playlist", seed);
  }

  function videoFromId(videoId: string | null): PlaylistUrlCheck {
    if (videoId === null || !VIDEO_ID.test(videoId)) return refused();
    return accepted("video");
  }

  /** A video shared with a `list=`, as watch, `youtu.be/<id>` and `/shorts/<id>` all spell it. */
  function videoWithList(videoId: string, list: string): PlaylistUrlCheck {
    if (isMix(list)) return videoFromId(videoId);
    return playlistFromList(list, videoId);
  }

  if (host === "youtu.be") {
    if (segments.length === 1 && segments[0] === "playlist") {
      const list = queryValue(query, "list");
      const seed = queryValue(query, "v");
      if (list === null || list === "conflict" || list === "") return refused();
      if (seed === "conflict" || seed === "") return refused();
      return playlistFromList(list, seed);
    }
    if (segments.length === 1) {
      const list = queryValue(query, "list");
      if (list === "conflict" || list === "") return refused();
      return list === null ? videoFromId(segments[0]) : videoWithList(segments[0], list);
    }
    return refused();
  }

  if (segments.length === 1 && segments[0] === "playlist") {
    const list = queryValue(query, "list");
    const seed = queryValue(query, "v");
    if (list === null || list === "conflict" || list === "") return refused();
    if (seed === "conflict" || seed === "") return refused();
    return playlistFromList(list, seed);
  }

  if (segments.length === 1 && segments[0] === "watch") {
    const list = queryValue(query, "list");
    const video = queryValue(query, "v");
    if (list === "conflict" || video === "conflict") return refused();
    if (list !== null) {
      if (list === "") return refused();
      if (video === "") return refused();
      if (video !== null) return videoWithList(video, list);
      return playlistFromList(list);
    }
    if (video === null || video === "") return refused();
    return videoFromId(video);
  }

  if (segments.length === 2 && segments[0] === "shorts") {
    const list = queryValue(query, "list");
    if (list === "conflict" || list === "") return refused();
    return list === null ? videoFromId(segments[1]) : videoWithList(segments[1], list);
  }

  return refused();
}

/**
 * The rows selected right after a read: every selectable row for the screenshot helper, the
 * `v=` row for a copied watch link, and nothing otherwise.
 */
export function initialPlaylistSelection(
  loaded: YoutubePlaylist,
  check: PlaylistUrlAccepted,
  library: MusicLibrary,
  selectAll = false,
): string[] {
  if (selectAll) {
    return loaded.items
      .filter((item) => isPlaylistItemSelectable(item, library))
      .map((item) => item.videoId);
  }
  if (check.preselectVideoId === null) return [];
  const item = loaded.items.find((entry) => entry.videoId === check.preselectVideoId);
  return item !== undefined && isPlaylistItemSelectable(item, library) ? [item.videoId] : [];
}

/**
 * The note under a Mix result. Curated collections may be stable and radio mixes usually change,
 * but this build has not verified either per collection, so it does not promise a new list.
 */
export const MIX_NOTE = "Mixes are generated by YouTube and may change each time you read them.";

/** The display context a download carries; never the pasted URL. */
export function playlistContext(playlist: YoutubePlaylist): YoutubePlaylistContext {
  return {
    playlistId: playlist.playlistId,
    title: playlist.title,
    source: playlist.source,
  };
}

/**
 * The batch context, or `null` for a single video.
 *
 * A video's `YoutubePlaylist` is a one-item transport shape, not a playlist; keeping it out of the
 * request is what leaves the library row's `playlistTitle` empty.
 */
export function downloadPlaylistContext(
  playlist: YoutubePlaylist,
  kind: YoutubeLinkKind,
): YoutubePlaylistContext | null {
  return kind === "video" ? null : playlistContext(playlist);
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
    experimentalConfirmed: boolean,
    onProgress: (progress: MusicUploadProgress) => void,
  ) => Promise<MusicUploadResult>,
  experimentalConfirmed = true,
): TransferJob[] {
  return tracks.map((track) => {
    nextLibraryJob += 1;
    return {
      id: `${YOUTUBE_LIBRARY_JOB_PREFIX}-${track.id}-${nextLibraryJob}`,
      label: libraryTrackFileName(track),
      detail: `${track.title} · ${track.artist}`,
      bytes: track.sizeBytes,
      run: (onProgress) => upload(track.id, true, experimentalConfirmed, onProgress),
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
