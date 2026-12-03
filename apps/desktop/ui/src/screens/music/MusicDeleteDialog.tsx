/**
 * The confirmation dialog for deleting songs and playlists from the watch.
 *
 * It is the only place that turns `confirmed` on. Like `UploadDialog`, it lists exactly what the
 * command will do, so one confirmation covers the checked rows and cancelling sends nothing. The
 * copy is explicit that the watch connection takes a moment, that a deleted playlist keeps its
 * songs (operation `1` removes only the playlist) and that a track delete cannot be
 * undone.
 */

import * as Dialog from "@radix-ui/react-dialog";

import { IconClose } from "../../components/icons";
import type { MusicPlaylistInfo, MusicTrackInfo } from "../../data/types";
import { EXPERIMENTAL_DETAIL, experimentalWarning } from "../../lib/model-support";

export default function MusicDeleteDialog({
  open,
  onOpenChange,
  tracks,
  playlists,
  demoOn,
  busy,
  error,
  stalePairing,
  experimental = false,
  modelName = "This watch",
  blockedReason = null,
  onConfirm,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  tracks: MusicTrackInfo[];
  playlists: MusicPlaylistInfo[];
  demoOn: boolean;
  busy: boolean;
  error: string | null;
  stalePairing: boolean;
  /** The connected model is experimental and needs the extra confirmation. */
  experimental?: boolean;
  /** The model name the experimental warning names. */
  modelName?: string;
  /** Why live writes are off on this build; demo mode never sets it. */
  blockedReason?: string | null;
  onConfirm: () => void;
}) {
  const itemCount = tracks.length + playlists.length;
  const label = itemCount === 1 ? "1 item" : `${itemCount} items`;

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="music-delete-confirm-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">This deletes from your watch.</Dialog.Title>
              <Dialog.Description id="music-delete-confirm-sub" className="dialog-sub">
                Delete {label}?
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
              The watch removes the files and playlists for good; this cannot be undone. The watch
              connection takes a moment, and the watch must be in range.
              {playlists.length > 0
                ? " Deleting a playlist keeps its songs on the watch."
                : ""}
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
            <ul className="stack-sm queue-confirm-list">
              {tracks.map((track, index) => (
                <li key={`track-${track.index ?? "none"}-${index}`}>
                  <div className="list-title">{track.title || track.file || "Untitled"}</div>
                  <div className="list-sub">
                    Track{track.artist ? ` · ${track.artist}` : ""}
                    {track.file ? ` · ${track.file}` : ""}
                  </div>
                </li>
              ))}
              {playlists.map((playlist, index) => (
                <li key={`playlist-${playlist.id ?? "none"}-${index}`}>
                  <div className="list-title">{playlist.name}</div>
                  <div className="list-sub">
                    Playlist · {playlist.tracks}{" "}
                    {playlist.tracks === 1 ? "track" : "tracks"} stays on the watch
                  </div>
                </li>
              ))}
            </ul>
            {error !== null ? (
              <div className="notice notice-warning" role="alert">
                <div>{error}</div>
              </div>
            ) : null}
            {blockedReason !== null ? (
              <div className="notice notice-warning" role="status">
                <div>{blockedReason}</div>
              </div>
            ) : null}
            {stalePairing ? (
              <div className="notice notice-warning" role="alert">
                <div>
                  The watch no longer accepts the saved pairing from this computer. Pair again before
                  trying another delete.
                </div>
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
                disabled={busy || itemCount === 0 || stalePairing || blockedReason !== null}
              >
                {busy ? "Deleting…" : `Delete ${label}`}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
