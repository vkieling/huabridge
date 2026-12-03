/**
 * The resolved Apple Music list: Apple Music's title/artist/duration beside the chosen YouTube
 * search result, its channel, duration and confidence, the watch-fit check at the fixed 128 kbps
 * estimate, and the one download button.
 *
 * A row without a match cannot be checked. A low-confidence match or a duration warning stays
 * selectable on purpose: the warning is information, not a block, and the user can exclude the row
 * with its checkbox. Rows with a warning are not selected by default.
 */

import { useEffect, useRef } from "react";

import { EmptyState, Pill } from "../../../components/ui";
import { formatBytes, formatDuration, formatInt } from "../../../data/format";
import type {
  AppleMusicResolveResult,
  AppleMusicTrack,
  MusicLibrary,
} from "../../../data/types";
import {
  appleMusicTrackFit,
  estimatedBytes,
  isAppleMusicTrackSelectable,
  summarizeAppleMusicSelection,
  truncationMessage,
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

function matchLabel(track: AppleMusicTrack): string {
  if (track.match === null) return "No YouTube match";
  const duration =
    track.match.durationSeconds === null
      ? ""
      : ` · ${formatDuration(track.match.durationSeconds)}`;
  return `${track.match.title} · ${track.match.channel}${duration}`;
}

function warningLabel(track: AppleMusicTrack): string | null {
  if (track.match === null) return "No match; it cannot be downloaded";
  if (track.durationMismatch) {
    const apple = track.durationSeconds;
    const youtube = track.match.durationSeconds;
    if (apple === null || youtube === null) return "Durations differ";
    return `Durations differ by ${formatDuration(Math.abs(apple - youtube))}`;
  }
  if (track.match.confidence === "low") return "Low confidence; check this match before downloading";
  return null;
}

function confidencePill(track: AppleMusicTrack) {
  if (track.match === null) return <Pill tone="warning">No match</Pill>;
  if (track.inLibrary) return <Pill tone="positive">On this computer</Pill>;
  if (track.match.confidence === "low") return <Pill tone="warning">Low confidence</Pill>;
  return <Pill tone="accent">High confidence</Pill>;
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
  result: AppleMusicResolveResult;
  library: MusicLibrary;
  selectedIds: readonly string[];
  onToggle: (appleMusicId: string, checked: boolean) => void;
  onToggleAll: (checked: boolean) => void;
  onDownload: () => void;
  downloadRunning: boolean;
  downloadBlockedReason: string | null;
  unsupported: boolean;
}) {
  const selectable = result.items.filter((track) =>
    isAppleMusicTrackSelectable(track, library),
  );
  const matched = result.items.filter((track) => track.match !== null).length;
  const summary = summarizeAppleMusicSelection(result.items, selectedIds, library);
  const allSelected =
    selectable.length > 0 &&
    selectable.every((track) => selectedIds.includes(track.appleMusicId));
  const someSelected = selectable.some((track) => selectedIds.includes(track.appleMusicId));
  const canDownload =
    summary.count > 0 &&
    summary.blocked.length === 0 &&
    !downloadRunning &&
    !unsupported;
  const truncated = truncationMessage(result);

  if (result.items.length === 0) {
    return (
      <EmptyState title="No tracks in that Apple Music link">
        Try another public playlist or album link.
      </EmptyState>
    );
  }

  return (
    <section className="youtube-block stack-sm" aria-labelledby="apple-music-list-heading">
      <div className="spread youtube-playlist-head">
        <div>
          <h3 className="section-title" id="apple-music-list-heading">
            {result.title ?? "Apple Music link"}
          </h3>
          <p className="note-text">
            {formatInt(result.items.length)}{" "}
            {result.items.length === 1 ? "track" : "tracks"} · {formatInt(matched)} matched on
            YouTube
            {result.unmatchedCount === 0
              ? ""
              : ` · ${formatInt(result.unmatchedCount)} without a match`}
          </p>
        </div>
        <span className="small muted">{result.kind}</span>
      </div>

      {truncated !== null ? (
        <div className="notice notice-warning" role="status">
          <div>{truncated}</div>
        </div>
      ) : null}

      <div className="spread">
        <label className="inline youtube-select-all">
          <SelectAllCheckbox
            checked={allSelected}
            indeterminate={someSelected && !allSelected}
            disabled={downloadRunning || selectable.length === 0}
            label="Select all matched tracks"
            onChange={onToggleAll}
          />
          <span className="small">Select all matched ({formatInt(selectable.length)})</span>
        </label>
        <span className="small muted">
          Low-confidence rows are unchecked until you look at them.
        </span>
      </div>

      <ul className="stack-sm youtube-item-list">
        {result.items.map((track) => {
          const fit = appleMusicTrackFit(track, library);
          const selectableRow = isAppleMusicTrackSelectable(track, library);
          const warning = warningLabel(track);
          const bytes = estimatedBytes(track);
          return (
            <li
              key={track.appleMusicId}
              className={`youtube-item${selectableRow ? "" : " youtube-item-unavailable"}`}
              data-testid={`apple-music-track-${track.appleMusicId}`}
            >
              <label className="select-row">
                <input
                  type="checkbox"
                  className="row-check"
                  checked={selectedIds.includes(track.appleMusicId)}
                  disabled={!selectableRow || downloadRunning}
                  aria-label={`Select ${track.title}${track.match === null ? " (no match)" : ""}`}
                  onChange={(event) => onToggle(track.appleMusicId, event.target.checked)}
                />
                <RowThumbnail src={null} source="apple-music" />
                <span className="select-row-main">
                  <span className="list-title">{track.title}</span>
                  <span className="list-sub">
                    {track.artist}
                    {track.durationSeconds === null
                      ? ""
                      : ` · ${formatDuration(track.durationSeconds)}`}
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
                  <span className="youtube-item-badges">{confidencePill(track)}</span>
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
            {summary.count === 1 ? "track" : "tracks"} selected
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
              ? "Select matched tracks to download them to this computer."
              : `About ${formatDuration(summary.transferSeconds)} to the watch later.`}
          </div>
          {summary.blocked.map(({ track, reasons }) => (
            <div key={track.appleMusicId} className="small youtube-field-error">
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
