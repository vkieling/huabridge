/**
 * The "Add music" tab: source list on the left, the chosen source on the right, one queue below.
 *
 * Files is the working source and Pocket Casts downloads episodes through the same backend upload;
 * Spotify, YouTube Music and YouTube stay explicit "Coming later" placeholders. The selected source
 * lives in `?source=` so a reload keeps the pane open, and a disabled entry is a real `aria-disabled`
 * button with its reason beside it, not a clickable placeholder.
 *
 * The upload path is the single existing command: a source builds a job, the app-wide queue runs
 * one job at a time through `uploadMusic`, and that wrapper keeps `withWatchWrite` and the upload
 * marker exactly as the old panel did. The queue belongs to this watch and data source, so the tab
 * renders only items with its own scope. A sync owns the one Bluetooth connection, so controls say
 * so and the confirmation button is disabled while `syncBusy`.
 */

import { useQueryClient } from "@tanstack/react-query";
import type { QueryClient } from "@tanstack/react-query";
import { useSearchParams } from "react-router-dom";

import { useAppActions } from "../../app-context";
import { dataSource } from "../../data";
import type { MusicLibrary } from "../../data/types";
import { musicQueue, useMusicQueue } from "../../lib/music-queue";
import { withWatchWrite } from "../../lib/refresh";
import { findMusicSource, MUSIC_SOURCES } from "./sources";
import type {
  MusicSourceId,
  MusicSourceProps,
  UploadLibraryTrackFn,
  UploadMusicFn,
  UploadProviderEpisodeFn,
} from "./sources";
import { searchWithSource } from "./tab-state";
import TransferQueue from "./TransferQueue";

/**
 * Builds YouTube's confirmed library upload.
 *
 * It is the same path as Files and Pocket Casts: `withWatchWrite` refreshes every watch-derived
 * screen after the upload closes its connection, and `onUploaded` records that the On watch
 * snapshot predates this file. Without the marker a YouTube upload would leave the Music screen
 * showing the cached list as if it had been read after the write.
 */
export function createLibraryUpload(
  queryClient: QueryClient,
  onUploaded: () => void,
): UploadLibraryTrackFn {
  return async (id, confirmed, onProgress) => {
    const result = await withWatchWrite(queryClient, () =>
      dataSource.uploadLibraryTrack(id, confirmed, onProgress),
    );
    onUploaded();
    return result;
  };
}

export default function AddMusic({
  library,
  unsupported,
  staleAfterUpload,
  uploadScope,
  onUploaded,
}: {
  library: MusicLibrary;
  unsupported: boolean;
  staleAfterUpload: boolean;
  /** `live:<address>` or `demo:<id>` for the selected watch; items from another scope are hidden. */
  uploadScope: string;
  onUploaded: () => void;
}) {
  const [search, setSearch] = useSearchParams();
  const { syncBusy, manageBusy } = useAppActions();
  const watchBusy = syncBusy || manageBusy;
  const queryClient = useQueryClient();
  const queue = useMusicQueue();
  const source = findMusicSource(search.get("source"));
  const Source = source.component;
  const items = queue.items.filter((item) => item.scope === uploadScope);
  const visible = {
    items,
    running: items.some((item) => item.status === "running"),
    pending: items.filter((item) => item.status === "pending").length,
    settled: items.filter((item) => item.status !== "pending" && item.status !== "running").length,
  };

  const uploadMusic: UploadMusicFn = async (request, onProgress) => {
    const result = await withWatchWrite(queryClient, () =>
      dataSource.uploadMusic(request, onProgress),
    );
    // The upload closed its own connection; do not open another one behind the user's back.
    // Record the snapshot the On watch list came from so it can say it predates this file.
    onUploaded();
    return result;
  };

  const uploadProviderEpisode: UploadProviderEpisodeFn = async (
    request,
    onDownloadProgress,
    onProgress,
  ) => {
    const result = await withWatchWrite(queryClient, () =>
      dataSource.uploadProviderEpisode(request, onDownloadProgress, onProgress),
    );
    onUploaded();
    return result;
  };

  const uploadLibraryTrack = createLibraryUpload(queryClient, onUploaded);

  function selectSource(id: MusicSourceId) {
    setSearch(searchWithSource(search, id), { replace: true });
  }

  const sourceProps: MusicSourceProps = {
    library,
    unsupported,
    syncBusy: watchBusy,
    uploadMusic,
    uploadProviderEpisode,
    uploadLibraryTrack,
    enqueue: (jobs) =>
      musicQueue.enqueue(jobs.map((job) => ({ ...job, scope: uploadScope }))),
  };

  return (
    <>
      {watchBusy ? (
        <div className="section">
          <div className="notice notice-warning" role="status">
            <div>
              A sync or a music delete is running and owns the watch's connection. Uploads wait
              until it finishes.
            </div>
          </div>
        </div>
      ) : null}

      <div className="section music-add">
        <nav className="music-sources" aria-label="Music sources">
          {MUSIC_SOURCES.map((entry) => {
            const unavailable = entry.status !== "available";
            const noteId = `music-source-note-${entry.id}`;
            return (
              <div className="music-source" key={entry.id}>
                <button
                  type="button"
                  className="rail-item source-item"
                  aria-current={entry.id === source.id ? "true" : undefined}
                  aria-disabled={unavailable || undefined}
                  aria-describedby={noteId}
                  onClick={unavailable ? undefined : () => selectSource(entry.id)}
                  title={unavailable ? `${entry.label}: ${entry.badge ?? "Coming later"}` : undefined}
                >
                  <span>{entry.label}</span>
                  {entry.badge ? <span className="rail-value">{entry.badge}</span> : null}
                </button>
                <p className="music-source-note" id={noteId}>
                  {entry.note}
                </p>
              </div>
            );
          })}
        </nav>

        <div className="music-source-panel">
          <Source {...sourceProps} />
        </div>
      </div>

      {visible.items.length > 0 ? (
        <div className="section">
          <TransferQueue
            state={visible}
            staleAfterUpload={staleAfterUpload}
            onCancelPending={() => musicQueue.cancelPending(uploadScope)}
            onClearFinished={() => musicQueue.clearFinished(uploadScope)}
          />
        </div>
      ) : null}
    </>
  );
}
