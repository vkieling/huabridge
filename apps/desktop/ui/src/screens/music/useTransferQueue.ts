/**
 * React adapter for the shared transfer queue.
 *
 * One queue instance lives for the mounted Music screen, so switching sources or tabs keeps the
 * running upload and its progress. The queue itself is in `lib/transfer-queue.ts`; this hook only
 * binds it to `useSyncExternalStore`.
 */

import { useState, useSyncExternalStore } from "react";

import { TransferQueue } from "../../lib/transfer-queue";
import type { TransferJob, TransferQueueState } from "../../lib/transfer-queue";

export interface UseTransferQueue {
  state: TransferQueueState;
  enqueue: (jobs: TransferJob[]) => void;
  cancelPending: () => void;
  clearFinished: () => void;
}

export function useTransferQueue(): UseTransferQueue {
  const [queue] = useState(() => new TransferQueue());
  const state = useSyncExternalStore(queue.subscribe, queue.getSnapshot, queue.getSnapshot);
  return {
    state,
    enqueue: queue.enqueue,
    cancelPending: queue.cancelPending,
    clearFinished: queue.clearFinished,
  };
}
