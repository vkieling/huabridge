/**
 * Connect: pick a watch, disconnect the phone first, and pair with the on-watch prompt in view.
 *
 * The picker is a native single-choice radio group: the row is a label, so the whole card selects
 * it, and arrow keys move between watches without a custom key handler. Every piece of pairing
 * state is keyed by the watch it belongs to, so a device-list refresh cannot move an old progress
 * line, result or confirmation onto the newly selected row. When the app is live and no listed
 * watch is one the registry knows, the empty panel offers the demo simulator as a secondary action.
 *
 * A watch with a saved credential gets a settled panel (Sync now, Pair again… and Open device)
 * instead of a ready-to-click Pair button. Re-pairing stays visible as an ordinary secondary action
 * because it is the only repair when the watch rejects that credential; the confirmation dialog
 * carries the phone-disconnected checkbox and the on-watch warning, which the settled panel hides.
 * A watch that already rejected the saved pairing gets the ordinary pairing flow with a warning:
 * it must not look settled or connected.
 *
 * The picker shows the watches macOS has paired. "Search nearby" is an explicit ten-second inquiry
 * (never automatic) whose result replaces that list for the visit; it is the only way to reach a
 * watch this computer has never paired. A found watch pairs through the same flow, whose first step
 * bonds it over Bluetooth.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useRef, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";

import { useAppActions, DEFAULT_SYNC_AREAS } from "../app-context";
import { ExternalLink } from "../components/ExternalLink";
import { dataSource, errorMessage } from "../data";
import type {
  AccountStatus,
  AreaId,
  DeviceSummary,
  PairOutcome,
  PairProgress,
  PairStage,
  PairingStatus,
} from "../data/types";
import { hasKnownWatch, switchDemoMode } from "../lib/demo";
import { usePrefs } from "../lib/prefs";
import { GENERIC_WATCH_NAME, sanitizeWatchName } from "../lib/identity";
import { keys } from "../lib/keys";
import { isNearbyWatch, pairPanelFor } from "../lib/nearby";
import { LINUX_DOC_URL, LINUX_UNVERIFIED_NOTE, useAbout } from "../lib/platform";
import { refreshEveryQuery, withWatchWrite } from "../lib/refresh";
import { IconClose } from "../components/icons";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  Pill,
} from "../components/ui";

/** The sentence before the masked id on the account line. */
export const ACCOUNT_BEFORE_PAIRING =
  "Set your Huawei account ID before pairing.";

/** One line describing where the configured account comes from. */
export function accountSourceNote(status: AccountStatus): string {
  switch (status.source) {
    case "app":
      return "set in App settings";
    case "environment":
      return "from HUABRIDGE_USER_ID";
    case "dotenv":
      return "from .env";
    case "none":
      return "not set";
  }
}

/** Pairing needs both the preflight confirmation and a configured account. */
export function canPairWithAccount(
  view: ReturnType<typeof pairView>,
  status: AccountStatus | undefined,
): boolean {
  return view.canPair && status?.configured === true;
}

/** The phone-side requirement both the normal flow and the repair dialog ask the user to confirm. */
export const PHONE_DISCONNECTED_LABEL = "Huawei Health is disconnected on the phone.";

/** The on-watch instruction that applies to every pairing attempt, first bind or repair. */
export const PAIRING_WATCH_WARNING =
  "On the watch, accept the pairing confirmation and decline any reset or restore prompt.";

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

/** The subset of `pairView` the settled panel and the repair dialog branch on. */
export type PairView = ReturnType<typeof pairView>;

/** The stages the Connect screen spells, in the order the watch reports them. */
export const PAIR_STEPS: { stage: PairStage; label: string }[] = [
  { stage: "discovering", label: "Find the watch" },
  { stage: "selecting", label: "Check the link" },
  { stage: "connecting", label: "Connect" },
  { stage: "authenticating", label: "Authenticate" },
  { stage: "capabilities", label: "Read the features" },
  { stage: "done", label: "Paired" },
];

/**
 * The quiet step strip for a pairing in flight.
 *
 * Only the current step takes the accent; earlier steps step back to muted and later ones stay
 * faint. A failed or idle stage has no meaningful current step, so the strip renders nothing.
 */
export function PairingSteps({ stage }: { stage: PairStage }) {
  const current = PAIR_STEPS.findIndex((step) => step.stage === stage);
  if (current < 0) return null;
  return (
    <ol className="pair-steps" aria-label="Pairing steps">
      {PAIR_STEPS.map((step, index) => {
        const state = index < current ? "done" : index === current ? "current" : "todo";
        return (
          <li
            key={step.stage}
            className="pair-step"
            data-state={state}
            aria-current={state === "current" ? "step" : undefined}
          >
            <span className="pair-step-dot" aria-hidden />
            {step.label}
          </li>
        );
      })}
    </ol>
  );
}

