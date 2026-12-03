/**
 * The Apple Music source panel.
 *
 * One public `music.apple.com` playlist or album link is read from its public page. Each track is
 * matched on YouTube with the user's own `yt-dlp` (`ytsearch5:`), and the existing YouTube runner
 * downloads the chosen row as MP3 128 kbps into the same library on this computer. The library, its
 * delete action and "Send to watch" live on Transfers.
 *
 * The panel is gated in this order: the one-time notice, the two tools (a missing one is a state,
 * not an error), the Apple Music link and its list, then the download. Downloads are local network
 * work and never take the watch lease. Apple Music subscription downloads are DRM-protected and out
 * of scope: the audio always comes from the matched YouTube video.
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
import { dataSource, errorMessage, usingMockSource } from "../../data";
import type {
  AppleMusicDownloadResult,
  AppleMusicResolveProgress,
  AppleMusicResolveResult,
  YoutubeDownloadProgress,
  YoutubePlaylistItem,
  YoutubeToolStatus,
} from "../../data/types";
import { keys } from "../../lib/keys";
import {
  APPLE_MUSIC_NOTICE,
  buildAppleMusicRequest,
  checkAppleMusicUrl,
  defaultAppleMusicSelection,
  downloadStatusItems,
  downloadStatusResult,
  isAppleMusicTrackSelectable,
} from "./appleMusic/logic";
import ResolveStatus from "./appleMusic/ResolveStatus";
import TrackSection from "./appleMusic/TrackSection";
import { useDroppedLink } from "./link-drop";
import type { MusicSourceProps } from "./sources";
import { SourcePanelTitle } from "./sources";
import DownloadStatus from "./youtube/DownloadStatus";
import ToolStatusCard from "./youtube/ToolStatusCard";

/** The mock's fixed public link, used only by the browser screenshot states. */
const DEMO_APPLE_MUSIC_URL =
  "https://music.apple.com/us/playlist/example-apple-music-playlist/pl.demoAppleMusic0000000000000001";

