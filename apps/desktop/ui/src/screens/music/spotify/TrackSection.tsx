/**
 * The resolved Spotify list: Spotify's title/artist/duration beside the YouTube match, a warning
 * for a duration mismatch or no match, the watch-fit check at the fixed 128 kbps estimate, and the
 * one download button.
 *
 * A row without a match cannot be checked. A mismatch stays selectable on purpose: the warning is
 * information, not a block, and the duration is shown on both sides. Rows with a warning are not
 * selected by default.
 */

import { useEffect, useRef } from "react";

import { EmptyState, Pill } from "../../../components/ui";
import { formatBytes, formatDuration, formatInt } from "../../../data/format";
import type {
  MusicLibrary,
  SpotifyResolveResult,
  SpotifyTrack,
} from "../../../data/types";
import {
  artistsLabel,
  estimatedBytes,
  isSpotifyTrackSelectable,
  spotifyTrackFit,
  summarizeSpotifySelection,
} from "./logic";
import { RowThumbnail } from "../RowThumbnail";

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

function matchLabel(track: SpotifyTrack): string {
  if (track.match === null) return "No YouTube match";
  const title = track.match.title ?? "YouTube video";
  const duration =
    track.match.durationSeconds === null
      ? ""
      : ` · ${formatDuration(track.match.durationSeconds)}`;
  return `${title}${duration}`;
}

function mismatchLabel(track: SpotifyTrack): string | null {
  if (track.match === null) return "No match; it cannot be downloaded";
  if (!track.durationMismatch) return null;
  const spotify = track.durationSeconds;
  const youtube = track.match.durationSeconds;
  if (spotify === null || youtube === null) return "Durations differ";
  return `Durations differ by ${formatDuration(Math.abs(spotify - youtube))}`;
}

