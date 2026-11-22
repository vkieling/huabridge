/**
 * Connect: pick a watch, disconnect the phone first, and pair with the on-watch prompt in view.
 *
 * The preflight is a real gate rather than a paragraph: the pair button stays disabled until the
 * user confirms Huawei Health is disconnected on the phone, and the reset/restore warning sits
 * directly above the button, not in a help page.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { formatRelative, isoDateOf } from "../data/format";
import type { PairOutcome, PairProgress, PairStage } from "../data/types";
import { keys } from "../lib/keys";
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
  { stage: "selecting", label: "Open a channel" },
  { stage: "connecting", label: "Connect over RFCOMM" },
  { stage: "authenticating", label: "Authenticate with HiChain" },
  { stage: "capabilities", label: "Read the capability map" },
  { stage: "done", label: "Ready to sync" },
];

const STAGE_ORDER: PairStage[] = STEPS.map((step) => step.stage);

export default function Connect() {
  const queryClient = useQueryClient();
  const { openSync } = useAppActions();
  const devices = useQuery({ queryKey: keys.devices, queryFn: () => dataSource.listDevices() });
  const [selected, setSelected] = useState<string | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const [progress, setProgress] = useState<PairProgress | null>(null);
  const [history, setHistory] = useState<PairProgress[]>([]);
  const [outcome, setOutcome] = useState<PairOutcome | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [pairing, setPairing] = useState(false);

  const now = dataSource.now();
  const chosen = devices.data?.find((device) => device.id === (selected ?? devices.data?.[0]?.id)) ?? null;
  const selectedId = chosen?.id ?? null;

  async function pair() {
    if (!selectedId) return;
    setPairing(true);
    setOutcome(null);
    setFailure(null);
    setProgress(null);
    setHistory([]);
    try {
      const result = await dataSource.pair(selectedId, (next) => {
        setProgress(next);
        setHistory((previous) => [...previous, next]);
      });
      setOutcome(result);
      if (result.ok) {
        await Promise.all([
          queryClient.invalidateQueries({ queryKey: keys.devices }),
          queryClient.invalidateQueries({ queryKey: keys.connection }),
          queryClient.invalidateQueries({ queryKey: ["device"] }),
        ]);
      }
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setPairing(false);
    }
  }

  const currentIndex = progress ? STAGE_ORDER.indexOf(progress.stage) : -1;

  return (
    <>
      <PageHeader
        title="Connect a watch"
        subtitle="One watch at a time. Pairing opens RFCOMM, runs the HiChain exchange and stores a credential; it never writes a setting."
        freshness={<span className="freshness">No Bluetooth is used while the mock source is selected</span>}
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
              <EmptyState title="No paired watch found">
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
                        {device.name}
                      </span>
                      <span className="list-sub" style={{ display: "block" }}>
                        {device.addressMasked} · {device.model} · firmware {device.firmware} ·{" "}
                        {device.lastSeen ? `seen ${formatRelative(device.lastSeen, now)}` : "not seen yet"}
                      </span>
                    </span>
                    {device.paired ? <Pill tone="positive">Paired</Pill> : <Pill tone="neutral">New</Pill>}
                  </button>
                ))}
              </div>
            )}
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
                    <strong>{outcome.deviceName ?? "The watch"} is paired.</strong> The credential is in the local file
                    store. Sync to read the first day, or open the device screen for the capability map.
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
                  {pairing ? "Pairing…" : `Pair ${chosen?.name ?? "the watch"}`}
                </button>
                {outcome?.ok ? (
                  <>
                    <button type="button" className="btn" onClick={() => openSync(["device", "activity", "sleep"])}>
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
          <Panel title="What pairing does" note="The flow in docs/fit4-connection-flow.md">
            <ol className="stack-sm" style={{ margin: 0, paddingLeft: 18, fontSize: 13 }}>
              <li>Find the watch through the system's paired-device list and its SDP record.</li>
              <li>Open the main RFCOMM channel. The dual channel is not advertised by this unit.</li>
              <li>Run the HiChain exchange until the watch shows a confirmation.</li>
              <li>Send the capability requests: 01/02, 01/03 and 01/37.</li>
              <li>Store the resulting credential in the local file store, mode 0600.</li>
            </ol>
            <p className="note-text" style={{ marginTop: 12 }}>
              No time, settings, sync, reset or account command is sent during pairing. Every request this build
              sends is listed in <span className="mono">huawei_proto::policy</span>.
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
              Bluetooth addresses, the account id, serial numbers, nonces, tokens and every health value stay on this
              machine. The trace prints tags and key names only. Example addresses in this build are fake
              (<span className="mono">AA:BB:CC:DD:EE:FF</span>). Today is {isoDateOf(now)}.
            </p>
          </Panel>
        </div>
      </div>
    </>
  );
}
