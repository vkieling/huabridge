/**
 * The shell's sync words, kept apart from the Bluetooth link.
 *
 * A finished sync closes the RFCOMM link on purpose, so the link snapshot says "Paired · idle"
 * while a sync is running or after one failed. The pill and the identity block therefore carry a
 * second, independent status: this module turns the shell's own busy/result state into one short
 * label, one tooltip sentence and a stable area count.
 */

import { formatRelative } from "../data/format";
import type {
  LastSyncOutcome,
  LastSyncStatus,
  SyncProgress,
  SyncRun,
} from "../data/types";
import { lastSyncText } from "./connection";

/** The note the Rust app stores on a run cancelled between areas. */
export const CANCELLED_SYNC_NOTE = "The sync was cancelled between areas.";

/**
 * The hint stored on a run whose watch never accepted a connection.
 *
 * Mirrors `UNREACHABLE_SYNC_NOTE` in `apps/desktop/src-tauri/src/dto.rs`. It names the Huawei
 * Health hypothesis as a possibility, never as a fact.
 */
export const UNREACHABLE_SYNC_NOTE =
  "The watch did not answer the Bluetooth connection. If Huawei Health on your phone is connected to the watch, it may be holding the link: close Huawei Health or turn off Bluetooth on the phone, then sync again.";

export type SyncTone = "idle" | "busy" | "ok" | "warning" | "error";

/** Where the words come from: the live run, a terminal result, saved history, or nothing. */
export type SyncStatusSource = "live" | "result" | "history" | "none";

/** A completed area count, or null before the session lists its areas. */
export interface SyncProgressSummary {
  done: number;
  total: number;
  /** `2 of 5 areas`, singular when one. */
  text: string;
}

/** Everything the pill and the identity block need to draw the sync state. */
export interface SyncStatusView {
  /** Short label: `Syncing`, `Synced`, `Sync failed`. */
  label: string;
  /** Full sentence for the tooltip. */
  detail: string;
  /** Short trailing context for the identity block: a time or the area count. */
  context: string | null;
  tone: SyncTone;
  /** True from the accepted start through cancellation teardown. */
  busy: boolean;
  /** Lets the shell avoid repeating saved history in a second line. */
  source: SyncStatusSource;
  progress: SyncProgressSummary | null;
}

export interface SyncStatusInput {
  busy: boolean;
  cancelling: boolean;
  progress: SyncProgress | null;
  run: SyncRun | null;
  error: string | null;
  /** A failed cancel command; the run itself may still be reading. */
  cancelError?: string | null;
  last: LastSyncStatus | null | undefined;
  now: string;
}

/** Counts the areas that will not change again, keeping the total the session listed. */
export function syncProgressSummary(
  progress: SyncProgress | null,
): SyncProgressSummary | null {
  if (!progress || progress.areas.length === 0) return null;
  const total = progress.areas.length;
  const done = progress.areas.filter(
    (area) =>
      area.state === "done" || area.state === "failed" || area.state === "skipped",
  ).length;
  return {
    done,
    total,
    text: `${done} of ${total} ${total === 1 ? "area" : "areas"}`,
  };
}

/** The outcome a finished run represents, matching the Rust app's stored history. */
export function syncRunOutcome(run: SyncRun): LastSyncOutcome {
  if (run.note === CANCELLED_SYNC_NOTE) return "cancelled";
  const failed = run.areas.filter((area) => area.state === "failed").length;
  const read = run.areas.filter((area) => area.state === "done").length;
  if (run.ok) return "ok";
  if (failed === 0) return "storeFailed";
  // Nothing was read: a dead link is a failed run even when later areas are skipped, not failed.
  if (read === 0) return "failed";
  if (failed === run.areas.length) return "failed";
  return "partial";
}

const OUTCOME_LABEL: Record<LastSyncOutcome, string> = {
  ok: "Synced",
  partial: "Partly synced",
  failed: "Sync failed",
  cancelled: "Sync cancelled",
  storeFailed: "Sync not saved",
};

const OUTCOME_TONE: Record<LastSyncOutcome, SyncTone> = {
  ok: "ok",
  partial: "warning",
  failed: "error",
  cancelled: "warning",
  storeFailed: "warning",
};

/** What a finished run says on the pill, in the dialog and in the Device sync log. */
export interface SyncRunSummary {
  /** The run's shape, independent of the stored outcome enum. */
  kind: "ok" | "partial" | "unreachable" | "failed" | "cancelled" | "storeFailed";
  /** Short label, e.g. `Partial · 3 of 6 read` or `Watch unreachable`. */
  label: string;
  tone: SyncTone;
  /** One sentence for the tooltip and the dialog footer. */
  detail: string;
  /** Areas read in this run. */
  read: number;
  /** Areas the run listed. */
  total: number;
  /** Areas that failed. */
  failed: number;
  /** Areas that were not read (capability gate or an unreachable watch). */
  skipped: number;
  /** At least one area's link never opened in this run. */
  unreachable: boolean;
}

