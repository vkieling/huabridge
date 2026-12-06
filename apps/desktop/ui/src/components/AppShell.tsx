/**
 * The shell: a stone-tinted frame holding the 232px sidebar and the 48px top bar, with the work on
 * a white sheet inset 8px from the window's right and bottom edges. On a phone the frame
 * disappears, the sheet becomes the screen and the nav moves into a full-screen sheet.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { QueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { Link, NavLink, Outlet, useLocation, useNavigate } from "react-router-dom";

import { AppActionsContext } from "../app-context";
import type { AppActions, OpenSyncOptions } from "../app-context";
import { dataSource, errorMessage, usingMockSource } from "../data";
import type {
  AreaId,
  ConnectionSnapshot,
  DeviceModel,
  StartupStatus,
  SyncProgress,
  SyncRequest,
  SyncRun,
} from "../data/types";
import { dataScope } from "../lib/data-scope";
import { installDropNavigationGuard } from "../lib/drop-navigation";
import { keys } from "../lib/keys";
import { modelSupport } from "../lib/model-support";
import { setMusicUploadRate } from "../lib/music-sources";
import type { AreaKey } from "../lib/palette";
import {
  musicManageBusy,
  musicManageKind,
  subscribeMusicManage,
} from "../lib/music-manage";
import {
  musicQueue,
  musicUploadScope,
  SCOPE_CHANGED_CANCELLED,
  useMusicQueue,
} from "../lib/music-queue";
import { refreshAfterWatchRead } from "../lib/refresh";
import { shouldRunStartupCheck, startupNotice } from "../lib/startup";
import { allAreasSettled, cancelControl, canCancelSync, syncAccepted } from "../lib/sync-cancel";
import {
  beginSyncRun,
  claimSyncStart,
  endSyncRun,
  isSyncRunCurrent,
  releaseSyncStart,
} from "../lib/sync-guard";
import { syncScope, valueForScope } from "../lib/sync-scope";
import type { ScopedValue } from "../lib/sync-scope";
import { resolveSyncAreas, useSyncSelection } from "../lib/sync-selection";
import { syncStatusView } from "../lib/sync-status";
import type { SyncStatusView } from "../lib/sync-status";
import { useTheme } from "../lib/theme";
import { watchFriendlyName } from "../lib/watch-art";
import {
  BrandMark,
  IconClose,
  IconInfo,
  IconMenu,
  IconMoon,
  IconMusic,
  IconPlug,
  IconSliders,
  IconSleep,
  IconSun,
  IconTerminal,
  IconToday,
  IconTrends,
  IconWatch,
  IconWatchface,
  IconWorkouts,
} from "./icons";
import { ConnectionPill } from "./ConnectionPill";
import { navAreaStyle, RouteChromeProvider } from "./areas";
import { PageNoticeProvider } from "./page-notice";
import { StartupNotice } from "./StartupNotice";
import { SyncDialog } from "./SyncDialog";
import { SyncControl } from "./SyncMenu";
import { Pill } from "./ui";
import { WatchIdentity } from "./WatchIdentity";

const NAV: {
  group: string;
  items: { to: string; label: string; icon: typeof IconToday; area: AreaKey; end?: boolean }[];
}[] = [
  {
    group: "Health",
    items: [
      { to: "/", label: "Today", icon: IconToday, area: "activity", end: true },
      { to: "/trends", label: "Trends", icon: IconTrends, area: "activity" },
      { to: "/sleep", label: "Sleep", icon: IconSleep, area: "sleep" },
      { to: "/workouts", label: "Workouts", icon: IconWorkouts, area: "workouts" },
    ],
  },
  {
    group: "Watch",
    items: [
      { to: "/device", label: "Device", icon: IconWatch, area: "device" },
      { to: "/watchfaces", label: "Watchfaces", icon: IconWatchface, area: "watchfaces" },
      { to: "/music", label: "Music", icon: IconMusic, area: "music" },
      { to: "/settings", label: "Settings", icon: IconSliders, area: "neutral" },
    ],
  },
  {
    group: "App",
    items: [
      { to: "/app-settings", label: "App settings", icon: IconSliders, area: "neutral" },
      { to: "/diagnostics", label: "Diagnostics", icon: IconTerminal, area: "neutral" },
      { to: "/connect", label: "Connect a watch", icon: IconPlug, area: "neutral" },
      { to: "/about", label: "About", icon: IconInfo, area: "neutral" },
    ],
  },
];

const TITLES: { match: RegExp; title: string }[] = [
  { match: /^\/today\/detail/, title: "Day details" },
  { match: /^\/$/, title: "Today" },
  { match: /^\/trends/, title: "Trends" },
  { match: /^\/sleep/, title: "Sleep" },
  { match: /^\/workouts/, title: "Workouts" },
  { match: /^\/device/, title: "Device" },
  { match: /^\/watchfaces/, title: "Watchfaces" },
  { match: /^\/music/, title: "Music" },
  { match: /^\/settings/, title: "Watch settings" },
  { match: /^\/app-settings/, title: "App settings" },
  { match: /^\/help\/huawei-account/, title: "Huawei account" },
  { match: /^\/diagnostics/, title: "Diagnostics" },
  { match: /^\/connect/, title: "Connect a watch" },
  { match: /^\/about/, title: "About" },
];

/** The element id a router hash such as `#/app-settings#maps` asks the sheet to reveal. */
export function hashTargetId(hash: string): string | null {
  if (!hash.startsWith("#")) return null;
  const id = hash.slice(1).trim();
  return id.length > 0 ? id : null;
}