/**
 * Whether to show the settled panel for a saved pairing rather than the ready-to-pair flow.
 *
 * Only an accepted (`paired`) state settles. A recorded rejection (`attention`) keeps the ordinary
 * flow so the user sees the warning and the one repair. An attempt started on this screen (running,
 * failed or successful) belongs to the walkthrough the user is in, so it keeps the ordinary
 * progress, failure and retry controls visible.
 */
export function showsSavedPairing(device: DeviceSummary | null, view: PairView): boolean {
  return device !== null && pairPanelFor(device.pairing) === "settled" && view.active === null;
}

/**
 * Where the stale-pairing notice lands. `?repair=1` asks for the confirmation dialog; whether it
 * actually opens is then decided per selected watch. The URL is the only dialog state, so a link
 * followed while this screen is already mounted works and closing leaves no stale parameter.
 */
export function repairRequested(search: URLSearchParams): boolean {
  return search.get("repair") === "1";
}

/** The same search params without a repair request, or null when there was nothing to remove. */
export function withoutRepairRequest(search: URLSearchParams): URLSearchParams | null {
  if (!search.has("repair")) return null;
  const next = new URLSearchParams(search);
  next.delete("repair");
  return next;
}

/** The same search params with an explicit repair request, keeping unrelated flags such as mock. */
export function withRepairRequest(search: URLSearchParams): URLSearchParams {
  const next = new URLSearchParams(search);
  next.set("repair", "1");
  return next;
}

/**
 * Whether the stale-notice link opens the repair dialog for the current watch.
 *
 * Only a saved pairing has a dialog to open. A watch that already rejected the credential gets the
 * ordinary pairing flow with its warning, so the link must not hide that behind another dialog.
 */
export function repairDialogOpen(
  search: URLSearchParams,
  device: DeviceSummary | null,
  view: PairView,
): boolean {
  return repairRequested(search) && showsSavedPairing(device, view);
}

/**
 * The repair dialog's body: the explanation, the reused phone confirmation and the one confirm
 * action. Kept outside the Radix wrapper so the copy and the disabled state can be tested without
 * a browser; the dialog itself supplies focus trapping and Escape.
 */
export function RepairPairingBody({
  watchName,
  confirmed,
  busy,
  canConfirm,
  onConfirmedChange,
  onConfirm,
  onClose,
}: {
  watchName: string;
  confirmed: boolean;
  busy: boolean;
  canConfirm: boolean;
  onConfirmedChange: (checked: boolean) => void;
  onConfirm: () => void;
  onClose: () => void;
}) {
  return (
    <div className="stack-sm">
      <p className="note-text" style={{ margin: 0 }}>
        Pairing again replaces the saved credential for {watchName} on this computer. The old one is
        backed up first.
      </p>
      <p className="note-text" style={{ margin: 0 }}>
        Use this when a sync or upload reports that the watch rejected the saved pairing.
      </p>

      <label className="checkline">
        <input
          type="checkbox"
          checked={confirmed}
          onChange={(event) => onConfirmedChange(event.target.checked)}
          disabled={busy}
        />
        <span>{PHONE_DISCONNECTED_LABEL}</span>
      </label>

      <div className="notice notice-warning">
        <div>
          <strong>{PAIRING_WATCH_WARNING}</strong>
        </div>
      </div>

      <div className="inline" style={{ marginTop: 6, justifyContent: "flex-end" }}>
        <button type="button" className="btn" onClick={onClose}>
          Cancel
        </button>
        <button type="button" className="btn btn-primary" onClick={onConfirm} disabled={!canConfirm}>
          Pair again
        </button>
      </div>
    </div>
  );
}

