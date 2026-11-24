/**
 * The words the shell uses for the link.
 *
 * Three facts are kept apart on purpose: whether this Mac holds a verified pairing, whether a
 * Bluetooth session is open right now, and when the watch last answered a sync. A finished sync
 * closes the RFCOMM link by design, so "disconnected" alone must not read as "unpaired".
 */

import { formatRelative } from "../data/format";
import type { ConnectionPhase, ConnectionSnapshot, LastSyncStatus } from "../data/types";

const PHASE_LABEL: Record<ConnectionPhase, string> = {
  disconnected: "Disconnected",
  discovering: "Discovering",
  connecting: "Connecting",
  authenticating: "Authenticating",
  connected: "Connected",
  failed: "Session failed",
};

/** True while this app is opening, authenticating or holding a session. */
export function hasActiveSession(link: ConnectionSnapshot | null | undefined): boolean {
  return (
    link?.phase === "discovering" ||
    link?.phase === "connecting" ||
    link?.phase === "authenticating" ||
    link?.phase === "connected"
  );
}

/** The last finished sync in plain words; a closed link does not erase it. */
export function lastSyncText(
  last: LastSyncStatus | null | undefined,
  now: string,
): string {
  // No record is not proof that a sync never ran: the snapshot may predate the history or the log
  // may be missing. Say what is known instead of inventing "never".
  if (!last) return "no sync history";
  const when = formatRelative(last.finishedAt, now);
  switch (last.outcome) {
    case "ok":
      return `synced ${when}`;
    case "partial": {
      if (last.unreachable && last.readAreas === 0) {
        return `the watch did not answer the Bluetooth connection ${when}`;
      }
      const counts =
        last.totalAreas > 0
          ? `${last.readAreas} of ${last.totalAreas} areas read`
          : `${last.failedAreas} ${last.failedAreas === 1 ? "area" : "areas"} failed`;
      return last.unreachable
        ? `synced ${when}, ${counts}; the watch stopped accepting connections`
        : `synced ${when}, ${counts}, ${last.failedAreas} failed`;
    }
    case "failed":
      return last.unreachable
        ? `the watch did not answer the Bluetooth connection ${when}`
        : `last sync failed ${when}`;
    case "cancelled":
      return `last sync was cancelled ${when}`;
    case "storeFailed":
      return `last sync was read but not saved ${when}`;
  }
}

/**
 * The short label for the sidebar and the top bar.
 *
 * A verified pairing with no open session is `Paired · idle`; the missing RFCOMM link is intended.
 * A failed phase with a saved pairing keeps saying `Session failed`, so a transport error is not
 * mistaken for a pairing problem.
 */
export function connectionStatusLabel(link: ConnectionSnapshot | null | undefined): string {
  if (hasActiveSession(link)) return PHASE_LABEL[link?.phase ?? "disconnected"];
  if (link?.pairing === "attention") return "Pairing needs attention";
  if (link?.phase === "failed") return PHASE_LABEL.failed;
  if (link?.pairing === "paired") return "Paired · idle";
  if (link?.pairing === "pending") return "Pairing incomplete";
  return "Disconnected";
}

/** The tooltip sentence for the link alone, without the last sync's time or outcome. */
export function connectionLinkDetail(link: ConnectionSnapshot | null | undefined): string {
  if (!link?.deviceId) return "No watch selected";
  if (hasActiveSession(link)) return link.detail;
  if (link.pairing === "attention") {
    return "The watch rejected this Mac's saved pairing. Pair again to continue.";
  }
  if (link.phase === "failed") return "Session failed";
  if (link.pairing === "paired") return "Paired · idle";
  if (link.pairing === "pending") return "Pairing incomplete · pair again";
  return "Not paired · pair to read the watch";
}

/** The tooltip sentence for the same state, with the last sync when there is one. */
export function connectionStatusDetail(
  link: ConnectionSnapshot | null | undefined,
  now: string,
): string {
  const linkDetail = connectionLinkDetail(link);
  if (!link?.deviceId || hasActiveSession(link)) return linkDetail;
  if (link.pairing === "attention" || link.pairing === "pending") return linkDetail;
  if (link.phase === "failed") {
    return `${linkDetail} · ${lastSyncText(link.lastSync, now)}`;
  }
  if (link.pairing === "paired") {
    return `${linkDetail} · ${lastSyncText(link.lastSync, now)}`;
  }
  return linkDetail;
}