export default function AppleMusicSource({
  library,
  unsupported,
  note,
  droppedLink,
  onDroppedLinkResult,
}: MusicSourceProps) {
  const queryClient = useQueryClient();
  const [search] = useSearchParams();

  const tools = useQuery<YoutubeToolStatus>({
    queryKey: keys.appleMusicToolStatus,
    queryFn: () => dataSource.appleMusicToolStatus(),
  });
  // One resolved link at a time, kept across a tab switch. Its empty value is `null`.
  const resolvedQuery = useQuery<AppleMusicResolveResult | null>({
    queryKey: keys.appleMusicResolve,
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
  const [resolveProgress, setResolveProgress] = useState<AppleMusicResolveProgress | null>(null);
  const [readStartedAt, setReadStartedAt] = useState<number | null>(null);
  const [elapsedMs, setElapsedMs] = useState(0);
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [downloadItems, setDownloadItems] = useState<YoutubePlaylistItem[]>([]);
  const [progress, setProgress] = useState<Record<string, YoutubeDownloadProgress>>({});
  const [downloadRunning, setDownloadRunning] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  const [downloadResult, setDownloadResult] = useState<AppleMusicDownloadResult | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const urlInput = useRef<HTMLInputElement>(null);

  const status = tools.data;
  const toolsReady =
    status !== undefined && status.ytDlp.found && status.ffmpeg.found;

  useDroppedLink({
    intent: droppedLink,
    tab: "apple-music",
    disabled: resolving || downloadRunning,
    apply: (url) => {
      setUrl(url);
      setUrlError(null);
    },
    field: urlInput,
    onOutcome: onDroppedLinkResult,
  });

  // Browser screenshot states; inert in the Tauri build.
  const screenshot = usingMockSource ? search.get("apple") : null;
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
      const loaded = await readLink(DEMO_APPLE_MUSIC_URL);
      if (loaded === null) return;
      if (screenshot === "downloading") {
        void beginDownload(
          loaded,
          loaded.items
            .filter((track) => isAppleMusicTrackSelectable(track, library))
            .map((track) => track.appleMusicId),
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
      const updated = await dataSource.appleMusicAcceptNotice();
      queryClient.setQueryData(keys.appleMusicToolStatus, updated);
    } catch (error) {
      setNoticeError(errorMessage(error));
    } finally {
      setNoticeBusy(false);
    }
  }

  async function readLink(raw: string): Promise<AppleMusicResolveResult | null> {
    setUrlError(null);
    const check = checkAppleMusicUrl(raw);
    if (!check.ok) {
      setUrlError(check.message);
      return null;
    }
    setResolving(true);
    setResolveProgress(null);
    setReadStartedAt(Date.now());
    setElapsedMs(0);
    try {
      const loaded = await dataSource.appleMusicResolve(check.url, (event) =>
        setResolveProgress(event),
      );
      queryClient.setQueryData(keys.appleMusicResolve, loaded);
      setUrl(check.url);
      setSelectedIds(defaultAppleMusicSelection(loaded, library));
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

  async function beginDownload(source: AppleMusicResolveResult, ids: string[]) {
    if (ids.length === 0 || downloadRunning) return;
    const request = buildAppleMusicRequest(source, ids);
    if (request === null) return;

    setDownloadItems(downloadStatusItems(source.items, ids));
    setProgress({});
    setDownloadResult(null);
    setDownloadError(null);
    setDownloadRunning(true);
    setCancelling(false);

    try {
      const result = await dataSource.appleMusicDownload(request, (event) =>
        setProgress((current) => ({ ...current, [event.videoId]: event })),
      );
      setDownloadResult(result);
      const installed = new Set(
        result.items.filter((item) => item.ok).map((item) => item.videoId),
      );
      queryClient.setQueryData<AppleMusicResolveResult | null>(
        keys.appleMusicResolve,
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
      // The existing command stops the runner shared by all three sources.
      await dataSource.youtubeCancelDownload();
    } catch (error) {
      setCancelling(false);
      setDownloadError(errorMessage(error));
    }
  }

  function toggleTrack(appleMusicId: string, checked: boolean) {
    setSelectedIds((current) =>
      checked
        ? current.includes(appleMusicId)
          ? current
          : [...current, appleMusicId]
        : current.filter((id) => id !== appleMusicId),
    );
  }

  if (tools.isPending) {
    return (
      <Panel title={<SourcePanelTitle tab="apple-music" label="Apple Music" />} note={note}>
        <LoadingBlock label="Checking the Apple Music tools" />
      </Panel>
    );
  }

  if (tools.isError) {
    return (
      <Panel title={<SourcePanelTitle tab="apple-music" label="Apple Music" />} note={note}>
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
      <Panel title={<SourcePanelTitle tab="apple-music" label="Apple Music" />} note="One-time network notice">
        <div className="stack">
          <div className="notice" role="note">
            <div className="stack-sm">
              <div>
                <strong>Apple Music needs network access.</strong>
              </div>
              <p>
                This app reads the public Apple Music playlist or album page, then runs your own{" "}
                <span className="mono">yt-dlp</span> to search YouTube for every track and download
                the best match. The audio comes from YouTube, not Apple Music, and both requests can
                see this computer's IP address. Matches can be wrong: check the YouTube title, channel and
                duration before you download. Downloading audio may break YouTube's Terms of Service.
                You are responsible for downloading only content you have the right to keep and use.
                Nothing is requested until you accept this notice.
              </p>
              <p>
                Apple Music subscription downloads are DRM-protected and not supported. This app
                never uses an Apple Music account, token or private web-player API, and it only
                supports public links. If the page asks for a sign-in, the panel reports it as an
                error; there is no account to add.
              </p>
              <p>
                Apple's own terms, including the Apple Media Services Terms and Conditions, may
                restrict automated access to Apple Music pages. This app reads only the public page
                you paste, as itself and not as a browser, and it is not affiliated with Apple. You
                are responsible for complying with Apple's terms.
              </p>
              <p>
                Only the accepted flag is stored, in a mode-0600 file. No Apple Music account, token
                or link is stored. Files stay in the library on this computer until you send them to the
                watch from Transfers. You can keep using Files without this.
              </p>
            </div>
          </div>
          {noticeError !== null ? (
            <ErrorBlock title="The Apple Music notice could not be saved" message={noticeError} />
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
      ? "Install yt-dlp and ffmpeg above before downloading."
      : null;
  const readDisabled = !toolsReady || downloadRunning;
  const readDisabledReason = downloadRunning
    ? "Wait for the running download to finish before reading another link."
    : !toolsReady
      ? "Reading an Apple Music link needs yt-dlp and ffmpeg."
      : null;
  const mappedResult = downloadStatusResult(downloadResult);

  return (
    <Panel title={<SourcePanelTitle tab="apple-music" label="Apple Music" />} note={note}>
      <div className="stack">
        {usingMockSource ? (
          <div className="notice notice-accent" role="status">
            <div>
              <strong>Browser mock.</strong> The tools, Apple Music list and library are synthetic
              and no request leaves this computer.
            </div>
          </div>
        ) : null}

        <div className="notice notice-warning" role="note">
          <div>{APPLE_MUSIC_NOTICE}</div>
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
          <ToolStatusCard
            status={status}
            checking={tools.isFetching}
            onCheck={() => void tools.refetch()}
          />
        ) : null}

        <section className="youtube-block stack-sm" aria-labelledby="apple-music-link-heading">
          <div className="spread">
            <h3 className="section-title" id="apple-music-link-heading">
              Apple Music link
            </h3>
            <span className="small muted">Public playlist or album.</span>
          </div>
          <div className="stack-sm">
            <label className="small muted" htmlFor="apple-music-url">
              Apple Music playlist or album link
            </label>
            <div className="inline youtube-url-row">
              <input
                id="apple-music-url"
                type="url"
                className="input"
                ref={urlInput}
                placeholder="https://music.apple.com/us/playlist/…"
                value={url}
                spellCheck={false}
                autoComplete="off"
                onChange={(event) => {
                  setUrl(event.target.value);
                  setUrlError(null);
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
            {resolving ? (
              <ResolveStatus progress={resolveProgress} elapsedMs={elapsedMs} />
            ) : null}
            {readDisabledReason !== null ? (
              <span className="small muted">{readDisabledReason}</span>
            ) : null}
            <span className="small muted">
              yt-dlp searches YouTube for each track; low-confidence matches are unchecked and
              tracks without a match cannot be downloaded.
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
                      .filter((track) => isAppleMusicTrackSelectable(track, library))
                      .map((track) => track.appleMusicId)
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
            The library in Transfers still works without yt-dlp; uploading an already downloaded
            track needs no network request.
          </p>
        ) : null}
      </div>
    </Panel>
  );
}
