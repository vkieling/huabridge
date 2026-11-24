/**
 * The Add music source registry.
 *
 * Every panel in the left-hand list is one entry here: an id, a label, a state and the component
 * that fills the right-hand side. "Files" is the only available source in this build. Pocket Casts
 * is registered as a disabled "coming soon" entry so the next connector only changes its state and
 * component; Spotify, YouTube Music and YouTube stay disabled "coming later" placeholders because
 * their official APIs do not provide downloadable audio.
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
} from "../../data/types";
import type { TransferJob } from "../../lib/transfer-queue";

import FilesSource from "./FilesSource";

export type MusicSourceId =
  | "files"
  | "pocket-casts"
  | "spotify"
  | "youtube-music"
  | "youtube";

export type MusicSourceStatus = "available" | "coming-later";

/** The existing upload command, unchanged: bytes in, watch progress and result out. */
export type UploadMusicFn = (
  request: MusicUploadRequest,
  onProgress: (progress: MusicUploadProgress) => void,
) => Promise<MusicUploadResult>;

/** What one source panel gets from the Add music tab. */
export interface MusicSourceProps {
  library: MusicLibrary;
  /** The last sync skipped music, so no upload can be accepted. */
  unsupported: boolean;
  /** A sync is running; the shell's one connection belongs to it. */
  syncBusy: boolean;
  /** The confirmed upload path; it closes its connection before returning. */
  uploadMusic: UploadMusicFn;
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
    status: "coming-later",
    badge: "Coming soon",
    note: "Sign-in and episode downloads are being added next.",
    component: () => (
      <ComingLaterSource
        title="Pocket Casts"
        badge="Coming soon"
        explanation="Pocket Casts is being added next. Its panel will sign in, list your episodes and download the audio to this Mac before the existing one-file upload runs."
        detail="Podcast feeds publish public enclosure URLs; the app will still ask before any network request and will never write the sign-in token to a log."
      />
    ),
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
  {
    id: "youtube-music",
    label: "YouTube Music",
    status: "coming-later",
    badge: "Coming later",
    note: "No official download API; downloads are against its terms.",
    component: () => (
      <ComingLaterSource
        title="YouTube Music"
        badge="Coming later"
        explanation="YouTube Music has no official API that returns downloadable audio. Its terms do not allow downloading tracks, so this build has no connector."
        detail="Only metadata and playback links could be offered, and neither becomes a file the watch can store."
      />
    ),
  },
  {
    id: "youtube",
    label: "YouTube",
    status: "coming-later",
    badge: "Coming later",
    note: "Its API offers metadata and embeds, not audio files.",
    component: () => (
      <ComingLaterSource
        title="YouTube"
        badge="Coming later"
        explanation="YouTube's official API offers metadata, thumbnails and embedded playback, not audio files. Downloading a video's audio is against YouTube's terms of service."
        detail="This build will not extract audio from YouTube, so the panel stays a placeholder rather than offering a download that could not be kept within the terms."
      />
    ),
  },
];

/** The source named by `?source=`, falling back to Files for a missing or unknown value. */
export function findMusicSource(id: string | null): MusicSource {
  return MUSIC_SOURCES.find((source) => source.id === id) ?? MUSIC_SOURCES[0];
}
