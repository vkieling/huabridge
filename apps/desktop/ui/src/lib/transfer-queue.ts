/**
 * The shared transfer queue: confirmed uploads run one at a time, in order.
 *
 * The watch takes one Bluetooth connection for a music upload and restarts an interrupted transfer
 * from zero (`docs/data/music-upload.md`, "Cut-off and resume"), so the queue never overlaps two
 * jobs and never retries a failed one. It is a plain class, not a hook, so the ordering rules can be
 * tested without a DOM; `screens/music/useTransferQueue.ts` is the React adapter.
 *
 * A job only exists after the user confirmed a batch. The class never asks for confirmation and
 * none of its state is persisted: leaving the screen drops the queue, while the Rust upload that is
 * already running finishes on its own connection.
 */

import type { MusicUploadProgress, MusicUploadResult } from "../data/types";
import { isStalePairingMessage } from "./stale-pairing";

/** One confirmed upload. `run` is called exactly once, after the preceding job finishes. */
export interface TransferJob {
  id: string;
  label: string;
  detail?: string;
  bytes: number;
  run: (onProgress: (progress: MusicUploadProgress) => void) => Promise<MusicUploadResult>;
}

export type TransferItemStatus = "pending" | "running" | "done" | "failed" | "cancelled";

/** What the queue panel shows for one job. */
export interface TransferItem {
  id: string;
  label: string;
  detail?: string;
  bytes: number;
  status: TransferItemStatus;
  progress: MusicUploadProgress | null;
  result: MusicUploadResult | null;
  error: string | null;
  /** The failed upload looks like a stale pairing; show its own notice instead of a generic error. */
  stalePairing: boolean;
  startedAt: number | null;
  finishedAt: number | null;
}

export interface TransferQueueState {
  items: TransferItem[];
  running: boolean;
  pending: number;
  /** Done, failed or cancelled items still on screen. */
  settled: number;
}

const EMPTY_STATE: TransferQueueState = {
  items: [],
  running: false,
  pending: 0,
  settled: 0,
};

function describeFailure(error: unknown): string {
  if (error instanceof Error && error.message.trim().length > 0) return error.message;
  return "The upload failed without a message.";
}

/**
 * Sequential queue with an external store interface.
 *
 * `subscribe`/`getSnapshot` fit `useSyncExternalStore`; the snapshot object is replaced on every
 * change and the item array is copied, so React sees a new value. Subscribing before a job exists is
 * safe and yields an empty queue.
 */
export class TransferQueue {
  private jobs = new Map<string, TransferJob>();
  private items: TransferItem[] = [];
  private snapshotValue: TransferQueueState = EMPTY_STATE;
  private listeners = new Set<(state: TransferQueueState) => void>();
  private pumping = false;
  private idleWaiters: (() => void)[] = [];
  private readonly now: () => number;

  constructor(now: () => number = () => Date.now()) {
    this.now = now;
  }

  /** Adds jobs in order and starts the first pending one; a duplicate ID is ignored. */
  enqueue = (jobs: TransferJob[]): void => {
    let added = false;
    for (const job of jobs) {
      if (this.jobs.has(job.id)) continue;
      this.jobs.set(job.id, job);
      this.items.push({
        id: job.id,
        label: job.label,
        ...(job.detail === undefined ? {} : { detail: job.detail }),
        bytes: job.bytes,
        status: "pending",
        progress: null,
        result: null,
        error: null,
        stalePairing: false,
        startedAt: null,
        finishedAt: null,
      });
      added = true;
    }
    if (!added) return;
    this.emit();
    void this.pump();
  };

  /**
   * Cancels every item that has not started. The running upload cannot be stopped: the watch owns
   * that connection, and interrupting it would only make the watch start over.
   */
  cancelPending = (): void => {
    let changed = false;
    for (const item of this.items) {
      if (item.status !== "pending") continue;
      item.status = "cancelled";
      item.finishedAt = this.now();
      changed = true;
    }
    if (changed) {
      this.emit();
      this.resolveIdleIfDone();
    }
  };

  /** Removes done, failed and cancelled rows; pending and running items stay. */
  clearFinished = (): void => {
    const keep = this.items.filter(
      (item) => item.status === "pending" || item.status === "running",
    );
    if (keep.length === this.items.length) return;
    for (const item of this.items) {
      if (!keep.includes(item)) this.jobs.delete(item.id);
    }
    this.items = keep;
    this.emit();
  };

  subscribe = (listener: (state: TransferQueueState) => void): (() => void) => {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  };

  getSnapshot = (): TransferQueueState => this.snapshotValue;

  /** Resolves when no job is running or waiting. Used by tests and by callers that must wait. */
  whenIdle = (): Promise<void> => {
    if (!this.pumping && !this.hasWork()) return Promise.resolve();
    return new Promise((resolve) => {
      this.idleWaiters.push(resolve);
    });
  };

  private hasWork(): boolean {
    return this.items.some((item) => item.status === "pending" || item.status === "running");
  }

  private async pump(): Promise<void> {
    if (this.pumping) return;
    this.pumping = true;
    try {
      for (;;) {
        const item = this.items.find((candidate) => candidate.status === "pending");
        if (!item) break;
        const job = this.jobs.get(item.id);
        if (!job) {
          item.status = "cancelled";
          item.finishedAt = this.now();
          this.emit();
          continue;
        }

        item.status = "running";
        item.startedAt = this.now();
        this.emit();
        try {
          const result = await job.run((progress) => {
            item.progress = progress;
            this.emit();
          });
          item.status = "done";
          item.result = result;
          item.error = null;
        } catch (error) {
          const message = describeFailure(error);
          item.status = "failed";
          item.error = message;
          item.stalePairing = isStalePairingMessage(message);
        } finally {
          item.progress = null;
          item.finishedAt = this.now();
          this.emit();
        }
      }
    } finally {
      this.pumping = false;
      this.resolveIdleIfDone();
    }
  }

  private resolveIdleIfDone(): void {
    if (this.hasWork()) return;
    const waiters = this.idleWaiters;
    this.idleWaiters = [];
    for (const resolve of waiters) resolve();
  }

  private emit(): void {
    const items = this.items.map((item) => ({
      ...item,
      progress: item.progress === null ? null : { ...item.progress },
    }));
    this.snapshotValue = {
      items,
      running: items.some((item) => item.status === "running"),
      pending: items.filter((item) => item.status === "pending").length,
      settled: items.filter(
        (item) => item.status === "done" || item.status === "failed" || item.status === "cancelled",
      ).length,
    };
    for (const listener of this.listeners) listener(this.snapshotValue);
  }
}
