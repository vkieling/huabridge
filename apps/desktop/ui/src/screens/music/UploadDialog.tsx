/**
 * The confirmation dialog for a batch of uploads.
 *
 * Files sends one item; a provider can send a checked batch. The dialog is the only place that turns
 * the `confirmed` flag on, and it lists every item, so one confirmation covers exactly what is
 * queued. Closing or cancelling it sends nothing.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../components/icons";
import { formatBytes, formatDuration, formatInt } from "../../data/format";
import { MUSIC_UPLOAD_BYTES_PER_SECOND, estimateTransferSeconds } from "../../lib/music-sources";

/** One item the dialog describes and the caller will queue on confirmation. */
export interface PendingUpload {
  fileName: string;
  title: string;
  artist: string;
  bytes: number;
}

export default function UploadDialog({
  open,
  onOpenChange,
  uploads,
  demoOn,
  syncBusy,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  uploads: PendingUpload[];
  demoOn: boolean;
  syncBusy: boolean;
  onConfirm: () => void;
}) {
  const total = uploads.reduce((sum, upload) => sum + upload.bytes, 0);
  const estimate = estimateTransferSeconds(total);
  const rate = Math.round(MUSIC_UPLOAD_BYTES_PER_SECOND / 1024);
  const single = uploads.length === 1 ? uploads[0] : null;

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="music-upload-confirm-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">This writes to your watch.</Dialog.Title>
              <Dialog.Description id="music-upload-confirm-sub" className="dialog-sub">
                {single ? `Upload ${single.fileName}?` : `Upload ${uploads.length} tracks?`}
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
              {uploads.length === 1
                ? "The file is sent to the watch's music storage."
                : `The files are sent one at a time, in this order, each on its own Bluetooth connection.`}{" "}
              Nothing is added to a playlist and nothing already stored is replaced.
              {demoOn
                ? " Demo mode sends them to the simulator, not to a real watch."
                : " The watch must be connected over Bluetooth."}
            </p>
            <ul className="stack-sm queue-confirm-list">
              {uploads.map((upload, index) => (
                <li key={`${upload.fileName}-${index}`}>
                  <div className="list-title">{upload.fileName}</div>
                  <div className="list-sub">
                    {upload.title} · {upload.artist} ·{" "}
                    <span title={`${formatInt(upload.bytes)} bytes`}>{formatBytes(upload.bytes)}</span>
                  </div>
                </li>
              ))}
            </ul>
            <p className="note-text">
              About {formatDuration(estimate)} to transfer{" "}
              <span title={`${formatInt(total)} bytes`}>{formatBytes(total)}</span> at {rate} KB/s,
              excluding setup. A dropped connection is not retried automatically.
            </p>
            {syncBusy ? (
              <div className="notice notice-warning" role="status">
                <div>Another watch operation is running. Wait for it to finish before uploading.</div>
              </div>
            ) : null}
            <div className="inline">
              <Dialog.Close asChild>
                <button type="button" className="btn">
                  Cancel
                </button>
              </Dialog.Close>
              <button
                type="button"
                className="btn btn-primary"
                onClick={onConfirm}
                disabled={syncBusy || uploads.length === 0}
              >
                {single ? `Upload ${single.fileName}` : `Upload ${uploads.length} tracks`}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
