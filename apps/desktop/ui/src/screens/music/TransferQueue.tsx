/**
 * The transfer queue panel: one confirmed upload at a time, with its estimate and status.
 *
 * The queue is shared by every source in Add music, so a Pocket Casts batch and a Files upload line
 * up behind each other instead of opening two Bluetooth connections. Nothing here retries: a failed
 * row says what happened and the queue stops the batch.
 */

import { ErrorBlock, Panel, Pill } from "../../components/ui";
import { StalePairingNotice } from "../../components/StalePairingNotice";
import { formatBytes, formatDuration, formatInt } from "../../data/format";
import type { MusicUploadProgress } from "../../data/types";
import { uploadRateKbPerSecond } from "../../lib/music";
import { estimateTransferSeconds, musicUploadRate, musicUploadRateIsModel } from "../../lib/music-sources";
import type { TransferItem, TransferQueueState } from "../../lib/transfer-queue";

const STAGE_LABEL: Record<MusicUploadProgress["stage"], string> = {
  downloading: "Downloading the episode",
  announced: "File announced",
  identified: "File id and hash accepted",
  metadata: "Title and artist sent",
  transferring: "Sending the audio",
  complete: "Watch confirmed the upload",
};

const STATUS_LABEL: Record<TransferItem["status"], string> = {
  pending: "Waiting",
  running: "Uploading",
  done: "Uploaded",
  failed: "Failed",
  cancelled: "Cancelled",
};

export default function TransferQueue({
  state,
  onCancelPending,
  onClearFinished,
}: {
  state: TransferQueueState;
  onCancelPending: () => void;
  onClearFinished: () => void;
}) {
  const rate = Math.round(musicUploadRate() / 1024);
  const modelRate = musicUploadRateIsModel();

  return (
    <Panel
      title="Transfer queue"
      note={
        modelRate
          ? `One file at a time over Bluetooth. Estimates use the watch's measured ${rate} KB/s.`
          : `One file at a time over Bluetooth. This model reports no measured transfer rate; estimates use a generic ${rate} KB/s.`
      }
      actions={
        <div className="inline">
          {state.pending > 0 ? (
            <button type="button" className="btn btn-sm" onClick={onCancelPending}>
              Cancel waiting
            </button>
          ) : null}
          {state.settled > 0 ? (
            <button type="button" className="btn btn-sm" onClick={onClearFinished}>
              Clear finished
            </button>
          ) : null}
        </div>
      }
    >
      <ol className="queue-list">
        {state.items.map((item) => (
          <li key={item.id} className="queue-item">
            <div className="spread">
              <div>
                <div className="list-title">{item.label}</div>
                <div className="list-sub">
                  {item.detail ? `${item.detail} · ` : ""}
                  <span title={`${formatInt(item.bytes)} bytes`}>{formatBytes(item.bytes)}</span>
                </div>
              </div>
              <Pill
                tone={
                  item.status === "done"
                    ? "positive"
                    : item.status === "failed"
                      ? "negative"
                      : item.status === "running"
                        ? "accent"
                        : "neutral"
                }
              >
                {STATUS_LABEL[item.status]}
              </Pill>
            </div>

            {item.status === "pending" ? (
              <p className="small muted">
                About {formatDuration(estimateTransferSeconds(item.bytes))} when its turn comes.
              </p>
            ) : null}

            {item.status === "running" ? <RunningProgress item={item} /> : null}

            {item.status === "failed" && item.error ? (
              item.stalePairing ? (
                <StalePairingNotice />
              ) : (
                <ErrorBlock title="Upload failed" message={item.error} />
              )
            ) : null}

            {item.status === "cancelled" ? (
              <p className="small muted">
                {item.cancelReason ?? "Cancelled before it started. Nothing was sent."}
              </p>
            ) : null}
          </li>
        ))}
      </ol>
    </Panel>
  );
}

function RunningProgress({ item }: { item: TransferItem }) {
  const progress = item.progress;
  const total = progress?.total ?? item.bytes;
  const sent = progress?.sent ?? 0;
  const fraction = progress?.fraction ?? 0;
  const downloading = progress?.stage === "downloading";
  // Publisher downloads run on this computer's network and don't use the watch transfer estimate.
  const rate = progress && !downloading ? uploadRateKbPerSecond(progress.sent, progress.elapsedMs) : 0;
  const stage = progress ? STAGE_LABEL[progress.stage] : "Starting";
  const left = downloading ? 0 : estimateTransferSeconds(Math.max(total - sent, 0));

  return (
    <div className="stack-sm">
      <div className="spread small muted">
        <span>
          {stage}
          {progress && progress.connection > 1
            ? ` · connection ${progress.connection} of ${progress.maxConnections}`
            : ""}
        </span>
        <span>
          {formatBytes(sent)} / {formatBytes(total)}
          {rate > 0 ? ` · ${rate.toFixed(1)} KB/s` : ""}
        </span>
      </div>
      <div
        className="progress-track progress-music"
        role="progressbar"
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(fraction * 100)}
        aria-label={`Transfer progress for ${item.label}`}
      >
        <div className="progress-fill" style={{ width: `${Math.round(fraction * 100)}%` }} />
      </div>
      {!downloading && fraction < 1 && left > 0 ? (
        <p className="small muted">About {formatDuration(left)} left.</p>
      ) : null}
    </div>
  );
}
