/**
 * The "On watch" tab: what the watch says it stores, and the way to delete from it.
 *
 * This is the original Music screen body without the page header and the upload panel. It keeps every
 * honest state: a not-yet-read library, a skipped area, a local reload failure and a failed watch
 * read each have their own copy, and only a successful read may call the watch empty.
 *
 * Deleting is a write, so selection is disabled unless the snapshot came from a successful read and
 * is complete: a partial or stale list must never be the basis of a delete. The confirmation
 * dialog is the only place `confirmed` becomes true, one command sends every checked song and
 * playlist, and the screen removes the acknowledged rows from the cached list afterwards without
 * opening a second connection (`docs/desktop-music.md`, "On watch management").
 */

import { useEffect, useRef, useState } from "react";

import { useAppActions } from "../../app-context";
import { StalePairingNotice } from "../../components/StalePairingNotice";
import { EmptyState, Panel, Pill, Stat } from "../../components/ui";
import { dataSource, errorMessage } from "../../data";
import { formatFixed, formatInt } from "../../data/format";
import type {
  MusicDeleteResult,
  MusicLibrary,
  MusicPlaylistInfo,
  MusicTrackInfo,
} from "../../data/types";
import { setMusicManageBusy } from "../../lib/music-manage";
import { isStalePairingMessage } from "../../lib/stale-pairing";
import MusicDeleteDialog from "./MusicDeleteDialog";

/** Free space in MB (the `25/04` tag `02` unit) as a short `4.1 GB` or `820 MB` label. */
export function formatSpace(megabytes: number | null): string {
  if (megabytes === null) return "Not reported";
  if (megabytes < 1_024) return `${formatInt(megabytes)} MB`;
  return `${formatFixed(megabytes / 1_024, 1)} GB`;
}

/** A checkbox that can render the mixed state of a partial table selection. */
function SelectAllCheckbox({
  checked,
  indeterminate,
  disabled,
  label,
  onChange,
}: {
  checked: boolean;
  indeterminate: boolean;
  disabled: boolean;
  label: string;
  onChange: (checked: boolean) => void;
}) {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (ref.current !== null) ref.current.indeterminate = indeterminate;
  }, [indeterminate]);
  return (
    <input
      ref={ref}
      type="checkbox"
      className="row-check"
      checked={checked}
      disabled={disabled}
      aria-label={label}
      onChange={(event) => onChange(event.target.checked)}
    />
  );
}

/** Adds or removes one id, preserving the list's order. */
function toggleId(ids: number[], id: number, checked: boolean): number[] {
  if (checked) return ids.includes(id) ? ids : [...ids, id];
  return ids.filter((current) => current !== id);
}

/** The selectable rows: a track without a watch id cannot be addressed by a delete. */
function selectableTracks(library: MusicLibrary): MusicTrackInfo[] {
  return library.tracks.filter((track) => track.index !== null);
}

function selectablePlaylists(library: MusicLibrary): MusicPlaylistInfo[] {
  return library.playlists.filter((playlist) => playlist.id !== null);
}

/**
 * The delete failure panel.
 *
 * The command boundary sends one message string; for a link the watch never answered it is
 * `UNREACHABLE_DELETE_NOTE` (`crates/huabridge-session/src/music_manage.rs`), which names Huawei
 * Health, says nothing was deleted and that no retry happens. This panel shows it unchanged
 * rather than a raw helper timeout.
 */
export function DeleteFailureNotice({ message }: { message: string }) {
  return (
    <div className="notice notice-warning" role="alert" style={{ marginTop: 8 }}>
      <div>{message}</div>
    </div>
  );
}

