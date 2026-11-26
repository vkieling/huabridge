/**
 * The demo/live decisions the shell, Settings and Connect share.
 *
 * The app is live by default: the simulator is only on when the user asks for it. Both switches
 * send one command and then clear every query, because each mode reads a different store.
 */

import type { DemoStatus, DeviceSummary } from "../data/types";

/** The model string the backend reports when the registry does not know the advertised name. */
export const UNKNOWN_MODEL = "Unknown";

/** What a demo-mode switch needs, passed in so a test can observe the call order. */
export interface DemoSwitchDeps {
  setDemoMode: (enabled: boolean, model?: string) => Promise<DemoStatus>;
  /** Clears every cached query after the store changed. */
  invalidate: () => Promise<void>;
}

/**
 * Switches the data source and refreshes every screen.
 *
 * The invalidate runs only after the command succeeded, so a refused switch leaves the old store's
 * data on screen instead of half-loading the new one.
 */
export async function switchDemoMode(
  enabled: boolean,
  deps: DemoSwitchDeps,
  model?: string,
): Promise<DemoStatus> {
  const status = await deps.setDemoMode(enabled, model);
  await deps.invalidate();
  return status;
}

/** True when the backend resolved the watch to a model in the device registry. */
export function isKnownWatch(device: DeviceSummary): boolean {
  const model = device.model.trim();
  return model.length > 0 && model !== UNKNOWN_MODEL;
}

/** True when at least one listed watch is a model the registry knows. */
export function hasKnownWatch(devices: DeviceSummary[] | undefined): boolean {
  return (devices ?? []).some(isKnownWatch);
}
