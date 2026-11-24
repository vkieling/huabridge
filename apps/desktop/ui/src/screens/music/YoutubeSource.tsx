/**
 * The YouTube source panel.
 *
 * One public playlist link, read with the user's own `yt-dlp`, downloaded as MP3 128 kbps into a
 * library on this Mac, then sent to the watch through the ordinary confirmation dialog and queue.
 * The panel is gated in this order: the one-time notice, the two tools (a missing one is a state,
 * not an error), the playlist and its local download, and finally the library, which stays usable
 * even when the tools are missing or the watch has never been read.
 *
 * The download is local network work and never takes the watch lease. Only "Send to watch" does,
 * through `withWatchWrite`, exactly like the Files and Pocket Casts panels.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";

import { useAppActions } from "../../app-context";
import { ErrorBlock, LoadingBlock, Panel } from "../../components/ui";
import { dataSource, errorMessage, usingMockSource } from "../../data";
import { formatInt } from "../../data/format";
import type {
  YoutubeDownloadProgress,
  YoutubeDownloadResult,
  YoutubePlaylist,
  YoutubePlaylistItem,
} from "../../data/types";
import { keys } from "../../lib/keys";
import { useMusicQueue } from "../../lib/music-queue";
import { withWatchWrite } from "../../lib/refresh";
import type { MusicSourceProps } from "./sources";
import UploadDialog from "./UploadDialog";
import type { PendingUpload } from "./UploadDialog";
import DownloadStatus from "./youtube/DownloadStatus";
import LibraryDeleteDialog from "./youtube/DeleteDialog";
import LibrarySection from "./youtube/LibrarySection";
import {
  buildYoutubeLibraryJobs,
  checkPlaylistUrl,
  isPlaylistItemSelectable,
  libraryTrackFileName,
  playlistContext,
  YOUTUBE_LIBRARY_JOB_PREFIX,
} from "./youtube/logic";
import { PlaylistForm, PlaylistPreview } from "./youtube/PlaylistSection";
import ToolStatusCard from "./youtube/ToolStatusCard";

/** The mock's fixed public playlist, used only by the browser screenshot states. */
const DEMO_PLAYLIST_URL = "https://www.youtube.com/playlist?list=PLdemoPlaylist00000000000000000001";

const LIBRARY_BUSY_REASON =
  "A sync or another watch operation is running. Wait for it to finish before sending or deleting.";