export default function TrackSection({
  result,
  library,
  selectedIds,
  onToggle,
  onToggleAll,
  onDownload,
  downloadRunning,
  downloadBlockedReason,
  unsupported,
}: {
  result: SpotifyResolveResult;
  library: MusicLibrary;
  selectedIds: readonly string[];
  onToggle: (spotifyId: string, checked: boolean) => void;
  onToggleAll: (checked: boolean) => void;
  onDownload: () => void;
  downloadRunning: boolean;
  downloadBlockedReason: string | null;
  unsupported: boolean;
}) {
  const selectable = result.items.filter((track) =>
    isSpotifyTrackSelectable(track, library),
  );
  const matched = result.items.filter((track) => track.match !== null).length;
  const summary = summarizeSpotifySelection(result.items, selectedIds, library);
  const allSelected =
    selectable.length > 0 &&
    selectable.every((track) => selectedIds.includes(track.spotifyId));
  const someSelected = selectable.some((track) => selectedIds.includes(track.spotifyId));
  const canDownload =
    summary.count > 0 &&
    summary.blocked.length === 0 &&
    !downloadRunning &&
    !unsupported;

  if (result.items.length === 0) {
    return (
      <EmptyState title="No songs in that Spotify link">
        Try another public playlist, album or track link.
      </EmptyState>
    );
  }

  return (
    <section className="youtube-block stack-sm" aria-labelledby="spotify-list-heading">
      <div className="spread youtube-playlist-head">
        <div>
          <h3 className="section-title" id="spotify-list-heading">
            {result.title ?? "Spotify link"}
          </h3>
          <p className="note-text">
            {formatInt(result.items.length)} {result.items.length === 1 ? "song" : "songs"} ·{" "}
            {formatInt(matched)} matched on YouTube
            {result.unmatchedCount === 0
              ? ""
              : ` · ${formatInt(result.unmatchedCount)} without a match`}
          </p>
        </div>
        <span className="small muted">{result.kind}</span>
      </div>

      <div className="spread">
        <label className="inline youtube-select-all">
          <SelectAllCheckbox
            checked={allSelected}
            indeterminate={someSelected && !allSelected}
            disabled={downloadRunning || selectable.length === 0}
            label="Select all matched songs"
            onChange={onToggleAll}
          />
          <span className="small">Select all matched ({formatInt(selectable.length)})</span>
        </label>
        <span className="small muted">
          Warnings are informational; a checked row still downloads.
        </span>
      </div>

      <ul className="stack-sm youtube-item-list">
        {result.items.map((track) => {
          const fit = spotifyTrackFit(track, library);
          const selectableRow = isSpotifyTrackSelectable(track, library);
          const warning = mismatchLabel(track);
          const bytes = estimatedBytes(track);
          return (
            <li
              key={track.spotifyId}
              className={`youtube-item${selectableRow ? "" : " youtube-item-unavailable"}`}
              data-testid={`spotify-track-${track.spotifyId}`}
            >
              <label className="select-row">
                <input
                  type="checkbox"
                  className="row-check"
                  checked={selectedIds.includes(track.spotifyId)}
                  disabled={!selectableRow || downloadRunning}
                  aria-label={`Select ${track.title}${track.match === null ? " (no match)" : ""}`}
                  onChange={(event) => onToggle(track.spotifyId, event.target.checked)}
                />
                <RowThumbnail src={track.imageUrl} source="spotify" />
                <span className="select-row-main">
                  <span className="list-title">{track.title}</span>
                  <span className="list-sub">
                    {artistsLabel(track)}
                    {track.durationSeconds === null
                      ? ""
                      : ` · ${formatDuration(track.durationSeconds)}`}
                    {track.album === null ? "" : ` · ${track.album}`}
                    {bytes === null ? null : (
                      <>
                        {" · "}
                        <span title={`${formatInt(bytes)} bytes (estimated)`}>
                          ~{formatBytes(bytes)}
                        </span>
                      </>
                    )}
                  </span>
                </span>
                <span className="select-row-extra">
                  <span className="spotify-match">
                    <span className="small muted">YouTube match</span>{" "}
                    <span className="small">{matchLabel(track)}</span>
                  </span>
                  <span className="youtube-item-badges">
                    {track.inLibrary ? (
                      <Pill tone="positive">On this computer</Pill>
                    ) : track.match === null ? (
                      <Pill tone="warning">No match</Pill>
                    ) : warning !== null ? (
                      <Pill tone="warning">Duration differs</Pill>
                    ) : (
                      <Pill tone="accent">Matched</Pill>
                    )}
                  </span>
                  {warning !== null ? (
                    <span className="small youtube-field-error">{warning}</span>
                  ) : null}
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

      <div className="youtube-selection-bar">
        <div>
          <div className="small">
            <strong>{formatInt(summary.count)}</strong>{" "}
            {summary.count === 1 ? "song" : "songs"} selected
            {summary.count === 0 ? null : (
              <>
                {" · "}
                <span title={`${formatInt(summary.totalEstimatedBytes)} bytes (estimated)`}>
                  ~{formatBytes(summary.totalEstimatedBytes)}
                </span>
              </>
            )}
          </div>
          <div className="small muted">
            {summary.count === 0
              ? "Select matched songs to download them to this computer."
              : `About ${formatDuration(summary.transferSeconds)} to the watch later.`}
          </div>
          {summary.blocked.map(({ track, reasons }) => (
            <div key={track.spotifyId} className="small youtube-field-error">
              {track.title}: {reasons.map((reason) => reason.message).join(" ")}
            </div>
          ))}
          {downloadBlockedReason !== null ? (
            <div className="small muted">{downloadBlockedReason}</div>
          ) : null}
        </div>
        <button
          type="button"
          className="btn btn-primary"
          onClick={onDownload}
          disabled={!canDownload}
        >
          {summary.count === 1
            ? "Download 1 to this computer"
            : `Download ${formatInt(summary.count)} to this computer`}
        </button>
      </div>
    </section>
  );
}
