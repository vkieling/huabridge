/**
 * Connect: pick a watch, disconnect the phone first, and pair with the on-watch prompt in view.
 *
 * The preflight is a real gate rather than a paragraph: the pair button stays disabled until the
 * user confirms Huawei Health is disconnected on the phone, and the reset/restore warning sits
 * directly above the button, not in a help page. When the app is live and no listed watch is one
 * the registry knows, the empty panel offers the demo simulator as a secondary action.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router-dom";

import { useAppActions, DEFAULT_SYNC_AREAS } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { formatRelative, isoDateOf } from "../data/format";
import type { AreaId, PairOutcome, PairProgress, PairStage } from "../data/types";
import { hasKnownWatch, switchDemoMode } from "../lib/demo";
import { sanitizeWatchName } from "../lib/identity";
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

const STEPS: { stage: PairStage; label: string }[] = [
  { stage: "discovering", label: "Find the watch" },
  { stage: "selecting", label: "Check the watch" },
  { stage: "connecting", label: "Open a Bluetooth link" },
  { stage: "authenticating", label: "Authenticate" },
  { stage: "capabilities", label: "Read the feature list" },
  { stage: "done", label: "Ready to sync" },
];

const STAGE_ORDER: PairStage[] = STEPS.map((step) => step.stage);

/**
 * The areas the post-pairing "Sync now" button reads.
 *
 * The whole default set, workouts and files included: the sleep screen's real nights live in the
 * files area's TruSleep dictionary, and the workouts screen needs its own area, so a first sync
 * that skipped either would leave two screens empty. `fetch` resumes long file reads across
 * connections, so the slower area does not lose the quicker ones.
 */
export const FIRST_SYNC_AREAS: AreaId[] = DEFAULT_SYNC_AREAS;