export default function YoutubeSource({ library, unsupported, syncBusy, enqueue }: MusicSourceProps) {
  const queryClient = useQueryClient();
  const actions = useAppActions();
  const [search] = useSearchParams();
  const queue = useMusicQueue();

  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const tools = useQuery({
    queryKey: keys.youtubeToolStatus,
    queryFn: () => dataSource.youtubeToolStatus(),
  });
  const libraryQuery = useQuery({
    queryKey: keys.youtubeLibrary,
    queryFn: () => dataSource.libraryTracks(),
  });
  // The playlist is read on demand and kept in the cache so a watch write does not discard it.
  // Its empty value is `null`: a store switch invalidates it back to "no playlist" rather than
  // leaving one Mac's playlist on screen for another source.
  const playlistQuery = useQuery<YoutubePlaylist | null>({
    queryKey: keys.youtubePlaylist,
    queryFn: () => Promise.resolve(null),
    initialData: null,
    staleTime: Infinity,
  });
  const playlist = playlistQuery.data ?? null;

  const [noticeBusy, setNoticeBusy] = useState(false);
  const [noticeError, setNoticeError] = useState<string | null>(null);
  const [url, setUrl] = useState("");
  const [urlError, setUrlError] = useState<string | null>(null);
  const [resolving, setResolving] = useState(false);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [downloadItems, setDownloadItems] = useState<YoutubePlaylistItem[]>([]);
  const [progress, setProgress] = useState<Record<string, YoutubeDownloadProgress>>({});
  const [downloadRunning, setDownloadRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [downloadResult, setDownloadResult] = useState<YoutubeDownloadResult | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const [librarySelected, setLibrarySelected] = useState<string[]>([]);
  const [uploadOpen, setUploadOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [deleteError, setDeleteError] = useState<string | null>(null);
  const [sentIds, setSentIds] = useState<string[]>([]);
  const [screenshotDismissed, setScreenshotDismissed] = useState(false);

  const status = tools.data;
  const toolsReady =
    status !== undefined && status.ytDlp.found && status.ffmpeg.found;
  const watchBusy = syncBusy || actions.syncBusy || actions.uploadBusy || actions.manageBusy;
  const librarySummary = libraryQuery.data;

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

  // The browser screenshot states load the demo playlist and optionally select, download or open
  // the send dialog once. They are inert in the Tauri build (`usingMockSource` is false there).
  const screenshot = usingMockSource ? search.get("youtube") : null;
  const screenshotStarted = useRef(false);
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

  useEffect(() => {
    if (screenshot === null || screenshotStarted.current) return;
    if (screenshot !== "playlist" && screenshot !== "downloading") return;
    screenshotStarted.current = true;
    void (async () => {
      const loaded = await readPlaylist(DEMO_PLAYLIST_URL, true);
      if (loaded === null) return;
      if (screenshot === "downloading") {
        const ids = loaded.items
          .filter((item) => isPlaylistItemSelectable(item, library))
          .map((item) => item.videoId);
        void beginDownload(ids, loaded);
      }
    })();
    // The screenshot bootstrap is a mock-only one-shot; the render closures are stable enough.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [screenshot]);

  async function acceptNotice() {
    setNoticeBusy(true);
    setNoticeError(null);
    try {
      const updated = await dataSource.youtubeAcceptNotice();
      queryClient.setQueryData(keys.youtubeToolStatus, updated);
    } catch (error) {
      setNoticeError(errorMessage(error));
    } finally {
      setNoticeBusy(false);
    }
  }

  async function readPlaylist(raw: string, selectAll = false): Promise<YoutubePlaylist | null> {
    setUrlError(null);
    const check = checkPlaylistUrl(raw);
    if (!check.ok) {
      setUrlError(check.message);
      return null;
    }
    setResolving(true);
    try {
      const loaded = await dataSource.youtubeResolvePlaylist(check.url);
      queryClient.setQueryData(keys.youtubePlaylist, loaded);
      setUrl(check.url);
      setSelectedIds(
        selectAll
          ? loaded.items
              .filter((item) => isPlaylistItemSelectable(item, library))
              .map((item) => item.videoId)
          : [],
      );
      setDownloadItems([]);
      setProgress({});
      setDownloadResult(null);
      setDownloadError(null);
      return loaded;
    } catch (error) {
      setUrlError(errorMessage(error));
      return null;
    } finally {
      setResolving(false);
    }
  }

  async function beginDownload(ids: string[], source: YoutubePlaylist) {
    if (ids.length === 0 || downloadRunning) return;
    const items = ids
      .map((id) => source.items.find((item) => item.videoId === id))
      .filter((item): item is YoutubePlaylistItem => item !== undefined);

    setDownloadItems(items);
    setProgress({});
    setDownloadResult(null);
    setDownloadError(null);
    setDownloadRunning(true);
    setCancelling(false);

    try {
      const result = await dataSource.youtubeDownload(
        { videoIds: ids, playlist: playlistContext(source) },
        (event) => setProgress((current) => ({ ...current, [event.videoId]: event })),
      );
      setDownloadResult(result);
      const installed = new Set(
        result.items.filter((item) => item.ok).map((item) => item.videoId),
      );
      queryClient.setQueryData<YoutubePlaylist>(keys.youtubePlaylist, (current) =>
        current === undefined
          ? current
          : {
              ...current,
              items: current.items.map((item) =>
                installed.has(item.videoId) ? { ...item, inLibrary: true } : item,
              ),
            },
      );
      await queryClient.invalidateQueries({ queryKey: keys.youtubeLibrary });
      setSelectedIds([]);
    } catch (error) {
      setDownloadError(errorMessage(error));
    } finally {
      setDownloadRunning(false);
      setCancelling(false);
    }
  }

  async function cancelDownload() {
    setCancelling(true);
    try {
      await dataSource.youtubeCancelDownload();
    } catch (error) {
      setCancelling(false);
      setDownloadError(errorMessage(error));
    }
  }

  async function uploadLibraryTrack(
    id: string,
    confirmed: boolean,
    onProgress: Parameters<MusicSourceProps["uploadMusic"]>[1],
  ) {
    return withWatchWrite(queryClient, () =>
      dataSource.uploadLibraryTrack(id, confirmed, onProgress),
    );
  }

  function sendToWatch() {
    if (selectedTracks.length === 0) return;
    enqueue(buildYoutubeLibraryJobs(selectedTracks, uploadLibraryTrack));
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

  function togglePlaylistItem(videoId: string, checked: boolean) {
    setSelectedIds((current) =>
      checked
        ? current.includes(videoId)
          ? current
          : [...current, videoId]
        : current.filter((id) => id !== videoId),
    );
  }

  const selectableIds =
    playlist?.items
      .filter((item) => isPlaylistItemSelectable(item, library))
      .map((item) => item.videoId) ?? [];

  const librarySection = (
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
      onToggleAll={(checked) => setLibrarySelected(checked ? (librarySummary?.tracks ?? []).map((track) => track.id) : [])}
      onSend={() => setUploadOpen(true)}
      onDelete={() => {
        setDeleteError(null);
        setDeleteOpen(true);
      }}
      onWatchHint={onWatchHint}
    />
  );

  if (tools.isPending) {
    return (
      <Panel title="YouTube" note="Checking the tools on this Mac.">
        <div className="stack">
          <LoadingBlock label="Checking the YouTube tools" />
          {librarySection}
        </div>
      </Panel>
    );
  }

  if (tools.isError) {
    return (
      <Panel title="YouTube" note="The tool check did not answer.">
        <div className="stack">
          <ErrorBlock
            title="The tool check did not answer"
            message={errorMessage(tools.error)}
            onRetry={() => void tools.refetch()}
          />
          {librarySection}
        </div>
      </Panel>
    );
  }

  if (status !== undefined && !status.noticeAccepted) {
    return (
      <Panel title="YouTube" note="One-time network notice">
        <div className="stack">
          <div className="notice" role="note">
            <div className="stack-sm">
              <div>
                <strong>YouTube needs network access.</strong>
              </div>
              <p>
                This app runs your own <span className="mono">yt-dlp</span> (and{" "}
                <span className="mono">ffmpeg</span>): it sends the playlist and video requests to
                YouTube and to the servers YouTube names, which can see this Mac's IP address and
                what is requested. Downloading audio may be against YouTube's Terms of Service. You
                are responsible for downloading only content you have the right to keep and use.
                Nothing is requested until you accept this notice.
              </p>
              <p>
                Private, Liked and members-only playlists need a YouTube sign-in. This app does not
                read cookies or sign in, so those playlists are not supported.
              </p>
              <p>
                Only the accepted flag is stored, in a mode-0600 file. No account, cookie or
                playlist URL is stored. Files stay in a library on this Mac until you send them to
                the watch. You can keep using Files without this.
              </p>
            </div>
          </div>
          {noticeError !== null ? (
            <ErrorBlock title="The YouTube notice could not be saved" message={noticeError} />
          ) : null}
          <div className="inline" style={{ alignItems: "center", flexWrap: "wrap", gap: 10 }}>
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void acceptNotice()}
              disabled={noticeBusy}
            >
              {noticeBusy ? "Saving…" : "I understand"}
            </button>
            <span className="small muted">
              Your library on this Mac stays available below.
            </span>
          </div>
          {librarySection}
        </div>
      </Panel>
    );
  }

  const downloadBlockedReason =
    downloadRunning
      ? "A download is already running."
      : !toolsReady
        ? "Install both tools above before downloading; the rest of this panel keeps working."
        : null;
  const readDisabled = !toolsReady || downloadRunning;
  const readDisabledReason = downloadRunning
    ? "Wait for the running download to finish before reading another playlist."
    : !toolsReady
      ? "Reading a playlist needs yt-dlp and ffmpeg. Your library below still works without them."
      : null;

  return (
    <Panel
      title="YouTube"
      note="Public playlists through your own yt-dlp. Downloads stay on this Mac until you send them."
    >
      <div className="stack">
        {usingMockSource ? (
          <div className="notice notice-accent" role="status">
            <div>
              <strong>Browser mock.</strong> The tools, playlist and library are synthetic and no
              request leaves this Mac.
            </div>
          </div>
        ) : null}

        {unsupported ? (
          <div className="notice notice-warning" role="alert">
            <div>
              This watch does not advertise music storage, so a downloaded track cannot be sent to
              it. The library on this Mac still works.
            </div>
          </div>
        ) : null}

        {status !== undefined ? (
          <ToolStatusCard
            status={status}
            checking={tools.isFetching}
            onCheck={() => void tools.refetch()}
          />
        ) : null}

        <PlaylistForm
          url={url}
          onUrlChange={setUrl}
          onRead={() => void readPlaylist(url)}
          resolving={resolving}
          error={urlError}
          disabled={readDisabled}
          disabledReason={readDisabledReason}
        />

        {playlist !== null && !downloadRunning ? (
          <PlaylistPreview
            playlist={playlist}
            library={library}
            selectedIds={selectedIds}
            onToggle={togglePlaylistItem}
            onToggleAll={(checked) => setSelectedIds(checked ? selectableIds : [])}
            onDownload={() => void beginDownload(selectedIds, playlist)}
            downloadRunning={downloadRunning}
            downloadBlockedReason={downloadBlockedReason}
          />
        ) : null}

        {downloadItems.length > 0 || downloadResult !== null || downloadError !== null ? (
          <DownloadStatus
            items={downloadItems}
            progress={progress}
            running={downloadRunning}
            cancelling={cancelling}
            result={downloadResult}
            error={downloadError}
            onCancel={() => void cancelDownload()}
          />
        ) : null}

        {librarySection}
      </div>

      <UploadDialog
        open={uploadOpen || screenshotSendTrack !== undefined}
        onOpenChange={(open) => {
          setUploadOpen(open);
          if (!open) setScreenshotDismissed(true);
        }}
        uploads={pendingUploads}
        demoOn={demo.data?.enabled === true}
        syncBusy={watchBusy}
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
    </Panel>
  );
}
