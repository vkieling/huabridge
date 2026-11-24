/**
 * Connect: pick a watch, disconnect the phone first, and pair with the on-watch prompt in view.
 *
 * The picker is a native single-choice radio group: the row is a label, so the whole card selects
 * it, and arrow keys move between watches without a custom key handler. Every piece of pairing
 * state is keyed by the watch it belongs to, so a device-list refresh cannot move an old progress
 * line, result or confirmation onto the newly selected row. When the app is live and no listed
 * watch is one the registry knows, the empty panel offers the demo simulator as a secondary action.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { Link } from "react-router-dom";

import { useAppActions, DEFAULT_SYNC_AREAS } from "../app-context";
import { dataSource, errorMessage } from "../data";
import type { AreaId, DeviceSummary, PairOutcome, PairProgress } from "../data/types";
import { hasKnownWatch, switchDemoMode } from "../lib/demo";
import { GENERIC_WATCH_NAME, sanitizeWatchName } from "../lib/identity";
import { keys } from "../lib/keys";
import { refreshEveryQuery, withWatchWrite } from "../lib/refresh";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  Pill,
} from "../components/ui";

/**
 * The areas the post-pairing "Sync now" button reads.
 *
 * The whole default set, workouts and files included: the sleep screen's real nights live in the
 * files area's TruSleep dictionary, and the workouts screen needs its own area, so a first sync
 * that skipped either would leave two screens empty. `fetch` resumes long file reads across
 * connections, so the slower area does not lose the quicker ones.
 */
export const FIRST_SYNC_AREAS: AreaId[] = DEFAULT_SYNC_AREAS;

/** The name to show for a watch, ignoring anything the backend reports as an identifier. */
export function deviceDisplayName(device: DeviceSummary): string {
  const name = sanitizeWatchName(device.name);
  if (name !== GENERIC_WATCH_NAME) return name;
  return sanitizeWatchName(device.model.trim().toLowerCase() === "unknown" ? null : device.model);
}

/**
 * The watch the pair action would use: the current choice while it is still listed, otherwise the
 * first listed watch. That keeps the first choice stable when no row has been picked yet and lets
 * the screen recover when a removed watch disappears from the list.
 */
export function resolveDevice(
  devices: DeviceSummary[] | undefined,
  selectedId: string | null,
): DeviceSummary | null {
  if (!devices || devices.length === 0) return null;
  return devices.find((device) => device.id === selectedId) ?? devices[0];
}

/** One pairing attempt, owned by the watch it was started for. */
export interface PairAttempt {
  deviceId: string;
  progress: PairProgress | null;
  outcome: PairOutcome | null;
  /** An error thrown before the watch returned an outcome. */
  failure: string | null;
  running: boolean;
}

/**
 * What the screen may show for the current effective choice.
 *
 * Only an attempt for the selected watch contributes progress, failure or success. A running
 * attempt for another watch still disables pairing, but none of its state leaks onto this row.
 */
export function pairView(
  attempt: PairAttempt | null,
  selectedId: string | null,
  confirmedId: string | null,
): {
  busy: boolean;
  active: PairAttempt | null;
  confirmed: boolean;
  canPair: boolean;
  failureMessage: string | null;
  success: PairOutcome | null;
} {
  const busy = attempt?.running === true;
  const active = attempt && selectedId !== null && attempt.deviceId === selectedId ? attempt : null;
  const success = active?.outcome?.ok === true ? active.outcome : null;
  const failureMessage =
    active?.failure ??
    (active?.outcome && !active.outcome.ok
      ? active.outcome.message ?? "No reason was returned."
      : null);
  const confirmed = selectedId !== null && confirmedId === selectedId;

  return {
    busy,
    active,
    confirmed,
    canPair: confirmed && !busy && success === null,
    failureMessage,
    success,
  };
}

