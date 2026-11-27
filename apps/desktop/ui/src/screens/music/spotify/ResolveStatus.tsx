/**
 * The Spotify read's live status: a spinner, the spotDL phase, the matched/total counts and the
 * elapsed time.
 *
 * The backend parses spotDL's own log into phases and integers; this component only formats them.
 * When the counts are missing the bar stays indeterminate and the hint explains that a long list is
 * slow rather than stuck.
 */

import { IconRefresh } from "../../../components/icons";
import type { SpotifyResolveProgress } from "../../../data/types";
import { formatReadElapsed, spotifyReadStatus, SPOTIFY_READ_HINT } from "./logic";

export default function ResolveStatus({
  progress,
  elapsedMs,
  onCancel,
  cancelling = false,
}: {
  progress: SpotifyResolveProgress | null;
  elapsedMs: number;
  /** Stops the read; the panel renders a Cancel button only while a read is running. */
  onCancel?: () => void;
  cancelling?: boolean;
}) {
  const status = spotifyReadStatus(progress);
  const percent = status.fraction === null ? null : Math.round(status.fraction * 100);

  return (
    <div
      className="spotify-resolve"
      role="status"
      aria-live="polite"
      data-testid="spotify-read-status"
    >
      <div className="spotify-resolve-line">
        <IconRefresh className="spin spotify-resolve-spinner" />
        <span className="spotify-resolve-message">{status.message}</span>
        <span className="small muted spotify-resolve-elapsed">
          {formatReadElapsed(elapsedMs)}
        </span>
        {onCancel ? (
          <button
            type="button"
            className="btn btn-sm"
            onClick={onCancel}
            disabled={cancelling}
            aria-label="Cancel the Spotify read"
          >
            {cancelling ? "Cancelling…" : "Cancel"}
          </button>
        ) : null}
      </div>
      {percent === null ? (
        <div className="progress-track progress-music youtube-progress-indeterminate" aria-hidden="true">
          <div className="progress-fill" />
        </div>
      ) : (
        <div
          className="progress-track progress-music"
          role="progressbar"
          aria-valuemin={0}
          aria-valuemax={100}
          aria-valuenow={percent}
          aria-label="Spotify read progress"
        >
          <div className="progress-fill" style={{ width: `${percent}%` }} />
        </div>
      )}
      <span className="small muted">{SPOTIFY_READ_HINT}</span>
    </div>
  );
}