/** The confirmation dialog around `RepairPairingBody`; Radix owns focus, Escape and the overlay. */
export function RepairPairingDialog({
  open,
  watchName,
  confirmed,
  busy,
  canConfirm,
  onConfirmedChange,
  onConfirm,
  onClose,
}: {
  open: boolean;
  watchName: string;
  confirmed: boolean;
  busy: boolean;
  canConfirm: boolean;
  onConfirmedChange: (checked: boolean) => void;
  onConfirm: () => void;
  onClose: () => void;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={(next) => (next ? undefined : onClose())}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog"
          aria-labelledby="repair-pairing-title"
          aria-describedby="repair-pairing-sub"
        >
          <div className="dialog-head">
            <div>
              <h2 className="dialog-title" id="repair-pairing-title">
                Pair {watchName} again?
              </h2>
              <p className="dialog-sub" id="repair-pairing-sub">
                This computer already has a credential for {watchName}.
              </p>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label="Close">
                <IconClose />
              </button>
            </Dialog.Close>
          </div>
          <RepairPairingBody
            watchName={watchName}
            confirmed={confirmed}
            busy={busy}
            canConfirm={canConfirm}
            onConfirmedChange={onConfirmedChange}
            onConfirm={onConfirm}
            onClose={onClose}
          />
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/**
 * The picker pill for one watch's saved pairing.
 *
 * "Saved pairing" is deliberately not "Connected": the pill describes this computer's credential, not a
 * live Bluetooth link. A rejection is a warning, not a neutral "not paired": the credential is
 * still on disk, and pairing again is the repair.
 */
export function pairingPill(pairing: PairingStatus): {
  label: string;
  tone: "positive" | "warning" | "neutral";
} {
  switch (pairing) {
    case "paired":
      return { label: "Saved pairing", tone: "positive" };
    case "attention":
      return { label: "Pairing rejected", tone: "warning" };
    case "pending":
      return { label: "Pairing incomplete", tone: "neutral" };
    case "unpaired":
      return { label: "Not paired", tone: "neutral" };
    case "nearby":
      return { label: "Nearby, not paired", tone: "neutral" };
  }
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
          const pill = pairingPill(device.pairing);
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
                {device.model.trim().toLowerCase() === "unknown" ? (
                  <span className="list-sub">Unknown model</span>
                ) : null}
              </span>
              <Pill tone={device.accountMismatch ? "warning" : pill.tone}>
            {device.accountMismatch ? "Different account" : pill.label}
          </Pill>
            </label>
          );
        })}
      </div>
    </fieldset>
  );
}

