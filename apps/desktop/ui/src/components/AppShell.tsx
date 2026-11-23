/**
 * The shell: a stone-tinted frame holding the 232px sidebar and the 48px top bar, with the work on
 * a white sheet inset 8px from the window's right and bottom edges. On a phone the frame
 * disappears, the sheet becomes the screen and the nav moves into a full-screen sheet.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import type { QueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { Link, NavLink, Outlet, useLocation, useNavigate } from "react-router-dom";

import { AppActionsContext, DEFAULT_SYNC_AREAS } from "../app-context";
import type { AppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import type { AreaId, ConnectionSnapshot, SyncProgress, SyncRequest, SyncRun } from "../data/types";
import { formatRelative } from "../data/format";
import {
  connectionStatusDetail,
  connectionStatusLabel,
  hasActiveSession,
} from "../lib/connection";
import { keys } from "../lib/keys";
import { startWatchReadSession } from "../lib/refresh";
import type { WatchReadSession } from "../lib/refresh";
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
import { SyncDialog } from "./SyncDialog";
import { Pill } from "./ui";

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
  const [run, setRun] = useState<SyncRun | null>(null);
  const [syncError, setSyncError] = useState<string | null>(null);
  const [syncing, setSyncing] = useState(false);
  const [session, setSession] = useState<WatchReadSession | null>(null);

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
        session?.observe(next);
      }),
    [session],
  );

  const link = connection.data;
  const now = dataSource.now();
  const statusLabel = connectionStatusLabel(link);
  const statusDetail = connectionStatusDetail(link, now);

  async function startSync(areas: AreaId[]) {
    const request = syncRequestFor(link, areas);
    if (!request) {
      // No watch has been chosen yet; the Connect screen lists the paired devices and explains the
      // first read. Never fall back to a fixture id here.
      setSyncOpen(false);
      setSyncError(null);
      navigate("/connect");
      return;
    }
    setProgress(null);
    setRun(null);
    setSyncError(null);
    setSyncOpen(true);
    setSyncing(true);
    try {
      const result = await startSyncWithRefresh(request, {
        queryClient,
        start: (next) => dataSource.startSync(next),
        onSession: (next) => setSession(next),
      });
      setRun(result);
    } catch (error) {
      setSyncError(errorMessage(error));
    } finally {
      setSyncing(false);
    }
  }

  const actions = useMemo<AppActions>(
    () => ({
      openSync: (areas?: AreaId[]) => {
        void startSync(areas ?? DEFAULT_SYNC_AREAS);
      },
    }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [link?.deviceId, navigate],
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
            <div className="device-row">
              <span
                className="device-dot"
                data-phase={link?.phase ?? "disconnected"}
                aria-hidden
              />
              <div>
                <div className="device-name">{link?.deviceName ?? "No watch"}</div>
                <div className="device-meta" title={statusDetail}>
                  {hasActiveSession(link)
                    ? `${statusLabel} · ${link?.batteryPercent ?? "—"}% · ${formatRelative(link?.since ?? now, now)}`
                    : statusDetail}
                </div>
              </div>
            </div>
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
              <span className="connection-pill" title={statusDetail}>
                <span className="device-dot" data-phase={link?.phase ?? "disconnected"} aria-hidden />
                <span className="connection-label">{statusLabel}</span>
                {link?.batteryPercent !== null && link?.batteryPercent !== undefined ? (
                  <b className="num">{link.batteryPercent}%</b>
                ) : null}
              </span>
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
                disabled={syncing}
                aria-label={syncing ? "Syncing the watch" : "Sync the watch now"}
              >
                <IconRefresh className={syncing ? "spin" : undefined} />
                <span className="btn-label">{syncing ? "Syncing" : "Sync now"}</span>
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
            <div className="small muted">
              {link ? `${link.deviceName} · ${link.batteryPercent ?? "—"}% battery` : "No watch connected"}
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <SyncDialog
        open={syncOpen}
        onClose={() => setSyncOpen(false)}
        progress={progress}
        run={run}
        error={syncError}
        busy={syncing}
        onCancel={() => {
          void dataSource.cancelSync().finally(() => {
            setSyncing(false);
            setSyncOpen(false);
          });
        }}
      />
    </AppActionsContext.Provider>
  );
}