export default function Connect() {
  const queryClient = useQueryClient();
  const { openSync } = useAppActions();
  const devices = useQuery({ queryKey: keys.devices, queryFn: () => dataSource.listDevices() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const [selected, setSelected] = useState<string | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const [progress, setProgress] = useState<PairProgress | null>(null);
  const [history, setHistory] = useState<PairProgress[]>([]);
  const [outcome, setOutcome] = useState<PairOutcome | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [pairing, setPairing] = useState(false);
  const [demoSwitching, setDemoSwitching] = useState(false);
  const [demoFailure, setDemoFailure] = useState<string | null>(null);

  const now = dataSource.now();
  const chosen = devices.data?.find((device) => device.id === (selected ?? devices.data?.[0]?.id)) ?? null;
  const selectedId = chosen?.id ?? null;
  // First run on a Mac without a watch: the simulator gives the screens something to show. The
  // action only appears when the app is live and no listed watch is one the registry knows.
  const offerDemo = demo.data?.enabled === false && !hasKnownWatch(devices.data);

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
    if (!selectedId) return;
    setPairing(true);
    setOutcome(null);
    setFailure(null);
    setProgress(null);
    setHistory([]);
    try {
      const result = await withWatchWrite(
        queryClient,
        () =>
          dataSource.pair(selectedId, (next) => {
            setProgress(next);
            setHistory((previous) => [...previous, next]);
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
      setPairing(false);
    }
  }

  const currentIndex = progress ? STAGE_ORDER.indexOf(progress.stage) : -1;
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

  return (
    <>
      <PageHeader
        title="Connect a watch"
        subtitle="One watch at a time. Pairing connects, authenticates and stores a credential; it never writes a setting."
        freshness={
          <span className="freshness">
            {demo.data?.enabled ? "Demo data · no Bluetooth is used" : "Reads only · nothing is written to the watch"}
          </span>
        }
      />

      <div className="row cols-2-1">
        <div className="stack">
          <Panel
            title="Choose the watch"
            note={devices.data ? `${devices.data.length} paired devices seen by the system` : "Asking the system for paired devices."}
          >
            {devices.isPending ? (
              <LoadingBlock rows={2} label="Loading devices" />
            ) : devices.isError ? (
              <ErrorBlock message={errorMessage(devices.error)} onRetry={() => void devices.refetch()} />
            ) : !devices.data || devices.data.length === 0 ? (
              <EmptyState
                title="No paired watch found"
                action={offerDemo ? demoAction : undefined}
              >
                Put the watch in pairing mode, then check Bluetooth on this Mac. A watch that is still bound to
                Huawei Health will not appear until the phone releases it.
              </EmptyState>
            ) : (
              <div className="stack-sm" role="group" aria-label="Watch to pair">
                {devices.data.map((device) => (
                  <button
                    key={device.id}
                    type="button"
                    aria-pressed={device.id === selectedId}
                    className="radio-card"
                    onClick={() => {
                      setSelected(device.id);
                      setOutcome(null);
                      setProgress(null);
                      setFailure(null);
                    }}
                  >
                    <span className="radio-mark" aria-hidden />
                    <span className="grow">
                      <span className="list-title" style={{ display: "block" }}>
                        {sanitizeWatchName(device.name)}
                      </span>
                      <span className="list-sub" style={{ display: "block" }}>
                        {device.addressMasked} · {device.model} · firmware {device.firmware} ·{" "}
                        {device.lastSeen ? `seen ${formatRelative(device.lastSeen, now)}` : "not seen yet"}
                      </span>
                    </span>
                    {device.paired ? (
                      <Pill tone="positive">Paired</Pill>
                    ) : (
                      <Pill tone="neutral">Not paired</Pill>
                    )}
                  </button>
                ))}
                <p className="note-text" style={{ margin: 0 }}>
                  These are the watches macOS has Bluetooth-paired. <strong>Paired</strong> here means this app
                  also holds a saved, verified Huawei credential; the macOS pairing alone does not let it read
                  the watch.
                </p>
                {offerDemo ? (
                  <div className="notice notice-accent" style={{ marginTop: 4 }}>
                    <div>
                      <strong>None of these is a watch this build recognises.</strong> The reader can open the
                      screens with demo data instead; nothing is sent to the listed devices.
                      <div style={{ marginTop: 10 }}>{demoAction}</div>
                    </div>
                  </div>
                ) : null}
              </div>
            )}

            {demoFailure ? (
              <ErrorBlock title="Demo mode did not start" message={demoFailure} />
            ) : null}
          </Panel>

          <Panel title="Disconnect the phone first" note="Huawei Health holds the watch's single pairing slot.">
            <div className="stack-sm">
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
                  <strong>On the watch, accept the pairing confirmation and decline any reset or restore prompt.</strong>{" "}
                  A reset or restore prompt is not part of pairing. Decline it: accepting one can erase the watch's
                  settings and is not needed to read data.
                </div>
              </div>

              <ol className="note-text" style={{ margin: 0, paddingLeft: 18 }}>
                <li>Open Huawei Health on the phone and disconnect this watch, or turn the phone's Bluetooth off.</li>
                <li>Keep the watch on the wrist, unlocked, within a metre of this Mac.</li>
                <li>Press Pair below; a confirmation appears on the watch. Accept it.</li>
                <li>If the watch offers to restore or reset, decline and let the flow finish.</li>
              </ol>
            </div>
          </Panel>

          <Panel
            title="Pair"
            note={
              progress
                ? progress.title
                : outcome?.ok
                  ? "The credential is stored; the watch is ready to read."
                  : "Nothing is sent until you press Pair."
            }
          >
            <div className="stack-sm">
              <div className="progress-track" role="progressbar" aria-valuemin={0} aria-valuemax={100} aria-valuenow={Math.round((progress?.fraction ?? 0) * 100)} aria-label="Pairing progress">
                <div className="progress-fill" style={{ width: `${Math.round((progress?.fraction ?? 0) * 100)}%` }} />
              </div>
              <div className="note-text" aria-live="polite">
                {progress?.detail ?? "Waiting for the preflight confirmation."}
              </div>

              <div className="stack-sm" style={{ gap: 4 }}>
                {STEPS.map((step) => {
                  const stepIndex = STAGE_ORDER.indexOf(step.stage);
                  const done = outcome?.ok === true || stepIndex < currentIndex;
                  const current = !outcome?.ok && stepIndex === currentIndex;
                  return (
                    <div className="list-row" key={step.stage} style={{ minHeight: 32, padding: "4px 0", borderTop: 0 }}>
                      <span className="small grow">{step.label}</span>
                      {outcome?.ok ? (
                        <Pill tone="positive">Done</Pill>
                      ) : current ? (
                        <Pill tone="accent">In progress</Pill>
                      ) : done ? (
                        <Pill tone="positive">Done</Pill>
                      ) : (
                        <span className="note-text">Waiting</span>
                      )}
                    </div>
                  );
                })}
              </div>

              {history.some((entry) => entry.stage === "failed") ? (
                <ErrorBlock message={history.at(-1)?.detail ?? "Pairing failed."} />
              ) : null}

              {failure ? <ErrorBlock title="Pairing did not start" message={failure} /> : null}

              {outcome && !outcome.ok ? (
                <ErrorBlock
                  title="The watch refused the pair"
                  message={outcome.message ?? "No reason was returned."}
                  onRetry={() => void pair()}
                />
              ) : null}

              {outcome?.ok ? (
                <div className="notice notice-accent">
                  <div>
                    <strong>{sanitizeWatchName(outcome.deviceName)} is paired.</strong> The credential is stored on this
                    Mac. Sync to read the first day, or open the device screen for the feature list.
                  </div>
                </div>
              ) : null}

              <div className="inline">
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => void pair()}
                  disabled={!selectedId || !confirmed || pairing || outcome?.ok === true}
                >
                  {pairing ? "Pairing…" : `Pair ${chosen ? sanitizeWatchName(chosen.name) : "the watch"}`}
                </button>
                {outcome?.ok ? (
                  <>
                    <button type="button" className="btn" onClick={() => openSync(FIRST_SYNC_AREAS)}>
                      Sync now
                    </button>
                    <Link className="btn" to="/device">
                      Open device
                    </Link>
                  </>
                ) : null}
              </div>
              {!confirmed && !outcome?.ok ? (
                <p className="note-text">Tick the preflight box above to enable Pair.</p>
              ) : null}
            </div>
          </Panel>
        </div>

        <div className="stack">
          <Panel title="What pairing does" note="Step by step">
            <ol className="stack-sm" style={{ margin: 0, paddingLeft: 18, fontSize: 13 }}>
              <li>Find the watch through the Mac's Bluetooth list.</li>
              <li>Open a Bluetooth link to the watch.</li>
              <li>Authenticate until the watch shows a confirmation.</li>
              <li>Ask the watch which features it supports.</li>
              <li>Store the credential on this Mac.</li>
            </ol>
            <p className="note-text" style={{ marginTop: 12 }}>
              Pairing does not change the time, settings, sync state or account on the watch.
            </p>
          </Panel>

          <Panel title="If the pair fails" note="One attempt per change">
            <div className="stack-sm">
              <p className="note-text">
                Failures at this stage are almost always one of three things: Huawei Health still holds the watch,
                the watch is out of range, or a reset/restore prompt was accepted instead of declined.
              </p>
              <p className="note-text">
                Read the trace in Diagnostics, fix the cause, then try once more. The app does not retry on its own.
              </p>
              <Link className="panel-link" to="/diagnostics">
                Open diagnostics →
              </Link>
            </div>
          </Panel>

          <Panel title="Privacy" note="What stays local">
            <p className="note-text">
              Bluetooth addresses, the account id, serial numbers and every health value stay on this machine.
              The diagnostics view never shows values. Example addresses in this build are fake
              (<span className="mono">AA:BB:CC:DD:EE:FF</span>). Today is {isoDateOf(now)}.
            </p>
          </Panel>
        </div>
      </div>
    </>
  );
}