export default function MusicLibrary({
  library,
  watchReadSkipped,
  localReadError,
  lastReadFailed,
  lastReadMessage,
  lastReadOk,
  incomplete,
  staleKind,
  demoOn,
  experimental,
  modelName,
  blockedReason = null,
  onDeleted,
}: {
  library: MusicLibrary;
  watchReadSkipped: boolean;
  localReadError: boolean;
  lastReadFailed: boolean;
  lastReadMessage: string | null;
  lastReadOk: boolean;
  incomplete: boolean;
  /** Why the snapshot is newer than the last read: a local upload or a local delete. */
  staleKind: "upload" | "delete" | null;
  demoOn: boolean;
  /** The connected model is experimental; the delete dialog shows the warning. */
  experimental: boolean;
  /** The connected model's display name for the experimental warning. */
  modelName: string;
  /** Why live writes are off on this build; the delete control and dialog are disabled on it. */
  blockedReason?: string | null;
  /** Removes the acknowledged rows from the screen's cached snapshot and marks it changed. */
  onDeleted: (result: MusicDeleteResult) => void;
}) {
  const { syncBusy, uploadBusy, manageBusy } = useAppActions();
  const [selectedTrackIds, setSelectedTrackIds] = useState<number[]>([]);
  const [selectedPlaylistIds, setSelectedPlaylistIds] = useState<number[]>([]);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);

  const trackCount = library.tracks.length;
  const uploadUnreflected = staleKind === "upload";
  const deleteUnreflected = staleKind === "delete";
  const tracks = selectableTracks(library);
  const playlists = selectablePlaylists(library);
  // A row that disappeared from a newer snapshot drops out of the effective selection; the raw
  // arrays are harmless and are cleared after a delete.
  const activeTrackIds = selectedTrackIds.filter((id) =>
    tracks.some((track) => track.index === id),
  );
  const activePlaylistIds = selectedPlaylistIds.filter((id) =>
    playlists.some((playlist) => playlist.id === id),
  );
  const selectionCount = activeTrackIds.length + activePlaylistIds.length;
  const busy = deleting || manageBusy || syncBusy || uploadBusy;
  // A failed or partial read cannot be the basis of a delete: the user would act on a list that is
  // not the watch's whole library.
  const selectionAvailable = lastReadOk && !incomplete && !watchReadSkipped && !localReadError;

  const selectedTracks = tracks.filter((track) => activeTrackIds.includes(track.index ?? -1));
  const selectedPlaylists = playlists.filter((playlist) =>
    activePlaylistIds.includes(playlist.id ?? -1),
  );

  if (!library.synced) {
    return (
      <div className="section">
        <Panel title="Stored music">
          {watchReadSkipped ? (
            <EmptyState title="Music is not supported on this watch">
              This watch does not advertise music storage, so the last sync skipped the music area
              and there is no list to read. Repeating Sync now will not change that.
            </EmptyState>
          ) : localReadError ? (
            <EmptyState title="The saved music list could not be reloaded">
              {lastReadMessage ?? "This computer could not load the saved music list."}{" "}
              {lastReadOk
                ? "The watch's last music read succeeded; only reloading the local snapshot failed."
                : "This computer could not reload the list after the last sync."}{" "}
              Nothing was stored, so the list is unknown rather than empty.
            </EmptyState>
          ) : lastReadFailed ? (
            <EmptyState title="The music read failed">
              {lastReadMessage ?? "The watch's music area did not answer."} Nothing was stored, so
              the list is unknown rather than empty. Use Sync now in the top bar to try again;
              reading it changes nothing on the watch.
            </EmptyState>
          ) : (
            <EmptyState title="Music has not been read">
              The watch's music area has not been synced in this store. A sync reads the areas in
              your selection, including music when Music is selected; it changes nothing on the
              watch.
            </EmptyState>
          )}
        </Panel>
      </div>
    );
  }

  async function confirmDelete() {
    if (selectionCount === 0) return;
    setDeleting(true);
    setMusicManageBusy(true);
    setError(null);
    setNotice(null);
    try {
      const result = await dataSource.deleteMusic({
        trackIds: activeTrackIds,
        playlistIds: activePlaylistIds,
        confirmed: true,
        experimentalConfirmed: true,
      });
      onDeleted(result);
      setSelectedTrackIds([]);
      setSelectedPlaylistIds([]);
      setDialogOpen(false);
      const songs = result.trackIds.length;
      const lists = result.playlistIds.length;
      const parts = [
        songs === 0 ? null : `${formatInt(songs)} ${songs === 1 ? "song" : "songs"}`,
        lists === 0 ? null : `${formatInt(lists)} ${lists === 1 ? "playlist" : "playlists"}`,
      ].filter((part): part is string => part !== null);
      setNotice(
        `Deleted ${parts.join(" and ")} from the watch. This list was updated locally; use Sync now to read the watch again.`,
      );
    } catch (failure) {
      // The list stays as it was: the next successful read is the authority on what changed.
      setError(errorMessage(failure));
    } finally {
      setDeleting(false);
      setMusicManageBusy(false);
    }
  }

  const allTracksSelected =
    tracks.length > 0 && tracks.every((track) => selectedTrackIds.includes(track.index ?? -1));
  const allPlaylistsSelected =
    playlists.length > 0 &&
    playlists.every((playlist) => selectedPlaylistIds.includes(playlist.id ?? -1));
  const stalePairing = error !== null && isStalePairingMessage(error);

  return (
    <>
      <div className="section">
        <div className="row cols-2-1">
          <Panel title="Storage and formats" note="What the watch says it accepts.">
            <div className="stack">
              <div className="row cols-3">
                <Stat
                  area="music"
                  label="Tracks"
                  value={formatInt(trackCount)}
                  sub={
                    library.maxTracks === null
                      ? "Maximum not reported"
                      : `of ${formatInt(library.maxTracks)} accepted`
                  }
                />
                <Stat
                  area="music"
                  label="Playlists"
                  value={formatInt(library.playlists.length)}
                  sub="Stored lists"
                />
                <Stat
                  area="music"
                  label="Free space"
                  value={formatSpace(library.availableSpaceMb)}
                  sub="Reported by the watch"
                />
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

          <Panel
            title="Playlists"
            note={`${formatInt(library.playlists.length)} reported`}
            actions={
              playlists.length > 0 ? (
                <SelectAllCheckbox
                  checked={allPlaylistsSelected}
                  indeterminate={selectedPlaylistIds.length > 0 && !allPlaylistsSelected}
                  disabled={!selectionAvailable}
                  label="Select all playlists"
                  onChange={(checked) =>
                    setSelectedPlaylistIds(
                      checked ? playlists.map((playlist) => playlist.id ?? -1) : [],
                    )
                  }
                />
              ) : null
            }
          >
            {library.playlists.length === 0 ? (
              <EmptyState title="No playlists">The watch reports no stored playlist.</EmptyState>
            ) : (
              <div className="stack-sm">
                {library.playlists.map((playlist, index) => {
                  const id = playlist.id;
                  return (
                    <label
                      className="select-row music-playlist-row"
                      key={`${playlist.name}-${id ?? index}`}
                    >
                      <input
                        type="checkbox"
                        className="row-check"
                        checked={id !== null && selectedPlaylistIds.includes(id)}
                        disabled={!selectionAvailable || id === null}
                        aria-label={`Select playlist ${playlist.name}`}
                        onChange={(event) => {
                          if (id === null) return;
                          setSelectedPlaylistIds((current) =>
                            toggleId(current, id, event.target.checked),
                          );
                        }}
                      />
                      <span className="select-row-main">
                        <span className="list-title">{playlist.name}</span>
                        <span className="list-sub">
                          {formatInt(playlist.tracks)} {playlist.tracks === 1 ? "track" : "tracks"}
                          {id === null ? " · no id, cannot be deleted" : ""}
                        </span>
                      </span>
                    </label>
                  );
                })}
              </div>
            )}
          </Panel>
        </div>
      </div>

      <div className="section">
        <div className="spread music-selection-bar">
          <div className="inline">
            <span className="small muted" role="status" aria-live="polite">
              {deleting
                ? `Deleting ${formatInt(selectionCount)} ${selectionCount === 1 ? "item" : "items"}…`
                : selectionCount === 0
                  ? "Select tracks or playlists to delete."
                  : `${formatInt(selectionCount)} selected`}
            </span>
            {!selectionAvailable ? (
              <span className="small muted">
                Selection is unavailable until the watch's music list has been read successfully.
              </span>
            ) : null}
          </div>
          <button
            type="button"
            className="btn btn-danger btn-sm"
            onClick={() => {
              setError(null);
              setNotice(null);
              setDialogOpen(true);
            }}
            disabled={
              selectionCount === 0 || busy || !selectionAvailable || blockedReason !== null
            }
          >
            Delete selected…
          </button>
        </div>
        {blockedReason !== null ? (
          <div className="notice notice-warning" role="status" style={{ marginTop: 8 }}>
            <div>{blockedReason}</div>
          </div>
        ) : null}
        {notice !== null ? (
          <div className="notice notice-accent" role="status" style={{ marginTop: 8 }}>
            <div>{notice}</div>
          </div>
        ) : null}
        {error !== null ? (
          stalePairing ? (
            <div style={{ marginTop: 8 }}>
              <StalePairingNotice />
            </div>
          ) : (
            <DeleteFailureNotice message={error} />
          )
        ) : null}
        {deleteUnreflected && notice === null ? (
          <div className="notice notice-warning" role="status" style={{ marginTop: 8 }}>
            <div>
              This list reflects your last delete locally. Use Sync now in the top bar to read the
              watch again; nothing was opened after the delete.
            </div>
          </div>
        ) : null}
      </div>

      <div className="section">
        <Panel
          title="Tracks"
          note="Titles and file names exactly as the watch reports them."
          actions={
            tracks.length > 0 ? (
              <SelectAllCheckbox
                checked={allTracksSelected}
                indeterminate={selectedTrackIds.length > 0 && !allTracksSelected}
                disabled={!selectionAvailable}
                label="Select all tracks"
                onChange={(checked) =>
                  setSelectedTrackIds(checked ? tracks.map((track) => track.index ?? -1) : [])
                }
              />
            ) : null
          }
        >
          {uploadUnreflected && trackCount > 0 ? (
            <div className="notice notice-warning" role="status" style={{ marginBottom: 12 }}>
              <div>
                This list predates the last upload, so the new track is not in it yet. Use Sync now
                in the top bar to read the watch again.
              </div>
            </div>
          ) : null}
          {trackCount === 0 ? (
            uploadUnreflected ? (
              <EmptyState title="No tracks in this snapshot yet">
                The snapshot predates your upload, so it cannot list the new track. Use Sync now in
                the top bar to read the track list again; the upload itself already finished.
              </EmptyState>
            ) : incomplete ? (
              <EmptyState title="Showing part of the library">
                The watch listed more track pages than this build reads, so it cannot say the watch
                is empty. The pages that were read held no tracks.
              </EmptyState>
            ) : watchReadSkipped ? (
              <EmptyState title="No tracks in the saved snapshot">
                This watch does not advertise music storage, so the last sync skipped the music
                area. Repeating Sync now will not change the saved snapshot.
              </EmptyState>
            ) : lastReadFailed ? (
              <EmptyState title="No tracks in the saved snapshot">
                {localReadError
                  ? "The watch's last music read succeeded, but this computer could not reload the saved list. It cannot call the watch empty."
                  : "The last music read failed, so this saved list cannot call the watch empty. Use Sync now in the top bar to read the watch again."}
              </EmptyState>
            ) : lastReadOk ? (
              <EmptyState title="No tracks on the watch">
                The last successful read found none. A playlist can still exist without tracks.
              </EmptyState>
            ) : (
              <EmptyState title="No tracks in this snapshot">
                No successful music read is recorded for this snapshot, so it cannot call the watch
                empty. Use Sync now in the top bar to check.
              </EmptyState>
            )
          ) : (
            <div className="table-wrap">
              <table className="table table-selectable">
                <caption className="sr-only">Stored tracks</caption>
                <thead>
                  <tr>
                    <th scope="col" className="check">
                      <span className="sr-only">Select</span>
                    </th>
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
                  {library.tracks.map((track, index) => {
                    const id = track.index;
                    const selectable = selectionAvailable && id !== null;
                    const selected = id !== null && selectedTrackIds.includes(id);
                    return (
                      <tr
                        key={`${track.file}-${index}`}
                        data-selectable={selectable ? "true" : "false"}
                        data-selected={selected ? "true" : undefined}
                        onClick={
                          selectable
                            ? (event) => {
                                // The checkbox owns its own click; a row click must not toggle it a
                                // second time.
                                if (
                                  event.target instanceof Element &&
                                  event.target.closest("input") !== null
                                ) {
                                  return;
                                }
                                // Dragging across the File column to copy it ends in a click on the
                                // row; a text selection inside this row means the user was
                                // selecting text, not the track.
                                const selection = window.getSelection();
                                if (
                                  selection !== null &&
                                  !selection.isCollapsed &&
                                  selection.anchorNode !== null &&
                                  event.currentTarget.contains(selection.anchorNode)
                                ) {
                                  return;
                                }
                                setSelectedTrackIds((current) =>
                                  toggleId(current, id, !current.includes(id)),
                                );
                              }
                            : undefined
                        }
                      >
                        <td className="check">
                          <input
                            type="checkbox"
                            className="row-check"
                            checked={selected}
                            disabled={!selectable}
                            aria-label={`Select track ${track.title || track.file || index + 1}`}
                            onChange={(event) => {
                              if (id === null) return;
                              setSelectedTrackIds((current) =>
                                toggleId(current, id, event.target.checked),
                              );
                            }}
                          />
                        </td>
                        <td className="num">{track.index ?? index + 1}</td>
                        <td className="identity">{track.title || "Untitled"}</td>
                        <td className="muted">{track.artist || "Unknown artist"}</td>
                        <td className="grow mono">{track.file || "—"}</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Panel>
      </div>

      <MusicDeleteDialog
        open={dialogOpen}
        onOpenChange={setDialogOpen}
        tracks={selectedTracks}
        playlists={selectedPlaylists}
        demoOn={demoOn}
        busy={deleting}
        error={error}
        stalePairing={stalePairing}
        experimental={experimental}
        modelName={modelName}
        blockedReason={blockedReason}
        onConfirm={() => void confirmDelete()}
      />
    </>
  );
}
