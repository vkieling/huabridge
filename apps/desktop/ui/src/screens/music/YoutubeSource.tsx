/**
 * The YouTube source panel.
 *
 * One public playlist link, read with the user's own `yt-dlp`, downloaded as MP3 128 kbps into a
 * library on this computer. This tab only reads and downloads; the library itself moved to the Transfers
 * tab, where "Send to watch" reuses the ordinary confirmation dialog and queue.
 *
 * The panel is gated in this order: the one-time notice, the two tools (a missing one is a state,
 * not an error), the playlist and its local download. The download is local network work and never
 * takes the watch lease.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";

import { ErrorBlock, LoadingBlock, Panel } from "../../components/ui";
import { dataSource, errorMessage, usingMockSource } from "../../data";
import type {
  YoutubeDownloadProgress,
  YoutubeDownloadResult,
  YoutubePlaylist,
  YoutubePlaylistItem,
} from "../../data/types";
import { keys } from "../../lib/keys";
import { useDroppedLink } from "./link-drop";
import type { MusicSourceProps } from "./sources";
import { SourcePanelTitle } from "./sources";
import DownloadStatus from "./youtube/DownloadStatus";
import {
  checkPlaylistUrl,
  downloadPlaylistContext,
  initialPlaylistSelection,
  isPlaylistItemSelectable,
} from "./youtube/logic";
import type { YoutubeLinkKind } from "./youtube/logic";
import { PlaylistForm, PlaylistPreview } from "./youtube/PlaylistSection";
import ToolStatusCard from "./youtube/ToolStatusCard";

/** The mock's fixed links, used only by the browser screenshot states. */
const DEMO_PLAYLIST_URL = "https://www.youtube.com/playlist?list=PLdemoPlaylist00000000000000000001";
const DEMO_SINGLE_URL = "https://www.youtube.com/watch?v=demoTrack03";
const DEMO_MIX_URL =
  "https://www.youtube.com/playlist?list=RDdemoMix000000000000000001";

export default function YoutubeSource({
  library,
  unsupported,
  note,
  droppedLink,
  onDroppedLinkResult,
}: MusicSourceProps) {
  const queryClient = useQueryClient();
  const [search] = useSearchParams();

  const tools = useQuery({
    queryKey: keys.youtubeToolStatus,
    queryFn: () => dataSource.youtubeToolStatus(),
  });
  // The playlist is read on demand and kept in the cache so a watch write does not discard it.
  // Its empty value is `null`: a store switch invalidates it back to "no playlist" rather than
  // leaving one computer's playlist on screen for another source.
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
  const [linkKind, setLinkKind] = useState<YoutubeLinkKind | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [downloadItems, setDownloadItems] = useState<YoutubePlaylistItem[]>([]);
  const [progress, setProgress] = useState<Record<string, YoutubeDownloadProgress>>({});
  const [downloadRunning, setDownloadRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [downloadResult, setDownloadResult] = useState<YoutubeDownloadResult | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const urlInput = useRef<HTMLInputElement>(null);

  const status = tools.data;
  const toolsReady =
    status !== undefined && status.ytDlp.found && status.ffmpeg.found;

  useDroppedLink({
    intent: droppedLink,
    tab: "youtube",
    disabled: resolving || downloadRunning,
    apply: (url) => {
      setUrl(url);
      setUrlError(null);
    },
    field: urlInput,
    onOutcome: onDroppedLinkResult,
  });

  // The browser screenshot states load the demo playlist and optionally select or download once.
  // They are inert in the Tauri build (`usingMockSource` is false there).
  const screenshot = usingMockSource ? search.get("youtube") : null;
  const screenshotStarted = useRef(false);

  useEffect(() => {
    if (screenshot === null || screenshotStarted.current) return;
    if (
      screenshot !== "playlist" &&
      screenshot !== "downloading" &&
      screenshot !== "single" &&
      screenshot !== "mix"
    ) {
      return;
    }
    screenshotStarted.current = true;
    void (async () => {
      const demoUrl =
        screenshot === "single"
          ? DEMO_SINGLE_URL
          : screenshot === "mix"
            ? DEMO_MIX_URL
            : DEMO_PLAYLIST_URL;
      const loaded = await readPlaylist(demoUrl, screenshot === "downloading");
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
      setLinkKind(check.kind);
      setSelectedIds(initialPlaylistSelection(loaded, check, library, selectAll));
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
      // A single video has no playlist title; the library row must not invent one.
      const context = downloadPlaylistContext(source, linkKind ?? "playlist");
      const result = await dataSource.youtubeDownload(
        { videoIds: ids, playlist: context },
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

  if (tools.isPending) {
    return (
      <Panel title={<SourcePanelTitle tab="youtube" label="YouTube & Music" />} note={note}>
        <LoadingBlock label="Checking the YouTube tools" />
      </Panel>
    );
  }

  if (tools.isError) {
    return (
      <Panel title={<SourcePanelTitle tab="youtube" label="YouTube & Music" />} note={note}>
        <ErrorBlock
          title="The tool check did not answer"
          message={errorMessage(tools.error)}
          onRetry={() => void tools.refetch()}
        />
      </Panel>
    );
  }

  if (status !== undefined && !status.noticeAccepted) {
    return (
      <Panel title={<SourcePanelTitle tab="youtube" label="YouTube & Music" />} note="One-time network notice">
        <div className="stack">
          <div className="notice" role="note">
            <div className="stack-sm">
              <div>
                <strong>YouTube needs network access.</strong>
              </div>
              <p>
                This app runs your own <span className="mono">yt-dlp</span> (and{" "}
                <span className="mono">ffmpeg</span>): it sends the playlist and video requests to
                YouTube and to the servers YouTube names, which can see this computer's IP address and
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
                playlist URL is stored. Files stay in a library on this computer until you send them to
                the watch from Transfers. You can keep using Files without this.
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
              Your library on this computer stays available in Transfers.
            </span>
          </div>
        </div>
      </Panel>
    );
  }

  const downloadBlockedReason =
    downloadRunning
      ? "A download is already running."
      : !toolsReady
        ? "Install both tools above before downloading."
        : null;
  const readDisabled = !toolsReady || downloadRunning;
  const readDisabledReason = downloadRunning
    ? "Wait for the running download to finish before reading another playlist."
    : !toolsReady
      ? "Reading a playlist needs yt-dlp and ffmpeg."
      : null;

  return (
    <Panel
      title={<SourcePanelTitle tab="youtube" label="YouTube & Music" />}
      note={note}
    >
      <div className="stack">
        {usingMockSource ? (
          <div className="notice notice-accent" role="status">
            <div>
              <strong>Browser mock.</strong> The tools, playlist and library are synthetic and no
              request leaves this computer.
            </div>
          </div>
        ) : null}

        {unsupported ? (
          <div className="notice notice-warning" role="alert">
            <div>
              This watch does not advertise music storage, so a downloaded track cannot be sent to
              it. Downloading and the library on this computer still work.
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
          inputRef={urlInput}
        />

        {playlist !== null && !downloadRunning ? (
          <PlaylistPreview
            playlist={playlist}
            kind={linkKind ?? "playlist"}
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
      </div>
    </Panel>
  );
}
