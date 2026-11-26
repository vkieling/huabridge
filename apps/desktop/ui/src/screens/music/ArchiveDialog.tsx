/**
 * The confirmation dialog for archiving Pocket Casts episodes.
 *
 * Archiving is a Pocket Casts account change, not a watch operation: the episodes leave Up Next and
 * smart playlists but the enclosures stay on the phone. This dialog is the only place that starts
 * it, and the caller offers Undo afterwards.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../components/icons";

export default function ArchiveDialog({
  open,
  onOpenChange,
  count,
  busy,
  error,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  count: number;
  busy: boolean;
  error: string | null;
  onConfirm: () => void;
}) {
  const label = count === 1 ? "1 episode" : `${count} episodes`;

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="provider-archive-confirm-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">Archive episodes in Pocket Casts?</Dialog.Title>
              <Dialog.Description id="provider-archive-confirm-sub" className="dialog-sub">
                Archive {label} in Pocket Casts? They leave Up Next and smart playlists.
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
              This changes your Pocket Casts account, not the watch. Nothing is deleted from the
              publisher, and you can undo it from the notice that follows.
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
                className="btn btn-primary"
                onClick={onConfirm}
                disabled={busy || count === 0}
              >
                {busy ? "Archiving…" : `Archive ${label}`}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
