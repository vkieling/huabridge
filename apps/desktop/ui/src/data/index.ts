/**
 * The source the application runs on.
 *
 * Inside the Tauri shell the data comes from the Rust commands in `src-tauri`; in a plain browser
 * (the Vitest run and `vite preview`) it falls back to the deterministic mock. The mock stays
 * reachable in the desktop app behind `?source=mock` or `?mock=<state>`, which is what the
 * screenshot and state-inspection loop uses.
 */

import { mockSource } from "./mock";
import type { DataSource } from "./source";
import { tauriSource } from "./tauri";

function inTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

function wantsMock(): boolean {
  if (import.meta.env.VITE_DATA_SOURCE === "mock") return true;
  if (typeof window === "undefined") return true;
  const search = new URLSearchParams(window.location.search);
  if (search.has("mock") || search.get("source") === "mock") return true;
  // The hash router keeps the query inside the hash when the app is served from `dist/`.
  const hash = window.location.hash;
  const hashQuery = hash.includes("?") ? hash.slice(hash.indexOf("?") + 1) : "";
  const inside = new URLSearchParams(hashQuery);
  return inside.has("mock") || inside.get("source") === "mock";
}

export const dataSource: DataSource = inTauri() && !wantsMock() ? tauriSource : mockSource;

/** True when the screens run on the mock; the mock-only `?provider=` screenshot state uses it. */
export const usingMockSource = dataSource === mockSource;

export { MOCK_NOW, MOCK_TODAY } from "./mock";
export type { DataSource } from "./source";
export {
  DataSourceError,
  errorMessage,
  isNotReadError,
  isSpotifyReadCancelled,
} from "./source";
