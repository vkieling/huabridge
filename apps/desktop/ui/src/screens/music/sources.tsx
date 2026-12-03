/**
 * The music source registry.
 *
 * Every source is one top-level Music tab now; this module keeps the data the tabs and panels
 * share: an id, a label, a state and the one-line note that titles the panel. Files, Pocket Casts,
 * YouTube and Spotify are available. One YouTube entry covers normal YouTube, `youtu.be` and
 * YouTube Music links; Spotify resolves its own links with the user's spotDL and downloads the
 * matched YouTube audio.
 *
 * A source receives the same library snapshot and the same upload functions the Files panel uses,
 * so a provider cannot invent a second transfer path. Its downloads are local work; the watch only
 * sees the existing one-file upload after the confirmation dialog.
 */

import type {
  MusicLibrary,
  MusicUploadProgress,
  MusicUploadRequest,
  MusicUploadResult,
  ProviderDownloadProgress,
  ProviderUploadRequest,
  YoutubeSource,
} from "../../data/types";
import type { TransferJob } from "../../lib/transfer-queue";
import type { DroppedLinkOutcome, DroppedMusicLink } from "./link-drop";
import { MusicTabIcon } from "./MusicTabIcon";
import type { MusicTab } from "./tab-state";

export type MusicSourceId = "files" | "pocket-casts" | "spotify" | "apple-music" | "youtube";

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
  experimentalConfirmed: boolean,
  onProgress: (progress: MusicUploadProgress) => void,
) => Promise<MusicUploadResult>;

/** What one source panel gets from the Music screen. */
export interface MusicSourceProps {
  library: MusicLibrary;
  /** The last sync skipped music, so no upload can be accepted. */
  unsupported: boolean;
  /** A sync or music delete is running; the shell's one connection belongs to it. */
  syncBusy: boolean;
  /** The connected model is experimental; every write needs the extra confirmation. */
  experimental?: boolean;
  /** The connected model's display name for the experimental warning. */
  modelName?: string;
  /**
   * Why live writes are off on this build, from the app info; `null` when an upload may start.
   * Demo mode never sets it.
   */
  blockedReason?: string | null;
  /** The panel's one-line subtitle. */
  note: string;
  /** The confirmed upload path; it closes its connection before returning. */
  uploadMusic: UploadMusicFn;
  /** Pocket Casts' confirmed path: download, then the same watch upload. */
  uploadProviderEpisode: UploadProviderEpisodeFn;
  /** YouTube's confirmed path: one library file on the same watch write and upload marker. */
  uploadLibraryTrack: UploadLibraryTrackFn;
  /** Adds jobs to the shared queue. Nothing runs until the source has confirmation. */
  enqueue: (jobs: TransferJob[]) => void;
  /** A link dropped anywhere on the Music screen, for the tab it names. */
  droppedLink?: DroppedMusicLink | null;
  /** Reports whether this panel applied a dropped link or was busy reading/downloading. */
  onDroppedLinkResult?: (outcome: DroppedLinkOutcome) => void;
}

export interface MusicSource {
  id: MusicSourceId;
  label: string;
  status: MusicSourceStatus;
  /** Badge on the tab/panel, e.g. "Coming later"; absent for an available source. */
  badge?: string;
  /** One line that becomes the panel subtitle. */
  note: string;
}

export const MUSIC_SOURCES: MusicSource[] = [
  {
    id: "files",
    label: "Files",
    status: "available",
    note: "An audio file already on this computer.",
  },
  {
    id: "pocket-casts",
    label: "Pocket Casts",
    status: "available",
    note: "Sign in, pick episodes, and download the publisher's audio.",
  },
  {
    id: "youtube",
    label: "YouTube & Music",
    status: "available",
    note: "Paste a public playlist, mix or video link; your own yt-dlp downloads it here. YouTube Music links work too.",
  },
  {
    id: "spotify",
    label: "Spotify",
    status: "available",
    note: "Paste a playlist, album or track link; your own spotDL finds each song on YouTube, and yt-dlp downloads it here.",
  },
  {
    id: "apple-music",
    label: "Apple Music",
    status: "available",
    note: "Paste a public playlist or album link; your own yt-dlp finds each track on YouTube and downloads it here.",
  },
];

/** The source named by `?source=` (legacy) or by a component, falling back to Files. */
export function findMusicSource(id: string | null): MusicSource {
  return MUSIC_SOURCES.find((source) => source.id === id) ?? MUSIC_SOURCES[0];
}

/** The tab whose mark names a downloaded track or playlist: Spotify, or the YouTube family. */
export function sourceTab(source: YoutubeSource): MusicTab {
  return source === "spotify" ? "spotify" : "youtube";
}

/**
 * A source panel's title with its tab mark.
 *
 * The mark keeps the same brand colour it has in the tab bar, so a panel's headline and the tab
 * that opened it read as the same place.
 */
export function SourcePanelTitle({ tab, label }: { tab: MusicTab; label: string }) {
  return (
    <span className="source-panel-title">
      <MusicTabIcon tab={tab} size={16} />
      <span>{label}</span>
    </span>
  );
}
