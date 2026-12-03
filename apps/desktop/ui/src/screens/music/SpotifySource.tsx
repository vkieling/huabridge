/**
 * The Spotify source panel.
 *
 * One public `open.spotify.com` playlist, album or track link is read with the user's own spotDL.
 * spotDL resolves each song to a YouTube match and never downloads audio; the existing YouTube
 * runner downloads the checked matches into the same library on this computer. The library, its delete
 * action and "Send to watch" live on Transfers.
 *
 * The panel is gated in this order: the one-time notice, the three tools (a missing one is a state,
 * not an error), the Spotify link and its list, then the download. Downloads are local network work
 * and never take the watch lease.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";

import {
  ErrorBlock,
  LoadingBlock,
  Panel,
  PanelLink,
} from "../../components/ui";
import {
  dataSource,
  errorMessage,
  isSpotifyReadCancelled,
  usingMockSource,
} from "../../data";
import type {
  SpotifyDownloadResult,
  SpotifyResolveProgress,
  SpotifyResolveResult,
  YoutubeDownloadProgress,
  YoutubePlaylistItem,
} from "../../data/types";
import { keys } from "../../lib/keys";
import DownloadStatus from "./youtube/DownloadStatus";
import { useDroppedLink } from "./link-drop";
import type { MusicSourceProps } from "./sources";
import { SourcePanelTitle } from "./sources";
import {
  buildSpotifyRequest,
  checkSpotifyUrl,
  defaultSpotifySelection,
  downloadStatusItems,
  downloadStatusResult,
  isSpotifyTrackSelectable,
  SPOTIFY_NOTICE,
} from "./spotify/logic";
import ResolveStatus from "./spotify/ResolveStatus";
import TrackSection from "./spotify/TrackSection";
import SpotifyToolStatusCard from "./spotify/ToolStatusCard";

/** The mock's fixed public link, used only by the browser screenshot states. */
const DEMO_SPOTIFY_URL = "https://open.spotify.com/playlist/demoSpotifyPlaylist001";

