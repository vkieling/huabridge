/**
 * The shell: a stone-tinted frame holding the 232px sidebar and the 48px top bar, with the work on
 * a white sheet inset 8px from the window's right and bottom edges. On a phone the frame
 * disappears, the sheet becomes the screen and the nav moves into a full-screen sheet.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { QueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState } from "react";
import { Link, NavLink, Outlet, useLocation, useNavigate } from "react-router-dom";

import { AppActionsContext, DEFAULT_SYNC_AREAS } from "../app-context";
import type { AppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import type { AreaId, ConnectionSnapshot, SyncProgress, SyncRequest, SyncRun } from "../data/types";
import { keys } from "../lib/keys";
import { startWatchReadSession } from "../lib/refresh";
import type { WatchReadSession } from "../lib/refresh";
import { allAreasSettled, cancelControl, canCancelSync, syncAccepted } from "../lib/sync-cancel";
import { claimSyncStart, releaseSyncStart } from "../lib/sync-guard";
import { syncScope, valueForScope } from "../lib/sync-scope";
import type { ScopedValue } from "../lib/sync-scope";
import { syncStatusView } from "../lib/sync-status";
import { useTheme } from "../lib/theme";
import {
  BrandMark,
  IconClose,
  IconMenu,
  IconMoon,
  IconMusic,
  IconPlug,
  IconRefresh,
  IconSliders,
  IconSleep,
  IconSun,
  IconTerminal,
  IconToday,
  IconTrends,
  IconWatch,
  IconWorkouts,
} from "./icons";
import { ConnectionPill } from "./ConnectionPill";
import { SyncDialog } from "./SyncDialog";
import { Pill } from "./ui";
import { WatchIdentity } from "./WatchIdentity";

const NAV: { group: string; items: { to: string; label: string; icon: typeof IconToday; end?: boolean }[] }[] = [
  {
    group: "Health",
    items: [
      { to: "/", label: "Today", icon: IconToday, end: true },
      { to: "/trends", label: "Trends", icon: IconTrends },
      { to: "/sleep", label: "Sleep", icon: IconSleep },
      { to: "/workouts", label: "Workouts", icon: IconWorkouts },
    ],
  },
  {
    group: "Watch",
    items: [
      { to: "/device", label: "Device", icon: IconWatch },
      { to: "/music", label: "Music", icon: IconMusic },
      { to: "/settings", label: "Watch settings", icon: IconSliders },
      { to: "/connect", label: "Connect a watch", icon: IconPlug },
    ],
  },
  {
    group: "App",
    items: [
      { to: "/app-settings", label: "App settings", icon: IconSliders },
      { to: "/diagnostics", label: "Diagnostics", icon: IconTerminal },
    ],
  },
];

const TITLES: { match: RegExp; title: string }[] = [
  { match: /^\/$/, title: "Today" },
  { match: /^\/trends/, title: "Trends" },
  { match: /^\/sleep/, title: "Sleep" },
  { match: /^\/workouts/, title: "Workouts" },
  { match: /^\/device/, title: "Device" },
  { match: /^\/music/, title: "Music" },
  { match: /^\/settings/, title: "Watch settings" },
  { match: /^\/app-settings/, title: "App settings" },
  { match: /^\/diagnostics/, title: "Diagnostics" },
  { match: /^\/connect/, title: "Connect a watch" },
];

/** The element id a router hash such as `#/app-settings#maps` asks the sheet to reveal. */
export function hashTargetId(hash: string): string | null {
  if (!hash.startsWith("#")) return null;
  const id = hash.slice(1).trim();
  return id.length > 0 ? id : null;
}

/**
 * The request for one sync, or null when no watch is selected.
 *
 * The device id comes from the live connection and never from demo fixtures: the mock ids
 * (`dev-fit4-01`) are not Bluetooth addresses, and sending one to the live backend fails with "No
 * Bluetooth device object is available for that address". A null result sends the user to Connect.
 */
export function syncRequestFor(
  link: ConnectionSnapshot | undefined,
  areas: AreaId[],
): SyncRequest | null {
  const deviceId = link?.deviceId?.trim();
  if (!deviceId) return null;
  return { deviceId, areas, sinceDays: 7 };
}

