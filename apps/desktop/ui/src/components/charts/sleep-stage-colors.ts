/**
 * Stable fills for a hypnogram by canonical stage label.
 *
 * `stageLabel` is the contract shared by the basic and TruSleep readers: the same name must keep
 * the same fill whichever reader produced it. Raw `Stage n` labels get the neutral fallback, so a
 * night that lacks a stage never shifts the colours of the stages it does have. The hues are the
 * sleep tokens in `lib/palette.ts` and `index.css`.
 */

import { sleepStageColor } from "../../lib/palette";

export function stageFill(label: string): string {
  return sleepStageColor(label);
}
