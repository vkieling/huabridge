/**
 * The Transfers tab: the one shared queue first, then the library on this computer.
 *
 * The queue is the app-wide singleton, so its rows and progress survive a tab switch and a
 * navigation away from Music. The panel below it is the one local library shared by the YouTube and
 * Spotify sources: selecting, deleting from this computer and sending to the watch all live here now,
 * reusing the same `LibrarySection`, delete dialog and confirmation dialog. Deletion changes only
 * this computer; sending goes through the ordinary `UploadDialog` and queue.
 *
 * The mock-only `?queue=active` state seeds two jobs for screenshots: the first reports progress and
 * never finishes, the second waits. `?youtube=send` opens the send dialog for the first library
 * track. Both are inert in the Tauri build (`usingMockSource` is false there).
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";

import { useAppActions } from "../../app-context";
import { EmptyState, Panel } from "../../components/ui";
import { dataSource, errorMessage, usingMockSource } from "../../data";
import { formatInt } from "../../data/format";
import type {
  MusicLibrary,
  MusicUploadProgress,
  MusicUploadResult,
  SpotifyResolveResult,
  YoutubePlaylist,
} from "../../data/types";
import { keys } from "../../lib/keys";
import { musicQueue, useMusicQueue } from "../../lib/music-queue";
import type { TransferJob, TransferQueueState } from "../../lib/transfer-queue";
import type { UploadLibraryTrackFn } from "./sources";
import UploadDialog from "./UploadDialog";
import type { PendingUpload } from "./UploadDialog";
import LibraryDeleteDialog from "./youtube/DeleteDialog";
import LibrarySection from "./youtube/LibrarySection";
import {
  buildYoutubeLibraryJobs,
  libraryTrackFileName,
  YOUTUBE_LIBRARY_JOB_PREFIX,
} from "./youtube/logic";
import TransferQueue from "./TransferQueue";

const LIBRARY_BUSY_REASON =
  "A sync or another watch operation is running. Wait for it to finish before sending or deleting.";

/** A mock-only job that shows progress and stays running until the page is closed. */
function mockQueueJob(
  id: string,
  label: string,
  detail: string,
  bytes: number,
  fraction: number | null,
): TransferJob {
  return {
    id,
    label,
    detail,
    bytes,
    run: (onProgress) => {
      if (fraction !== null) {
        const progress: MusicUploadProgress = {
          stage: "transferring",
          sent: Math.round(bytes * fraction),
          total: bytes,
          elapsedMs: 20_000,
          connection: 1,
          maxConnections: 1,
          fraction,
        };
        onProgress(progress);
      }
      // Never settles: the screenshot keeps one running and one waiting row.
      return new Promise<MusicUploadResult>(() => {});
    },
  };
}

