/**
 * Sync progress dialog. The per-area list and the bar are both drawn from the same
 * `SyncProgress`, and the bar's fraction is recomputed by `syncFraction`, never typed in.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { Link } from "react-router-dom";

import type { SyncProgress, SyncRun } from "../data/types";
import { formatDuration } from "../data/format";
import { isStalePairingMessage } from "../lib/stale-pairing";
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
}: {
  open: boolean;
  onClose: () => void;
  progress: SyncProgress | null;
  run: SyncRun | null;
  error: string | null;
  onCancel: () => void;
  busy: boolean;
}) {
  const areas = run?.areas ?? progress?.areas ?? [];
  const fraction = run ? 1 : progress?.fraction ?? 0;
  // A stale pairing has one repair (pair again), so it replaces the session's technical sentence.
  const stalePairing = isStalePairingMessage(error) || isStalePairingMessage(run?.note);

  return (
    <Dialog.Root open={open} onOpenChange={(next) => (next ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="sync-dialog-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">
                {run ? (run.ok ? "Sync finished" : "Sync finished with a failed area") : "Syncing the watch"}
              </Dialog.Title>
              <Dialog.Description id="sync-dialog-sub" className="dialog-sub">
                {run
                  ? `${formatDuration(run.durationMs / 1000)} · ${run.records} records · ${run.deviceName}`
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
              <Pill tone={run.ok ? "positive" : "warning"}>
                {run.records} records
              </Pill>
              <span className="small muted">
                {stalePairing
                  ? "The stored credential is stale; pair again to read the watch."
                  : run.ok
                    ? "Every area answered."
                    : "One area failed; the rest were read."}
              </span>
            </div>
          ) : null}

          <div className="inline" style={{ marginTop: 18, justifyContent: "flex-end" }}>
            {busy ? (
              <button type="button" className="btn" onClick={onCancel}>
                Cancel sync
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