export default function Connect() {
  const [prefs] = usePrefs();
  const queryClient = useQueryClient();
  const { openSync, syncBusy, startupBusy, uploadBusy } = useAppActions();
  const [search, setSearch] = useSearchParams();
  const devices = useQuery({ queryKey: keys.devices, queryFn: () => dataSource.listDevices() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const account = useQuery({ queryKey: keys.account, queryFn: () => dataSource.accountStatus() });
  const about = useAbout();
  const [selected, setSelected] = useState<string | null>(null);
  const [confirmedId, setConfirmedId] = useState<string | null>(null);
  const [attempt, setAttempt] = useState<PairAttempt | null>(null);
  const [demoSwitching, setDemoSwitching] = useState(false);
  const [demoFailure, setDemoFailure] = useState<string | null>(null);
  const [nearby, setNearby] = useState<{ running: boolean; results: DeviceSummary[] | null; failure: string | null }>({
    running: false,
    results: null,
    failure: null,
  });
  // `attempt.running` only becomes visible on the next render, so a double click in one tick would
  // call the pairing command twice. The ref makes the guard synchronous.
  const pairingRef = useRef(false);
  const scanningRef = useRef(false);

  // A search replaces the list for this view; until one has run, the paired list is what shows.
  const listed = nearby.results ?? devices.data;
  const chosen = resolveDevice(listed, selected);
  const selectedId = chosen?.id ?? null;
  const view = pairView(attempt, selectedId, confirmedId);
  // An accepted saved pairing settles the panel unless this session already has an attempt for
  // this watch. A rejection keeps the ordinary flow and adds its warning.
  const savedPairing = showsSavedPairing(chosen, view);
  const rejected = chosen?.pairing === "attention";
  const differentAccount = chosen?.accountMismatch === true;
  // The startup check owns the watch's one operation until it closes; pairing waits for it.
  const pairAllowed = canPairWithAccount(view, account.data) && !startupBusy;
  // The step strip only has a current stage while this screen's attempt is live or just completed.
  const pairingStage: PairStage | null = view.busy
    ? (view.active?.progress?.stage ?? null)
    : view.success
      ? "done"
      : null;
  // The search param is the dialog's only state: a stale-notice link followed on this screen opens
  // it on the next render, and closing removes the param so a later visit stays closed. A rejected
  // watch gets the ordinary flow instead, so the dialog does not open for it.
  const repairOpen = repairDialogOpen(search, chosen, view);
  // The saved credential belongs to the watch that completed pairing; mark that row even before
  // the device list is refetched, and never mark a different row from an old result.
  const pickerDevices = (listed ?? []).map((device) =>
    device.id === attempt?.deviceId && attempt.outcome?.ok === true
      ? { ...device, pairing: "paired" as const }
      : device,
  );
  // First run on a computer without a watch: the simulator gives the screens something to show. The
  // action only appears when the app is live and no listed watch is one the registry knows.
  const offerDemo = demo.data?.enabled === false && !hasKnownWatch(listed);

  function closeRepair() {
    const next = withoutRepairRequest(search);
    if (next) setSearch(next, { replace: true });
  }

  function openRepair() {
    setSearch(withRepairRequest(search), { replace: true });
  }

  function chooseDevice(deviceId: string) {
    if (deviceId === selectedId) return;
    setSelected(deviceId);
    // The confirmation was about the previous watch. The attempt stays keyed to its own device, so
    // it can never surface on this one. The repair prompt is about this watch too.
    setConfirmedId(null);
    closeRepair();
  }

  function setPhoneConfirmed(checked: boolean) {
    setConfirmedId(checked && selectedId ? selectedId : null);
  }

  function confirmRepair() {
    // The dialog closes first; `pair` runs the same flow and its synchronous ref still guards a
    // double submit. The panel behind it switches to the ordinary progress view.
    if (!view.canPair) return;
    closeRepair();
    void pair();
  }

  /**
   * Runs the one nearby search the user asked for.
   *
   * It is never automatic: it wakes the radio. The old list stays visible while it runs, then the
   * result replaces it for this view. The choice and the phone confirmation belonged to the old
   * list, so a new one resets both.
   */
  async function searchNearby() {
    if (scanningRef.current || view.busy) return;
    scanningRef.current = true;
    setNearby((current) => ({ ...current, running: true, failure: null }));
    try {
      const results = await dataSource.scanNearbyDevices();
      setNearby({ running: false, results, failure: null });
      setSelected(null);
      setConfirmedId(null);
      closeRepair();
    } catch (error) {
      setNearby((current) => ({
        running: false,
        results: current.results,
        failure: errorMessage(error),
      }));
    } finally {
      scanningRef.current = false;
    }
  }

  function clearSearch() {
    setNearby((current) => ({ ...current, results: null, failure: null }));
    setSelected(null);
    setConfirmedId(null);
    closeRepair();
  }

  async function exploreDemo() {
    if (pairingRef.current) return;
    setDemoSwitching(true);
    setDemoFailure(null);
    try {
      await switchDemoMode(
        true,
        {
          setDemoMode: (enabled, model) => dataSource.setDemoMode(enabled, model),
          invalidate: () => refreshEveryQuery(queryClient),
        },
        prefs.demoModel ?? "watch-fit-4",
      );
    } catch (error) {
      setDemoFailure(errorMessage(error));
    } finally {
      setDemoSwitching(false);
    }
  }

  async function pair() {
    const deviceId = selectedId;
    if (startupBusy || pairingRef.current || deviceId === null || confirmedId !== deviceId) return;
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
          {about.data?.platform === "linux" ? (
            <div className="notice" role="status">
              <div>
                <strong>{LINUX_UNVERIFIED_NOTE}.</strong>{" "}
                <ExternalLink href={LINUX_DOC_URL}>Read the Linux notes</ExternalLink>
              </div>
            </div>
          ) : null}
          <div className="inline">
            <button
              type="button"
              className="btn"
              onClick={() => void searchNearby()}
              disabled={nearby.running || view.busy}
            >
              {nearby.running
                ? "Searching nearby watches…"
                : nearby.results === null
                  ? "Search nearby"
                  : "Search again"}
            </button>
            {nearby.results !== null ? (
              <button
                type="button"
                className="btn"
                onClick={clearSearch}
                disabled={nearby.running || view.busy}
              >
                Show paired watches
              </button>
            ) : null}
            {nearby.running ? (
              <span className="note-text" role="status">
                The search takes about 10 seconds.
              </span>
            ) : null}
          </div>

          {nearby.failure ? (
            <ErrorBlock title="The nearby search failed" message={nearby.failure} />
          ) : null}

          {devices.isPending && nearby.results === null ? (
            <LoadingBlock rows={2} label="Loading devices" />
          ) : devices.isError && nearby.results === null ? (
            <ErrorBlock message={errorMessage(devices.error)} onRetry={() => void devices.refetch()} />
          ) : !listed || listed.length === 0 ? (
            nearby.results !== null ? (
              <EmptyState title="No watch found nearby">
                Wake the watch, keep it close to this computer, and turn the phone's Bluetooth off.
              </EmptyState>
            ) : (
              <EmptyState title="No paired watch found" action={offerDemo ? demoAction : undefined}>
                Put the watch in pairing mode and check Bluetooth on this computer.
              </EmptyState>
            )
          ) : (
            <>
              <WatchPicker
                devices={pickerDevices}
                selectedId={selectedId}
                disabled={view.busy}
                onSelect={chooseDevice}
              />
              {chosen && isNearbyWatch(chosen.pairing) ? (
                <p className="note-text" style={{ margin: 0 }}>
                  <strong>Found nearby.</strong> Pairing adds {watchName} to this computer for the
                  first time. Keep the watch close and accept the confirmation on it.
                </p>
              ) : null}
              <p className="note-text" style={{ margin: 0 }}>
                <strong>Saved pairing</strong> means this computer has a credential for the watch. It
                does not mean the watch is connected.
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

          {account.isPending ? (
            <p className="note-text" style={{ margin: 0 }}>
              Reading the Huawei account…
            </p>
          ) : account.isError ? (
            <ErrorBlock
              title="The Huawei account could not be read"
              message={errorMessage(account.error)}
              onRetry={() => void account.refetch()}
            />
          ) : account.data?.configured ? (
            <p className="note-text" style={{ margin: 0 }}>
              Huawei account: <span className="mono">{account.data.masked}</span> (
              {accountSourceNote(account.data)}).{" "}
              <Link to="/help/huawei-account">What is this?</Link>
            </p>
          ) : (
            <div className="notice notice-warning" role="alert">
              <div>
                <strong>{ACCOUNT_BEFORE_PAIRING}</strong> Pairing needs the account the watch is
                bound to.{" "}
                <Link to="/app-settings">Open App settings</Link> ·{" "}
                <Link to="/help/huawei-account">What is this?</Link>
              </div>
            </div>
          )}

          {savedPairing ? (
            <>
              <p className="note-text" style={{ margin: 0 }}>
                This computer has a saved pairing for {watchName}. It is not connected now.
              </p>
              <div className="inline">
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => openSync(FIRST_SYNC_AREAS)}
                  disabled={syncBusy || uploadBusy}
                >
                  Sync now
                </button>
                <button
                  type="button"
                  className="btn"
                  onClick={openRepair}
                  disabled={view.busy}
                >
                  Pair again…
                </button>
                <Link className="btn" to="/device">
                  Open device
                </Link>
              </div>
              <p className="note-text" style={{ margin: 0 }}>
                Paired the watch with your phone again? The saved pairing may no longer work. Sync
                to check, or pair again.
              </p>
            </>
          ) : (
            <>
              {rejected ? (
                differentAccount ? (
                  <div className="notice notice-warning" role="alert">
                    <div>
                      <strong>The saved pairing was made with a different Huawei account.</strong>{" "}
                      Set the account ID it was paired with, or pair the watch again.{" "}
                      <Link to="/app-settings">Open App settings</Link>
                    </div>
                  </div>
                ) : (
                  <div className="notice notice-warning" role="alert">
                    <div>
                      <strong>The watch rejected the saved pairing.</strong> Pair again to restore
                      access.
                    </div>
                  </div>
                )
              ) : null}

              <label className="checkline">
                <input
                  type="checkbox"
                  checked={view.confirmed}
                  onChange={(event) => setPhoneConfirmed(event.target.checked)}
                  disabled={view.busy || view.success !== null || selectedId === null}
                />
                <span>{PHONE_DISCONNECTED_LABEL}</span>
              </label>

              <div className="notice notice-warning">
                <div>
                  <strong>{PAIRING_WATCH_WARNING}</strong>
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
                    disabled={!pairAllowed}
                  >
                    {view.busy ? "Pairing…" : `Pair ${watchName}`}
                  </button>
                )}
              </div>
            </>
          )}

          {view.busy ? (
            <p className="note-text" role="status" aria-live="polite" style={{ margin: 0 }}>
              {view.active
                ? view.active.progress?.detail ??
                  view.active.progress?.title ??
                  "Starting the pairing flow…"
                : "Pairing another watch…"}
            </p>
          ) : null}
          {pairingStage !== null ? <PairingSteps stage={pairingStage} /> : null}
        </div>
      </Panel>

      <RepairPairingDialog
        open={repairOpen}
        watchName={watchName}
        confirmed={view.confirmed}
        busy={view.busy}
        canConfirm={view.canPair}
        onConfirmedChange={setPhoneConfirmed}
        onConfirm={confirmRepair}
        onClose={closeRepair}
      />
    </>
  );
}
