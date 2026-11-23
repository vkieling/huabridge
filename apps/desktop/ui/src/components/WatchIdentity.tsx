/**
 * The sidebar's watch identity block: model thumbnail, safe name and the link state.
 *
 * Extracted from the shell so the identity rules live in one place. The name comes from
 * `watchDisplayName`, which rejects legacy address-like values; the drawing comes from the local
 * model-keyed catalog and is generic unless the model is the verified Watch Fit 4. The block never
 * prints the Bluetooth address: that stays in the link snapshot for selection and protocol use.
 */

import { formatRelative } from "../data/format";
import type { ConnectionSnapshot } from "../data/types";
import { connectionStatusDetail, connectionStatusLabel, hasActiveSession } from "../lib/connection";
import { watchDisplayName } from "../lib/identity";
import { syncStatusView } from "../lib/sync-status";
import type { SyncStatusView } from "../lib/sync-status";
import { watchArtwork } from "../lib/watch-art";
import { IconRefresh } from "./icons";
import { WatchArt } from "./WatchArt";

interface WatchIdentityProps {
  /** The current link snapshot, or nothing while it loads. */
  link: ConnectionSnapshot | null | undefined;
  /** The shell's one clock reading, so relative text is stable between renders. */
  now: string;
  /**
   * The shell's sync status. The identity block stands alone in tests and the mobile menu, so it
   * falls back to the saved last-sync history when the shell does not pass a live one.
   */
  sync?: SyncStatusView;
}

/** The sidebar identity row: who the watch is, its link, and the last or current read. */
export function WatchIdentity({ link, now, sync }: WatchIdentityProps) {
  const name = watchDisplayName(link);
  const artwork = watchArtwork(link);
  const statusLabel = connectionStatusLabel(link);
  const statusDetail = connectionStatusDetail(link, now);
  const syncView =
    sync ??
    syncStatusView({
      busy: false,
      cancelling: false,
      progress: null,
      run: null,
      error: null,
      last: link?.lastSync,
      now,
    });

  return (
    <div className="device-row" data-model={artwork.key}>
      <span className="device-thumb" title={artwork.label}>
        <WatchArt model={artwork.key} />
      </span>
      <div className="device-copy">
        <div className="device-name" title={name}>
          {name}
        </div>
        <div className="device-meta" title={statusDetail}>
          {hasActiveSession(link)
            ? `${statusLabel} · ${link?.batteryPercent ?? "—"}% · ${formatRelative(link?.since ?? now, now)}`
            : statusDetail}
        </div>
        <div className="device-sync" data-sync-state={syncView.tone} title={syncView.detail}>
          {syncView.busy ? <IconRefresh className="spin device-sync-icon" /> : null}
          <span className="device-sync-label">{syncView.label}</span>
          {syncView.context ? (
            <span className="device-sync-context"> · {syncView.context}</span>
          ) : null}
        </div>
      </div>
      <span className="device-dot" data-phase={link?.phase ?? "disconnected"} aria-hidden />
    </div>
  );
}
