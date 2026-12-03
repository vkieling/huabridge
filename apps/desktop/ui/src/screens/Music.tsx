/**
 * Music: what the watch stores, and one tab per way to add to it.
 *
 * "On watch" is the read-only library view. Files, Pocket Casts, YouTube and Spotify are the
 * sources, each with its own tab and its one-line note as the panel subtitle. Spotify resolves its
 * link with spotDL and downloads the matched YouTube audio. Transfers holds the shared upload queue
 * and the one library on this computer, which is where every "send to watch" starts.
 *
 * The open tab is URL state (`?tab=files`, `?tab=transfers`) so it survives a reload. The removed
 * Add music tab's `?tab=add&source=X` links still work: they open tab X and the screen rewrites the
 * URL with `replace: true`. Every upload still needs the confirmation dialog before the one
 * Bluetooth connection opens, and the queue itself lives in `lib/music-queue.ts`, so it survives
 * tab switches and leaving the screen.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState, useSyncExternalStore } from "react";
import { useSearchParams } from "react-router-dom";

import { useAppActions } from "../app-context";
import {
  ErrorBlock,
  Freshness,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
} from "../components/ui";
import { dataSource, errorMessage } from "../data";
import type { MusicDeleteResult, MusicLibrary as MusicLibraryData } from "../data/types";
import { formatInt, formatRelative } from "../data/format";
import { keys } from "../lib/keys";
import { isExperimentalModel } from "../lib/model-support";
import {
  applyMusicMarker,
  forgetMusicUpload,
  musicReadReflected,
  musicScope,
  musicUploadMarker,
  rememberMusicUpload,
  subscribeMusicUpload,
} from "../lib/music-refresh";
import { musicQueue, musicUploadScope, useMusicQueue } from "../lib/music-queue";
import { useWriteBlockedReason } from "../lib/platform";
import { withWatchWrite } from "../lib/refresh";
import type { TransferJob } from "../lib/transfer-queue";
import { shouldAutoReadMusic, useMusicAutoRead } from "./music/auto-read";
import FilesSource from "./music/FilesSource";
import { createLibraryUpload } from "./music/library-upload";
import MusicLinkDrop, { useMusicLinkDrop } from "./music/MusicLinkDrop";
import MusicLibrary, { formatSpace } from "./music/MusicLibrary";
import PocketCastsSource from "./music/PocketCastsSource";
import { findMusicSource } from "./music/sources";
import type {
  MusicSourceProps,
  UploadMusicFn,
  UploadProviderEpisodeFn,
} from "./music/sources";
import SpotifySource from "./music/SpotifySource";
import AppleMusicSource from "./music/AppleMusicSource";
import {
  legacyMusicSearch,
  musicTabFromSearch,
  searchWithTab,
} from "./music/tab-state";
import type { MusicTab } from "./music/tab-state";
import { MusicTabPanel, MusicTabs } from "./music/Tabs";
import Transfers from "./music/Transfers";
import UploadStatus from "./music/UploadStatus";
import YoutubeSource from "./music/YoutubeSource";

/**
 * The wall-clock time a command finished.
 *
 * It is a module helper rather than a direct `Date.now()` in the component so the render body stays
 * free of impure calls; it only runs from the post-command callbacks below.
 */
function finishedAt(): number {
  return Date.now();
}

export default function Music() {
  return (
    <MusicLinkDrop>
      <MusicScreen />
    </MusicLinkDrop>
  );
}

