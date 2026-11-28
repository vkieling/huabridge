/**
 * Route → area mapping and the small chrome pieces that carry it.
 *
 * One table drives both the sidebar and `PageHeader`, so every screen's badge and every active nav
 * row agree on the hue and the icon without each screen restating them. `PageHeader` may still take
 * an explicit `area`/`icon` when a screen wants to override the route's default.
 */

import { createContext, useContext } from "react";
import type { ComponentType, CSSProperties, ReactNode, SVGProps } from "react";
import { useLocation } from "react-router-dom";

import type { AreaKey } from "../lib/palette";
import { areaColor, areaSoft } from "../lib/palette";
import {
  IconInfo,
  IconMusic,
  IconPlug,
  IconSliders,
  IconSleep,
  IconTerminal,
  IconToday,
  IconTrends,
  IconWatch,
  IconWatchface,
  IconWorkouts,
} from "./icons";

export type AreaIcon = ComponentType<SVGProps<SVGSVGElement> & { size?: number }>;

/** The default icon for an area when no route provides a better one. */
export const AREA_ICONS: Record<AreaKey, AreaIcon> = {
  activity: IconToday,
  calories: IconToday,
  heart: IconTrends,
  stress: IconTrends,
  spo2: IconTrends,
  sleep: IconSleep,
  workouts: IconWorkouts,
  device: IconWatch,
  watchfaces: IconWatchface,
  music: IconMusic,
  neutral: IconSliders,
};

interface RouteChrome {
  area: AreaKey;
  Icon: AreaIcon;
}

/**
 * Longest-prefix route table. Detail routes inherit their parent's area and icon, so a workout's
 * page and the workout list share one hue, and Day details keeps Today's.
 */
const ROUTES: { match: RegExp; area: AreaKey; Icon: AreaIcon }[] = [
  { match: /^\/today\/detail/, area: "activity", Icon: IconToday },
  { match: /^\/$/, area: "activity", Icon: IconToday },
  { match: /^\/trends/, area: "activity", Icon: IconTrends },
  { match: /^\/sleep/, area: "sleep", Icon: IconSleep },
  { match: /^\/workouts/, area: "workouts", Icon: IconWorkouts },
  { match: /^\/device/, area: "device", Icon: IconWatch },
  { match: /^\/watchfaces/, area: "watchfaces", Icon: IconWatchface },
  { match: /^\/music/, area: "music", Icon: IconMusic },
  { match: /^\/settings/, area: "neutral", Icon: IconSliders },
  { match: /^\/app-settings/, area: "neutral", Icon: IconSliders },
  { match: /^\/help\//, area: "neutral", Icon: IconSliders },
  { match: /^\/diagnostics/, area: "neutral", Icon: IconTerminal },
  { match: /^\/connect/, area: "neutral", Icon: IconPlug },
  { match: /^\/about/, area: "neutral", Icon: IconInfo },
];

/** The area and icon for a route path; unknown routes get the neutral Settings furniture. */
export function routeChrome(pathname: string): RouteChrome {
  return ROUTES.find((route) => route.match.test(pathname)) ?? { area: "neutral", Icon: IconSliders };
}

const RouteChromeContext = createContext<RouteChrome>({ area: "neutral", Icon: IconSliders });

export function RouteChromeProvider({
  pathname,
  children,
}: {
  pathname: string;
  children: ReactNode;
}) {
  return (
    <RouteChromeContext.Provider value={routeChrome(pathname)}>
      {children}
    </RouteChromeContext.Provider>
  );
}

export function useRouteChrome(): RouteChrome {
  return useContext(RouteChromeContext);
}

/** Inline custom properties for a badge or icon that CSS paints with the area's hue. */
export function areaStyle(area: AreaKey): CSSProperties {
  return {
    "--area-color": areaColor(area),
    "--area-soft": areaSoft(area),
  } as CSSProperties;
}

/** The sidebar row's private names for the same two values. */
export function navAreaStyle(area: AreaKey): CSSProperties {
  return {
    "--nav-area": areaColor(area),
    "--nav-area-soft": areaSoft(area),
  } as CSSProperties;
}

/** The area of the current route, for a screen that wants the same cue outside its header. */
export function useRouteArea(): AreaKey {
  const { pathname } = useLocation();
  return routeChrome(pathname).area;
}
