/**
 * Stable fills for a hypnogram by canonical stage label.
 *
 * `stageLabel` is the contract shared by the basic and TruSleep readers: the same name must keep
 * the same fill whichever reader produced it. Raw `Stage n` labels get the neutral fallback, so a
 * night that lacks a stage never shifts the colours of the stages it does have.
 */

const STAGE_FILLS = new Map<string, string>([
  ["Light", "var(--sleep-light)"],
  ["Deep", "var(--sleep-deep)"],
  ["REM", "var(--sleep-rem)"],
  ["Awake", "var(--sleep-awake)"],
  ["Nap", "var(--sleep-nap)"],
]);

export function stageFill(label: string): string {
  return STAGE_FILLS.get(label) ?? "var(--sleep-unknown)";
}
