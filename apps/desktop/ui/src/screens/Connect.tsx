/**
 * Connect: pick a watch, disconnect the phone first, and pair with the on-watch prompt in view.
 *
 * The picker is a native single-choice radio group: the row is a label, so the whole card selects
 * it, and arrow keys move between watches without a custom key handler. The preflight is a real
 * gate rather than a paragraph: Pair stays disabled until the user confirms Huawei Health is
 * disconnected on the phone, and the reset/restore warning sits directly above it. When the app is
 * live and no listed watch is one the registry knows, the empty panel offers the demo simulator as
 * a secondary action.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useRef, useState } from "react";
import { Link } from "react-router-dom";

import { useAppActions, DEFAULT_SYNC_AREAS } from "../app-context";
import { dataSource, errorMessage } from "../data";
import type { AreaId, DeviceSummary, PairOutcome, PairProgress } from "../data/types";
import { hasKnownWatch, switchDemoMode } from "../lib/demo";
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
  const name = device.name.trim();
  if (name) return name;
  return device.model.trim() || "This watch";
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
      <legend className="sr-only">Watch to pair</legend>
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
    </fieldset>
  );
}

export default function Connect() {
  const queryClient = useQueryClient();
  const { openSync } = useAppActions();
  const devices = useQuery({ queryKey: keys.devices, queryFn: () => dataSource.listDevices() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const [selected, setSelected] = useState<string | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const [progress, setProgress] = useState<PairProgress | null>(null);
  const [outcome, setOutcome] = useState<PairOutcome | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [pairing, setPairing] = useState(false);
  const [demoSwitching, setDemoSwitching] = useState(false);
  const [demoFailure, setDemoFailure] = useState<string | null>(null);
  // `pairing` only becomes visible on the next render, so a double click in one tick would call
  // the pairing command twice. The ref makes the guard synchronous and keeps one attempt at a time.
  const pairingRef = useRef(false);
  const lastChoice = useRef<string | null>(null);

  const chosen = resolveDevice(devices.data, selected);
  const selectedId = chosen?.id ?? null;
  // The stored credential is the result of a successful pair, even before the device list has been
  // refetched; show that row as saved instead of leaving the stale "Not paired" pill on screen.
  const pickerDevices =
    outcome?.ok && selectedId
      ? (devices.data ?? []).map((device) =>
          device.id === selectedId ? { ...device, paired: true } : device,
        )
      : devices.data;
  // First run on a Mac without a watch: the simulator gives the screens something to show. The
  // action only appears when the app is live and no listed watch is one the registry knows.
  const offerDemo = demo.data?.enabled === false && !hasKnownWatch(devices.data);

  // The confirmation and the result belong to one watch. If the effective choice changes because
  // the list did (not on the first load), the next watch starts from a clean preflight.
  useEffect(() => {
    if (lastChoice.current === selectedId) return;
    const hadChoice = lastChoice.current !== null;
    lastChoice.current = selectedId;
    if (!hadChoice) return;
    setConfirmed(false);
    setProgress(null);
    setOutcome(null);
    setFailure(null);
  }, [selectedId]);

  function chooseDevice(deviceId: string) {
    if (deviceId === selectedId) return;
    setSelected(deviceId);
    setConfirmed(false);
    setProgress(null);
    setOutcome(null);
    setFailure(null);
  }

  async function exploreDemo() {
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
    if (pairingRef.current || !selectedId || !confirmed || outcome?.ok === true) return;
    pairingRef.current = true;
    setPairing(true);
    setOutcome(null);
    setFailure(null);
    setProgress(null);
    try {
      const result = await withWatchWrite(
        queryClient,
        () =>
          dataSource.pair(selectedId, (next) => {
            setProgress(next);
          }),
        // A successful pair stores a credential and reads the capability list; a refused one can
        // still change the link snapshot (a rejected stored credential needs attention, a
        // transport failure does not). Refresh the watch-derived screens either way.
        () => true,
      );
      setOutcome(result);
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      pairingRef.current = false;
      setPairing(false);
    }
  }

  const demoAction = (
    <button
      type="button"
      className="btn btn-sm"
      onClick={() => void exploreDemo()}
      disabled={demoSwitching}
    >
      {demoSwitching ? "Starting the simulator…" : "Explore with demo data"}
    </button>
  );

  const failureMessage =
    failure ?? (outcome && !outcome.ok ? outcome.message ?? "No reason was returned." : null);
  const failureTitle = failure ? "Pairing did not start" : "The watch refused the pair";
  const canRetry = selectedId !== null && confirmed && !pairing;
  const successName = outcome?.deviceName ?? (chosen ? deviceDisplayName(chosen) : "The watch");

  return (
    <>
      <PageHeader
        title="Connect a watch"
        subtitle="Pair one watch at a time. Pairing connects, authenticates and stores a credential; it never writes a setting."
        freshness={
          <span className="freshness">
            {demo.data?.enabled ? "Demo data · no Bluetooth is used" : "Reads only · nothing is written to the watch"}
          </span>
        }
      />

      <Panel
        className="connect-pair"
        title="Pair"
        note={
          outcome?.ok
            ? "The credential is stored; the watch is ready to read."
            : pairing
              ? "Pairing…"
              : "Nothing is sent until you press Pair."
        }
        footer={
          <span>Bluetooth addresses, the account ID and health data stay on this Mac.</span>
        }
      >
        <div className="stack-sm">
          {devices.isPending ? (
            <LoadingBlock rows={2} label="Loading devices" />
          ) : devices.isError ? (
            <ErrorBlock message={errorMessage(devices.error)} onRetry={() => void devices.refetch()} />
          ) : !devices.data || devices.data.length === 0 ? (
            <EmptyState title="No paired watch found" action={offerDemo ? demoAction : undefined}>
              Put the watch in pairing mode, then check Bluetooth on this Mac. A watch that is still bound to
              Huawei Health will not appear until the phone releases it.
            </EmptyState>
          ) : (
            <>
              <WatchPicker
                devices={pickerDevices ?? []}
                selectedId={selectedId}
                disabled={pairing}
                onSelect={chooseDevice}
              />
              <p className="note-text" style={{ margin: 0 }}>
                These are the watches macOS has Bluetooth-paired. <strong>Paired</strong> here means this app
                also holds a saved, verified Huawei credential; the macOS pairing alone does not let it read the
                watch.
              </p>
              {offerDemo ? (
                <div className="notice notice-accent">
                  <div>
                    <strong>None of these is a watch this build recognises.</strong> The reader can open the
                    screens with demo data instead; nothing is sent to the listed devices.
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
              checked={confirmed}
              onChange={(event) => setConfirmed(event.target.checked)}
              disabled={pairing || outcome?.ok === true}
            />
            <span>
              <strong>Huawei Health is disconnected on the phone.</strong> The watch shows no phone connection.
            </span>
          </label>

          <div className="notice notice-warning">
            <div>
              <strong>
                On the watch, accept the pairing confirmation and decline any reset or restore prompt.
              </strong>{" "}
              It is not part of pairing.
            </div>
          </div>

          {failureMessage ? (
            <>
              <ErrorBlock
                title={failureTitle}
                message={failureMessage}
                onRetry={canRetry ? () => void pair() : undefined}
              />
              <p className="note-text" style={{ margin: 0 }}>
                Fix the cause, then try once. The app never retries on its own.{" "}
                <Link className="link" to="/diagnostics">
                  Open diagnostics
                </Link>{" "}
                has the trace.
              </p>
            </>
          ) : null}

          {outcome?.ok ? (
            <div className="notice notice-accent" role="status">
              <div>
                <strong>{successName} is paired.</strong> The credential is stored on this Mac. Sync to read
                the first day, or open the device screen for the feature list.
              </div>
            </div>
          ) : null}

          <div className="inline">
            {outcome?.ok ? (
              <>
                <button type="button" className="btn btn-primary" onClick={() => openSync(FIRST_SYNC_AREAS)}>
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
                disabled={!selectedId || !confirmed || pairing}
              >
                {pairing ? "Pairing…" : `Pair ${chosen ? deviceDisplayName(chosen) : "the watch"}`}
              </button>
            )}
          </div>

          {pairing ? (
            <p className="note-text" role="status" aria-live="polite" style={{ margin: 0 }}>
              {progress?.detail ?? progress?.title ?? "Starting the pairing flow…"}
            </p>
          ) : null}

          {!confirmed && !outcome?.ok && !pairing ? (
            <p className="note-text" style={{ margin: 0 }}>
              Tick the preflight box above to enable Pair.
            </p>
          ) : null}
        </div>
      </Panel>
    </>
  );
}
