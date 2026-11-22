/**
 * Music: what the watch stores, not the phone's library.
 *
 * The screen is read-only: it prints the capabilities the watch advertises, the playlists with
 * their track counts, and the tracks themselves. When the music area has never been read, the empty
 * state offers the sync instead of pretending the watch is empty.
 */

import { useQuery } from "@tanstack/react-query";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { formatFixed, formatInt, formatRelative } from "../data/format";
import { keys } from "../lib/keys";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  Pill,
  Stat,
} from "../components/ui";

/** Free space in KB as a short `4.2 MB` or `820 KB` label. */
function formatSpace(kilobytes: number | null): string {
  if (kilobytes === null) return "Not reported";
  if (kilobytes < 1_024) return `${formatInt(kilobytes)} KB`;
  return `${formatFixed(kilobytes / 1_024, 1)} MB`;
}

export default function Music() {
  const { openSync } = useAppActions();
  const music = useQuery({ queryKey: keys.music, queryFn: () => dataSource.music() });
  const now = dataSource.now();

  if (music.isPending) {
    return (
      <>
        <PageHeader title="Music" subtitle="Reading the music stored on the watch." />
        <Panel title="Stored music">
          <LoadingBlock rows={6} />
        </Panel>
        <div className="section">
          <Panel title="Tracks">
            <LoadingRows rows={5} label="Loading tracks" />
          </Panel>
        </div>
      </>
    );
  }

  if (music.isError) {
    return (
      <>
        <PageHeader title="Music" subtitle="The watch's music list did not answer." />
        <ErrorBlock message={errorMessage(music.error)} onRetry={() => void music.refetch()} />
      </>
    );
  }

  const library = music.data;

  if (!library.synced) {
    return (
      <>
        <PageHeader
          title="Music"
          subtitle="The music stored on the watch, not the phone's library."
          freshness={<span className="freshness">Not read yet</span>}
        />
        <Panel title="Stored music">
          <EmptyState
            title="Music has not been read"
            action={
              <button type="button" className="btn btn-sm" onClick={() => openSync(["music"])}>
                Sync music
              </button>
            }
          >
            The watch's music area has not been synced in this store. Syncing reads the capabilities,
            playlists and track list; it changes nothing on the watch.
          </EmptyState>
        </Panel>
      </>
    );
  }

  const trackCount = library.tracks.length;

  return (
    <>
      <PageHeader
        title="Music"
        subtitle={`${formatInt(trackCount)} ${trackCount === 1 ? "track" : "tracks"} · ${formatInt(
          library.playlists.length,
        )} ${library.playlists.length === 1 ? "playlist" : "playlists"} on the watch.`}
        freshness={<span className="freshness">Read {formatRelative(library.readAt, now)}</span>}
      />

      <div className="row cols-2-1">
        <Panel title="Storage and formats" note="What the watch says it accepts.">
          <div className="stat-row">
            <Stat
              label="Tracks"
              value={formatInt(trackCount)}
              sub={library.maxTracks === null ? "Maximum not reported" : `of ${formatInt(library.maxTracks)} accepted`}
            />
            <Stat label="Playlists" value={formatInt(library.playlists.length)} sub="Stored lists" />
            <Stat label="Free space" value={formatSpace(library.availableSpaceKb)} sub="Reported by the watch" />
            <Stat label="Track pages" value={formatInt(library.frameCount)} sub="Announced frame count" />
          </div>
          <div className="inline" style={{ marginTop: 16 }}>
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

      <div className="section">
        <Panel title="Tracks" note="Titles and file names exactly as the watch reports them.">
          {trackCount === 0 ? (
            <EmptyState title="No tracks on the watch">
              The watch's music area answered, and it stores nothing. A playlist can still exist
              without tracks.
            </EmptyState>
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
          <div className="table-foot">
            <span>This is the watch's own storage; the phone's library is never read.</span>
            <span>{formatInt(library.frameCount)} pages announced</span>
          </div>
        </Panel>
      </div>
    </>
  );
}
