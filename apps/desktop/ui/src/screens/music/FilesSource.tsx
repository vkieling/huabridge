/**
 * The Files source: an audio file from this computer, stored on the watch.
 *
 * This is the original upload panel, now the Files tab. It still picks one file,
 * derives a title from its name, lets the user correct title and artist, checks the watch's limits,
 * shows the transfer estimate, and only queues the upload after the confirmation dialog. The watch's
 * capabilities are checked by the shared `checkTrackFit` helper so the file path and a future
 * provider path cannot disagree.
 */

import { useQuery } from "@tanstack/react-query";
import { useRef, useState } from "react";

import { Panel } from "../../components/ui";
import { dataSource } from "../../data";
import { formatBytes, formatDuration, formatInt } from "../../data/format";
import type { MusicUploadRequest } from "../../data/types";
import { keys } from "../../lib/keys";
import { MUSIC_NOT_READ, MUSIC_UNSUPPORTED } from "../../lib/music";
import {
  checkTrackFit,
  estimateTransferSeconds,
  extensionOf,
} from "../../lib/music-sources";
import type { MusicSourceProps } from "./sources";
import { SourcePanelTitle } from "./sources";
import UploadDialog from "./UploadDialog";
import type { PendingUpload } from "./UploadDialog";

/** One file chosen in the picker, with the metadata the watch will store. */
interface ChosenTrack {
  name: string;
  bytes: Uint8Array;
  title: string;
  artist: string;
}

let nextFilesJob = 0;

function filesJobId(): string {
  nextFilesJob += 1;
  return `files-${nextFilesJob}`;
}

function titleFromName(name: string): string {
  const withoutExtension = name.includes(".") ? name.slice(0, name.lastIndexOf(".")) : name;
  return withoutExtension.replace(/[_-]+/g, " ").trim() || name;
}

export default function FilesSource({
  library,
  unsupported,
  syncBusy,
  experimental,
  modelName,
  blockedReason,
  note,
  uploadMusic,
  enqueue,
}: MusicSourceProps) {
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const fileInput = useRef<HTMLInputElement>(null);
  const [chosen, setChosen] = useState<ChosenTrack | null>(null);
  const [confirmOpen, setConfirmOpen] = useState(false);

  async function choose(file: File | undefined) {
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

  const fit = chosen
    ? checkTrackFit(
        { sizeBytes: chosen.bytes.length, format: extensionOf(chosen.name) },
        library,
      )
    : null;
  const problems = unsupported
    ? [MUSIC_UNSUPPORTED]
    : fit
      ? fit.reasons.map((reason) => reason.message)
      : library.synced
        ? []
        : [MUSIC_NOT_READ];

  const estimate = chosen ? estimateTransferSeconds(chosen.bytes.length) : 0;
  const canConfirm =
    chosen !== null &&
    problems.length === 0 &&
    chosen.title.trim() !== "" &&
    chosen.artist.trim() !== "" &&
    !syncBusy;

  const pending: PendingUpload[] = chosen
    ? [
        {
          fileName: chosen.name,
          title: chosen.title.trim(),
          artist: chosen.artist.trim(),
          bytes: chosen.bytes.length,
        },
      ]
    : [];

  function confirmUpload() {
    if (!chosen || !canConfirm) return;
    const request: MusicUploadRequest = {
      fileName: chosen.name,
      data: chosen.bytes,
      title: chosen.title.trim(),
      artist: chosen.artist.trim(),
      // Set only here, after the dialog the user accepted. The command refuses a live upload whose
      // flag is false, and an experimental model whose warning was not acknowledged.
      confirmed: true,
      experimentalConfirmed: true,
    };
    const bytes = chosen.bytes.length;
    const detail = `${chosen.title.trim()} · ${chosen.artist.trim()}`;
    enqueue([
      {
        id: filesJobId(),
        label: chosen.name,
        detail,
        bytes,
        run: (onProgress) => uploadMusic(request, onProgress),
      },
    ]);
    setConfirmOpen(false);
    setChosen(null);
    if (fileInput.current) fileInput.current.value = "";
  }

  return (
    <Panel
      title={<SourcePanelTitle tab="files" label="Files" />}
      note={note}
    >
      <div className="stack">
        {chosen ? (
          <div className="stack-sm">
            <div className="spread">
              <div>
                <div className="list-title">{chosen.name}</div>
                <div className="list-sub">
                  <span title={`${formatInt(chosen.bytes.length)} bytes`}>
                    {formatBytes(chosen.bytes.length)}
                  </span>{" "}
                  · {chosen.title}
                </div>
              </div>
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => {
                  setChosen(null);
                  if (fileInput.current) fileInput.current.value = "";
                }}
                disabled={syncBusy}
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
                />
              </label>
              <label className="field">
                <span className="field-label">Artist</span>
                <input
                  className="input"
                  value={chosen.artist}
                  onChange={(event) => setChosen({ ...chosen, artist: event.target.value })}
                />
              </label>
            </div>
            {problems.length === 0 ? (
              <p className="small muted">
                About {formatDuration(estimate)} to send{" "}
                <span title={`${formatInt(chosen.bytes.length)} bytes`}>
                  {formatBytes(chosen.bytes.length)}
                </span>{" "}
                over Bluetooth, not including setup.
              </p>
            ) : null}
            <div className="inline">
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => setConfirmOpen(true)}
                disabled={!canConfirm}
              >
                Upload to the watch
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
                disabled={syncBusy}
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

        {problems.length > 0 ? (
          <div className="notice notice-warning" role="alert">
            <div>
              {problems.map((problem) => (
                <div key={problem}>{problem}</div>
              ))}
            </div>
          </div>
        ) : null}
      </div>

      <UploadDialog
        open={confirmOpen && chosen !== null}
        onOpenChange={setConfirmOpen}
        uploads={pending}
        demoOn={demo.data?.enabled === true}
        syncBusy={syncBusy}
        experimental={experimental}
        modelName={modelName}
        blockedReason={blockedReason}
        onConfirm={confirmUpload}
      />
    </Panel>
  );
}
