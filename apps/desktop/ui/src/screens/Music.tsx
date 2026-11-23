/**
 * Music: what the watch stores, not the phone's library.
 *
 * The screen lists the capabilities, playlists and tracks, and offers one file for upload. Upload
 * is the only write path in this build: it asks for confirmation, shows the watch-driven progress
 * and is disabled while one transfer is running.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";

import { dataSource, errorMessage } from "../data";
import { formatFixed, formatInt, formatRelative } from "../data/format";
import type { MusicLibrary, MusicUploadProgress, MusicUploadResult } from "../data/types";
import { keys } from "../lib/keys";
import {
  forgetMusicUpload,
  musicReadReflected,
  musicScope,
  musicUploadMarker,
  rememberMusicUpload,
  subscribeMusicUpload,
} from "../lib/music-refresh";
import { withWatchWrite } from "../lib/refresh";
import { isStalePairingMessage } from "../lib/stale-pairing";
import {
  MUSIC_NOT_READ,
  musicUploadProblem,
  uploadRateKbPerSecond,
} from "../lib/music";
import {
  EmptyState,
  ErrorBlock,
  Freshness,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  Pill,
  Stat,
} from "../components/ui";
import { IconClose } from "../components/icons";
import { StalePairingNotice } from "../components/StalePairingNotice";

const MUSIC_UNSUPPORTED =
  "This watch does not advertise music storage, so it cannot accept music uploads.";

/** Free space in MB (the `25/04` tag `02` unit) as a short `4.1 GB` or `820 MB` label. */
export function formatSpace(megabytes: number | null): string {
  if (megabytes === null) return "Not reported";
  if (megabytes < 1_024) return `${formatInt(megabytes)} MB`;
  return `${formatFixed(megabytes / 1_024, 1)} GB`;
}

