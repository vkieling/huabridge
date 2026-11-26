/**
 * The Apple Music read's live status: a spinner, the phase, the matched/total counts and the
 * elapsed time.
 *
 * The backend emits integer counts only. When they are missing the bar stays indeterminate and the
 * hint explains that matching a long list is slow rather than stuck.
 */

import { IconRefresh } from "../../../components/icons";
import type { AppleMusicResolveProgress } from "../../../data/types";
import {
  appleMusicReadStatus,
  APPLE_MUSIC_READ_HINT,
  formatReadElapsed,
} from "./logic";

export default function ResolveStatus({
  progress,
  elapsedMs,
}: {
  progress: AppleMusicResolveProgress | null;
  elapsedMs: number;
}) {
  const status = appleMusicReadStatus(progress);
  const percent = status.fraction === null ? null : Math.round(status.fraction * 100);

  return (
    <div
      className="spotify-resolve"
      role="status"
      aria-live="polite"
      data-testid="apple-music-read-status"
    >
      <div className="spotify-resolve-line">
        <IconRefresh className="spin spotify-resolve-spinner" />
        <span className="spotify-resolve-message">{status.message}</span>
        <span className="small muted spotify-resolve-elapsed">
          {formatReadElapsed(elapsedMs)}
        </span>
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
          aria-label="Apple Music read progress"
        >
          <div className="progress-fill" style={{ width: `${percent}%` }} />
        </div>
      )}
      <span className="small muted">{APPLE_MUSIC_READ_HINT}</span>
    </div>
  );
}
