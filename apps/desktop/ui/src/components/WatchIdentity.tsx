/**
 * The sidebar's watch identity block: model thumbnail, safe name and the link state.
 *
 * Extracted from the shell so the identity rules live in one place. The name comes from
 * `watchDisplayName`, which rejects legacy address-like values; the drawing comes from the local
 * model-keyed catalog and is generic unless the model is the verified Watch Fit 4. The block never
 * prints the Bluetooth address: that stays in the link snapshot for selection and protocol use.
 */

import { formatRelative } from "../data/format";
import type { ConnectionSnapshot, StartupStatus } from "../data/types";
import {
  batteryTone,
  connectionLinkDetail,
  connectionStatusDetail,
  hasActiveSession,
} from "../lib/connection";
import { watchDisplayName } from "../lib/identity";
import { linkLabel, startupLinkDetail } from "../lib/startup";
import { syncStatusView } from "../lib/sync-status";
import type { SyncStatusView } from "../lib/sync-status";
import { watchArtwork } from "../lib/watch-art";
import { IconBattery, IconRefresh } from "./icons";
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
  /** The remembered watch's startup state, when the shell has read it. */
  startup?: StartupStatus | null;
}

/** The sidebar identity row: who the watch is, its link, and the last or current read. */
export function WatchIdentity({ link, now, sync, startup }: WatchIdentityProps) {
  const name = watchDisplayName(link);
  const artwork = watchArtwork(link);
  const statusLabel = linkLabel(link, startup);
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
  // The link line already carries the saved last sync. A second line only says something new
  // while a run is live or has a terminal result for this selection.
  const showSync = Boolean(link?.deviceId) && (syncView.source === "live" || syncView.source === "result");
  // While the sync line is present, keep saved history out of the link line as well: the live or
  // terminal run is the one status that matters, not the previous run's relative time.
  const statusDetail = showSync
    ? (startupLinkDetail(link, startup) ?? connectionLinkDetail(link))
    : (startupLinkDetail(link, startup) ?? connectionStatusDetail(link, now));

  return (
    <div className="device-row" data-model={artwork.key}>
      <span className="device-thumb" title={artwork.label}>
        <WatchArt model={artwork.key} size={35} />
      </span>
      <div className="device-copy">
        <div className="device-name device-name-clamp" title={name}>
          {name}
        </div>
        <div className="device-meta" title={statusDetail}>
          {startup?.phase === "checking" ? (
            statusDetail
          ) : hasActiveSession(link) ? (
            <>
              {statusLabel} ·{" "}
              <span className="device-battery">
                <IconBattery
                  className="battery-level"
                  level={link?.batteryPercent ?? null}
                  charging={link?.charging}
                  data-battery-tone={batteryTone(link?.batteryPercent)}
                />
                {link?.batteryPercent ?? "—"}%
              </span>{" "}
              · {formatRelative(link?.since ?? now, now)}
            </>
          ) : (
            statusDetail
          )}
        </div>
        {showSync ? (
          <div className="device-sync" data-sync-state={syncView.tone} title={syncView.detail}>
            {syncView.busy ? <IconRefresh className="spin device-sync-icon" /> : null}
            <span className="device-sync-label">{syncView.label}</span>
            {syncView.context ? (
              <span className="device-sync-context"> · {syncView.context}</span>
            ) : null}
          </div>
        ) : null}
      </div>
      <span className="device-dot" data-phase={link?.phase ?? "disconnected"} aria-hidden />
    </div>
  );
}
