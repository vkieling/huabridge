/**
 * The confirmation dialog for activating or deleting one watchface.
 *
 * It is the only place that sets `confirmed` for the watchface command. The copy names the face and
 * the exact effect: an activation can be undone by switching back, a delete cannot be undone here
 * and needs Huawei Health (or another installer) to reinstall the face. A watch refusal is shown
 * inside the dialog, so the user keeps the face they selected while reading the error.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../components/icons";
import type { WatchfaceInfo, WatchfaceOperation } from "../../data/types";

export default function WatchfaceManageDialog({
  open,
  onOpenChange,
  face,
  operation,
  demoOn,
  busy,
  error,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  face: WatchfaceInfo | null;
  operation: WatchfaceOperation;
  demoOn: boolean;
  busy: boolean;
  error: string | null;
  onConfirm: () => void;
}) {
  const activate = operation === "activate";
  const label = face?.name || face?.fileName || "this face";
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="watchface-manage-confirm-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">
                {activate ? "Change the active face?" : "Delete this face from the watch?"}
              </Dialog.Title>
              <Dialog.Description id="watchface-manage-confirm-sub" className="dialog-sub">
                {activate ? `Set "${label}" as the active face?` : `Delete "${label}"?`}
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
              {activate
                ? "The watch switches to this face. The previous face stays installed, so you can switch back from this screen."
                : "The watch removes this face, and this cannot be undone here. To use it again, reinstall it with Huawei Health or another watchface installer."}{" "}
              The watch connection takes a moment, and the watch must be in range.
              {demoOn ? " Demo mode changes the simulator, not a real watch." : ""}
            </p>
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
                className={activate ? "btn" : "btn btn-danger"}
                onClick={onConfirm}
                disabled={busy || face === null}
              >
                {busy ? "Working…" : activate ? "Set as active" : "Delete face"}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
