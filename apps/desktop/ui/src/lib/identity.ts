/**
 * The safe name the shell shows for the selected watch.
 *
 * The backend resolves a live watch's name from the Bluetooth list, the stored record and the
 * device registry. Older stores and snapshots still carry the masked address a previous build used
 * as a name, so every render path filters those values here as well: an address is identity for
 * the selection and the protocol, never for the sidebar, the nav sheet or a sync row. The result is
 * a cosmetic label only; capability and transport decisions stay with the backend.
 */

import type { ConnectionSnapshot } from "../data/types";

/** Shown when no watch is selected. */
export const NO_WATCH = "No watch";

/** Shown for a selected watch with no usable name. Deliberately not a model claim. */
export const GENERIC_WATCH_NAME = "Huawei watch";

const MASKED_OCTET = /^(?:[0-9a-f]{2}|xx|\*\*)$/i;

/**
 * True when a string is a raw or masked Bluetooth address rather than a name.
 *
 * Accepts the colon and hyphen forms with six two-character groups (hex pairs, `xx` or `**`) and
 * the unseparated twelve-digit form. `AA:BB:CC:DD:EE:FF` and `AA:BB:CC:xx:xx:xx` both qualify.
 */
export function isAddressLike(value: string): boolean {
  const trimmed = value.trim();
  if (!trimmed) return false;
  if (/^[0-9a-f]{12}$/i.test(trimmed)) return true;
  return [":", "-"].some((separator) => {
    const groups = trimmed.split(separator);
    return groups.length === 6 && groups.every((group) => MASKED_OCTET.test(group));
  });
}

/**
 * A legacy name sanitized for display.
 *
 * Empty strings, addresses and the two placeholder sentences the shell writes are not names; they
 * become the neutral fallback. A real name is returned trimmed.
 */
export function sanitizeWatchName(name: string | null | undefined): string {
  const trimmed = name?.trim() ?? "";
  const lower = trimmed.toLowerCase();
  if (
    !trimmed ||
    isAddressLike(trimmed) ||
    lower === NO_WATCH.toLowerCase() ||
    lower === GENERIC_WATCH_NAME.toLowerCase()
  ) {
    return GENERIC_WATCH_NAME;
  }
  return trimmed;
}

/**
 * The name for a link snapshot.
 *
 * No selected address means `No watch` even if a stale snapshot still carries a name. A selected
 * watch whose name is missing or address-like gets the neutral `Huawei watch`.
 */
export function watchDisplayName(link: ConnectionSnapshot | null | undefined): string {
  if (!link?.deviceId?.trim()) return NO_WATCH;
  return sanitizeWatchName(link.deviceName);
}
