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
  if (run.ok) return "ok";
  if (failed === 0) return "storeFailed";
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

function statusFromLast(last: LastSyncStatus, now: string): SyncStatusView {
  const outcome = last.outcome;
  return {
    label: OUTCOME_LABEL[outcome],
    detail: lastSyncText(last, now),
    context: formatRelative(last.finishedAt, now),
    tone: OUTCOME_TONE[outcome],
    busy: false,
    source: "history",
    progress: null,
  };
}

function statusFromRun(run: SyncRun, now: string): SyncStatusView {
  const outcome = syncRunOutcome(run);
  const failedAreas = run.areas.filter((area) => area.state === "failed").length;
  const records = `${run.records} ${run.records === 1 ? "record" : "records"}`;
  // A cancelled run does not persist the areas it read; do not imply they were saved.
  const detail =
    outcome === "cancelled"
      ? "The sync was cancelled before the areas were saved; previously saved data is unchanged."
      : `${lastSyncText({ finishedAt: run.finishedAt, outcome, failedAreas }, now)} · ${records}`;
  return {
    label: OUTCOME_LABEL[outcome],
    detail,
    context: formatRelative(run.finishedAt, now),
    tone: OUTCOME_TONE[outcome],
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
    detail: "No sync history on this Mac yet.",
    context: null,
    tone: "idle",
    busy: false,
    source: "none",
    progress: null,
  };
}
