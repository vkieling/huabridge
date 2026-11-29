/**
 * Display rules for the durable per-source status.
 *
 * A source status is not a data value: `empty` means the watch answered successfully and had
 * nothing for the window, while `unrecognized` and `failed` mean no usable answer. The short forms
 * below are used beside the Sleep and stress charts; Diagnostics prints the full reason and the
 * last successful read separately.
 */

import { formatDate, formatRelative, isoDateOf } from "../data/format";
import type { IsoInstant, SourceStatus } from "../data/types";

/** The three sources the read status covers, in screen order. */
export const SOURCE_IDS = ["sleep-basic", "files-sleep", "stress"] as const;

/** Find one source's status, or `undefined` while the read is pending. */
export function findSourceStatus(
  statuses: SourceStatus[] | undefined,
  source: (typeof SOURCE_IDS)[number],
): SourceStatus | undefined {
  return statuses?.find((status) => status.source === source);
}

/** The pill tone for a source state. */
export function sourceStateTone(
  state: SourceStatus["state"],
): "neutral" | "positive" | "warning" | "negative" {
  switch (state) {
    case "ok":
      return "positive";
    case "unrecognized":
      return "warning";
    case "failed":
      return "negative";
    case "stale":
      return "warning";
    case "empty":
    case "unsupported":
    case "notSynced":
      return "neutral";
  }
}

/** The short pill label for a source state. */
export function sourceStateLabel(state: SourceStatus["state"]): string {
  switch (state) {
    case "ok":
      return "Read";
    case "empty":
      return "No data";
    case "stale":
      return "Old data";
    case "unsupported":
      return "Not supported";
    case "unrecognized":
      return "Format not recognized";
    case "failed":
      return "Failed";
    case "notSynced":
      return "Not synced";
  }
}

/** The window the last successful read covered, as a short date range. */
export function sourceWindow(status: SourceStatus): string | null {
  const since = status.lastSuccessWindowSince ?? status.windowSince;
  const until = status.lastSuccessWindowUntil ?? status.windowUntil;
  if (!since || !until) return null;
  const from = formatDate(isoDateOf(since));
  const to = formatDate(isoDateOf(until));
  return from === to ? from : `${from} – ${to}`;
}

/** One line beside a chart: what the source last did, without a raw error. */
export function sourceShortStatus(status: SourceStatus, now: IsoInstant): string {
  const lossy = (): string =>
    status.lastSuccessAt
      ? `Last success ${formatRelative(status.lastSuccessAt, now)}`
      : "Never read successfully";
  switch (status.state) {
    case "ok":
      return status.lastSuccessAt ? formatRelative(status.lastSuccessAt, now) : "read";
    case "empty":
      return status.lastSuccessAt
        ? `Read ${formatRelative(status.lastSuccessAt, now)}`
        : "Nothing in this window";
    case "stale":
      return "Only older records";
    case "unsupported":
      return "This watch does not advertise it";
    case "unrecognized":
    case "failed":
      return lossy();
    case "notSynced":
      return status.lastSuccessAt
        ? `Last read ${formatRelative(status.lastSuccessAt, now)}`
        : "Never read";
  }
}

/** The full, redacted explanation shown in a tooltip or the Diagnostics row. */
export function sourceStatusReason(status: SourceStatus, now: IsoInstant): string {
  const window = sourceWindow(status);
  switch (status.state) {
    case "ok":
      return status.origin
        ? `Read from ${status.origin}${window ? ` for ${window}` : ""}.`
        : "Read successfully.";
    case "empty":
      return `The watch answered and had no records${window ? ` for ${window}` : " in this window"}.`;
    case "stale":
      return `The watch returned only records older than${window ? ` ${window}` : " this window"}. Nothing here was read as a recent window.`;
    case "unsupported":
      return "This watch does not advertise this source.";
    case "unrecognized":
      return "The watch’s file uses a format this app does not decode.";
    case "failed":
      return status.lastSuccessAt
        ? `The last read did not produce a complete answer; the last successful read was ${formatRelative(status.lastSuccessAt, now)}.`
        : "The last read did not produce a complete answer; this source has never been read successfully.";
    case "notSynced":
      return status.lastSuccessAt
        ? `Not read in the last run; the last successful read was ${formatRelative(status.lastSuccessAt, now)}.`
        : "Not read yet.";
  }
}
