/**
 * "On this computer": the app-local YouTube library.
 *
 * It is deliberately independent of the tools and the notice: uploading a file that is already
 * downloaded needs neither `yt-dlp` nor a network request. Selection drives two actions with
 * different reach — a delete changes only this computer, while Send to watch goes through the ordinary
 * confirmation dialog and transfer queue. Rows show the same watch-fit reasons as a playlist row.
 */

import { useEffect, useRef } from "react";

import { EmptyState, ErrorBlock, LoadingRows, Pill } from "../../../components/ui";
import { formatBytes, formatDuration, formatInt } from "../../../data/format";
import type { LibrarySummary, LibraryTrack, MusicLibrary } from "../../../data/types";
import { estimateTransferSeconds } from "../../../lib/music-sources";
import { MusicTabIcon } from "../MusicTabIcon";
import { RowThumbnail } from "../RowThumbnail";
import { sourceTab } from "../sources";
import { libraryTrackFit } from "./logic";

function sourceLabel(track: LibraryTrack): string {
  if (track.source === "spotify") return "Spotify → YouTube";
  return track.source === "youtubeMusic" ? "YouTube Music" : "YouTube";
}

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

export default function LibrarySection({
  summary,
  library,
  pending,
  error,
  onRetry,
  busy,
  busyReason,
  unsupported,
  selectedIds,
  onToggle,
  onToggleAll,
  onSend,
  onDelete,
  onWatchHint,
}: {
  summary: LibrarySummary | undefined;
  library: MusicLibrary;
  pending: boolean;
  error: string | null;
  onRetry: () => void;
  busy: boolean;
  busyReason: string | null;
  unsupported: boolean;
  selectedIds: readonly string[];
  onToggle: (id: string, checked: boolean) => void;
  onToggleAll: (checked: boolean) => void;
  onSend: () => void;
  onDelete: () => void;
  onWatchHint: string | null;
}) {
  const tracks = summary?.tracks ?? [];
  const selected = tracks.filter((track) => selectedIds.includes(track.id));
  const selectedBytes = selected.reduce((sum, track) => sum + track.sizeBytes, 0);
  const allSelected = tracks.length > 0 && tracks.every((track) => selectedIds.includes(track.id));
  const someSelected = tracks.some((track) => selectedIds.includes(track.id));
  const fits = selected.map((track) => ({ track, fit: libraryTrackFit(track, library) }));
  const blocked = fits.filter(({ fit }) => !fit.ok);
  const canSend = selected.length > 0 && blocked.length === 0 && !busy && !unsupported;
  const canDelete = selected.length > 0 && !busy;

  return (
    <section className="youtube-block stack-sm" aria-labelledby="youtube-library-heading">
      <div className="spread youtube-library-head">
        <div>
          <h3 className="section-title" id="youtube-library-heading">
            On this computer
          </h3>
          <p className="note-text">
            Downloads stay in this library until you send them to the watch. Deleting a track here
            never changes the watch.
          </p>
        </div>
        <span className="small muted">
          {formatInt(tracks.length)} {tracks.length === 1 ? "track" : "tracks"}
          {summary === undefined ? null : (
            <>
              {" · "}
              <span title={`${formatInt(summary.totalBytes)} bytes`}>
                {formatBytes(summary.totalBytes)}
              </span>
            </>
          )}
        </span>
      </div>

      {pending ? <LoadingRows label="Loading the YouTube library" /> : null}
      {error !== null ? (
        <ErrorBlock title="The YouTube library could not be read" message={error} onRetry={onRetry} />
      ) : null}

      {summary !== undefined ? (
        tracks.length === 0 ? (
          <EmptyState title="No downloads on this computer yet">
            Read a public playlist, mix or video on the YouTube &amp; Music tab or a link on the
            Spotify tab and download the
            items you want; they appear here, and can be sent to the watch, even when the tools are
            missing.
          </EmptyState>
        ) : (
          <>
            <div className="spread">
              <label className="inline youtube-select-all">
                <SelectAllCheckbox
                  checked={allSelected}
                  indeterminate={someSelected && !allSelected}
                  disabled={busy}
                  label={`Select all ${tracks.length} library tracks`}
                  onChange={onToggleAll}
                />
                <span className="small">Select all ({formatInt(tracks.length)})</span>
              </label>
              <span className="small muted">Send to watch uses the normal confirmation.</span>
            </div>

            <ul className="stack-sm youtube-item-list">
              {tracks.map((track) => {
                const fit = libraryTrackFit(track, library);
                return (
                  <li key={track.id} className="youtube-item" data-testid={`youtube-library-${track.id}`}>
                    <label className="select-row">
                      <input
                        type="checkbox"
                        className="row-check"
                        checked={selectedIds.includes(track.id)}
                        disabled={busy}
                        aria-label={`Select ${track.title}`}
                        onChange={(event) => onToggle(track.id, event.target.checked)}
                      />
                      <RowThumbnail src={null} source={sourceTab(track.source)} />
                      <span className="select-row-main">
                        <span className="list-title">{track.title}</span>
                        <span className="list-sub">
                          {track.artist}
                          {track.durationSeconds === null
                            ? ""
                            : ` · ${formatDuration(track.durationSeconds)}`}
                          {" · "}
                          <span title={`${formatInt(track.sizeBytes)} bytes`}>
                            {formatBytes(track.sizeBytes)}
                          </span>
                          {track.playlistTitle === null ? "" : ` · ${track.playlistTitle}`}
                        </span>
                      </span>
                      <span className="select-row-extra">
                        <span className="youtube-item-badges">
                          <Pill tone="outline">{track.format.toUpperCase()}</Pill>
                          <Pill tone="accent">
                            <MusicTabIcon tab={sourceTab(track.source)} size={11} />
                            {sourceLabel(track)}
                          </Pill>
                          {track.onWatch ? <Pill tone="positive">On watch</Pill> : null}
                        </span>
                        {!fit.ok
                          ? fit.reasons.map((reason) => (
                              <span key={reason.code} className="small muted youtube-item-reason">
                                {reason.message}
                              </span>
                            ))
                          : null}
                      </span>
                    </label>
                  </li>
                );
              })}
            </ul>

            {onWatchHint !== null ? (
              <div className="notice notice-warning" role="status">
                <div>{onWatchHint}</div>
              </div>
            ) : null}

            <div className="youtube-selection-bar">
              <div>
                <div className="small">
                  <strong>{formatInt(selected.length)}</strong>{" "}
                  {selected.length === 1 ? "track" : "tracks"} selected
                  {selected.length === 0 ? null : (
                    <>
                      {" · "}
                      <span title={`${formatInt(selectedBytes)} bytes`}>
                        {formatBytes(selectedBytes)}
                      </span>
                    </>
                  )}
                </div>
                <div className="small muted">
                  {selected.length === 0
                    ? "Select tracks to send or delete them."
                    : `About ${formatDuration(estimateTransferSeconds(selectedBytes))} to the watch.`}
                </div>
                {blocked.map(({ track, fit }) => (
                  <div key={track.id} className="small youtube-field-error">
                    {track.title}: {fit.reasons.map((reason) => reason.message).join(" ")}
                  </div>
                ))}
                {busyReason !== null ? <div className="small muted">{busyReason}</div> : null}
              </div>
              <div className="inline" style={{ gap: 8, flexWrap: "wrap" }}>
                <button type="button" className="btn btn-danger" onClick={onDelete} disabled={!canDelete}>
                  Delete from this computer
                </button>
                <button type="button" className="btn btn-primary" onClick={onSend} disabled={!canSend}>
                  {selected.length > 1 ? `Send ${formatInt(selected.length)} to watch` : "Send to watch"}
                </button>
              </div>
            </div>
          </>
        )
      ) : null}
    </section>
  );
}
