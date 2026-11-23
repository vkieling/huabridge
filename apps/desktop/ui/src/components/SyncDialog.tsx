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
import { CANCELLED_SYNC_NOTE } from "../lib/sync-status";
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
  const failedAreas = run?.areas.filter((area) => area.state === "failed") ?? [];
  // A run where nothing answered is a session/transport failure; a run with some areas read is a
  // partial sync. The RFCOMM link is closed after either, so only the first is a failed session.
  const noAreaAnswered =
    run !== null && run.areas.length > 0 && failedAreas.length === run.areas.length;
  const cancelled = run?.note === CANCELLED_SYNC_NOTE;
  const title = run
    ? cancelled
      ? "Sync cancelled"
      : run.ok
        ? "Sync finished"
        : noAreaAnswered
          ? "Sync failed; no area answered"
          : "Sync finished with failed areas"
    : cancelling
      ? "Cancelling the sync"
      : "Syncing the watch";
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
                    : `${formatDuration(run.durationMs / 1000)} · ${run.records} records · ${sanitizeWatchName(run.deviceName)}`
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
                <Pill tone={STATE_TONE[area.state]}>{STATE_LABEL[area.state]}</Pill>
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
              <Pill tone={cancelled ? "warning" : run.ok ? "positive" : "warning"}>
                {cancelled ? "Not saved" : `${run.records} records`}
              </Pill>
              <span className="small muted">
                {cancelled
                  ? "The sync was cancelled before the areas were saved; previously saved data is unchanged."
                  : stalePairing
                    ? "The saved pairing is no longer accepted; pair again to read the watch."
                    : run.ok
                      ? "Every area answered."
                      : noAreaAnswered
                        ? "No area answered; the session or transport failed."
                        : `${failedAreas.length} ${failedAreas.length === 1 ? "area" : "areas"} failed; the rest were read.`}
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
