/**
 * The confirmation dialog for one watchface change.
 *
 * Delete always asks here because it cannot be undone in the app. Activation starts from the row
 * without a dialog on a verified model; an experimental model asks here too, because its write
 * path is borrowed from the Watch Fit 4. A watch refusal is shown inside the dialog, so the user
 * keeps the face they selected while reading the error.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../components/icons";
import type { WatchfaceInfo, WatchfaceOperation } from "../../data/types";
import { EXPERIMENTAL_DETAIL, experimentalWarning } from "../../lib/model-support";

export default function WatchfaceManageDialog({
  open,
  onOpenChange,
  face,
  operation,
  demoOn,
  busy,
  error,
  experimental = false,
  modelName = "This watch",
  blockedReason = null,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  face: WatchfaceInfo | null;
  operation: WatchfaceOperation;
  demoOn: boolean;
  busy: boolean;
  error: string | null;
  /** The connected model is experimental; show the warning and make the user continue. */
  experimental?: boolean;
  /** The connected model's display name for the experimental warning. */
  modelName?: string;
  /** Why live writes are off on this build; demo mode never sets it. */
  blockedReason?: string | null;
  onConfirm: () => void;
}) {
  const label = face?.name || face?.fileName || "this face";
  const deleting = operation === "delete";
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="watchface-manage-confirm-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">
                {deleting ? "Delete this face from the watch?" : "Use this face on the watch?"}
              </Dialog.Title>
              <Dialog.Description id="watchface-manage-confirm-sub" className="dialog-sub">
                {deleting ? `Delete "${label}"?` : `Make "${label}" the active face?`}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label="Close">
                <IconClose />
              </button>
            </Dialog.Close>
          </div>
          <div className="stack">
            {face !== null ? (
              <div className="stack-sm">
                <div className="list-title">{face.name || face.fileName}</div>
                <div className="list-sub">
                  {face.fileName}
                  {face.version ? ` · version ${face.version}` : ""}
                </div>
              </div>
            ) : null}
            <p className="note-text">
              {deleting
                ? "The watch removes this face, and this cannot be undone here. To use it again, reinstall it with Huawei Health or another watchface installer. The watch connection takes a moment, and the watch must be in range."
                : "The watch switches to this face in one connection. The watch connection takes a moment, and the watch must be in range."}
              {demoOn ? " Demo mode changes the simulator, not a real watch." : ""}
            </p>
            {experimental ? (
              <div className="notice notice-warning" role="status">
                <div>{experimentalWarning(modelName)}</div>
                <div className="note-text" style={{ marginTop: 6 }}>
                  {EXPERIMENTAL_DETAIL}
                </div>
              </div>
            ) : null}
            {blockedReason !== null ? (
              <div className="notice notice-warning" role="status">
                <div>{blockedReason}</div>
              </div>
            ) : null}
            {error !== null ? (
              <div className="notice notice-warning" role="alert">
                <div>{error}</div>
              </div>
            ) : null}
            <div className="inline">
              <Dialog.Close asChild>
                <button type="button" className="btn" disabled={busy}>
                  Cancel
                </button>
              </Dialog.Close>
              <button
                type="button"
                className={deleting ? "btn btn-danger" : "btn btn-primary"}
                onClick={onConfirm}
                disabled={busy || face === null || blockedReason !== null}
              >
                {busy ? "Working…" : deleting ? "Delete face" : "Use this face"}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
