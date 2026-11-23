/**
 * Music: what the watch stores, not the phone's library.
 *
 * The screen lists the capabilities, playlists and tracks, and offers one file for upload. Upload
 * is the only write path in this build: it asks for confirmation, shows the watch-driven progress
 * and is disabled while one transfer is running.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { formatFixed, formatInt, formatRelative } from "../data/format";
import type { MusicLibrary, MusicUploadProgress, MusicUploadResult } from "../data/types";
import { keys } from "../lib/keys";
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
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  Pill,
  Stat,
} from "../components/ui";
import { IconClose } from "../components/icons";
import { StalePairingNotice } from "../components/StalePairingNotice";

/** Free space in MB (the `25/04` tag `02` unit) as a short `4.1 GB` or `820 MB` label. */
export function formatSpace(megabytes: number | null): string {
  if (megabytes === null) return "Not reported";
  if (megabytes < 1_024) return `${formatInt(megabytes)} MB`;
  return `${formatFixed(megabytes / 1_024, 1)} GB`;
}

export default function Music() {
  const { openSync } = useAppActions();
  const music = useQuery({ queryKey: keys.music, queryFn: () => dataSource.music() });
  const now = dataSource.now();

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

  if (music.isError) {
    return (
      <>
        <PageHeader title="Music" subtitle="The watch's music list did not answer." />
        <div className="section">
          <ErrorBlock message={errorMessage(music.error)} onRetry={() => void music.refetch()} />
        </div>
      </>
    );
  }

  const library = music.data;

  if (!library.synced) {
    return (
      <>
        <PageHeader
          title="Music"
          subtitle="The music stored on the watch, not the phone's library."
          freshness={<span className="freshness">Not read yet</span>}
        />
        <div className="section">
          <Panel title="Stored music">
            <EmptyState
              title="Music has not been read"
              action={
                <button type="button" className="btn btn-sm" onClick={() => openSync(["music"])}>
                  Sync music
                </button>
              }
            >
              The watch's music area has not been synced in this store. Syncing reads the capabilities,
              playlists and track list; it changes nothing on the watch.
            </EmptyState>
          </Panel>
        </div>
        <div className="section">
          <UploadPanel library={library} />
        </div>
      </>
    );
  }

  const trackCount = library.tracks.length;

  return (
    <>
      <PageHeader
        title="Music"
        subtitle={`${formatInt(trackCount)} ${trackCount === 1 ? "track" : "tracks"} · ${formatInt(
          library.playlists.length,
        )} ${library.playlists.length === 1 ? "playlist" : "playlists"} on the watch.`}
        freshness={<span className="freshness">Read {formatRelative(library.readAt, now)}</span>}
      />

      <div className="section">
        <div className="row cols-2-1">
          <Panel title="Storage and formats" note="What the watch says it accepts.">
            <div className="stack">
              <div className="stat-row">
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
                <Stat label="Track pages" value={formatInt(library.frameCount)} sub="Announced frame count" />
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
          {trackCount === 0 ? (
            <EmptyState title="No tracks on the watch">
              The watch's music area answered, and it stores nothing. A playlist can still exist
              without tracks.
            </EmptyState>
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
          <div className="table-foot">
            <span>This is the watch's own storage; the phone's library is never read.</span>
            <span>{formatInt(library.frameCount)} pages announced</span>
          </div>
        </Panel>
      </div>

      <div className="section">
        <UploadPanel library={library} />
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
function UploadPanel({ library }: { library: MusicLibrary }) {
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
  const problem = chosen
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
