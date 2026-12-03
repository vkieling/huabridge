/**
 * The playlist side of the YouTube panel: the link form and the resolved playlist with its check
 * rows, selection summary and the "Download … to this computer" action.
 *
 * Both halves are presentational so the notice/tool gates stay in `YoutubeSource`; the form owns no
 * request and the preview owns no selection state. Downloads are local work: the copy says the
 * watch is untouched, and no button here claims a watch operation.
 */

import { useEffect, useRef } from "react";
import type { RefObject } from "react";

import { Pill } from "../../../components/ui";
import { formatBytes, formatDuration, formatInt } from "../../../data/format";
import type { MusicLibrary, YoutubePlaylist, YoutubePlaylistItem } from "../../../data/types";
import { MUSIC_NOT_READ } from "../../../lib/music";
import { estimateTransferSeconds } from "../../../lib/music-sources";
import {
  isPlaylistItemSelectable,
  MIX_NOTE,
  playlistItemFit,
  summarizePlaylistSelection,
} from "./logic";
import type { YoutubeLinkKind } from "./logic";
import { RowThumbnail } from "../RowThumbnail";
import { MusicTabIcon } from "../MusicTabIcon";

/** A select-all checkbox that renders the mixed state of a partial selection. */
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

export function PlaylistForm({
  url,
  onUrlChange,
  onRead,
  resolving,
  error,
  disabled,
  disabledReason,
  inputRef,
}: {
  url: string;
  onUrlChange: (url: string) => void;
  onRead: () => void;
  resolving: boolean;
  error: string | null;
  disabled: boolean;
  disabledReason: string | null;
  inputRef?: RefObject<HTMLInputElement | null>;
}) {
  return (
    <form
      className="stack-sm"
      onSubmit={(event) => {
        event.preventDefault();
        onRead();
      }}
    >
      <div className="field">
        <label className="field-label" htmlFor="youtube-playlist-url">
          Playlist or video link
        </label>
        <div className="youtube-url-row">
          <input
            id="youtube-playlist-url"
            className="input"
            type="url"
            name="youtube-playlist-url"
            ref={inputRef}
            value={url}
            onChange={(event) => onUrlChange(event.target.value)}
            placeholder="https://www.youtube.com/watch?v=… or /playlist?list=…"
            spellCheck={false}
            autoComplete="off"
            disabled={disabled || resolving}
            aria-invalid={error === null ? undefined : true}
            aria-describedby={error === null ? "youtube-url-hint" : "youtube-url-hint youtube-url-error"}
          />
          <button
            type="submit"
            className="btn btn-primary"
            disabled={disabled || resolving || url.trim() === ""}
          >
            {resolving ? "Reading…" : "Read link"}
          </button>
        </div>
      </div>
      <p className="small muted" id="youtube-url-hint">
        Downloads use your own <span className="mono">yt-dlp</span> and may be against YouTube's
        terms. Only download what you have the right to.
      </p>
      {error !== null ? (
        <p className="small youtube-field-error" id="youtube-url-error" role="alert">
          {error}
        </p>
      ) : null}
      {disabledReason !== null ? <p className="small muted">{disabledReason}</p> : null}
    </form>
  );
}

function sourceLabel(playlist: YoutubePlaylist): string {
  return playlist.source === "youtubeMusic" ? "YouTube Music" : "YouTube";
}