function MusicScreen() {
  const [search, setSearch] = useSearchParams();
  const { intent, report } = useMusicLinkDrop();
  const tab = musicTabFromSearch(search);
  const queryClient = useQueryClient();
  const { openSync, syncBusy, startupBusy, uploadBusy, manageBusy } = useAppActions();
  const watchBusy = syncBusy || manageBusy;
  const queue = useMusicQueue();

  // Panels mount on first visit and then stay mounted (hidden), so a half-filled playlist or a
  // chosen file survives a look at another tab. A panel that was never opened starts no query.
  const [visited, setVisited] = useState<ReadonlySet<MusicTab>>(() => new Set([tab]));
  if (!visited.has(tab)) {
    // Render-phase adjustment: the panel for the tab in the URL must mount on its first render.
    setVisited((current) => new Set(current).add(tab));
  }
  const mounted = (candidate: MusicTab) => visited.has(candidate) || candidate === tab;

  const music = useQuery({ queryKey: keys.music, queryFn: () => dataSource.music() });
  const syncStatus = useQuery({ queryKey: keys.syncStatus, queryFn: () => dataSource.syncStatus() });
  const connection = useQuery({ queryKey: keys.connection, queryFn: () => dataSource.connection() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const scope = demo.data?.enabled
    ? musicScope(true, demo.data.directory.trim() || "demo")
    : musicScope(false, connection.data?.deviceId);
  const now = dataSource.now();

  // Old `?tab=add&source=X` links keep working, but the URL is rewritten once with replace so the
  // removed parameters do not stay in history or in a copied link.
  const legacySearch = legacyMusicSearch(search);
  useEffect(() => {
    if (legacySearch !== null) setSearch(legacySearch, { replace: true });
  }, [legacySearch, setSearch]);

  const musicStatus = syncStatus.data?.find((row) => row.area === "music");
  // A failed read never replaces the cache, so a snapshot can be older than the failure. Keep the
  // watch's own outcome separate from a local query failure: the latter says nothing about the
  // watch. A skipped area means the watch does not advertise music storage, so asking for another
  // sync cannot help; a "not read" skip (dead link or cancelled run) is different and is reported
  // like a failed attempt, because another sync can help.
  const musicReadError = music.isError ? errorMessage(music.error) : null;
  const watchReadOk = syncStatus.isSuccess && musicStatus?.outcome === "ok";
  const watchReadFailed = syncStatus.isSuccess && musicStatus?.outcome === "error";
  const watchReadNotRead = syncStatus.isSuccess && musicStatus?.notRead === true;
  const watchReadSkipped = syncStatus.isSuccess && musicStatus?.outcome === "skipped" && !watchReadNotRead;
  // A failed run does not erase an earlier successful read of the area: `lastOkAt` is the evidence
  // that the cached list came from a real read, and the upload marker only clears on a read after
  // the upload.
  const watchReadAt = musicStatus?.lastOkAt ?? musicStatus?.finishedAt ?? null;
  const watchEverRead = watchReadOk || (musicStatus?.lastOkAt ?? null) !== null;
  const localReadError = musicReadError !== null && !watchReadFailed;
  const lastReadFailed = !watchReadSkipped && (watchReadFailed || watchReadNotRead || localReadError);
  const lastReadOk = musicReadError === null && watchReadOk;
  const statusMessage =
    musicStatus?.message && musicStatus.message.trim() !== "" ? musicStatus.message : null;
  const lastReadMessage =
    watchReadFailed || watchReadNotRead
      ? statusMessage ?? musicReadError
      : localReadError
        ? musicReadError
        : statusMessage;

  // The marker is device- and mode-scoped and outlives screen navigation (this module's memory,
  // not persistent storage). It is cleared only once a successful music read is strictly after the
  // upload, so the warning cannot vanish because a screen was reopened or a cached list re-read.
  const uploadMarker = useSyncExternalStore(
    subscribeMusicUpload,
    () => musicUploadMarker(scope),
    () => null,
  );
  const reflected =
    uploadMarker !== null &&
    music.data !== undefined &&
    musicReadReflected(
      uploadMarker,
      music.data.readAt,
      watchReadAt,
      watchEverRead,
    );
  useEffect(() => {
    if (uploadMarker !== null && reflected) forgetMusicUpload(scope);
  }, [uploadMarker, reflected, scope]);
  const uploadUnreflected = uploadMarker !== null && !reflected;
  const staleKind: "upload" | "delete" | null = uploadUnreflected
    ? (uploadMarker.kind ?? "upload")
    : null;

  // One automatic read per On watch visit. It uses the shell's ordinary music-only sync path, so
  // the existing busy flags are the authority on whether the watch is free; `startupBusy` is
  // optional because an isolated screen test provider predates it.
  const demoOn = demo.data?.enabled === true;
  // Live writes are verified on macOS only; the backend reports the one reason a disabled control
  // shows, and demo mode never blocks (nothing reaches a watch).
  const writeBlocked = useWriteBlockedReason(demoOn);
  const liveDevice = connection.data?.deviceId?.trim() ?? "";
  const selectedWatch =
    demoOn || (liveDevice !== "" && connection.data?.pairing === "paired");
  // A skipped music area means the watch does not advertise music storage; another automatic read
  // would only be skipped again. A "Not read" skip (dead link or cancelled run) is not that.
  const canReadMusic = selectedWatch && !watchReadSkipped;
  const anyWatchBusy = watchBusy || uploadBusy || startupBusy === true;
  const autoReadReady =
    music.data !== undefined &&
    syncStatus.data !== undefined &&
    connection.data !== undefined &&
    demo.data !== undefined;
  const autoReadNeeded = shouldAutoReadMusic({
    nowMs: Date.parse(now),
    evidence: { libraryReadAt: music.data?.readAt, lastOkAt: musicStatus?.lastOkAt },
    unreflectedWrite: uploadUnreflected,
  });
  const autoRefreshing = useMusicAutoRead({
    visible: tab === "library",
    scope,
    ready: autoReadReady,
    eligible: canReadMusic,
    busy: anyWatchBusy,
    shouldRead: autoReadNeeded,
    openMusicRead: () => openSync(["music"], { background: true }),
  });
  const refreshDisabled = anyWatchBusy || !canReadMusic;

  const rememberUpload = () => {
    rememberMusicUpload(scope, { uploadedAt: finishedAt(), kind: "upload" });
  };

  // The delete command never opens a second connection: remove the acknowledged rows from the
  // cached snapshot and keep the marker, so the screen says the list predates the last read until
  // the next successful music read.
  const rememberDelete = (deleted: MusicDeleteResult) => {
    queryClient.setQueryData<MusicLibraryData>(keys.music, (current) => {
      if (current === undefined) return current;
      return {
        ...current,
        tracks: current.tracks.filter(
          (track) => track.index === null || !deleted.trackIds.includes(track.index),
        ),
        playlists: current.playlists.filter(
          (playlist) => playlist.id === null || !deleted.playlistIds.includes(playlist.id),
        ),
      };
    });
    rememberMusicUpload(scope, {
      uploadedAt: finishedAt(),
      kind: "delete",
      removedTrackIds: deleted.trackIds,
      removedPlaylistIds: deleted.playlistIds,
    });
  };

  function changeTab(next: MusicTab) {
    setSearch(searchWithTab(search, next), { replace: true });
  }

  if (music.isPending) {
    return (
      <>
        <PageHeader title="Music" subtitle="Reading the music stored on the watch." />
        <div className="section">
          <Panel title="Stored music">
            <LoadingBlock rows={6} />
          </Panel>
        </div>
        <div className="section">
          <Panel title="Tracks">
            <LoadingRows rows={5} label="Loading tracks" />
          </Panel>
        </div>
      </>
    );
  }

  // A failed refetch keeps the last successful snapshot in React Query. Only a read that never
  // produced data replaces the screen; otherwise the snapshot stays visible with a stale notice.
  if (music.data === undefined) {
    return (
      <>
        <PageHeader title="Music" subtitle="The watch's music list did not answer." />
        <div className="section">
          <ErrorBlock
            message={errorMessage(music.error)}
            onRetry={() => void music.refetch()}
          />
        </div>
      </>
    );
  }

  const loaded = music.data;
  // A delete is applied to the webview's copy immediately; the same removal is kept in the marker
  // so an ordinary refetch of the unchanged cache cannot bring the rows back before a real read.
  const library: MusicLibraryData = applyMusicMarker(loaded, uploadMarker, reflected);
  const readLabel = library.readAt
    ? `Read ${formatRelative(library.readAt, now)}`
    : "Read time unknown";
  const incomplete = library.incomplete === true;
  const trackCount = library.tracks.length;
  const uploadScope = musicUploadScope(
    connection.data?.deviceId,
    demo.data?.enabled === true,
  );

  const uploadMusic: UploadMusicFn = async (request, onProgress) => {
    const result = await withWatchWrite(queryClient, () =>
      dataSource.uploadMusic(request, onProgress),
    );
    // The upload closed its own connection; do not open another one behind the user's back.
    // Record the snapshot the On watch list came from so it can say it predates this file.
    rememberUpload();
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
    rememberUpload();
    return result;
  };

  const uploadLibraryTrack = createLibraryUpload(queryClient, rememberUpload);
  // Every queued job carries the selected watch and data source; the queue itself is app-wide.
  const enqueueUploads = (jobs: TransferJob[]) =>
    musicQueue.enqueue(jobs.map((job) => ({ ...job, scope: uploadScope })));

  const connectedModel = connection.data?.model;
  const sourceProps: MusicSourceProps = {
    library,
    unsupported: watchReadSkipped,
    syncBusy: watchBusy,
    experimental: isExperimentalModel(connectedModel),
    modelName: connectedModel?.displayName ?? "This watch",
    blockedReason: writeBlocked,
    note: "",
    uploadMusic,
    uploadProviderEpisode,
    uploadLibraryTrack,
    enqueue: enqueueUploads,
    droppedLink: intent,
    onDroppedLinkResult: report,
  };

  const activeUploads = queue.items.filter(
    (item) =>
      item.scope === uploadScope &&
      (item.status === "running" || item.status === "pending"),
  );

  const busyNotice = watchBusy ? (
    <div className="section">
      <div className="notice notice-warning" role="status">
        <div>
          A sync or another watch operation is running and owns the watch's connection. Uploads
          wait until it finishes.
        </div>
      </div>
    </div>
  ) : null;

  const summary = library.synced ? (
    <span className="music-header-summary">
      {" · "}
      {formatInt(trackCount)} {trackCount === 1 ? "track" : "tracks"}
      {library.maxTracks === null ? "" : ` of ${formatInt(library.maxTracks)}`}
      {" · "}
      {formatInt(library.playlists.length)}{" "}
      {library.playlists.length === 1 ? "playlist" : "playlists"}
      {" · "}
      {formatSpace(library.availableSpaceMb)} free
      {library.formats.length === 0
        ? ""
        : ` · ${library.formats.map((format) => format.toUpperCase()).join(" ")}`}
    </span>
  ) : null;

  return (
    <>
      <PageHeader
        title="Music"
        subtitle={
          <>
            Music stored on your watch
            {summary}
          </>
        }
        freshness={
          <Freshness
            label={readLabel}
            onRefresh={() => openSync(["music"])}
            refreshLabel="Refresh music from watch"
            refreshText="Refresh"
            disabled={refreshDisabled}
          />
        }
      />

      {watchReadSkipped && library.synced ? (
        <div className="section">
          <div className="notice notice-warning" role="status">
            <div>
              <strong>Music is not supported on this watch.</strong> The last sync skipped the music
              area, so it did not read the list. Showing the saved snapshot from{" "}
              {library.readAt ? formatRelative(library.readAt, now) : "an unknown time"}; repeating
              Sync now will not change that.
            </div>
          </div>
        </div>
      ) : lastReadFailed && trackCount > 0 ? (
        <div className="section">
          <div className="notice notice-warning" role="status">
            <div>
              <strong>
                {localReadError
                  ? "The saved music list could not be reloaded."
                  : "The last music read failed."}
              </strong>{" "}
              {lastReadMessage ? `${lastReadMessage} ` : ""}
              Showing the snapshot from{" "}
              {library.readAt ? formatRelative(library.readAt, now) : "an unknown time"};{" "}
              {localReadError
                ? "the watch's last read succeeded and only reloading the local snapshot failed."
                : "it can be older than the watch. Use Sync now in the top bar to try again."}
            </div>
          </div>
        </div>
      ) : null}

      {incomplete && trackCount > 0 ? (
        <div className="section">
          <div className="notice notice-warning" role="status">
            <div>
              <strong>Showing part of the library.</strong> The watch listed more track pages than
              this build reads, so the tracks below are not its whole library.
            </div>
          </div>
        </div>
      ) : null}

      <div className="section">
        <MusicTabs value={tab} onChange={changeTab} activeCount={activeUploads.length} />
        {/* The queue and its progress are already on the Transfers tab; a second copy there would
            only point at itself. Every other tab keeps the live one-line status. */}
        {tab === "transfers" ? null : (
          <UploadStatus
            active={activeUploads}
            to={`?${searchWithTab(search, "transfers").toString()}`}
          />
        )}
      </div>

      {/* Every panel element stays in the DOM so each tab's aria-controls target exists. A panel's
          content mounts on first visit and stays mounted but hidden, which keeps a chosen file or
          a resolved playlist across tab switches without starting another tab's queries. */}
      <MusicTabPanel tab="library" active={tab === "library"}>
        {autoRefreshing ? (
          <div className="section">
            <p className="small muted" role="status" aria-live="polite">
              Refreshing from watch…
            </p>
          </div>
        ) : null}
        <MusicLibrary
          library={library}
          watchReadSkipped={watchReadSkipped}
          localReadError={localReadError}
          lastReadFailed={lastReadFailed}
          lastReadMessage={lastReadMessage}
          lastReadOk={lastReadOk}
          incomplete={incomplete}
          staleKind={staleKind}
          demoOn={demo.data?.enabled === true}
          experimental={isExperimentalModel(connectedModel)}
          modelName={connectedModel?.displayName ?? "This watch"}
          blockedReason={writeBlocked}
          onDeleted={rememberDelete}
        />
      </MusicTabPanel>

      <MusicTabPanel tab="files" active={tab === "files"}>
        {mounted("files") ? (
          <>
            {busyNotice}
            <FilesSource {...sourceProps} note={findMusicSource("files").note} />
          </>
        ) : null}
      </MusicTabPanel>

      <MusicTabPanel tab="pocket-casts" active={tab === "pocket-casts"}>
        {mounted("pocket-casts") ? (
          <>
            {busyNotice}
            <PocketCastsSource
              {...sourceProps}
              active={tab === "pocket-casts"}
              note={findMusicSource("pocket-casts").note}
            />
          </>
        ) : null}
      </MusicTabPanel>

      <MusicTabPanel tab="youtube" active={tab === "youtube"}>
        {mounted("youtube") ? (
          <YoutubeSource {...sourceProps} note={findMusicSource("youtube").note} />
        ) : null}
      </MusicTabPanel>

      <MusicTabPanel tab="spotify" active={tab === "spotify"}>
        {mounted("spotify") ? (
          <SpotifySource {...sourceProps} note={findMusicSource("spotify").note} />
        ) : null}
      </MusicTabPanel>

      <MusicTabPanel tab="apple-music" active={tab === "apple-music"}>
        {mounted("apple-music") ? (
          <AppleMusicSource {...sourceProps} note={findMusicSource("apple-music").note} />
        ) : null}
      </MusicTabPanel>

      <MusicTabPanel tab="transfers" active={tab === "transfers"}>
        {mounted("transfers") ? (
          <Transfers
            library={library}
            unsupported={watchReadSkipped}
            syncBusy={watchBusy}
            uploadScope={uploadScope}
            demoOn={demo.data?.enabled === true}
            experimental={isExperimentalModel(connectedModel)}
            modelName={connectedModel?.displayName ?? "This watch"}
            blockedReason={writeBlocked}
            uploadLibraryTrack={uploadLibraryTrack}
            enqueue={enqueueUploads}
          />
        ) : null}
      </MusicTabPanel>
    </>
  );
}
