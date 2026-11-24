/**
 * The compact one-line upload status shown under the Music tabs.
 *
 * It reads the current scope's running and waiting queue items, says what is happening in one line
 * and links to Transfers. It is a polite live region so a screen reader hears the stage changes
 * without the full queue panel being open.
 */

import { PanelLink } from "../../components/ui";
import type { TransferItem } from "../../lib/transfer-queue";

/** `Sending 1 of 2 · 40%`, `Downloading the episode`, or `2 uploads waiting`. */
export function uploadStatusText(active: readonly TransferItem[]): string | null {
  if (active.length === 0) return null;
  const running = active.find((item) => item.status === "running");
  if (running === undefined) {
    return `${active.length} ${active.length === 1 ? "upload" : "uploads"} waiting`;
  }
  if (running.progress?.stage === "downloading") return "Downloading the episode";

  const position = active.findIndex((item) => item.id === running.id) + 1;
  const fraction = running.progress?.fraction;
  const percent =
    fraction === undefined || fraction === null ? null : Math.round(fraction * 100);
  return `Sending ${position} of ${active.length}${percent === null ? "" : ` · ${percent}%`}`;
}

export default function UploadStatus({
  active,
  to,
}: {
  active: readonly TransferItem[];
  /** The Transfers tab URL for the current query string. */
  to: string;
}) {
  const text = uploadStatusText(active);
  if (text === null) return null;
  return (
    <div className="music-upload-status" role="status" aria-live="polite">
      <span>{text}</span>
      <PanelLink to={to}>View Transfers</PanelLink>
    </div>
  );
}