/** True for a run that stopped because the watch never accepted a connection. */
function stoppedUnreachable(run: SyncRun): boolean {
  return run.unreachable === true;
}
/**
 * The one place a finished run's words come from.
 *
 * "Read" counts areas that actually answered, so a dead link with one failed area and five skipped
 * ones can never read as a partial sync: it says the watch was unreachable instead.
 */
export function syncRunSummary(run: SyncRun): SyncRunSummary {
  const total = run.areas.length;
  const read = run.areas.filter((area) => area.state === "done").length;
  const failed = run.areas.filter((area) => area.state === "failed").length;
  const skipped = run.areas.filter((area) => area.state === "skipped").length;
  const unreachable = stoppedUnreachable(run);
  const base = { read, total, failed, skipped, unreachable };

  if (run.note === CANCELLED_SYNC_NOTE) {
    return {
      ...base,
      kind: "cancelled",
      label: OUTCOME_LABEL.cancelled,
      tone: OUTCOME_TONE.cancelled,
      detail:
        "The sync was cancelled before the areas were saved; previously saved data is unchanged.",
    };
  }
  if (unreachable && read === 0) {
    return {
      ...base,
      kind: "unreachable",
      label: "Watch unreachable",
      tone: "error",
      detail: run.note ?? UNREACHABLE_SYNC_NOTE,
    };
  }
  if (run.ok) {
    return {
      ...base,
      kind: "ok",
      label: OUTCOME_LABEL.ok,
      tone: OUTCOME_TONE.ok,
      detail: "Every area answered.",
    };
  }
  if (read === 0 && failed > 0) {
    return {
      ...base,
      kind: "failed",
      label: OUTCOME_LABEL.failed,
      tone: OUTCOME_TONE.failed,
      detail: "No area answered; the session or transport failed.",
    };
  }
  if (failed === 0) {
    return {
      ...base,
      kind: "storeFailed",
      label: OUTCOME_LABEL.storeFailed,
      tone: OUTCOME_TONE.storeFailed,
      detail: run.note ?? "The read was not saved.",
    };
  }
  return {
    ...base,
    kind: "partial",
    label: `Partial · ${read} of ${total} read`,
    tone: OUTCOME_TONE.partial,
    // The Huawei-Health hint belongs to a run where at least one area's link never opened, and
    // only to that run: an ordinary partial failure keeps its own counts.
    detail: unreachable
      ? UNREACHABLE_SYNC_NOTE
      : `${read} of ${total} areas read; ${failed} failed.`,
  };
}

function statusFromLast(last: LastSyncStatus, now: string): SyncStatusView {
  const outcome = last.outcome;
  const read = last.readAreas;
  const total = last.totalAreas;
  // A dead link with no area read is not "partly synced": say what the user needs to know.
  const unreachable = last.unreachable === true && read === 0;
  return {
    label: unreachable
      ? "Watch unreachable"
      : outcome === "partial" && total > 0
        ? `Partial · ${read} of ${total} read`
        : OUTCOME_LABEL[outcome],
    detail: lastSyncText(last, now),
    context: formatRelative(last.finishedAt, now),
    tone: unreachable ? "error" : OUTCOME_TONE[outcome],
    busy: false,
    source: "history",
    progress: null,
  };
}

function statusFromRun(run: SyncRun, now: string): SyncStatusView {
  const summary = syncRunSummary(run);
  const records = `${run.records} ${run.records === 1 ? "record" : "records"}`;
  // A cancelled run does not persist the areas it read; do not imply they were saved.
  const detail =
    summary.kind === "cancelled"
      ? summary.detail
      : `${summary.detail} · ${records}`;
  return {
    label: summary.label,
    detail,
    context: formatRelative(run.finishedAt, now),
    tone: summary.tone,
    busy: false,
    source: "result",
    progress: null,
  };
}

/**
 * The shell's one sync status.
 *
 * The live run wins over the saved history, and an error wins over history only when no run came
 * back. A busy sync is never described with the link's phase: the two facts answer different
 * questions.
 */
export function syncStatusView(input: SyncStatusInput): SyncStatusView {
  const { busy, cancelling, progress, run, error, cancelError, last, now } = input;

  if (busy) {
    const summary = syncProgressSummary(progress);
    if (cancelling) {
      return {
        label: "Cancelling",
        detail: "Stopping the sync; previously saved data is unchanged.",
        context: summary?.text ?? null,
        tone: "busy",
        busy: true,
        source: "live",
        progress: summary,
      };
    }
    const stageDetail = progress
      ? `${progress.stage} · ${summary?.text ?? "listing the areas"}`
      : "Opening a session and reading the selected areas.";
    return {
      label: "Syncing",
      detail: cancelError ? `Cancel failed: ${cancelError}` : stageDetail,
      context: summary?.text ?? null,
      tone: "busy",
      busy: true,
      source: "live",
      progress: summary,
    };
  }

  if (run) return statusFromRun(run, now);
  if (error) {
    return {
      label: "Sync failed",
      detail: error,
      context: null,
      tone: "error",
      busy: false,
      source: "result",
      progress: null,
    };
  }
  if (last) return statusFromLast(last, now);
  return {
    label: "Not synced",
    detail: "No sync history on this computer yet.",
    context: null,
    tone: "idle",
    busy: false,
    source: "none",
    progress: null,
  };
}