/**
 * Runs one sync and refreshes every screen whichever way it ends.
 *
 * The refresh sits in a `finally` on purpose: a failed or cancelled sync has still stored the areas
 * it finished, so leaving the screens as they were would show data the store no longer has. The
 * session is handed to the shell through `onSession` so the progress events feed the same throttle.
 * Exported for the test; the button only adds the dialog state around it.
 */
export async function startSyncWithRefresh(
  request: SyncRequest,
  deps: {
    queryClient: QueryClient;
    start: (request: SyncRequest) => Promise<SyncRun>;
    onSession?: (session: WatchReadSession | null) => void;
  },
): Promise<SyncRun> {
  const session = startWatchReadSession(deps.queryClient);
  deps.onSession?.(session);
  try {
    return await deps.start(request);
  } finally {
    deps.onSession?.(null);
    await session.finish();
  }
}

export default function AppShell() {
  const location = useLocation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { resolved, setTheme } = useTheme();
  const [navOpen, setNavOpen] = useState(false);
  const [syncOpen, setSyncOpen] = useState(false);
  const [progress, setProgress] = useState<SyncProgress | null>(null);
  // Terminal results are kept with the device and source that produced them; a selection change
  // falls back to that selection's saved lastSync instead of showing another watch's run.
  const [runResult, setRunResult] = useState<ScopedValue<SyncRun> | null>(null);
  const [syncFailure, setSyncFailure] = useState<ScopedValue<string> | null>(null);
  const [cancelError, setCancelError] = useState<string | null>(null);
  // The one authoritative busy state: set synchronously with the guard below and cleared only
  // after the run settled and its final refresh finished. It is deliberately not derived from the
  // link snapshot (a sync may run with the link idle) or from the dialog being open (a run can
  // continue in the background).
  const [syncBusy, setSyncBusy] = useState(false);
  const [cancelling, setCancelling] = useState(false);
  // Cancel is only offered once the backend has claimed its one-run slot (first progress event)
  // and only until the command settles or every area is terminal.
  const [backendAccepted, setBackendAccepted] = useState(false);
  const [commandSettled, setCommandSettled] = useState(false);
  const [cancelCommandSettled, setCancelCommandSettled] = useState(false);
  // State updates land on the next render; the refs make double clicks in one tick harmless and
  // keep the async cancel gate and a second cancel from reading stale state.
  const syncRef = useRef(false);
  const cancelRequestedRef = useRef(false);
  const cancellingRef = useRef(false);
  const backendAcceptedRef = useRef(false);
  const commandSettledRef = useRef(false);
  const cancelCommandSettledRef = useRef(false);

  const connection = useQuery({
    queryKey: keys.connection,
    queryFn: () => dataSource.connection(),
  });
  const demo = useQuery({
    queryKey: keys.demo,
    queryFn: () => dataSource.demoStatus(),
  });
  const demoOn = demo.data?.enabled === true;

  const screenTitle = useMemo(
    () => TITLES.find((entry) => entry.match.test(location.pathname))?.title ?? "Fit Reader",
    [location.pathname],
  );

  useEffect(() => {
    const sheet = document.querySelector(".sheet-scroll");
    if (!(sheet instanceof HTMLElement)) return;
    const target = hashTargetId(location.hash);
    const element = target ? document.getElementById(target) : null;
    if (element) {
      element.scrollIntoView({ block: "start" });
    } else {
      sheet.scrollTop = 0;
    }
  }, [location.pathname, location.search, location.hash]);

  useEffect(
    () =>
      dataSource.onSyncProgress((next) => {
        setProgress(next);
        // A progress line is the first evidence that this run owns the backend's one-sync slot;
        // an earlier Cancel would return Ok without finding a run to stop.
        if (syncRef.current && syncAccepted(next)) {
          backendAcceptedRef.current = true;
          setBackendAccepted(true);
        }
      }),
    [],
  );

  const link = connection.data;
  const now = dataSource.now();
  const currentScope = syncScope(link?.deviceId, demoOn);
  const currentScopeKey = currentScope
    ? `${currentScope.demo ? "demo" : "live"}:${currentScope.deviceId}`
    : "";
  const run = valueForScope(runResult, currentScope);
  const syncError = valueForScope(syncFailure, currentScope);
  const resultScope = runResult?.scope ?? syncFailure?.scope ?? null;
  const resultScopeKey = resultScope
    ? `${resultScope.demo ? "demo" : "live"}:${resultScope.deviceId}`
    : null;
  // A finished result from another watch or the other data source must not keep its dialog open.
  const dialogOpen =
    syncOpen &&
    (syncBusy || resultScopeKey === null || resultScopeKey === currentScopeKey);
  const cancel = cancelControl({
    busy: syncBusy,
    accepted: backendAccepted,
    commandSettled,
    cancelling,
    cancelCommandSettled,
    allAreasSettled: allAreasSettled(progress),
  });
  const syncStatus = syncStatusView({
    busy: syncBusy,
    cancelling,
    progress,
    run,
    error: syncError,
    cancelError,
    last: link?.lastSync,
    now,
  });

  async function startSync(areas: AreaId[]) {
    // Claimed before the first `await`, so a second click in the same tick cannot also start.
    if (!claimSyncStart(syncRef)) return;
    try {
      const request = syncRequestFor(link, areas);
      if (!request) {
        // No watch has been chosen yet; the Connect screen lists the paired devices and explains
        // the first read. Never fall back to a fixture id here.
        setSyncOpen(false);
        setSyncFailure(null);
        navigate("/connect");
        return;
      }
      const activeScope = syncScope(request.deviceId, demoOn);
      cancelRequestedRef.current = false;
      cancellingRef.current = false;
      backendAcceptedRef.current = false;
      commandSettledRef.current = false;
      cancelCommandSettledRef.current = false;
      setCancelling(false);
      setBackendAccepted(false);
      setCommandSettled(false);
      setCancelCommandSettled(false);
      setCancelError(null);
      setProgress(null);
      setRunResult(null);
      setSyncFailure(null);
      setSyncOpen(true);
      setSyncBusy(true);
      try {
        const result = await startSyncWithRefresh(request, {
          queryClient,
          // Mark the command's own settle time: the helper may still be refreshing every screen
          // afterwards, and Cancel must already be disabled by then.
          start: async (next) => {
            try {
              return await dataSource.startSync(next);
            } finally {
              commandSettledRef.current = true;
              setCommandSettled(true);
            }
          },
        });
        if (activeScope) setRunResult({ scope: activeScope, value: result });
      } catch (error) {
        if (activeScope) {
          setSyncFailure({ scope: activeScope, value: errorMessage(error) });
        }
      }
    } finally {
      // `startSyncWithRefresh` has already awaited the final refresh in its own `finally`.
      const closeAfterCancel = cancelRequestedRef.current;
      cancelRequestedRef.current = false;
      cancellingRef.current = false;
      backendAcceptedRef.current = false;
      releaseSyncStart(syncRef);
      setSyncBusy(false);
      setCancelling(false);
      setBackendAccepted(false);
      setCancelCommandSettled(false);
      if (closeAfterCancel) setSyncOpen(false);
    }
  }

  function cancelSync() {
    if (
      !canCancelSync({
        busy: syncRef.current,
        accepted: backendAcceptedRef.current,
        commandSettled: commandSettledRef.current,
        cancelling: cancellingRef.current,
        cancelCommandSettled: cancelCommandSettledRef.current,
        allAreasSettled: allAreasSettled(progress),
      })
    ) {
      return;
    }
    // A cancel is a request, not the end of the run: the link and the final refresh still have to
    // close, so busy stays set until `startSync`'s `finally` above.
    setCancelError(null);
    cancelRequestedRef.current = true;
    cancellingRef.current = true;
    setCancelling(true);
    void dataSource
      .cancelSync()
      .then(() => {
        // The signal was delivered. Keep saying "Cancelling" and keep the control disabled until
        // the run closes; the command returning does not mean the session has torn down.
        cancelCommandSettledRef.current = true;
        setCancelCommandSettled(true);
      })
      .catch((error) => {
        // The cancel did not take; let the user try once more in this run, and say why. Never
        // retry on their behalf.
        cancellingRef.current = false;
        cancelRequestedRef.current = false;
        setCancelling(false);
        setCancelError(errorMessage(error));
      });
  }

  const actions = useMemo<AppActions>(
    () => ({
      syncBusy,
      openSync: (areas?: AreaId[]) => {
        if (syncRef.current) return;
        void startSync(areas ?? DEFAULT_SYNC_AREAS);
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [syncBusy, link?.deviceId, navigate],
  );

  const nav = (
    <nav className="nav" aria-label="Screens">
      {NAV.map((group) => (
        <div key={group.group}>
          <div className="nav-group">{group.group}</div>
          {group.items.map((item) => (
            <NavLink
              key={item.to}
              to={item.to}
              end={item.end}
              className={({ isActive }) => (isActive ? "nav-item active" : "nav-item")}
              onClick={() => setNavOpen(false)}
            >
              <item.icon />
              {item.label}
            </NavLink>
          ))}
        </div>
      ))}
    </nav>
  );

  return (
    <AppActionsContext.Provider value={actions}>
      <a className="skip-link" href="#main">
        Skip to the screen
      </a>
      <div className="app-frame">
        <aside className="sidebar" aria-label="Fit Reader">
          <div className="brand">
            <div className="brand-mark">
              <BrandMark />
            </div>
            <div>
              <div className="brand-name">Fit Reader</div>
              <div className="brand-scope">Watch Fit 4</div>
            </div>
          </div>
          {nav}
          <div className="sidebar-foot">
            {demoOn ? (
              <Link className="demo-pill" to="/app-settings" title="Demo data · open App settings to switch back">
                <Pill tone="accent">Demo data</Pill>
              </Link>
            ) : null}
            <WatchIdentity link={link} now={now} sync={syncStatus} />
            <p className="sidebar-note">
              {demoOn
                ? "Synthetic data from the simulator · no watch is contacted."
                : "Live watch · reads data; music upload is the only write, and it always asks first."}
            </p>
          </div>
        </aside>

        <div className="work">
          <header className="topbar">
            <button
              type="button"
              className="icon-button menu-button"
              aria-label="Open the screens menu"
              onClick={() => setNavOpen(true)}
            >
              <IconMenu />
            </button>
            <span className="topbar-title">{screenTitle}</span>
            <span className="topbar-spacer" />
            <div className="topbar-group">
              <ConnectionPill link={link} now={now} sync={syncStatus} />
              <button
                type="button"
                className="icon-button"
                aria-label={resolved === "dark" ? "Switch to the light theme" : "Switch to the dark theme"}
                onClick={() => setTheme(resolved === "dark" ? "light" : "dark")}
              >
                {resolved === "dark" ? <IconSun /> : <IconMoon />}
              </button>
              <button
                type="button"
                className="btn btn-primary btn-sm"
                onClick={() => void startSync(DEFAULT_SYNC_AREAS)}
                disabled={syncBusy}
                aria-label={syncBusy ? "Syncing the watch" : "Sync the watch now"}
              >
                <IconRefresh className={syncBusy ? "spin" : undefined} />
                <span className="btn-label">{syncBusy ? "Syncing" : "Sync now"}</span>
              </button>
            </div>
          </header>

          <main className="sheet" id="main" tabIndex={-1}>
            <div className="sheet-scroll">
              <div className="page">
                <Outlet />
              </div>
            </div>
          </main>
        </div>
      </div>

      <Dialog.Root open={navOpen} onOpenChange={setNavOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content className="nav-sheet" aria-label="Screens">
            <Dialog.Title className="sr-only">Screens</Dialog.Title>
            <div className="spread">
              <div className="brand">
                <div className="brand-mark">
                  <BrandMark />
                </div>
                <div>
                  <div className="brand-name">Fit Reader</div>
                  <div className="brand-scope">Watch Fit 4</div>
                </div>
              </div>
              <Dialog.Close asChild>
                <button type="button" className="icon-button" aria-label="Close the menu">
                  <IconClose />
                </button>
              </Dialog.Close>
            </div>
            <div className="sheet">{nav}</div>
            <WatchIdentity link={link} now={now} sync={syncStatus} />
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <SyncDialog
        open={dialogOpen}
        onClose={() => setSyncOpen(false)}
        progress={progress}
        run={run}
        error={syncError}
        busy={syncBusy}
        cancelling={cancelling}
        cancel={cancel}
        cancelError={cancelError}
        onCancel={cancelSync}
      />
    </AppActionsContext.Provider>
  );
}
