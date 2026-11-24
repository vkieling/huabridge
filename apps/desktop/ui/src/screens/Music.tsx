/**
 * Music: what the watch stores, plus the way to add a file to it.
 *
 * The page is one header and two tabs. "On watch" is the original read-only library view; "Add
 * music" is a source list (Files today, providers later) with one shared transfer queue. The tab is
 * URL state (`?tab=add&source=files`) so it survives a reload, and every upload still needs the
 * confirmation dialog before the one Bluetooth connection opens.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useSyncExternalStore } from "react";
import { useSearchParams } from "react-router-dom";

import { ErrorBlock, Freshness, LoadingBlock, LoadingRows, PageHeader, Panel } from "../components/ui";
import { dataSource, errorMessage } from "../data";
import type { MusicDeleteResult, MusicLibrary as MusicLibraryData } from "../data/types";
import { formatInt, formatRelative } from "../data/format";
import { keys } from "../lib/keys";
import {
  applyMusicMarker,
  forgetMusicUpload,
  musicReadReflected,
  musicScope,
  musicUploadMarker,
  rememberMusicUpload,
  subscribeMusicUpload,
} from "../lib/music-refresh";
import { musicUploadScope } from "../lib/music-queue";
import AddMusic from "./music/AddMusic";
import MusicLibrary, { formatSpace } from "./music/MusicLibrary";
import { musicTabFromParam, searchWithTab } from "./music/tab-state";
import type { MusicTab } from "./music/tab-state";
import { MusicTabPanel, MusicTabs } from "./music/Tabs";

export default function Music() {
  const [search, setSearch] = useSearchParams();
  const tab = musicTabFromParam(search.get("tab"));
  const queryClient = useQueryClient();

  const music = useQuery({ queryKey: keys.music, queryFn: () => dataSource.music() });
  const syncStatus = useQuery({ queryKey: keys.syncStatus, queryFn: () => dataSource.syncStatus() });
  const connection = useQuery({ queryKey: keys.connection, queryFn: () => dataSource.connection() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const scope = demo.data?.enabled
    ? musicScope(true, demo.data.directory.trim() || "demo")
    : musicScope(false, connection.data?.deviceId);
  const now = dataSource.now();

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

  const rememberUpload = () => {
    rememberMusicUpload(scope, { uploadedAt: Date.now(), kind: "upload" });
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
      uploadedAt: Date.now(),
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
        freshness={<Freshness label={readLabel} />}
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
        <MusicTabs value={tab} onChange={changeTab} />
      </div>

      {/* Both panels stay mounted so switching tabs keeps the transfer queue and its progress.
          The inactive one is hidden, which also keeps every tab's aria-controls target present. */}
      <MusicTabPanel tab="library" active={tab === "library"}>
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
          onDeleted={rememberDelete}
        />
      </MusicTabPanel>
      <MusicTabPanel tab="add" active={tab === "add"}>
        <AddMusic
          library={library}
          unsupported={watchReadSkipped}
          staleAfterUpload={uploadUnreflected && staleKind === "upload"}
          uploadScope={uploadScope}
          onUploaded={rememberUpload}
        />
      </MusicTabPanel>
    </>
  );
}