export default function SpotifySource({
  library,
  unsupported,
  note,
  droppedLink,
  onDroppedLinkResult,
}: MusicSourceProps) {
  const queryClient = useQueryClient();
  const [search] = useSearchParams();

  const tools = useQuery({
    queryKey: keys.spotifyToolStatus,
    queryFn: () => dataSource.spotifyToolStatus(),
  });
  // One resolved link at a time, kept across a tab switch. Its empty value is `null`.
  const resolvedQuery = useQuery<SpotifyResolveResult | null>({
    queryKey: keys.spotifyResolve,
    queryFn: () => Promise.resolve(null),
    initialData: null,
    staleTime: Infinity,
  });
  const resolved = resolvedQuery.data ?? null;

  const [noticeBusy, setNoticeBusy] = useState(false);
  const [noticeError, setNoticeError] = useState<string | null>(null);
  const [url, setUrl] = useState("");
  const [urlError, setUrlError] = useState<string | null>(null);
  const [resolving, setResolving] = useState(false);
  const [resolveCancelling, setResolveCancelling] = useState(false);
  const [resolveCancelled, setResolveCancelled] = useState(false);
  const [resolveProgress, setResolveProgress] = useState<SpotifyResolveProgress | null>(null);
  const [readStartedAt, setReadStartedAt] = useState<number | null>(null);
  const [elapsedMs, setElapsedMs] = useState(0);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [downloadItems, setDownloadItems] = useState<YoutubePlaylistItem[]>([]);
  const [progress, setProgress] = useState<Record<string, YoutubeDownloadProgress>>({});
  const [downloadRunning, setDownloadRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [downloadResult, setDownloadResult] = useState<SpotifyDownloadResult | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const urlInput = useRef<HTMLInputElement>(null);

  const status = tools.data;
  const toolsReady =
    status !== undefined &&
    status.spotdl.found &&
    status.ytDlp.found &&
    status.ffmpeg.found;

  useDroppedLink({
    intent: droppedLink,
    tab: "spotify",
    disabled: resolving || downloadRunning,
    apply: (url) => {
      setUrl(url);
      setUrlError(null);
      setResolveCancelled(false);
    },
    field: urlInput,
    onOutcome: onDroppedLinkResult,
  });

  // Browser screenshot states; inert in the Tauri build.
  const screenshot = usingMockSource ? search.get("spotify") : null;
  const screenshotStarted = useRef(false);

  // The elapsed line ticks once a second while the read runs; the backend's events are sparse.
  useEffect(() => {
    if (!resolving || readStartedAt === null) return;
    const timer = window.setInterval(() => setElapsedMs(Date.now() - readStartedAt), 1000);
    return () => window.clearInterval(timer);
  }, [resolving, readStartedAt]);

  useEffect(() => {
    if (screenshot === null || screenshotStarted.current) return;
    if (screenshot !== "resolved" && screenshot !== "reading" && screenshot !== "downloading") {
      return;
    }
    screenshotStarted.current = true;
    void (async () => {
      const loaded = await readLink(DEMO_SPOTIFY_URL);
      if (loaded === null) return;
      if (screenshot === "downloading") {
        void beginDownload(
          loaded,
          loaded.items
            .filter((track) => isSpotifyTrackSelectable(track, library))
            .map((track) => track.spotifyId),
        );
      }
    })();
    // A mock-only one-shot; render closures are stable enough.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [screenshot]);

  async function acceptNotice() {
    setNoticeBusy(true);
    setNoticeError(null);
    try {
      const updated = await dataSource.spotifyAcceptNotice();
      queryClient.setQueryData(keys.spotifyToolStatus, updated);
    } catch (error) {
      setNoticeError(errorMessage(error));
    } finally {
      setNoticeBusy(false);
    }
  }

  async function readLink(raw: string): Promise<SpotifyResolveResult | null> {
    setUrlError(null);
    setResolveCancelled(false);
    const check = checkSpotifyUrl(raw);
    if (!check.ok) {
      setUrlError(check.message);
      return null;
    }
    setResolving(true);
    setResolveCancelling(false);
    setResolveProgress(null);
    setReadStartedAt(Date.now());
    setElapsedMs(0);
    try {
      const loaded = await dataSource.spotifyResolve(check.url, (progress) =>
        setResolveProgress(progress),
      );
      queryClient.setQueryData(keys.spotifyResolve, loaded);
      setUrl(check.url);
      setSelectedIds(defaultSpotifySelection(loaded, library));
      setDownloadItems([]);
      setProgress({});
      setDownloadResult(null);
      setDownloadError(null);
      return loaded;
    } catch (error) {
      if (isSpotifyReadCancelled(error)) {
        // Cancel returns to the idle state with a quiet note; it is not a failed read.
        setResolveCancelled(true);
        setUrlError(null);
      } else {
        setUrlError(errorMessage(error));
      }
      return null;
    } finally {
      setResolving(false);
      setResolveCancelling(false);
    }
  }

  async function cancelResolve() {
    setResolveCancelling(true);
    try {
      await dataSource.spotifyCancelResolve();
    } catch (error) {
      setResolveCancelling(false);
      setUrlError(errorMessage(error));
    }
  }

  async function beginDownload(source: SpotifyResolveResult, ids: string[]) {
    if (ids.length === 0 || downloadRunning) return;
    const request = buildSpotifyRequest(source, ids);
    if (request === null) return;

    setDownloadItems(downloadStatusItems(source.items, ids));
    setProgress({});
    setDownloadResult(null);
    setDownloadError(null);
    setDownloadRunning(true);
    setCancelling(false);

    try {
      const result = await dataSource.spotifyDownload(request, (event) =>
        setProgress((current) => ({ ...current, [event.videoId]: event })),
      );
      setDownloadResult(result);
      const installed = new Set(
        result.items.filter((item) => item.ok).map((item) => item.videoId),
      );
      queryClient.setQueryData<SpotifyResolveResult | null>(
        keys.spotifyResolve,
        (current) =>
          current === null || current === undefined
            ? current
            : {
                ...current,
                items: current.items.map((item) =>
                  item.match !== null && installed.has(item.match.videoId)
                    ? { ...item, inLibrary: true }
                    : item,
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
      // The existing command stops the runner shared by both sources.
      await dataSource.youtubeCancelDownload();
    } catch (error) {
      setCancelling(false);
      setDownloadError(errorMessage(error));
    }
  }

  function toggleTrack(spotifyId: string, checked: boolean) {
    setSelectedIds((current) =>
      checked
        ? current.includes(spotifyId)
          ? current
          : [...current, spotifyId]
        : current.filter((id) => id !== spotifyId),
    );
  }

  if (tools.isPending) {
    return (
      <Panel title={<SourcePanelTitle tab="spotify" label="Spotify" />} note={note}>
        <LoadingBlock label="Checking the Spotify tools" />
      </Panel>
    );
  }

  if (tools.isError) {
    return (
      <Panel title={<SourcePanelTitle tab="spotify" label="Spotify" />} note={note}>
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
      <Panel title={<SourcePanelTitle tab="spotify" label="Spotify" />} note="One-time network notice">
        <div className="stack">
          <div className="notice" role="note">
            <div className="stack-sm">
              <div>
                <strong>Spotify needs network access.</strong>
              </div>
              <p>
                This app runs your own <span className="mono">spotDL</span> to read the Spotify list
                and find each song on YouTube. The audio comes from YouTube, not Spotify, and both
                requests can see this computer's IP address. Matches can be wrong: check the YouTube
                title and duration before you download. Downloading audio may break YouTube's Terms
                of Service. You are responsible for downloading only content you have the right to
                keep and use. Nothing is requested until you accept this notice.
              </p>
              <p>
                No Spotify account is used. spotDL runs in a private throw-away home with its own
                default configuration, and this app only supports public links. If spotDL asks for a
                sign-in, the panel reports it as an error; there is no account to add. Spotify's own
                terms may restrict automated access to its service; this app is not affiliated with
                Spotify, and you are responsible for complying with those terms.
              </p>
              <p>
                Only the accepted flag is stored, in a mode-0600 file. No Spotify account, token or
                link is stored. Files stay in the library on this computer until you send them to the
                watch from Transfers. You can keep using Files without this.
              </p>
            </div>
          </div>
          {noticeError !== null ? (
            <ErrorBlock title="The Spotify notice could not be saved" message={noticeError} />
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

  const downloadBlockedReason = downloadRunning
    ? "A download is already running."
    : !toolsReady
      ? "Install spotDL, yt-dlp and ffmpeg above before downloading."
      : null;
  const readDisabled = !toolsReady || downloadRunning;
  const readDisabledReason = downloadRunning
    ? "Wait for the running download to finish before reading another link."
    : !toolsReady
      ? "Reading a Spotify link needs spotDL, yt-dlp and ffmpeg."
      : null;
  const mappedResult = downloadStatusResult(downloadResult);

  return (
    <Panel title={<SourcePanelTitle tab="spotify" label="Spotify" />} note={note}>
      <div className="stack">
        {usingMockSource ? (
          <div className="notice notice-accent" role="status">
            <div>
              <strong>Browser mock.</strong> The tools, Spotify list and library are synthetic and
              no request leaves this computer.
            </div>
          </div>
        ) : null}

        <div className="notice notice-warning" role="note">
          <div>{SPOTIFY_NOTICE}</div>
        </div>

        {unsupported ? (
          <div className="notice notice-warning" role="alert">
            <div>
              This watch does not advertise music storage, so a downloaded track cannot be sent to
              it. Downloading and the library on this computer still work.
            </div>
          </div>
        ) : null}

        {status !== undefined ? (
          <SpotifyToolStatusCard
            status={status}
            checking={tools.isFetching}
            onCheck={() => void tools.refetch()}
          />
        ) : null}

        <section className="youtube-block stack-sm" aria-labelledby="spotify-link-heading">
          <div className="spread">
            <h3 className="section-title" id="spotify-link-heading">
              Spotify link
            </h3>
            <span className="small muted">Public playlist, album or single track.</span>
          </div>
          <div className="stack-sm">
            <label className="small muted" htmlFor="spotify-url">
              Spotify playlist, album or track link
            </label>
            <div className="inline youtube-url-row">
              <input
                id="spotify-url"
                type="url"
                className="input"
                ref={urlInput}
                placeholder="https://open.spotify.com/playlist/…"
                value={url}
                spellCheck={false}
                autoComplete="off"
                onChange={(event) => {
                  setUrl(event.target.value);
                  setUrlError(null);
                  setResolveCancelled(false);
                }}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !readDisabled && !resolving) {
                    void readLink(url);
                  }
                }}
                disabled={readDisabled}
              />
              <button
                type="button"
                className="btn"
                onClick={() => void readLink(url)}
                disabled={readDisabled || resolving}
                title={readDisabledReason ?? undefined}
              >
                {resolving ? "Reading…" : "Load"}
              </button>
            </div>
            {urlError !== null ? (
              <span className="small youtube-field-error" role="alert">
                {urlError}
              </span>
            ) : null}
            {resolveCancelled ? (
              <span className="small muted" role="status">
                Cancelled
              </span>
            ) : null}
            {resolving ? (
              <ResolveStatus
                progress={resolveProgress}
                elapsedMs={elapsedMs}
                onCancel={() => void cancelResolve()}
                cancelling={resolveCancelling}
              />
            ) : null}
            {readDisabledReason !== null ? (
              <span className="small muted">{readDisabledReason}</span>
            ) : null}
            <span className="small muted">
              spotDL matches each song on YouTube; songs without a match are listed but cannot be
              downloaded.
            </span>
          </div>
        </section>

        {resolved !== null && !downloadRunning ? (
          <TrackSection
            result={resolved}
            library={library}
            selectedIds={selectedIds}
            onToggle={toggleTrack}
            onToggleAll={(checked) =>
              setSelectedIds(
                checked
                  ? resolved.items
                      .filter((track) => isSpotifyTrackSelectable(track, library))
                      .map((track) => track.spotifyId)
                  : [],
              )
            }
            onDownload={() => void beginDownload(resolved, selectedIds)}
            downloadRunning={downloadRunning}
            downloadBlockedReason={downloadBlockedReason}
            unsupported={unsupported}
          />
        ) : null}

        {downloadItems.length > 0 || mappedResult !== null || downloadError !== null ? (
          <>
            <DownloadStatus
              items={downloadItems}
              progress={progress}
              running={downloadRunning}
              cancelling={cancelling}
              result={mappedResult}
              error={downloadError}
              onCancel={() => void cancelDownload()}
            />
            {mappedResult !== null ? (
              <div className="notice notice-accent" role="status">
                <div>
                  <strong>On this computer now.</strong> The track is in the Transfers library, where
                  “Send to watch” uses the ordinary confirmation and queue.{" "}
                  <PanelLink to="?tab=transfers">Open Transfers</PanelLink>
                </div>
              </div>
            ) : null}
          </>
        ) : null}

        {!toolsReady && status !== undefined ? (
          <p className="note-text">
            The library in Transfers still works without spotDL; uploading an already downloaded
            track needs no network request.
          </p>
        ) : null}
      </div>
    </Panel>
  );
}
