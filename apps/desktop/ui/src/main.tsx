import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { createHashRouter, RouterProvider } from "react-router-dom";

import "@fontsource/ibm-plex-sans/latin-400.css";
import "@fontsource/ibm-plex-sans/latin-500.css";
import "@fontsource/ibm-plex-sans/latin-600.css";
import "@fontsource/ibm-plex-mono/latin-400.css";
import "./index.css";

import AppShell from "./components/AppShell";
import Connect from "./screens/Connect";
import Device from "./screens/Device";
import Diagnostics from "./screens/Diagnostics";
import Music from "./screens/Music";
import NotFound from "./screens/NotFound";
import Settings from "./screens/Settings";
import Sleep from "./screens/Sleep";
import Today from "./screens/Today";
import Trends from "./screens/Trends";
import WorkoutDetail from "./screens/WorkoutDetail";
import Workouts from "./screens/Workouts";

/**
 * Hash routing keeps the built app working when it is opened straight from `dist/index.html` and
 * inside the Tauri webview, where the asset protocol has no history fallback.
 */
const router = createHashRouter([
  {
    path: "/",
    element: <AppShell />,
    children: [
      { index: true, element: <Today /> },
      { path: "trends", element: <Trends /> },
      { path: "trends/:metric", element: <Trends /> },
      { path: "sleep", element: <Sleep /> },
      { path: "sleep/:date", element: <Sleep /> },
      { path: "workouts", element: <Workouts /> },
      { path: "workouts/:id", element: <WorkoutDetail /> },
      { path: "device", element: <Device /> },
      { path: "music", element: <Music /> },
      { path: "settings", element: <Settings /> },
      { path: "diagnostics", element: <Diagnostics /> },
      { path: "connect", element: <Connect /> },
      { path: "*", element: <NotFound /> },
    ],
  },
]);

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 20_000,
      retry: 1,
      refetchOnWindowFocus: false,
    },
  },
});

const container = document.getElementById("root");
if (!container) {
  throw new Error("missing #root element");
}

createRoot(container).render(
  <StrictMode>
    <QueryClientProvider client={queryClient}>
      <RouterProvider router={router} />
    </QueryClientProvider>
  </StrictMode>,
);
