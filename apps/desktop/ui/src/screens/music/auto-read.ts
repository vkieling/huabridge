/**
 * The one automatic music read per visit to On watch.
 *
 * The list is a cached snapshot, so a visit to On watch starts one music-only read when the
 * snapshot has aged past the stale window or an upload/delete has not been reflected by a read
 * yet. The read goes through the shell's ordinary `openSync(["music"])` path: the same guard,
 * progress dialog, cancellation and final refresh as a manual Sync now.
 *
 * The visit is the unit of restraint. Entering On watch arms one automatic attempt; leaving it
 * disarms the attempt, so coming back is a new visit. If the watch is busy when the visit starts,
 * the attempt is remembered once and made when the operation finishes; it is never put in a retry
 * loop. A failure leaves the saved list and the screen's existing stale warning in place, and the
 * visit has spent its one attempt.
 */

import { useEffect, useMemo, useRef, useSyncExternalStore } from "react";

/** A music read older than this makes On watch read again on the next visit. */
export const MUSIC_AUTO_READ_STALE_MS = 15 * 60 * 1_000;

/** The two successful-read timestamps the music snapshot can offer. */
export interface MusicReadEvidence {
  /** The snapshot's write time (`MusicLibrary.readAt`). */
  libraryReadAt: string | null | undefined;
  /** The music area's last successful run (`AreaSyncStatus.lastOkAt`). */
  lastOkAt: string | null | undefined;
}

/**
 * The newest successful music read the evidence can prove, in milliseconds, or null when neither
 * timestamp is usable.
 *
 * Both values are evidence of the same fact from two places: the store's snapshot write and the
 * area's last `ok` run. A failed run contributes neither. Taking the newest means a music read from
 * a full sync is not hidden by an older snapshot or the other way round.
 */
export function newestMusicReadAt(evidence: MusicReadEvidence): number | null {
  let newest: number | null = null;
  for (const value of [evidence.libraryReadAt, evidence.lastOkAt]) {
    if (value === null || value === undefined || value === "") continue;
    const millis = Date.parse(value);
    if (!Number.isFinite(millis)) continue;
    if (newest === null || millis > newest) newest = millis;
  }
  return newest;
}

/**
 * True when the newest successful read is strictly older than [`MUSIC_AUTO_READ_STALE_MS`], or
 * when no successful read is recorded at all.
 *
 * Exactly 15 minutes is not older than 15 minutes, so the boundary stays fresh; the next
 * millisecond turns stale.
 */
export function musicReadIsStale(nowMs: number, evidence: MusicReadEvidence): boolean {
  if (!Number.isFinite(nowMs)) return true;
  const newest = newestMusicReadAt(evidence);
  if (newest === null) return true;
  return nowMs - newest > MUSIC_AUTO_READ_STALE_MS;
}

/**
 * Whether a visit to On watch should start a read.
 *
 * An unreflected upload or delete is always worth reading, whatever the timestamps say: the
 * snapshot cannot contain the new track, or still contains the deleted one.
 */
export function shouldAutoReadMusic(input: {
  nowMs: number;
  evidence: MusicReadEvidence;
  unreflectedWrite: boolean;
}): boolean {
  return input.unreflectedWrite || musicReadIsStale(input.nowMs, input.evidence);
}

/** Everything the visit hook needs from the screen. */
export interface MusicAutoReadInput {
  /** The On watch tab is the visible one. */
  visible: boolean;
  /** Mode and watch; a change is a new visit and resets the one-attempt state. */
  scope: string | null;
  /** The queries that prove who the watch is and what the last read was have answered. */
  ready: boolean;
  /** A live paired watch is selected, or the simulator is the data source. */
  eligible: boolean;
  /** The shell's sync, upload, delete or startup check owns the watch. */
  busy: boolean;
  /** The staleness rule or an unreflected upload/delete asks for a read. */
  shouldRead: boolean;
  /** Starts exactly one music-only read through the shell (openSync(["music"])). */
  openMusicRead: () => void;
}

interface Visit {
  scope: string | null;
  /** The visit has already used its one automatic attempt. */
  attempted: boolean;
  /** The visit wanted a read but the watch was busy; try once when it is free. */
  deferred: boolean;
}

/**
 * The one "this visit started a read" bit, kept outside React.
 *
 * The effect that starts the read must also tell the screen to draw the small status, but a
 * `setState` in an effect is exactly the cascading render the hooks lint (rightly) rejects. An
 * external store with `useSyncExternalStore` is the pattern the screen already uses for the upload
 * marker: the effect writes one fact, the subscription redraws.
 */
interface Flight {
  subscribe: (listener: () => void) => () => void;
  getSnapshot: () => boolean;
  start: () => void;
  settle: () => void;
}

function createFlight(): Flight {
  let started = false;
  const listeners = new Set<() => void>();
  const notify = () => {
    for (const listener of listeners) listener();
  };
  return {
    subscribe(listener) {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    getSnapshot: () => started,
    start() {
      if (started) return;
      started = true;
      notify();
    },
    settle() {
      if (!started) return;
      started = false;
      notify();
    },
  };
}

/**
 * Runs the one automatic read for the current On watch visit and returns whether one is in flight.
 *
 * Effects are the only place the shell is called, and the attempt is recorded before the call, so
 * a re-render (or StrictMode's second effect pass) cannot ask twice.
 */
export function useMusicAutoRead(input: MusicAutoReadInput): boolean {
  const { visible, scope, ready, eligible, busy, shouldRead, openMusicRead } = input;
  const visit = useRef<Visit>({ scope: null, attempted: false, deferred: false });
  const previousVisible = useRef(false);
  const flight = useMemo(() => createFlight(), []);
  const started = useSyncExternalStore(flight.subscribe, flight.getSnapshot, () => false);

  useEffect(() => {
    const current = visit.current;

    if (!visible) {
      previousVisible.current = false;
      if (current.attempted || current.deferred) {
        visit.current = { scope, attempted: false, deferred: false };
        flight.settle();
      }
      return;
    }

    if (!previousVisible.current || current.scope !== scope) {
      // A return to the tab, or another watch/source, is a new visit with a fresh attempt.
      visit.current = { scope, attempted: false, deferred: false };
      flight.settle();
    }
    previousVisible.current = true;

    const state = visit.current;
    if (!ready || !eligible || state.attempted) return;

    if (state.deferred) {
      if (busy) return;
      state.deferred = false;
      // The operation we waited for may have been the music read itself; in that case the visit
      // is satisfied without opening a second connection.
      state.attempted = true;
      if (!shouldRead) return;
    } else {
      if (!shouldRead) return;
      if (busy) {
        state.deferred = true;
        return;
      }
      state.attempted = true;
    }

    flight.start();
    openMusicRead();
  }, [visible, scope, ready, eligible, busy, shouldRead, openMusicRead, flight]);

  // The shell sets busy synchronously when it accepts the read. If the line's own render still sees
  // an idle watch, the shell did not start it (a guard won the race), so drop the line.
  useEffect(() => {
    if (started && !busy) flight.settle();
  }, [started, busy, flight]);

  return started && busy && visible;
}
