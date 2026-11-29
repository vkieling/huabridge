/**
 * A short source-status line for the Sleep screen and the stress chart.
 *
 * The pill names the read outcome; the muted text says what it means without turning an empty
 * window into a zero. The title carries the longer, redacted explanation.
 */

import type { IsoInstant, SourceStatus } from "../data/types";
import {
  sourceShortStatus,
  sourceStateLabel,
  sourceStateTone,
  sourceStatusReason,
} from "../lib/source-status";
import { Pill } from "./ui";

export function SourceStatusChip({
  status,
  now,
}: {
  status: SourceStatus | undefined;
  now: IsoInstant;
}) {
  if (!status) return null;
  return (
    <span className="inline" style={{ gap: 6 }} title={sourceStatusReason(status, now)}>
      <span className="small">{status.label}</span>
      <Pill tone={sourceStateTone(status.state)}>{sourceStateLabel(status.state)}</Pill>
      <span className="small muted">{sourceShortStatus(status, now)}</span>
    </span>
  );
}
