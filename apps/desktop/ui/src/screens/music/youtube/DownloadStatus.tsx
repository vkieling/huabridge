/**
 * The download batch's per-item state: waiting, downloading, converting, done or failed.
 *
 * One row per requested video, a fraction bar when the runner knows the estimate, and one polite
 * live line for the item currently running. Cancelling asks the runner to stop; the batch result is
 * the authority and a failed item is never retried here.
 */

import { ErrorBlock, Pill } from "../../../components/ui";
import { formatBytes, formatInt } from "../../../data/format";
import type {
  YoutubeDownloadProgress,
  YoutubeDownloadResult,
  YoutubePlaylistItem,
} from "../../../data/types";
import { downloadStageLabel } from "./logic";

function toneFor(progress: YoutubeDownloadProgress | undefined): "neutral" | "accent" | "positive" | "negative" {
  if (!progress) return "neutral";
  switch (progress.stage) {
    case "downloading":
    case "converting":
      return "accent";
    case "done":
      return "positive";
    case "failed":
      return "negative";
  }
}

function liveText(
  items: YoutubePlaylistItem[],
  progress: Record<string, YoutubeDownloadProgress>,
): string {
  for (const item of items) {
    const current = progress[item.videoId];
    if (current !== undefined && (current.stage === "downloading" || current.stage === "converting")) {
      const percent =
        current.fraction === null ? "" : ` ${Math.round(current.fraction * 100)} percent`;
      return `${downloadStageLabel(current.stage)} ${item.title}${percent}.`;
    }
  }
  return "";
}

export default function DownloadStatus({
  items,
  progress,
  running,
  cancelling,
  result,
  error,
  onCancel,
}: {
  items: YoutubePlaylistItem[];
  progress: Record<string, YoutubeDownloadProgress>;
  running: boolean;
  cancelling: boolean;
  result: YoutubeDownloadResult | null;
  error: string | null;
  onCancel: () => void;
}) {
  const okCount = result?.items.filter((item) => item.ok).length ?? 0;
  const failures = result?.items.filter((item) => !item.ok) ?? [];

  return (
    <section className="youtube-block stack-sm" aria-labelledby="youtube-download-heading">
      <div className="spread">
        <h3 className="section-title" id="youtube-download-heading">
          Download to this computer
        </h3>
        {running ? (
          <button
            type="button"
            className="btn btn-sm"
            onClick={onCancel}
            disabled={cancelling}
          >
            {cancelling ? "Cancelling…" : "Cancel download"}
          </button>
        ) : null}
      </div>

      <p className="small muted" aria-live="polite">
        {running
          ? liveText(items, progress) || "Starting the download."
          : result !== null
            ? `Finished: ${formatInt(okCount)} of ${formatInt(items.length)} downloaded.`
            : "This is local work; the watch is not touched."}
      </p>

      <ul className="stack-sm youtube-download-list">
        {items.map((item) => {
          const current = progress[item.videoId];
          const fraction = current?.fraction ?? null;
          return (
            <li key={item.videoId} className="youtube-download-row">
              <div className="spread">
                <div className="list-title">{item.title}</div>
                <Pill tone={toneFor(current)}>
                  {current === undefined ? "Waiting" : downloadStageLabel(current.stage)}
                </Pill>
              </div>
              {fraction === null ? (
                <div className="progress-track progress-music youtube-progress-indeterminate" aria-hidden="true">
                  <div className="progress-fill" />
                </div>
              ) : (
                <div
                  className="progress-track progress-music"
                  role="progressbar"
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={Math.round(fraction * 100)}
                  aria-label={`Download progress for ${item.title}`}
                >
                  <div
                    className="progress-fill"
                    style={{ width: `${Math.round(fraction * 100)}%` }}
                  />
                </div>
              )}
              <div className="spread small muted">
                <span>
                  {current?.bytes === null || current?.bytes === undefined ? (
                    "Byte count not reported yet"
                  ) : (
                    <span title={`${formatInt(current.bytes)} bytes`}>
                      {formatBytes(current.bytes)}
                    </span>
                  )}
                </span>
                {fraction === null ? null : <span>{Math.round(fraction * 100)}%</span>}
              </div>
              {current?.message ? (
                <span className="small youtube-field-error">{current.message}</span>
              ) : null}
            </li>
          );
        })}
      </ul>

      {error !== null ? <ErrorBlock title="The download batch could not start" message={error} /> : null}

      {result !== null ? (
        <div
          className={`notice ${result.items.every((item) => item.ok) ? "notice-accent" : "notice-warning"}`}
          role="status"
        >
          <div>
            <strong>
              Downloaded {formatInt(okCount)} of {formatInt(items.length)} to this computer.
            </strong>{" "}
            {result.cancelled
              ? "The batch was cancelled; the remaining items were not requested."
              : failures.length === 0
                ? "Every file is in the Transfers library on this computer and can be sent to the watch from there."
                : "A failed item is not retried; the rest of the batch continues."}
            {failures.length > 0 ? (
              <ul className="youtube-failure-list">
                {failures.map((failure) => {
                  const item = items.find((entry) => entry.videoId === failure.videoId);
                  return (
                    <li key={failure.videoId}>
                      {item?.title ?? "A requested item"}:{" "}
                      {failure.error ?? "The download failed without a message."}
                    </li>
                  );
                })}
              </ul>
            ) : null}
          </div>
        </div>
      ) : null}
    </section>
  );
}