function PlaylistItemRow({
  item,
  library,
  checked,
  disabled,
  onToggle,
}: {
  item: YoutubePlaylistItem;
  library: MusicLibrary;
  checked: boolean;
  disabled: boolean;
  onToggle: (checked: boolean) => void;
}) {
  const fit = playlistItemFit(item, library);
  const selectable = isPlaylistItemSelectable(item, library);
  const unavailable = !item.available;
  const sizeLabel =
    item.estimatedBytes === null
      ? "size estimated after download"
      : `~${formatBytes(item.estimatedBytes)}`;
  const sizeTitle =
    item.estimatedBytes === null
      ? undefined
      : `${formatInt(item.estimatedBytes)} bytes (estimated)`;

  return (
    <li
      className={`youtube-item${unavailable ? " youtube-item-unavailable" : ""}`}
      data-testid={`youtube-item-${item.videoId}`}
    >
      <label className="select-row">
        <input
          type="checkbox"
          className="row-check"
          checked={checked}
          disabled={disabled || !selectable}
          aria-label={`Select ${item.title}`}
          onChange={(event) => onToggle(event.target.checked)}
        />
        <RowThumbnail src={item.imageUrl} source="youtube" />
        <span className="select-row-main">
          <span className="list-title">{item.title}</span>
          <span className="list-sub">
            {item.artist}
            {item.durationSeconds === null ? "" : ` · ${formatDuration(item.durationSeconds)}`}
            {" · "}
            <span title={sizeTitle}>{sizeLabel}</span>
          </span>
        </span>
        <span className="select-row-extra">
          <span className="youtube-item-badges">
            <Pill tone="outline">MP3</Pill>
            {item.inLibrary ? <Pill tone="positive">In library</Pill> : null}
            {unavailable ? <Pill tone="warning">Unavailable</Pill> : null}
            {item.available && !item.inLibrary && fit.ok && item.estimatedBytes !== null ? (
              <span className="small muted">
                About {formatDuration(estimateTransferSeconds(item.estimatedBytes))} on the watch
              </span>
            ) : null}
          </span>
          {unavailable ? (
            <span className="small muted">This entry was not offered by the playlist.</span>
          ) : null}
          {!unavailable && !item.inLibrary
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
}

export function PlaylistPreview({
  playlist,
  kind,
  library,
  selectedIds,
  onToggle,
  onToggleAll,
  onDownload,
  downloadRunning,
  downloadBlockedReason,
}: {
  playlist: YoutubePlaylist;
  /** What the pasted link named: a playlist, a mix or one video. */
  kind: YoutubeLinkKind;
  library: MusicLibrary;
  selectedIds: readonly string[];
  onToggle: (videoId: string, checked: boolean) => void;
  onToggleAll: (checked: boolean) => void;
  onDownload: () => void;
  downloadRunning: boolean;
  downloadBlockedReason: string | null;
}) {
  const selectable = playlist.items.filter((item) => isPlaylistItemSelectable(item, library));
  const summary = summarizePlaylistSelection(playlist.items, selectedIds, library);
  const allSelected =
    selectable.length > 0 && selectable.every((item) => selectedIds.includes(item.videoId));
  const someSelected = selectable.some((item) => selectedIds.includes(item.videoId));
  const canDownload =
    summary.count > 0 && summary.blocked.length === 0 && !downloadRunning && downloadBlockedReason === null;

  return (
    <section className="youtube-block stack-sm" aria-labelledby="youtube-playlist-heading">
      <div className="spread youtube-playlist-head">
        <div>
          <div className="inline" style={{ gap: 8, flexWrap: "wrap" }}>
            <h3 className="section-title" id="youtube-playlist-heading">
              {playlist.title}
            </h3>
            <Pill tone="accent">
              <MusicTabIcon tab="youtube" size={11} />
              {sourceLabel(playlist)}
            </Pill>
            {kind === "video" ? <Pill tone="outline">Single video</Pill> : null}
            {kind === "mix" ? <Pill tone="outline">Mix</Pill> : null}
          </div>
          <div className="list-sub">
            {playlist.uploader === null ? "Uploader not reported" : playlist.uploader}
            {playlist.unavailableCount > 0
              ? ` · ${formatInt(playlist.unavailableCount)} unavailable ${
                  playlist.unavailableCount === 1 ? "entry" : "entries"
                } not offered`
              : ""}
          </div>
        </div>
        <span className="small muted">
          {formatInt(playlist.items.length)} {playlist.items.length === 1 ? "item" : "items"}
        </span>
      </div>

      {kind === "mix" ? (
        <p className="small muted" role="note">
          {MIX_NOTE}
        </p>
      ) : null}

      {!library.synced ? (
        <div className="notice notice-warning" role="status">
          <div>
            {MUSIC_NOT_READ} Previewing the playlist is fine, but nothing can be selected until
            Sync now reads the watch's music limits.
          </div>
        </div>
      ) : null}

      <div className="spread">
        <label className="inline youtube-select-all">
          <SelectAllCheckbox
            checked={allSelected}
            indeterminate={someSelected && !allSelected}
            disabled={selectable.length === 0 || downloadRunning}
            label={`Select all ${selectable.length} available items`}
            onChange={onToggleAll}
          />
          <span className="small">
            Select all available ({formatInt(selectable.length)})
          </span>
        </label>
        <span className="small muted">
          Checked items download to this computer; send them to the watch from Transfers.
        </span>
      </div>

      <ul className="stack-sm youtube-item-list">
        {playlist.items.map((item) => (
          <PlaylistItemRow
            key={item.videoId}
            item={item}
            library={library}
            checked={selectedIds.includes(item.videoId)}
            disabled={downloadRunning}
            onToggle={(checked) => onToggle(item.videoId, checked)}
          />
        ))}
      </ul>

      <div className="youtube-selection-bar">
        <div>
          <div className="small">
            <strong>{formatInt(summary.count)}</strong>{" "}
            {summary.count === 1 ? "item" : "items"} selected
            {summary.count === 0 ? "" : " · "}
            {summary.count === 0 ? null : (
              <span title={`${formatInt(summary.totalEstimatedBytes)} bytes (estimated)`}>
                ~{formatBytes(summary.totalEstimatedBytes)}
              </span>
            )}
          </div>
          <div className="small muted">
            {summary.count === 0
              ? "Select items to see the download and watch estimate."
              : `About ${formatDuration(summary.transferSeconds)} to transfer to the watch.`}
          </div>
          {summary.blocked.map(({ item, reasons }) => (
            <div key={item.videoId} className="small youtube-field-error">
              {item.title}: {reasons.map((reason) => reason.message).join(" ")}
            </div>
          ))}
        </div>
        <button type="button" className="btn btn-primary" onClick={onDownload} disabled={!canDownload}>
          {downloadRunning ? "Downloading…" : `Download ${formatInt(summary.count)} to this computer`}
        </button>
      </div>
      {downloadBlockedReason !== null ? (
        <p className="small muted">{downloadBlockedReason}</p>
      ) : null}
    </section>
  );
}
