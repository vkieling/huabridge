/**
 * Sync progress dialog. The per-area list and the bar are both drawn from the same
 * `SyncProgress`, and the bar's fraction is recomputed by `syncFraction`, never typed in.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { Link } from "react-router-dom";

import type { SyncProgress, SyncRun } from "../data/types";
import { formatDuration } from "../data/format";
import { sanitizeWatchName } from "../lib/identity";
import { isStalePairingMessage } from "../lib/stale-pairing";
import type { CancelControl } from "../lib/sync-cancel";
import { syncRunSummary } from "../lib/sync-status";
import { IconClose } from "./icons";
import { StalePairingNotice } from "./StalePairingNotice";
import { Pill } from "./ui";

const STATE_TONE = {
  pending: "neutral",
  running: "accent",
  done: "positive",
  failed: "negative",
  skipped: "outline",
} as const;

const STATE_LABEL = {
  pending: "Waiting",
  running: "Reading",
  done: "Read",
  failed: "Failed",
  skipped: "Skipped",
} as const;

/** The dialog's title for a finished run, or the live phase sentence before one exists. */
export function syncDialogTitle(run: SyncRun | null, cancelling: boolean): string {
  if (!run) return cancelling ? "Cancelling the sync" : "Syncing the watch";
  const summary = syncRunSummary(run);
  switch (summary.kind) {
    case "cancelled":
      return "Sync cancelled";
    case "ok":
      return "Sync finished";
    case "unreachable":
      return "The watch did not answer";
    case "failed":
      return "Sync failed; no area answered";
    case "storeFailed":
      return "Sync finished; not saved";
    case "partial":
      return `Sync finished · ${summary.read} of ${summary.total} read`;
  }
}

/**
 * The pill word for one area.
 *
 * A skipped area whose message starts with "Not read:" was never attempted (an unreachable watch
 * or a cancelled run), which is different from a capability gate skip.
 */
export function syncAreaStateLabel(area: {
  state: keyof typeof STATE_LABEL;
  message: string | null;
}): string {
  return area.state === "skipped" && area.message?.startsWith("Not read:")
    ? "Not read"
    : STATE_LABEL[area.state];
}

export function SyncDialog({
  open,
  onClose,
  progress,
  run,
  error,
  onCancel,
  busy,
  cancelling = false,
  cancel,
  cancelError = null,
}: {
  open: boolean;
  onClose: () => void;
  progress: SyncProgress | null;
  run: SyncRun | null;
  error: string | null;
  onCancel: () => void;
  busy: boolean;
  /** The user asked to stop; the run stays busy until it closes its session. */
  cancelling?: boolean;
  /** Whether Cancel can still change the run, and what to call it. */
  cancel: CancelControl;
  /** A cancel command rejection; the run itself may still be reading. */
  cancelError?: string | null;
}) {
  const areas = run?.areas ?? progress?.areas ?? [];
  const fraction = run ? 1 : progress?.fraction ?? 0;
  const summary = run ? syncRunSummary(run) : null;
  const cancelled = summary?.kind === "cancelled";
  // A run with no area read is a dead link, not a partial sync. `unreachable` says the link never
  // opened (the typed `FetchStop`), which is a different repair from a session that failed later.
  const title = syncDialogTitle(run, cancelling);
  // A stale pairing has one repair (pair again), so it replaces the session's technical sentence.
  const stalePairing = isStalePairingMessage(error) || isStalePairingMessage(run?.note);

  return (
    <Dialog.Root open={open} onOpenChange={(next) => (next ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="sync-dialog-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">{title}</Dialog.Title>
              <Dialog.Description id="sync-dialog-sub" className="dialog-sub">
                {run
                  ? cancelled
                    ? `${formatDuration(run.durationMs / 1000)} · not saved · ${sanitizeWatchName(run.deviceName)}`
                    : summary?.kind === "unreachable"
                      ? `${formatDuration(run.durationMs / 1000)} · no area read · ${sanitizeWatchName(run.deviceName)}`
                      : `${formatDuration(run.durationMs / 1000)} · ${summary?.read ?? 0} of ${summary?.total ?? 0} read · ${run.records} records · ${sanitizeWatchName(run.deviceName)}`
                  : progress
                    ? progress.stage
                    : "Opening a session and reading the selected areas."}
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label="Close">
                <IconClose />
              </button>
            </Dialog.Close>
          </div>

          <div className="progress-track" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round(fraction * 100)} aria-label="Sync progress">
            <div className="progress-fill" style={{ width: `${Math.round(fraction * 100)}%` }} />
          </div>

          <div className="stack-sm" style={{ marginTop: 14 }}>
            {areas.map((area) => (
              <div key={area.area} className="list-row" style={{ minHeight: 38, padding: "6px 0" }}>
                <span className="list-title grow">{area.label}</span>
                {area.records !== null ? (
                  <span className="small muted num">{area.records} records</span>
                ) : null}
                {area.message ? <span className="small muted">{area.message}</span> : null}
                <Pill tone={STATE_TONE[area.state]}>{syncAreaStateLabel(area)}</Pill>
              </div>
            ))}
            {areas.length === 0 && !run ? (
              <p className="small muted">The session has not listed its areas yet.</p>
            ) : null}
          </div>

          {stalePairing ? <StalePairingNotice onClose={onClose} /> : null}
          {error && !stalePairing ? (
            <p className="small neg" style={{ marginTop: 12, color: "var(--negative)" }}>{error}</p>
          ) : null}

          {run ? (
            <div className="inline" style={{ marginTop: 16 }}>
              <Pill tone={summary?.tone === "error" ? "negative" : summary?.tone === "warning" ? "warning" : "positive"}>
                {cancelled ? "Not saved" : `${run.records} records`}
              </Pill>
              <span className="small muted">
                {stalePairing
                  ? "The saved pairing is no longer accepted; pair again to read the watch."
                  : (summary?.detail ?? "")}
              </span>
            </div>
          ) : null}

          {cancelError ? (
            <p className="small" role="alert" style={{ marginTop: 12, color: "var(--negative)" }}>
              Cancel failed: {cancelError}
            </p>
          ) : null}

          <div className="inline" style={{ marginTop: 18, justifyContent: "flex-end" }}>
            {busy ? (
              <button
                type="button"
                className="btn"
                onClick={onCancel}
                disabled={!cancel.enabled}
                title={cancel.hint ?? undefined}
              >
                {cancel.label}
              </button>
            ) : null}
            {run ? (
              <Link className="btn" to="/device" onClick={onClose}>
                Open device
              </Link>
            ) : null}
            <button type="button" className="btn btn-primary" onClick={onClose}>
              {busy ? "Run in background" : "Close"}
            </button>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