/**
 * The shell's model advisory, placed by `PageHeader` under every screen's title and subtitle.
 *
 * A compact notice rather than a panel: it is one sentence about the selected model, and the
 * screen's own first panel is what the eye should land on. An experimental or unverified model
 * uses the same warning callout as the Spotify limit; a verified model only appears here to name
 * its connection-time limit.
 */
export function ModelNotice({ model }: { model: DeviceModel | null }) {
  if (!model) return null;
  const support = modelSupport(model);
  if (support === "verified" && model.connectionTimeLimitSeconds == null) return null;
  const limit =
    model.connectionTimeLimitSeconds != null
      ? ` The watch may close a connection after about ${model.connectionTimeLimitSeconds} seconds; a long transfer can be interrupted and will report that failure instead of retrying.`
      : "";
  return (
    <div className="page-notice">
      <div className={support === "verified" ? "notice" : "notice notice-warning"} role="note">
        <div>
          {support === "verified" ? (
            <>
              <strong>Watch model.</strong> {model.displayName} is verified with this build.
              {limit}
            </>
          ) : support === "experimental" ? (
            <>
              <strong>Experimental support.</strong> {model.displayName} hasn't been tested with
              this app; it borrows a verified model's protocol behaviour. Watch writes ask for a confirmation
              first. See docs/devices/verification.md for what verification means and how a model
              is promoted.
              {limit}
            </>
          ) : (
            <>
              <strong>Unverified model.</strong> This model isn't verified yet; changes to the
              watch are disabled. Pairing, connecting and reads still work.
              {limit}
            </>
          )}
        </div>
      </div>
    </div>
  );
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
  fullResync = false,
): SyncRequest | null {
  const deviceId = link?.deviceId?.trim();
  if (!deviceId) return null;
  return { deviceId, areas, sinceDays: 7, fullResync };
}

/**
 * Runs one sync and refreshes every screen whichever way it ends.
 *
 * The refresh sits in a `finally` on purpose: the command persists whatever it read before it
 * resolves, and a failed, partial or cancelled run still has to show the store as it now is. The
 * refresh runs only here, after the command resolves; the backend's per-area `done` progress events
 * are published before it saves the report, so refreshing from them would read stale data.
 * Exported for the test; the button only adds the dialog state around it.
 */
