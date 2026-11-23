/**
 * The top bar's link and sync pill.
 *
 * The link (pairing, session phase) and the sync state are separate facts: a finished sync closes
 * the RFCOMM link on purpose, and the Bluetooth session can be idle while a read is not running.
 * The pill keeps the link dot/label/battery, then a divider, then the sync status. On a narrow
 * window the link label and battery step out but the sync status stays, because that is the part
 * that keeps changing.
 */

import type { ConnectionSnapshot } from "../data/types";
import {
  connectionLinkDetail,
  connectionStatusDetail,
  connectionStatusLabel,
} from "../lib/connection";
import type { SyncStatusView } from "../lib/sync-status";
import { IconRefresh } from "./icons";

export function ConnectionPill({
  link,
  now,
  sync,
}: {
  link: ConnectionSnapshot | null | undefined;
  /** The shell's one clock reading for relative link and sync words. */
  now: string;
  sync: SyncStatusView;
}) {
  const label = connectionStatusLabel(link);
  const linkDetail = connectionLinkDetail(link);
  // No watch means no sync belonged to this pill. Saved history is already part of the link
  // tooltip, so the sync span carries no second tooltip in that case.
  const showSync = Boolean(link?.deviceId) && sync.source !== "none";
  const showSyncTooltip = showSync && sync.source !== "history";
  const title = showSyncTooltip ? linkDetail : connectionStatusDetail(link, now);

  return (
    <span className="connection-pill" title={title}>
      <span className="device-dot" data-phase={link?.phase ?? "disconnected"} aria-hidden />
      <span className="connection-label">{label}</span>
      {link?.batteryPercent !== null && link?.batteryPercent !== undefined ? (
        <b className="num">{link.batteryPercent}%</b>
      ) : null}
      {showSync ? (
        <>
          <span className="connection-divider" aria-hidden />
          <span
            className="connection-sync"
            data-sync-state={sync.tone}
            data-busy={sync.busy ? "true" : "false"}
            role="status"
            aria-live="polite"
            aria-atomic="true"
            title={showSyncTooltip ? sync.detail : undefined}
          >
            {sync.busy ? <IconRefresh className="spin connection-sync-icon" /> : null}
            <span className="connection-sync-label">{sync.label}</span>
            {sync.progress ? (
              <span className="connection-sync-count">
                {sync.progress.done} of {sync.progress.total}
              </span>
            ) : null}
          </span>
        </>
      ) : null}
    </span>
  );
}
