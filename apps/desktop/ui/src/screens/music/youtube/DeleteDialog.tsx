/**
 * The confirmation for deleting library files.
 *
 * It is the only place the delete button becomes destructive, and the copy is explicit that the
 * watch is untouched: a delete here removes the computer's copy, never the watch's stored track. One
 * confirmation covers exactly the checked rows; closing it deletes nothing.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../../components/icons";
import { formatBytes, formatInt } from "../../../data/format";
import type { LibraryTrack } from "../../../data/types";

/** The dialog's wording, kept pure so its count and reach can be tested without a portal. */
export function deleteConfirmCopy(count: number) {
  const label = count === 1 ? "1 track" : `${formatInt(count)} tracks`;
  return {
    title: "This deletes from this computer.",
    subtitle: `Delete ${label} from this computer?`,
    body: "The files are removed from this computer's library. Nothing on the watch changes, and a track already sent to the watch stays there. A failed deletion leaves the library unchanged.",
    confirmLabel: `Delete ${label}`,
  };
}

export default function LibraryDeleteDialog({
  open,
  onOpenChange,
  tracks,
  busy,
  error,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  tracks: LibraryTrack[];
  busy: boolean;
  error: string | null;
  onConfirm: () => void;
}) {
  const copy = deleteConfirmCopy(tracks.length);

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="youtube-delete-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">{copy.title}</Dialog.Title>
              <Dialog.Description id="youtube-delete-sub" className="dialog-sub">
                {copy.subtitle}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label="Close">
                <IconClose />
              </button>
            </Dialog.Close>
          </div>
          <div className="stack">
            <p className="note-text">{copy.body}</p>
            <ul className="stack-sm queue-confirm-list">
              {tracks.map((track) => (
                <li key={track.id}>
                  <div className="list-title">{track.title}</div>
                  <div className="list-sub">
                    {track.artist} ·{" "}
                    <span title={`${formatInt(track.sizeBytes)} bytes`}>
                      {formatBytes(track.sizeBytes)}
                    </span>
                    {track.playlistTitle === null ? "" : ` · ${track.playlistTitle}`}
                  </div>
                </li>
              ))}
            </ul>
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
                disabled={busy || tracks.length === 0}
              >
                {busy ? "Deleting…" : copy.confirmLabel}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