/** One native radio row per watch: the label is the click target and the input is the control. */
export function WatchPicker({
  devices,
  selectedId,
  disabled = false,
  onSelect,
}: {
  devices: DeviceSummary[];
  selectedId: string | null;
  disabled?: boolean;
  onSelect: (deviceId: string) => void;
}) {
  return (
    <fieldset className="watch-picker" disabled={disabled}>
      <legend className="watch-picker-legend">Choose the watch</legend>
      <div className="watch-picker-options">
        {devices.map((device) => {
          const checked = device.id === selectedId;
          return (
            <label
              key={device.id}
              className={`radio-card${checked ? " is-selected" : ""}${disabled ? " is-disabled" : ""}`}
            >
              <input
                type="radio"
                name="watch-to-pair"
                value={device.id}
                checked={checked}
                onChange={() => onSelect(device.id)}
              />
              <span className="radio-mark" aria-hidden="true" />
              <span className="grow">
                <span className="list-title radio-card-title">{deviceDisplayName(device)}</span>
              </span>
              <Pill tone={device.paired ? "positive" : "neutral"}>
                {device.paired ? "Paired" : "Not paired"}
              </Pill>
            </label>
          );
        })}
      </div>
    </fieldset>
  );
}

export default function Connect() {
  const queryClient = useQueryClient();
  const { openSync, syncBusy, uploadBusy } = useAppActions();
  const devices = useQuery({ queryKey: keys.devices, queryFn: () => dataSource.listDevices() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const [selected, setSelected] = useState<string | null>(null);
  const [confirmedId, setConfirmedId] = useState<string | null>(null);
  const [attempt, setAttempt] = useState<PairAttempt | null>(null);
  const [demoSwitching, setDemoSwitching] = useState(false);
  const [demoFailure, setDemoFailure] = useState<string | null>(null);
  // `attempt.running` only becomes visible on the next render, so a double click in one tick would
  // call the pairing command twice. The ref makes the guard synchronous.
  const pairingRef = useRef(false);

  const chosen = resolveDevice(devices.data, selected);
  const selectedId = chosen?.id ?? null;
  const view = pairView(attempt, selectedId, confirmedId);
  // The saved credential belongs to the watch that completed pairing; mark that row even before
  // the device list is refetched, and never mark a different row from an old result.
  const pickerDevices = (devices.data ?? []).map((device) =>
    device.id === attempt?.deviceId && attempt.outcome?.ok === true
      ? { ...device, paired: true }
      : device,
  );
  // First run on a Mac without a watch: the simulator gives the screens something to show. The
  // action only appears when the app is live and no listed watch is one the registry knows.
  const offerDemo = demo.data?.enabled === false && !hasKnownWatch(devices.data);

  function chooseDevice(deviceId: string) {
    if (deviceId === selectedId) return;
    setSelected(deviceId);
    // The confirmation was about the previous watch. The attempt stays keyed to its own device, so
    // it can never surface on this one.
    setConfirmedId(null);
  }

  async function exploreDemo() {
    if (pairingRef.current) return;
    setDemoSwitching(true);
    setDemoFailure(null);
    try {
      await switchDemoMode(true, {
        setDemoMode: (enabled) => dataSource.setDemoMode(enabled),
        invalidate: () => refreshEveryQuery(queryClient),
      });
    } catch (error) {
      setDemoFailure(errorMessage(error));
    } finally {
      setDemoSwitching(false);
    }
  }

  async function pair() {
    const deviceId = selectedId;
    if (pairingRef.current || deviceId === null || confirmedId !== deviceId) return;
    if (attempt?.deviceId === deviceId && (attempt.running || attempt.outcome?.ok === true)) return;
    if (attempt?.running === true) return;

    pairingRef.current = true;
    setAttempt({ deviceId, progress: null, outcome: null, failure: null, running: true });
    try {
      const result = await withWatchWrite(
        queryClient,
        () =>
          dataSource.pair(deviceId, (next) => {
            setAttempt((current) =>
              current?.deviceId === deviceId && current.running
                ? { ...current, progress: next }
                : current,
            );
          }),
        // A successful pair stores a credential and reads the capability list; a refused one can
        // still change the link snapshot (a rejected stored credential needs attention, a
        // transport failure does not). Refresh the watch-derived screens either way.
        () => true,
      );
      setAttempt((current) =>
        current?.deviceId === deviceId ? { ...current, outcome: result } : current,
      );
    } catch (error) {
      setAttempt((current) =>
        current?.deviceId === deviceId ? { ...current, failure: errorMessage(error) } : current,
      );
    } finally {
      pairingRef.current = false;
      setAttempt((current) =>
        current?.deviceId === deviceId ? { ...current, running: false } : current,
      );
    }
  }

  const demoAction = (
    <button
      type="button"
      className="btn btn-sm"
      onClick={() => void exploreDemo()}
      disabled={demoSwitching || view.busy}
    >
      {demoSwitching ? "Starting the simulator…" : "Explore with demo data"}
    </button>
  );

  const watchName = chosen ? deviceDisplayName(chosen) : "the watch";
  const outcomeName = sanitizeWatchName(view.success?.deviceName);
  const successName = outcomeName === GENERIC_WATCH_NAME ? watchName : outcomeName;

  return (
    <>
      <PageHeader
        title="Choose a watch to pair"
        freshness={
          demo.data?.enabled ? (
            <span className="freshness">Demo data · no Bluetooth is used</span>
          ) : undefined
        }
      />

      <Panel className="connect-pair" title="Pair">
        <div className="stack-sm">
          {devices.isPending ? (
            <LoadingBlock rows={2} label="Loading devices" />
          ) : devices.isError ? (
            <ErrorBlock message={errorMessage(devices.error)} onRetry={() => void devices.refetch()} />
          ) : !devices.data || devices.data.length === 0 ? (
            <EmptyState title="No paired watch found" action={offerDemo ? demoAction : undefined}>
              Put the watch in pairing mode and check Bluetooth on this Mac.
            </EmptyState>
          ) : (
            <>
              <WatchPicker
                devices={pickerDevices}
                selectedId={selectedId}
                disabled={view.busy}
                onSelect={chooseDevice}
              />
              <p className="note-text" style={{ margin: 0 }}>
                <strong>Paired</strong> means a credential is saved on this Mac.
              </p>
              {offerDemo ? (
                <div className="notice notice-accent">
                  <div>
                    <strong>None of these is a watch this build recognises.</strong> Use demo data
                    instead.
                    <div style={{ marginTop: 10 }}>{demoAction}</div>
                  </div>
                </div>
              ) : null}
            </>
          )}

          {demoFailure ? (
            <ErrorBlock title="Demo mode did not start" message={demoFailure} />
          ) : null}

          <label className="checkline">
            <input
              type="checkbox"
              checked={view.confirmed}
              onChange={(event) =>
                setConfirmedId(event.target.checked && selectedId ? selectedId : null)
              }
              disabled={view.busy || view.success !== null || selectedId === null}
            />
            <span>Huawei Health is disconnected on the phone.</span>
          </label>

          <div className="notice notice-warning">
            <div>
              <strong>
                On the watch, accept the pairing confirmation and decline any reset or restore prompt.
              </strong>
            </div>
          </div>

          {view.failureMessage ? (
            <ErrorBlock title="Pairing failed" message={view.failureMessage} />
          ) : null}

          {view.success ? (
            <div className="notice notice-accent" role="status">
              <div>
                <strong>{successName} is paired.</strong> Sync to read the first day.
              </div>
            </div>
          ) : null}

          <div className="inline">
            {view.success ? (
              <>
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => openSync(FIRST_SYNC_AREAS)}
                  disabled={syncBusy || uploadBusy}
                >
                  Sync now
                </button>
                <Link className="btn" to="/device">
                  Open device
                </Link>
              </>
            ) : (
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => void pair()}
                disabled={!view.canPair}
              >
                {view.busy ? "Pairing…" : `Pair ${watchName}`}
              </button>
            )}
          </div>

          {view.busy ? (
            <p className="note-text" role="status" aria-live="polite" style={{ margin: 0 }}>
              {view.active
                ? view.active.progress?.detail ??
                  view.active.progress?.title ??
                  "Starting the pairing flow…"
                : "Pairing another watch…"}
            </p>
          ) : null}
        </div>
      </Panel>
    </>
  );
}
