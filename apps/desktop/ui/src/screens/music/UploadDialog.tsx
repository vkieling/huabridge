/**
 * The confirmation dialog for a batch of uploads.
 *
 * Files sends one item; a provider can send a checked batch. The dialog is the only place that turns
 * the `confirmed` flag on, and it names every item in the order the queue will send them, so one
 * confirmation covers exactly what is queued. Closing or cancelling it sends nothing.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../components/icons";
import { formatBytes, formatDuration, formatInt } from "../../data/format";
import {
  EXPERIMENTAL_DETAIL,
  experimentalWarning,
} from "../../lib/model-support";
import { estimateTransferSeconds } from "../../lib/music-sources";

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
  experimental = false,
  modelName = "This watch",
  blockedReason = null,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  uploads: PendingUpload[];
  demoOn: boolean;
  syncBusy: boolean;
  /** The connected model is experimental and needs the extra confirmation. */
  experimental?: boolean;
  /** The model name the experimental warning names. */
  modelName?: string;
  /**
   * Why live writes are off on this build, from the app info. Demo mode never sets it, and the
   * backend refuses the same write with this sentence if a caller misses the gate.
   */
  blockedReason?: string | null;
  onConfirm: () => void;
}) {
  const total = uploads.reduce((sum, upload) => sum + upload.bytes, 0);
  const estimate = estimateTransferSeconds(total);
  const single = uploads.length === 1 ? uploads[0] : null;
  const count = uploads.length === 1 ? "1 track" : `${formatInt(uploads.length)} tracks`;

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="music-upload-confirm-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">Upload to watch?</Dialog.Title>
              <Dialog.Description id="music-upload-confirm-sub" className="dialog-sub upload-confirm-name">
                {single ? single.fileName : count}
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
              <span title={`${formatInt(total)} bytes`}>{formatBytes(total)}</span> · about{" "}
              {formatDuration(estimate)}
            </p>
            {uploads.length > 1 ? (
              <ol className="upload-confirm-list">
                {uploads.map((upload, index) => (
                  <li key={`${upload.fileName}-${index}`}>{upload.fileName}</li>
                ))}
              </ol>
            ) : null}
            {experimental ? (
              <div className="notice notice-warning" role="status">
                <div>{experimentalWarning(modelName)}</div>
                <div className="note-text" style={{ marginTop: 6 }}>
                  {EXPERIMENTAL_DETAIL}
                </div>
              </div>
            ) : null}
            {demoOn ? (
              <div className="notice notice-accent" role="status">
                <div>Demo mode sends this to the simulator, not a real watch.</div>
              </div>
            ) : null}
            {blockedReason !== null ? (
              <div className="notice notice-warning" role="status">
                <div>{blockedReason}</div>
              </div>
            ) : null}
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
                disabled={syncBusy || uploads.length === 0 || blockedReason !== null}
              >
                Upload
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