export default function Music() {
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
  // sync cannot help.
  const musicReadError = music.isError ? errorMessage(music.error) : null;
  const watchReadOk = syncStatus.isSuccess && musicStatus?.outcome === "ok";
  const watchReadFailed = syncStatus.isSuccess && musicStatus?.outcome === "error";
  const watchReadSkipped = syncStatus.isSuccess && musicStatus?.outcome === "skipped";
  const localReadError = musicReadError !== null && !watchReadFailed;
  const lastReadFailed = !watchReadSkipped && (watchReadFailed || localReadError);
  const lastReadOk = musicReadError === null && watchReadOk;
  const statusMessage =
    musicStatus?.message && musicStatus.message.trim() !== "" ? musicStatus.message : null;
  const lastReadMessage = watchReadFailed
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
      musicStatus?.finishedAt ?? null,
      lastReadOk,
    );
  useEffect(() => {
    if (uploadMarker !== null && reflected) forgetMusicUpload(scope);
  }, [uploadMarker, reflected, scope]);
  const uploadUnreflected = uploadMarker !== null && !reflected;

  const rememberUpload = () => {
    rememberMusicUpload(scope, { uploadedAt: Date.now() });
  };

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

  const library = music.data;
  const readLabel = library.readAt
    ? `Read ${formatRelative(library.readAt, now)}`
    : "Read time unknown";
  const incomplete = library.incomplete === true;

  if (!library.synced) {
    return (
      <>
        <PageHeader
          title="Music"
          subtitle="Music stored on your watch"
          freshness={
            <Freshness
              label={
                watchReadSkipped
                  ? "Not supported"
                  : localReadError
                    ? "Reload failed"
                    : lastReadFailed
                      ? "Last read failed"
                      : "Not read yet"
              }
            />
          }
        />
        <div className="section">
          <Panel title="Stored music">
            {watchReadSkipped ? (
              <EmptyState title="Music is not supported on this watch">
                This watch does not advertise music storage, so the last sync skipped the music area
                and there is no list to read. Repeating Sync now will not change that.
              </EmptyState>
            ) : localReadError ? (
              <EmptyState title="The saved music list could not be reloaded">
                {lastReadMessage ?? "This Mac could not load the saved music list."}{" "}
                {watchReadOk
                  ? "The watch's last music read succeeded; only reloading the local snapshot failed."
                  : "This Mac could not reload the list after the last sync."}{" "}
                Nothing was stored, so the list is unknown rather than empty.
              </EmptyState>
            ) : lastReadFailed ? (
              <EmptyState title="The music read failed">
                {lastReadMessage ?? "The watch's music area did not answer."} Nothing was stored, so
                the list is unknown rather than empty. Use Sync now in the top bar to try again;
                reading it changes nothing on the watch.
              </EmptyState>
            ) : (
              <EmptyState title="Music has not been read">
                The watch's music area has not been synced in this store. Sync now reads the
                capabilities, playlists and track list along with the other standard areas; it
                changes nothing on the watch.
              </EmptyState>
            )}
          </Panel>
        </div>
        <div className="section">
          <UploadPanel
            library={library}
            staleAfterUpload={false}
            unsupported={watchReadSkipped}
            onUploaded={rememberUpload}
          />
        </div>
      </>
    );
  }

  const trackCount = library.tracks.length;

  return (
    <>
      <PageHeader
        title="Music"
        subtitle="Music stored on your watch"
        freshness={<Freshness label={readLabel} />}
      />

      {watchReadSkipped ? (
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
        <div className="row cols-2-1">
          <Panel title="Storage and formats" note="What the watch says it accepts.">
            <div className="stack">
              <div className="row cols-3">
                <Stat
                  label="Tracks"
                  value={formatInt(trackCount)}
                  sub={
                    library.maxTracks === null
                      ? "Maximum not reported"
                      : `of ${formatInt(library.maxTracks)} accepted`
                  }
                />
                <Stat label="Playlists" value={formatInt(library.playlists.length)} sub="Stored lists" />
                <Stat label="Free space" value={formatSpace(library.availableSpaceMb)} sub="Reported by the watch" />
              </div>
              <div className="inline">
                <span className="small muted">Accepted formats</span>
                {library.formats.length === 0 ? (
                  <span className="small muted">not reported</span>
                ) : (
                  library.formats.map((format) => (
                    <Pill key={format} tone="outline">
                      {format.toUpperCase()}
                    </Pill>
                  ))
                )}
              </div>
            </div>
          </Panel>

          <Panel title="Playlists" note={`${formatInt(library.playlists.length)} reported`}>
            {library.playlists.length === 0 ? (
              <EmptyState title="No playlists">The watch reports no stored playlist.</EmptyState>
            ) : (
              <div className="stack-sm">
                {library.playlists.map((playlist, index) => (
                  <div className="spread" key={`${playlist.name}-${index}`}>
                    <span className="list-title">{playlist.name}</span>
                    <span className="small muted">
                      {formatInt(playlist.tracks)} {playlist.tracks === 1 ? "track" : "tracks"}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </Panel>
        </div>
      </div>

      <div className="section">
        <Panel title="Tracks" note="Titles and file names exactly as the watch reports them.">
          {uploadUnreflected && trackCount > 0 ? (
            <div className="notice notice-warning" role="status" style={{ marginBottom: 12 }}>
              <div>
                This list predates the last upload, so the new track is not in it yet. Use Sync now
                in the top bar to read the watch again.
              </div>
            </div>
          ) : null}
          {trackCount === 0 ? (
            uploadUnreflected ? (
              <EmptyState title="No tracks in this snapshot yet">
                The snapshot predates your upload, so it cannot list the new track. Use Sync now in
                the top bar to read the track list again; the upload itself already finished.
              </EmptyState>
            ) : incomplete ? (
              <EmptyState title="Showing part of the library">
                The watch listed more track pages than this build reads, so it cannot say the watch
                is empty. The pages that were read held no tracks.
              </EmptyState>
            ) : watchReadSkipped ? (
              <EmptyState title="No tracks in the saved snapshot">
                This watch does not advertise music storage, so the last sync skipped the music
                area. Repeating Sync now will not change the saved snapshot.
              </EmptyState>
            ) : lastReadFailed ? (
              <EmptyState title="No tracks in the saved snapshot">
                {localReadError
                  ? "The watch's last music read succeeded, but this Mac could not reload the saved list. It cannot call the watch empty."
                  : "The last music read failed, so this saved list cannot call the watch empty. Use Sync now in the top bar to read the watch again."}
              </EmptyState>
            ) : lastReadOk ? (
              <EmptyState title="No tracks on the watch">
                The last successful read found none. A playlist can still exist without tracks.
              </EmptyState>
            ) : (
              <EmptyState title="No tracks in this snapshot">
                No successful music read is recorded for this snapshot, so it cannot call the watch
                empty. Use Sync now in the top bar to check.
              </EmptyState>
            )
          ) : (
            <div className="table-wrap">
              <table className="table">
                <caption className="sr-only">Stored tracks</caption>
                <thead>
                  <tr>
                    <th scope="col" className="num">
                      #
                    </th>
                    <th scope="col">Title</th>
                    <th scope="col">Artist</th>
                    <th scope="col" className="grow">
                      File
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {library.tracks.map((track, index) => (
                    <tr key={`${track.file}-${index}`}>
                      <td className="num">{track.index ?? index + 1}</td>
                      <td className="identity">{track.title || "Untitled"}</td>
                      <td className="muted">{track.artist || "Unknown artist"}</td>
                      <td className="grow mono">{track.file || "—"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Panel>
      </div>

      <div className="section">
        <UploadPanel
          library={library}
          staleAfterUpload={uploadUnreflected}
          unsupported={watchReadSkipped}
          onUploaded={rememberUpload}
        />
      </div>
    </>
  );
}

/** One file chosen in the picker, with the metadata the watch will store. */
interface ChosenTrack {
  name: string;
  bytes: Uint8Array;
  title: string;
  artist: string;
}

const STAGE_LABEL: Record<MusicUploadProgress["stage"], string> = {
  announced: "File announced",
  identified: "File id and hash accepted",
  metadata: "Title and artist sent",
  transferring: "Sending the audio",
  complete: "Watch confirmed the upload",
};

function titleFromName(name: string): string {
  const withoutExtension = name.includes(".") ? name.slice(0, name.lastIndexOf(".")) : name;
  return withoutExtension.replace(/[_-]+/g, " ").trim() || name;
}

/**
 * The upload control: pick one audio file, confirm, then show the watch-driven progress.
 *
 * The picker passes bytes because this app has no Tauri dialog plugin; the file-name argument is
 * the name the watch will store and ask back in `25/09`.
 */
function UploadPanel({
  library,
  staleAfterUpload,
  unsupported,
  onUploaded,
}: {
  library: MusicLibrary;
  staleAfterUpload: boolean;
  unsupported: boolean;
  onUploaded: () => void;
}) {
  const queryClient = useQueryClient();
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const fileInput = useRef<HTMLInputElement>(null);
  const [chosen, setChosen] = useState<ChosenTrack | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [progress, setProgress] = useState<MusicUploadProgress | null>(null);
  const [result, setResult] = useState<MusicUploadResult | null>(null);
  const [failure, setFailure] = useState<string | null>(null);

  async function choose(file: File | undefined) {
    setResult(null);
    setFailure(null);
    setProgress(null);
    if (!file) {
      setChosen(null);
      return;
    }
    const bytes = new Uint8Array(await file.arrayBuffer());
    setChosen({
      name: file.name,
      bytes,
      title: titleFromName(file.name),
      artist: "Unknown artist",
    });
  }

  async function upload(track: ChosenTrack) {
    setConfirmOpen(false);
    setUploading(true);
    setFailure(null);
    setResult(null);
    setProgress({
      stage: "announced",
      sent: 0,
      total: track.bytes.length,
      elapsedMs: 0,
      connection: 1,
      maxConnections: 1,
      fraction: 0,
    });
    try {
      const outcome = await withWatchWrite(queryClient, () =>
        dataSource.uploadMusic(
          {
            fileName: track.name,
            data: track.bytes,
            title: track.title.trim(),
            artist: track.artist.trim(),
            confirmed: true,
          },
          setProgress,
        ),
      );
      setResult(outcome);
      // The upload closed its own connection; do not open another one behind the user's back.
      // Record the snapshot the list came from so the screen can say it predates this file.
      onUploaded();
      setChosen(null);
      if (fileInput.current) fileInput.current.value = "";
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setUploading(false);
    }
  }

  const fraction = progress?.fraction ?? 0;
  const rate = progress ? uploadRateKbPerSecond(progress.sent, progress.elapsedMs) : 0;
  const demoOn = demo.data?.enabled === true;
  const problem = unsupported
    ? MUSIC_UNSUPPORTED
    : chosen
      ? musicUploadProblem(chosen.name, chosen.bytes.length, library)
      : library.synced
        ? null
        : MUSIC_NOT_READ;

  return (
    <Panel
      title="Upload music"
      note="One audio file at a time. The watch asks for the title, artist and chunks; it confirms the finish."
    >
      <div className="stack">
        {chosen ? (
          <div className="stack-sm">
            <div className="spread">
              <div>
                <div className="list-title">{chosen.name}</div>
                <div className="list-sub">
                  {formatInt(chosen.bytes.length)} bytes · {chosen.title}
                </div>
              </div>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  setChosen(null);
                  setResult(null);
                  if (fileInput.current) fileInput.current.value = "";
                }}
                disabled={uploading}
              >
                Remove
              </button>
            </div>
            <div className="row cols-1-1">
              <label className="field">
                <span className="field-label">Title</span>
                <input
                  className="input"
                  value={chosen.title}
                  onChange={(event) => setChosen({ ...chosen, title: event.target.value })}
                  disabled={uploading}
                />
              </label>
              <label className="field">
                <span className="field-label">Artist</span>
                <input
                  className="input"
                  value={chosen.artist}
                  onChange={(event) => setChosen({ ...chosen, artist: event.target.value })}
                  disabled={uploading}
                />
              </label>
            </div>
            <div className="inline">
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => setConfirmOpen(true)}
                disabled={
                  uploading ||
                  problem !== null ||
                  chosen.title.trim() === "" ||
                  chosen.artist.trim() === ""
                }
              >
                {uploading ? "Uploading" : "Upload to the watch"}
              </button>
              <span className="small muted">Nothing is sent until you confirm.</span>
            </div>
          </div>
        ) : (
          <div className="stack-sm">
            <div className="inline">
              <input
                ref={fileInput}
                id="music-file"
                className="sr-only"
                type="file"
                accept="audio/*"
                aria-label="Choose a music file"
                onChange={(event) => void choose(event.target.files?.[0])}
                disabled={uploading}
              />
              <label className="btn" htmlFor="music-file">
                Choose a file
              </label>
              <span className="small muted">One audio file, stored on the watch.</span>
            </div>
            <p className="note-text">
              The watch stores its own copy. The file never leaves this machine except over Bluetooth
              to the watch (or to the simulator in demo mode).
            </p>
          </div>
        )}

        {problem ? (
          <div className="notice notice-warning" role="alert">
            <div>{problem}</div>
          </div>
        ) : null}

        {uploading || progress ? (
          <div className="stack-sm">
            <div className="spread small muted">
              <span>
                {progress ? STAGE_LABEL[progress.stage] : "Starting"}
                {progress && progress.connection > 1
                  ? ` · connection ${progress.connection} of ${progress.maxConnections}`
                  : ""}
              </span>
              <span>
                {formatInt(progress?.sent ?? 0)} /{" "}
                {formatInt(progress?.total ?? chosen?.bytes.length ?? 0)}
                {rate > 0 ? ` · ${rate.toFixed(1)} KB/s` : ""}
              </span>
            </div>
            <div
              className="progress-track"
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(fraction * 100)}
              aria-label="Music upload progress"
            >
              <div className="progress-fill" style={{ width: `${Math.round(fraction * 100)}%` }} />
            </div>
          </div>
        ) : null}

        {failure && isStalePairingMessage(failure) ? <StalePairingNotice /> : null}
        {failure && !isStalePairingMessage(failure) ? (
          <ErrorBlock title="Upload failed" message={failure} />
        ) : null}

        {result ? (
          <div className="notice notice-accent">
            <div>
              {result.metadataSent ? (
                <div>
                  <strong>Uploaded {result.fileName}.</strong> The watch stored “{result.title}” by{" "}
                  {result.artist}
                  {result.songIndex === null ? "" : ` as track ${result.songIndex}`}.{" "}
                  {formatInt(result.bytesSent)} bytes transferred.
                  {result.watchFileName !== null && result.watchFileName !== result.fileName ? (
                    <> The watch lists the file under its own name {result.watchFileName}.</>
                  ) : null}
                </div>
              ) : (
                <div>
                  <strong>Uploaded {result.fileName}.</strong> The watch did not ask for the title
                  and artist, so it keeps its own name for the track.{" "}
                  {formatInt(result.bytesSent)} bytes transferred.
                </div>
              )}
              {staleAfterUpload ? (
                <p className="note-text" style={{ margin: "8px 0 0" }}>
                  The track list above was read before this upload, so the new track is not in it
                  yet. Use Sync now in the top bar to read the watch again; the upload itself
                  already finished.
                </p>
              ) : null}
            </div>
          </div>
        ) : null}
      </div>

      <Dialog.Root open={confirmOpen} onOpenChange={setConfirmOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="dialog" aria-describedby="music-upload-confirm-sub">
            <div className="dialog-head">
              <div>
                <Dialog.Title className="dialog-title">This writes to your watch.</Dialog.Title>
                <Dialog.Description id="music-upload-confirm-sub" className="dialog-sub">
                  {chosen ? `Upload ${chosen.name}?` : "Upload this file?"}
                </Dialog.Description>
              </div>
              <Dialog.Close asChild>
                <button type="button" className="icon-button" aria-label="Close">
                  <IconClose />
                </button>
              </Dialog.Close>
            </div>
            <div className="stack">
              <p className="note-text">
                The file is sent to the watch's music storage. It is not added to a playlist and does
                not replace anything already stored.
                {demoOn
                  ? " Demo mode sends it to the simulator, not to a real watch."
                  : " The watch must be connected over Bluetooth."}
              </p>
              <div className="inline">
                <Dialog.Close asChild>
                  <button type="button" className="btn">
                    Cancel
                  </button>
                </Dialog.Close>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => chosen && void upload(chosen)}
                >
                  Upload {chosen?.name ?? "the file"}
                </button>
              </div>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>
    </Panel>
  );
}
