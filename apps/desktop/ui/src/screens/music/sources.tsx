/**
 * The Add music source registry.
 *
 * Every panel in the left-hand list is one entry here: an id, a label, a state and the component
 * that fills the right-hand side. "Files", "Pocket Casts" and "YouTube" are available; Spotify stays
 * a disabled "coming later" placeholder because its API provides no downloadable audio. One YouTube
 * entry covers normal YouTube, `youtu.be` and YouTube Music links.
 *
 * A source receives the same library snapshot and the same upload function the Files panel uses, so
 * a provider cannot invent a second transfer path. Its downloads are local work; the watch only
 * sees the existing one-file upload after the confirmation dialog.
 */

import type { ComponentType } from "react";

import { Panel } from "../../components/ui";
import type {
  MusicLibrary,
  MusicUploadProgress,
  MusicUploadRequest,
  MusicUploadResult,
  ProviderDownloadProgress,
  ProviderUploadRequest,
} from "../../data/types";
import type { TransferJob } from "../../lib/transfer-queue";

import FilesSource from "./FilesSource";
import PocketCastsSource from "./PocketCastsSource";
import YoutubeSource from "./YoutubeSource";

export type MusicSourceId = "files" | "pocket-casts" | "spotify" | "youtube";

export type MusicSourceStatus = "available" | "coming-later";

/** The existing upload command, unchanged: bytes in, watch progress and result out. */
export type UploadMusicFn = (
  request: MusicUploadRequest,
  onProgress: (progress: MusicUploadProgress) => void,
) => Promise<MusicUploadResult>;

/** The provider upload: publisher download first, then the same watch upload. */
export type UploadProviderEpisodeFn = (
  request: ProviderUploadRequest,
  onDownloadProgress: (progress: ProviderDownloadProgress) => void,
  onProgress: (progress: MusicUploadProgress) => void,
) => Promise<MusicUploadResult>;

/** One confirmed track from the YouTube library, through the existing watch upload. */
export type UploadLibraryTrackFn = (
  id: string,
  confirmed: boolean,
  onProgress: (progress: MusicUploadProgress) => void,
) => Promise<MusicUploadResult>;

/** What one source panel gets from the Add music tab. */
export interface MusicSourceProps {
  library: MusicLibrary;
  /** The last sync skipped music, so no upload can be accepted. */
  unsupported: boolean;
  /** A sync or music delete is running; the shell's one connection belongs to it. */
  syncBusy: boolean;
  /** The confirmed upload path; it closes its connection before returning. */
  uploadMusic: UploadMusicFn;
  /** Pocket Casts' confirmed path: download, then the same watch upload. */
  uploadProviderEpisode: UploadProviderEpisodeFn;
  /** YouTube's confirmed path: one library file on the same watch write and upload marker. */
  uploadLibraryTrack: UploadLibraryTrackFn;
  /** Adds jobs to the shared queue. Nothing runs until the source has confirmation. */
  enqueue: (jobs: TransferJob[]) => void;
}

export interface MusicSource {
  id: MusicSourceId;
  label: string;
  status: MusicSourceStatus;
  /** Badge in the list, e.g. "Coming later"; absent for an available source. */
  badge?: string;
  /** One line under the source name in the list. */
  note: string;
  component: ComponentType<MusicSourceProps>;
}

function ComingLaterSource({
  title,
  badge,
  explanation,
  detail,
}: {
  title: string;
  badge: string;
  explanation: string;
  detail: string;
}) {
  return (
    <Panel title={title} note={badge}>
      <div className="stack-sm">
        <p className="note-text">{explanation}</p>
        <p className="note-text">{detail}</p>
        <div className="notice">
          <div>
            <strong>Use Files meanwhile.</strong> An audio file already on this Mac can go to the
            watch today, with the same limits and confirmation described on the right.
          </div>
        </div>
      </div>
    </Panel>
  );
}

export const MUSIC_SOURCES: MusicSource[] = [
  {
    id: "files",
    label: "Files",
    status: "available",
    note: "An audio file already on this Mac.",
    component: FilesSource,
  },
  {
    id: "pocket-casts",
    label: "Pocket Casts",
    status: "available",
    note: "Sign in, pick episodes, and download the publisher's audio.",
    component: PocketCastsSource,
  },
  {
    id: "youtube",
    label: "YouTube",
    status: "available",
    note: "Paste a public playlist link; your own yt-dlp downloads it here. YouTube Music links work too.",
    component: YoutubeSource,
  },
  {
    id: "spotify",
    label: "Spotify",
    status: "coming-later",
    badge: "Coming later",
    note: "Its API exposes metadata and playback, not downloadable audio.",
    component: () => (
      <ComingLaterSource
        title="Spotify"
        badge="Coming later"
        explanation="Spotify's Web API provides metadata, search and playback control, but not audio files. Playback is DRM-protected and the developer terms forbid downloading or re-recording tracks."
        detail="A future integration could only show what you have and control playback on another device; it cannot put a Spotify track on the watch."
      />
    ),
  },
];

/** The source named by `?source=`, falling back to Files for a missing or unknown value. */
export function findMusicSource(id: string | null): MusicSource {
  return MUSIC_SOURCES.find((source) => source.id === id) ?? MUSIC_SOURCES[0];
}
