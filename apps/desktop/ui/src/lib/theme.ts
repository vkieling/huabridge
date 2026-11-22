/**
 * Theme selection: light, dark or follow the system. Stored locally; no network, no analytics.
 *
 * `useTheme` reads through `useSyncExternalStore`, so every mounted toggle stays in step and the
 * resolved value also follows a system change while the app is open.
 */

import { useSyncExternalStore } from "react";

export type ThemeChoice = "light" | "dark" | "system";

const STORAGE_KEY = "fit-reader.theme";
const listeners = new Set<() => void>();

function read(): ThemeChoice {
  if (typeof window === "undefined") return "system";
  // A query flag lets a reviewer screenshot both themes without touching stored preferences.
  const fromQuery = new URLSearchParams(window.location.search).get("theme");
  if (fromQuery === "light" || fromQuery === "dark") return fromQuery;
  const stored = window.localStorage.getItem(STORAGE_KEY);
  return stored === "light" || stored === "dark" || stored === "system" ? stored : "system";
}

let choice: ThemeChoice = read();

const media =
  typeof window !== "undefined" ? window.matchMedia("(prefers-color-scheme: dark)") : null;

function systemIsDark(): boolean {
  return media?.matches ?? false;
}

export function resolveTheme(value: ThemeChoice = choice): "light" | "dark" {
  return value === "dark" || (value === "system" && systemIsDark()) ? "dark" : "light";
}

function apply(): void {
  if (typeof document === "undefined") return;
  document.documentElement.dataset.theme = resolveTheme();
  document.documentElement.style.colorScheme = resolveTheme();
}

apply();

media?.addEventListener("change", () => {
  if (choice === "system") apply();
  for (const listener of listeners) listener();
});

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function setTheme(next: ThemeChoice): void {
  choice = next;
  window.localStorage.setItem(STORAGE_KEY, next);
  apply();
  for (const listener of listeners) listener();
}

function getSnapshot(): ThemeChoice {
  return choice;
}

export function useTheme(): { choice: ThemeChoice; resolved: "light" | "dark"; setTheme: (next: ThemeChoice) => void } {
  const current = useSyncExternalStore(subscribe, getSnapshot, () => "system" as ThemeChoice);
  return { choice: current, resolved: resolveTheme(current), setTheme };
}
