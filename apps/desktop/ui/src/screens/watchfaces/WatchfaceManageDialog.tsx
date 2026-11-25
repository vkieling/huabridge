/**
 * The confirmation dialog for deleting one watchface.
 *
 * Activation is one explicit user action and starts from the row; only Delete asks here. The copy
 * names the face and says the delete cannot be undone in the app and needs Huawei Health (or
 * another installer) to reinstall it. A watch refusal is shown inside the dialog, so the user
 * keeps the face they selected while reading the error.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../components/icons";
import type { WatchfaceInfo } from "../../data/types";

export default function WatchfaceManageDialog({
  open,
  onOpenChange,
  face,
  demoOn,
  busy,
  error,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  face: WatchfaceInfo | null;
  demoOn: boolean;
  busy: boolean;
  error: string | null;
  onConfirm: () => void;
}) {
  const label = face?.name || face?.fileName || "this face";
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="watchface-manage-confirm-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">
                Delete this face from the watch?
              </Dialog.Title>
              <Dialog.Description id="watchface-manage-confirm-sub" className="dialog-sub">
                {`Delete "${label}"?`}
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
              The watch removes this face, and this cannot be undone here. To use it again,
              reinstall it with Huawei Health or another watchface installer. The watch connection
              takes a moment, and the watch must be in range.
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
                className="btn btn-danger"
                onClick={onConfirm}
                disabled={busy || face === null}
              >
                {busy ? "Working…" : "Delete face"}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
