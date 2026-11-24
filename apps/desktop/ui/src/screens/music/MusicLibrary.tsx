/**
 * The "On watch" tab: what the watch says it stores.
 *
 * This is the original Music screen body without the page header and the upload panel. It keeps every
 * honest state: a not-yet-read library, a skipped area, a local reload failure and a failed watch
 * read each have their own copy, and only a successful read may call the watch empty.
 */

import { EmptyState, Panel, Pill, Stat } from "../../components/ui";
import { formatFixed, formatInt } from "../../data/format";
import type { MusicLibrary } from "../../data/types";

/** Free space in MB (the `25/04` tag `02` unit) as a short `4.1 GB` or `820 MB` label. */
export function formatSpace(megabytes: number | null): string {
  if (megabytes === null) return "Not reported";
  if (megabytes < 1_024) return `${formatInt(megabytes)} MB`;
  return `${formatFixed(megabytes / 1_024, 1)} GB`;
}

export default function MusicLibrary({
  library,
  watchReadSkipped,
  localReadError,
  lastReadFailed,
  lastReadMessage,
  lastReadOk,
  incomplete,
  uploadUnreflected,
}: {
  library: MusicLibrary;
  watchReadSkipped: boolean;
  localReadError: boolean;
  lastReadFailed: boolean;
  lastReadMessage: string | null;
  lastReadOk: boolean;
  incomplete: boolean;
  uploadUnreflected: boolean;
}) {
  const trackCount = library.tracks.length;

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
              {lastReadMessage ?? "This Mac could not load the saved music list."}{" "}
              {lastReadOk
                ? "The watch's last music read succeeded; only reloading the local snapshot failed."
                : "This Mac could not reload the list after the last sync."}{" "}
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
              The watch's music area has not been synced in this store. Sync now reads the
              capabilities, playlists and track list along with the other standard areas; it
              changes nothing on the watch.
            </EmptyState>
          )}
        </Panel>
      </div>
    );
  }

  return (
    <>
      <div className="section">
        <div className="row cols-2-1">
          <Panel title="Storage and formats" note="What the watch says it accepts.">
            <div className="stack">
              <div className="row cols-3">
                <Stat
                  label="Tracks"
                  value={formatInt(trackCount)}
                  sub={
                    library.maxTracks === null
                      ? "Maximum not reported"
                      : `of ${formatInt(library.maxTracks)} accepted`
                  }
                />
                <Stat label="Playlists" value={formatInt(library.playlists.length)} sub="Stored lists" />
                <Stat label="Free space" value={formatSpace(library.availableSpaceMb)} sub="Reported by the watch" />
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

          <Panel title="Playlists" note={`${formatInt(library.playlists.length)} reported`}>
            {library.playlists.length === 0 ? (
              <EmptyState title="No playlists">The watch reports no stored playlist.</EmptyState>
            ) : (
              <div className="stack-sm">
                {library.playlists.map((playlist, index) => (
                  <div className="spread" key={`${playlist.name}-${index}`}>
                    <span className="list-title">{playlist.name}</span>
                    <span className="small muted">
                      {formatInt(playlist.tracks)} {playlist.tracks === 1 ? "track" : "tracks"}
                    </span>
                  </div>
                ))}
              </div>
            )}
          </Panel>
        </div>
      </div>

      <div className="section">
        <Panel title="Tracks" note="Titles and file names exactly as the watch reports them.">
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
                  ? "The watch's last music read succeeded, but this Mac could not reload the saved list. It cannot call the watch empty."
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
              <table className="table">
                <caption className="sr-only">Stored tracks</caption>
                <thead>
                  <tr>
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
                  {library.tracks.map((track, index) => (
                    <tr key={`${track.file}-${index}`}>
                      <td className="num">{track.index ?? index + 1}</td>
                      <td className="identity">{track.title || "Untitled"}</td>
                      <td className="muted">{track.artist || "Unknown artist"}</td>
                      <td className="grow mono">{track.file || "—"}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </Panel>
      </div>
    </>
  );
}
