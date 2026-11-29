/**
 * The support tier of the connected model and the warning every write path shows.
 *
 * The backend sends `support` on `ConnectionSnapshot.model`; older snapshots and mock data may
 * lack it, so `modelSupport` falls back to the `verified` boolean instead of guessing a tier.
 * The gate itself is enforced in the Tauri backend (`AppState::require_write_support`); this
 * module only decides which copy a screen shows and which confirmation it asks for.
 */

import type { DeviceModel, DeviceSupport } from "../data/types";

/** The tier for a snapshot, treating a missing `support` field as the legacy boolean. */
export function modelSupport(model: DeviceModel | null | undefined): DeviceSupport {
  if (!model) return "unverified";
  return model.support ?? (model.verified ? "verified" : "unverified");
}

/** True when a write needs the experimental confirmation in front of it. */
export function isExperimentalModel(model: DeviceModel | null | undefined): boolean {
  return modelSupport(model) === "experimental";
}

/** The exact sentence the CLI prints (without its re-run suffix) and the dialogs show. */
export function experimentalWarning(modelName: string): string {
  return `Experimental support: ${modelName} hasn't been tested with this app; it uses a verified model's protocol behaviour. Continue?`;
}

/**
 * The short explanation under the warning.
 *
 * The runbook is the place that defines what "verified" means and how an experimental row is
 * promoted, so the screen names the document instead of inventing a second procedure.
 */
export const EXPERIMENTAL_DETAIL =
  "This watch borrows the observed protocol behaviour of a verified model. See docs/devices/verification.md for what verification means and how a model is promoted.";