export async function startSyncWithRefresh(
  request: SyncRequest,
  deps: {
    queryClient: QueryClient;
    start: (request: SyncRequest) => Promise<SyncRun>;
  },
): Promise<SyncRun> {
  try {
    return await deps.start(request);
  } finally {
    await refreshAfterWatchRead(deps.queryClient);
  }
}

export default function AppShell() {
  const location = useLocation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const { resolved, setTheme } = useTheme();
  // The user's saved sync selection, shared with the screens that describe an omitted area.
  const [syncAreas, setSyncAreas] = useSyncSelection();
  const [navOpen, setNavOpen] = useState(false);
  const [syncOpen, setSyncOpen] = useState(false);
  // A background run keeps its progress out of the dialog and uses the top bar's cancel control.
  const [backgroundSync, setBackgroundSync] = useState(false);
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
  // State updates land on the next render; the refs make double clicks in one tick harmless,
  // keep the async cancel gate from reading stale state, and fence late cancel callbacks by run.
  const syncRef = useRef(false);
  const cancelRequestedRef = useRef(false);
  const cancellingRef = useRef(false);
  const backendAcceptedRef = useRef(false);
  const commandSettledRef = useRef(false);
  const runFenceRef = useRef({ current: 0 });

  const connection = useQuery({
    queryKey: keys.connection,
    queryFn: () => dataSource.connection(),
  });
  const startup = useQuery({
    queryKey: keys.startup,
    queryFn: () => dataSource.startupStatus(),
  });
  const demo = useQuery({
    queryKey: keys.demo,
    queryFn: () => dataSource.demoStatus(),
  });
  const demoOn = demo.data?.enabled === true;
  // The one startup check owns the watch until it closes. It never interrupts a manual operation,
  // and the backend refuses a manual operation until its own slot is free. The automatic phase is
  // carried by the status query; `retryBusy` covers the explicit recovery button before the
  // backend's checking phase reaches the same query.
  const [retryBusy, setRetryBusy] = useState(false);
  const startupBusy = startup.data?.phase === "checking" || retryBusy;
  // The automatic check is decided once per launch. A later settings toggle cannot schedule a
  // second check, and a manual watch action supersedes the automatic one for this session.
  const startupDecidedRef = useRef(false);

  // The queue is app-wide (lib/music-queue.ts), so its busy state survives leaving Music. The shell
  // is the only subscriber that always exists; it uses it to refuse and disable a second operation.
  const uploadQueue = useMusicQueue();
  const uploadBusy = uploadQueue.running || uploadQueue.pending > 0;
  // A music delete is a watch write like an upload: one connection, one operation at a time.
  const manageBusy = useSyncExternalStore(
    subscribeMusicManage,
    musicManageBusy,
    () => false,
  );

  const screenTitle = useMemo(
    () => TITLES.find((entry) => entry.match.test(location.pathname))?.title ?? "HuaBridge",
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

  // WKWebView's default for a dropped URL or file is navigation. Keep the app on its route; the
  // Music screen's own drop zone still receives the event because this listener never stops it.
  useEffect(() => installDropNavigationGuard(window), []);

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
  const model = link?.model ?? null;
  // Music estimates come from the connected model, not a Fit 4 constant. A model without a
  // measured rate publishes null, and the estimate helper falls back to its generic rate.
  useEffect(() => {
    setMusicUploadRate(model?.uploadRateBytesPerSecond ?? null);
  }, [model?.uploadRateBytesPerSecond]);
  // The registry carries the full model name; the brand subtitle reads the friendly product name
  // and falls back to whatever name the snapshot carries for an unknown model.
  const brandScope = watchFriendlyName(link);
  // The device/store scope is part of every watch-data query key that opts in. A different watch
  // starts in a fresh key space instead of showing the previous watch's cached day while its own
  // read is pending. The browser mock has its own source even when the demo label is on.
  const scope = useMemo(
    () =>
      dataScope(link?.deviceId, usingMockSource ? "mock" : demoOn ? "demo" : "live"),
    [demoOn, link?.deviceId],
  );
  // The backend emits each link transition. Writing it into the query keeps the pill honest while
  // a startup check runs, instead of waiting for the next screen refresh.
  useEffect(
    () =>
      dataSource.onConnectionChange((snapshot) => {
        queryClient.setQueryData(keys.connection, snapshot);
      }),
    [queryClient],
  );

  // One automatic check per app session, only for a remembered watch whose saved credential is
  // still accepted. Demo and the browser mock never open a Bluetooth check.
  useEffect(() => {
    if (usingMockSource || startupDecidedRef.current) return;
    const status = startup.data;
    if (!status) return;
    startupDecidedRef.current = true;
    if (
      !shouldRunStartupCheck(status, {
        demo: demoOn,
        busy: syncBusy || uploadBusy || manageBusy,
        link,
      })
    ) {
      return;
    }
    queryClient.setQueryData<StartupStatus>(keys.startup, {
      ...status,
      phase: "checking",
      detail:
        "Checking the saved watch over one read-only connection. Cached screens stay available.",
    });
    void dataSource
      .startupCheck(false)
      .then((next) => queryClient.setQueryData(keys.startup, next))
      .catch(() => {
        // A refused check leaves the restored status in place. The recovery controls read the
        // backend status on the next refresh instead of inventing a failure.
        void queryClient.invalidateQueries({ queryKey: keys.startup });
      })
      .finally(() => {
        void queryClient.invalidateQueries({ queryKey: keys.connection });
      });
  }, [demoOn, link, manageBusy, queryClient, startup.data, syncBusy, uploadBusy]);

  async function retryStartupCheck() {
    if (startupBusy) return;
    setRetryBusy(true);
    const status = startup.data;
    if (status) {
      queryClient.setQueryData<StartupStatus>(keys.startup, {
        ...status,
        phase: "checking",
        detail:
          "Checking the saved watch over one read-only connection. Cached screens stay available.",
      });
    }
    try {
      const next = await dataSource.startupCheck(true);
      queryClient.setQueryData(keys.startup, next);
    } catch {
      void queryClient.invalidateQueries({ queryKey: keys.startup });
    } finally {
      setRetryBusy(false);
      void queryClient.invalidateQueries({ queryKey: keys.connection });
    }
  }

  const now = dataSource.now();
  const uploadScope = musicUploadScope(link?.deviceId, demoOn);
  // A queued upload belongs to the watch it was confirmed for. If the selection changes before it
  // starts, drop it with a reason instead of letting it upload to the newly selected watch.
  useEffect(() => {
    musicQueue.cancelPendingOutsideScope(uploadScope, SCOPE_CHANGED_CANCELLED);
  }, [uploadScope]);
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

  // The pill has one status slot. An upload owns the watch's one connection just as a sync does, so
  // it takes that slot while the queue is busy; the two states cannot overlap in normal use.
  const uploadStatus: SyncStatusView | null = uploadBusy
    ? {
        label: uploadQueue.running ? "Uploading music" : "Music queued",
        detail: uploadQueue.running
          ? demoOn
            ? "A music upload is running in the simulator. Sync now waits."
            : "A music upload is running over the watch's one Bluetooth connection. Sync now waits."
          : demoOn
            ? "Music uploads are waiting in the simulator queue. Sync now waits."
            : "Music uploads are waiting in the queue. Sync now waits.",
        context: uploadQueue.pending > 0 ? `${uploadQueue.pending} waiting` : null,
        tone: "busy",
        busy: true,
        source: "live",
        progress: null,
      }
    : null;
  const shellSyncStatus = uploadStatus ?? syncStatus;

  // A running delete or watchface change owns the same single status slot while it is in flight.
  const manageIsWatchface = musicManageKind() === "watchface";
  const manageNoun = manageIsWatchface ? "watchface change" : "music delete";
  const manageStatus: SyncStatusView | null = manageBusy
    ? {
        label: manageIsWatchface ? "Changing watchface" : "Deleting music",
        detail: demoOn
          ? `A ${manageNoun} is running in the simulator. Sync now waits.`
          : `A ${manageNoun} is running over the watch's one Bluetooth connection. Sync now waits.`,
        context: null,
        tone: "busy",
        busy: true,
        source: "live",
        progress: null,
      }
    : null;
  const shellStatus = manageStatus ?? shellSyncStatus;
  // One reason for both halves of the split control; the upload and delete sentences match the
  // words the old single button used.
  const syncDisabledReason = startupBusy
    ? "Checking the saved watch; wait for the one startup check to finish"
    : manageBusy
      ? manageIsWatchface
        ? "A watchface change is running; wait for it to finish before syncing"
        : "A music delete is running; wait for it to finish before syncing"
      : uploadBusy
        ? "A music upload is running; wait for it to finish before syncing"
        : syncBusy
          ? "Syncing the watch"
          : null;
  const syncBusyLabel = syncBusy
    ? "Syncing"
    : startupBusy
      ? "Checking"
      : uploadBusy
        ? "Uploading"
        : manageBusy
          ? manageIsWatchface
            ? "Changing"
            : "Deleting"
          : null;

  async function startSync(areas: AreaId[], background = false, fullResync = false) {
    // The backend also refuses a second operation; this keeps the button and direct callers from
    // even trying while the startup check, a confirmed music upload or a delete owns the watch.
    if (startupBusy || musicQueue.isBusy() || musicManageBusy()) return;
    // A manual run is a newer, explicit wish: it supersedes the one startup check for this session.
    startupDecidedRef.current = true;
    // Claimed before the first `await`, so a second click in the same tick cannot also start.
    if (!claimSyncStart(syncRef)) return;
    try {
      const request = syncRequestFor(link, areas, fullResync);
      if (!request) {
        // No watch has been chosen yet; the Connect screen lists the paired devices and explains
        // the first read. Never fall back to a fixture id here.
        setSyncOpen(false);
        setSyncFailure(null);
        // The route table has no loaders or actions, so this navigation has no async work to
        // complete. It is intentionally fire-and-forget: the user is being sent to the screen
        // that explains how to choose a watch, and a failed push leaves the shell in place.
        void navigate("/connect");
        return;
      }
      const activeScope = syncScope(request.deviceId, demoOn);
      beginSyncRun(runFenceRef.current);
      cancelRequestedRef.current = false;
      cancellingRef.current = false;
      backendAcceptedRef.current = false;
      commandSettledRef.current = false;
      setCancelling(false);
      setBackendAccepted(false);
      setCommandSettled(false);
      setCancelError(null);
      setProgress(null);
      setRunResult(null);
      setSyncFailure(null);
      // Background runs keep the saved screen visible: the top bar pill, progress and cancel
      // control carry the state instead of a dialog.
      setBackgroundSync(background);
      setSyncOpen(!background);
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
      endSyncRun(runFenceRef.current);
      releaseSyncStart(syncRef);
      setSyncBusy(false);
      setBackgroundSync(false);
      setCancelling(false);
      setBackendAccepted(false);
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
        allAreasSettled: allAreasSettled(progress),
      })
    ) {
      return;
    }
    // A cancel is a request, not the end of the run: the link and the final refresh still have to
    // close, so busy stays set until `startSync`'s `finally` above. The token keeps a late
    // rejection from run A from touching run B's state.
    const runToken = runFenceRef.current.current;
    setCancelError(null);
    cancelRequestedRef.current = true;
    cancellingRef.current = true;
    setCancelling(true);
    void dataSource.cancelSync().catch((error) => {
      if (!isSyncRunCurrent(runFenceRef.current, runToken) || !syncRef.current) return;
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
      // Screens use `syncBusy` to disable watch controls. The startup check owns the same slot, so
      // it joins that flag; the sync dialog keeps the separate `syncBusy` above.
      syncBusy: syncBusy || startupBusy,
      startupBusy,
      uploadBusy,
      manageBusy,
      scope,
      openSync: (areas?: AreaId[], options?: OpenSyncOptions) => {
        if (syncRef.current || startupBusy || musicQueue.isBusy() || musicManageBusy()) return;
        // A screen's explicit list wins; only a sync started without areas uses the saved choice.
        void startSync(resolveSyncAreas(areas, syncAreas), options?.background === true);
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [syncBusy, startupBusy, uploadBusy, manageBusy, scope, link?.deviceId, demoOn, navigate, syncAreas],
  );

  const restoreNotice = startupNotice(startup.data, Boolean(link?.deviceId));

  // Day details lives under Today: its own route must keep Today's sidebar item highlighted.
  const todayDetailOpen = /^\/today\/detail(?:\/|$)/.test(location.pathname);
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
              style={navAreaStyle(item.area)}
              className={({ isActive }) =>
                isActive || (item.to === "/" && todayDetailOpen)
                  ? "nav-item active"
                  : "nav-item"
              }
              onClick={() => setNavOpen(false)}
            >
              <item.icon className="nav-icon" />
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
        <aside className="sidebar" aria-label="HuaBridge">
          <div className="brand">
            <div className="brand-mark">
              <BrandMark />
            </div>
            <div>
              <div className="brand-name">HuaBridge</div>
              <div className="brand-scope">{brandScope}</div>
            </div>
          </div>
          {nav}
          <div className="sidebar-foot">
            {demoOn ? (
              <Link className="demo-pill" to="/app-settings" title="Demo data · open App settings to switch back">
                <Pill tone="accent">Demo data</Pill>
              </Link>
            ) : null}
            <WatchIdentity link={link} now={now} sync={shellStatus} startup={startup.data} />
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
              <ConnectionPill link={link} now={now} sync={shellStatus} startup={startup.data} />
              <button
                type="button"
                className="icon-button"
                aria-label={resolved === "dark" ? "Switch to the light theme" : "Switch to the dark theme"}
                onClick={() => setTheme(resolved === "dark" ? "light" : "dark")}
              >
                {resolved === "dark" ? <IconSun /> : <IconMoon />}
              </button>
              {syncBusy && backgroundSync ? (
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={cancelSync}
                  disabled={!cancel.enabled}
                  aria-label={cancel.label}
                  title={cancel.hint ?? undefined}
                >
                  {cancel.label === "Cancel sync" ? "Cancel" : cancel.label}
                </button>
              ) : null}
              <SyncControl
                areas={syncAreas}
                disabled={syncBusy || startupBusy || uploadBusy || manageBusy}
                disabledReason={syncDisabledReason}
                busyLabel={syncBusyLabel}
                onSync={(areas) => void startSync(areas)}
                onFullResync={(areas) => void startSync(areas, false, true)}
                onChange={setSyncAreas}
              />
            </div>
          </header>

          <main className="sheet" id="main" tabIndex={-1}>
            <div className="sheet-scroll">
              <div className="page">
                {restoreNotice ? (
                  <StartupNotice
                    startup={startup.data}
                    hasWatch={Boolean(link?.deviceId)}
                    onRetry={() => void retryStartupCheck()}
                    retrying={startupBusy}
                  />
                ) : null}
                <PageNoticeProvider notice={<ModelNotice model={model} />}>
                  <RouteChromeProvider pathname={location.pathname}>
                    <Outlet />
                  </RouteChromeProvider>
                </PageNoticeProvider>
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
                  <div className="brand-name">HuaBridge</div>
                  <div className="brand-scope">{brandScope}</div>
                </div>
              </div>
              <Dialog.Close asChild>
                <button type="button" className="icon-button" aria-label="Close the menu">
                  <IconClose />
                </button>
              </Dialog.Close>
            </div>
            <div className="sheet">{nav}</div>
            <WatchIdentity link={link} now={now} sync={shellStatus} startup={startup.data} />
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