export default function Transfers({
  library,
  unsupported,
  syncBusy,
  uploadScope,
  demoOn,
  experimental,
  modelName,
  blockedReason,
  uploadLibraryTrack,
  enqueue,
}: {
  library: MusicLibrary;
  unsupported: boolean;
  syncBusy: boolean;
  /** `live:<address>` or `demo:<id>` for the selected watch; other scopes are hidden. */
  uploadScope: string;
  demoOn: boolean;
  /** The connected model is experimental; the dialog shows the warning. */
  experimental: boolean;
  /** The connected model's display name for the experimental warning. */
  modelName: string;
  /** Why live writes are off on this build; the send dialog disables its confirm. */
  blockedReason?: string | null;
  uploadLibraryTrack: UploadLibraryTrackFn;
  enqueue: (jobs: TransferJob[]) => void;
}) {
  const actions = useAppActions();
  const queryClient = useQueryClient();
  const [search] = useSearchParams();
  const queue = useMusicQueue();

  const libraryQuery = useQuery({
    queryKey: keys.youtubeLibrary,
    queryFn: () => dataSource.libraryTracks(),
  });

  const [librarySelected, setLibrarySelected] = useState<string[]>([]);
  const [uploadOpen, setUploadOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [sentIds, setSentIds] = useState<string[]>([]);
  const [screenshotDismissed, setScreenshotDismissed] = useState(false);

  const watchBusy = syncBusy || actions.syncBusy || actions.uploadBusy || actions.manageBusy;
  const librarySummary = libraryQuery.data;

  const items = queue.items.filter((item) => item.scope === uploadScope);
  const state: TransferQueueState = {
    items,
    running: items.some((item) => item.status === "running"),
    pending: items.filter((item) => item.status === "pending").length,
    settled: items.filter((item) => item.status !== "pending" && item.status !== "running").length,
  };

  const screenshot = usingMockSource ? search.get("youtube") : null;
  const screenshotQueue = usingMockSource ? search.get("queue") : null;
  const queueSeeded = useRef(false);

  useEffect(() => {
    if (screenshotQueue !== "active" || queueSeeded.current) return;
    queueSeeded.current = true;
    enqueue([
      mockQueueJob(
        "mock-queue-1",
        "Demo Channel - Example Session One.mp3",
        "Example Session One · Demo Channel",
        3_424_000,
        0.4,
      ),
      mockQueueJob(
        "mock-queue-2",
        "Demo Channel - Example Session Two.mp3",
        "Example Session Two · Demo Channel",
        2_992_000,
        null,
      ),
    ]);
  }, [screenshotQueue, enqueue]);

  const sentAndDone = sentIds.filter((id) =>
    queue.items.some(
      (item) => item.id.startsWith(`${YOUTUBE_LIBRARY_JOB_PREFIX}-${id}-`) && item.status === "done",
    ),
  );
  const notOnWatchYet = (librarySummary?.tracks ?? []).filter(
    (track) => sentAndDone.includes(track.id) && !track.onWatch,
  );
  const onWatchHint =
    notOnWatchYet.length === 0
      ? null
      : `${formatInt(notOnWatchYet.length)} uploaded ${
          notOnWatchYet.length === 1 ? "track is" : "tracks are"
        } not in the watch's cached music list yet. “On watch” appears after the next Music read (Sync now); the upload itself already finished.`;

  const screenshotSendTrack =
    !screenshotDismissed && screenshot === "send" ? libraryQuery.data?.tracks[0] : undefined;
  const activeLibrarySelected =
    librarySelected.length > 0
      ? librarySelected
      : screenshotSendTrack === undefined
        ? []
        : [screenshotSendTrack.id];
  const selectedTracks = (librarySummary?.tracks ?? []).filter((track) =>
    activeLibrarySelected.includes(track.id),
  );
  const pendingUploads: PendingUpload[] = selectedTracks.map((track) => ({
    fileName: libraryTrackFileName(track),
    title: track.title,
    artist: track.artist,
    bytes: track.sizeBytes,
  }));

  function sendToWatch() {
    if (selectedTracks.length === 0) return;
    enqueue(buildYoutubeLibraryJobs(selectedTracks, uploadLibraryTrack, experimental));
    setSentIds((current) => Array.from(new Set([...current, ...selectedTracks.map((track) => track.id)])));
    setLibrarySelected([]);
    setUploadOpen(false);
    setScreenshotDismissed(true);
  }

  async function confirmDelete() {
    const ids = [...librarySelected];
    if (ids.length === 0) return;
    setDeleting(true);
    setDeleteError(null);
    try {
      const summary = await dataSource.libraryDelete(ids);
      queryClient.setQueryData(keys.youtubeLibrary, summary);
      const available = new Set(summary.tracks.map((track) => track.id));
      queryClient.setQueryData<YoutubePlaylist>(keys.youtubePlaylist, (current) =>
        current === undefined
          ? current
          : {
              ...current,
              items: current.items.map((item) => ({
                ...item,
                inLibrary: available.has(item.videoId),
              })),
            },
      );
      queryClient.setQueryData<SpotifyResolveResult | null>(
        keys.spotifyResolve,
        (current) =>
          current === null || current === undefined
            ? current
            : {
                ...current,
                items: current.items.map((item) => ({
                  ...item,
                  inLibrary:
                    item.match !== null && available.has(item.match.videoId),
                })),
              },
      );
      setLibrarySelected([]);
      setDeleteOpen(false);
    } catch (error) {
      setDeleteError(errorMessage(error));
    } finally {
      setDeleting(false);
    }
  }

  function toggleLibraryTrack(id: string, checked: boolean) {
    setLibrarySelected((current) =>
      checked ? (current.includes(id) ? current : [...current, id]) : current.filter((item) => item !== id),
    );
  }

  return (
    <>
      <div className="section">
        {items.length === 0 ? (
          <Panel title="Transfers" note="Uploads to the watch, one file at a time.">
            <EmptyState title="No transfers yet">
              Send a file, a podcast episode or a downloaded track to the watch and it appears here,
              with its progress and result.
            </EmptyState>
          </Panel>
        ) : (
          <TransferQueue
            state={state}
            onCancelPending={() => musicQueue.cancelPending(uploadScope)}
            onClearFinished={() => musicQueue.clearFinished(uploadScope)}
          />
        )}
      </div>

      <div className="section">
        {unsupported ? (
          <div className="notice notice-warning" role="alert">
            <div>
              This watch does not advertise music storage, so a library track cannot be sent to it.
              The library on this computer still works.
            </div>
          </div>
        ) : null}

        <LibrarySection
          summary={librarySummary}
          library={library}
          pending={libraryQuery.isPending}
          error={libraryQuery.isError ? errorMessage(libraryQuery.error) : null}
          onRetry={() => void libraryQuery.refetch()}
          busy={watchBusy}
          busyReason={watchBusy ? LIBRARY_BUSY_REASON : null}
          unsupported={unsupported}
          selectedIds={activeLibrarySelected}
          onToggle={toggleLibraryTrack}
          onToggleAll={(checked) =>
            setLibrarySelected(
              checked ? (librarySummary?.tracks ?? []).map((track) => track.id) : [],
            )
          }
          onSend={() => setUploadOpen(true)}
          onDelete={() => {
            setDeleteError(null);
            setDeleteOpen(true);
          }}
          onWatchHint={onWatchHint}
        />
      </div>

      <UploadDialog
        open={uploadOpen || screenshotSendTrack !== undefined}
        onOpenChange={(open) => {
          setUploadOpen(open);
          if (!open) setScreenshotDismissed(true);
        }}
        uploads={pendingUploads}
        demoOn={demoOn}
        syncBusy={watchBusy}
        experimental={experimental}
        modelName={modelName}
        blockedReason={blockedReason}
        onConfirm={sendToWatch}
      />

      <LibraryDeleteDialog
        open={deleteOpen}
        onOpenChange={(open) => {
          setDeleteOpen(open);
          if (!open) setDeleteError(null);
        }}
        tracks={selectedTracks}
        busy={deleting}
        error={deleteError}
        onConfirm={() => void confirmDelete()}
      />
    </>
  );
}
