/**
 * The severity of one redacted trace event.
 *
 * The protocol trace has no level field: it prints one line per request, reply or local step. The
 * line's own label is what says a step failed or the link asked for a retry, so the screen derives
 * the small cue from that vocabulary. A label without those words stays neutral.
 */

import type { TraceEvent } from "../data/types";

export type TraceTone = "info" | "warning" | "error";

const ERROR = /\b(fail(?:ed|ure)?|error|reject(?:ed)?|refused|denied|aborted)\b/i;
const WARNING = /\b(warn(?:ing)?|retry|busy|timeout|timed out|slow|unavailable|skipped)\b/i;

/** Classifies a trace label as an error, a warning or ordinary information. */
export function traceTone(event: Pick<TraceEvent, "label">): TraceTone {
  if (ERROR.test(event.label)) return "error";
  if (WARNING.test(event.label)) return "warning";
  return "info";
}
