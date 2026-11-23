/**
 * When the sync dialog's Cancel can do something.
 *
 * The Rust command only signals a run that already owns the one-sync slot. Its preflight runs
 * before the slot is claimed, and a run that has finished reading has no boundary left to stop at,
 * so a cancel sent then returns Ok without doing anything. The dialog must therefore wait for the
 * first progress event (proof the backend owns this run) and disable itself once the command
 * settles or every area has finished.
 */

import type { SyncProgress } from "../data/types";

export interface CancelGate {
  busy: boolean;
  /** A progress event for this run arrived, so the backend has claimed its slot. */
  accepted: boolean;
  /** `startSync` returned or rejected; the final refresh may still be running. */
  commandSettled: boolean;
  /** The cancel command is in flight. */
  cancelling: boolean;
  /** The cancel command returned Ok; do not offer a second one. */
  cancelCommandSettled: boolean;
  /** Every requested area is done, failed or skipped, with no boundary left to stop at. */
  allAreasSettled: boolean;
}

export interface CancelControl {
  enabled: boolean;
  label: "Cancel sync" | "Cancelling…" | "Finishing…";
  /** Why the button is disabled, when that is useful to say. */
  hint: string | null;
}

/**
 * True once the session has started an area, not merely announced that it is opening one.
 *
 * The Rust command claims its slot before publishing progress, and its first snapshot for a run is
 * an area turning `running`. The mock publishes an earlier "Opening the session" snapshot with
 * every area still pending, which must not open the cancel gate.
 */
export function syncAccepted(progress: SyncProgress | null): boolean {
  return progress?.areas.some((area) => area.state !== "pending") ?? false;
}

/** True only when the cancel command can still change this run. */
export function canCancelSync(gate: CancelGate): boolean {
  return (
    gate.busy &&
    gate.accepted &&
    !gate.commandSettled &&
    !gate.cancelling &&
    !gate.cancelCommandSettled &&
    !gate.allAreasSettled
  );
}

/** True once every area the session listed will not change again. */
export function allAreasSettled(progress: SyncProgress | null): boolean {
  return (
    progress !== null &&
    progress.areas.length > 0 &&
    progress.areas.every(
      (area) => area.state === "done" || area.state === "failed" || area.state === "skipped",
    )
  );
}

export function cancelControl(gate: CancelGate): CancelControl {
  if (canCancelSync(gate)) {
    return { enabled: true, label: "Cancel sync", hint: null };
  }
  if (gate.cancelling) {
    return {
      enabled: false,
      label: "Cancelling…",
      hint: "Stopping the sync; previously saved data is unchanged.",
    };
  }
  if (gate.commandSettled || gate.cancelCommandSettled || gate.allAreasSettled) {
    return {
      enabled: false,
      label: "Finishing…",
      hint: "The read is finishing; there is no area left to cancel.",
    };
  }
  return {
    enabled: false,
    label: "Cancel sync",
    hint: "Cancel becomes available when the watch starts reading.",
  };
}
