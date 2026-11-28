/**
 * The screen route table.
 *
 * It lives outside `main.tsx` so tests can mount the real routes with a memory history, including
 * the hash a workout uses to point at the map section of App settings.
 */

import type { RouteObject } from "react-router-dom";

import AppShell from "./components/AppShell";
import About from "./screens/About";
import AppSettings from "./screens/AppSettings";
import Connect from "./screens/Connect";
import DayDetail from "./screens/DayDetail";
import Device from "./screens/Device";
import Diagnostics from "./screens/Diagnostics";
import HuaweiAccountHelp from "./screens/HuaweiAccountHelp";
import Music from "./screens/Music";
import NotFound from "./screens/NotFound";
import Settings from "./screens/Settings";
import Sleep from "./screens/Sleep";
import Today from "./screens/Today";
import Trends from "./screens/Trends";
import Watchfaces from "./screens/Watchfaces";
import WorkoutDetail from "./screens/WorkoutDetail";
import Workouts from "./screens/Workouts";

export const routes: RouteObject[] = [
  {
    path: "/",
    element: <AppShell />,
    children: [
      { index: true, element: <Today /> },
      { path: "today/detail", element: <DayDetail /> },
      { path: "trends", element: <Trends /> },
      { path: "trends/:metric", element: <Trends /> },
      { path: "sleep", element: <Sleep /> },
      { path: "sleep/:date", element: <Sleep /> },
      { path: "workouts", element: <Workouts /> },
      { path: "workouts/:id", element: <WorkoutDetail /> },
      { path: "device", element: <Device /> },
      { path: "watchfaces", element: <Watchfaces /> },
      { path: "music", element: <Music /> },
      { path: "settings", element: <Settings /> },
      { path: "app-settings", element: <AppSettings /> },
      { path: "help/huawei-account", element: <HuaweiAccountHelp /> },
      { path: "diagnostics", element: <Diagnostics /> },
      { path: "connect", element: <Connect /> },
      { path: "about", element: <About /> },
      { path: "*", element: <NotFound /> },
    ],
  },
];
