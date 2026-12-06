import { describe, expect, it } from "vitest";

import type { TraceTone } from "./trace-level";
import { traceTone } from "./trace-level";

describe("traceTone", () => {
  it.each<[string, TraceTone]>([
    ["Session failed", "error"],
    ["Pairing rejected", "error"],
    ["Account submission refused", "error"],
    ["Watch busy, retry in 250 ms", "warning"],
    ["Block request timed out", "warning"],
    ["Music area skipped", "warning"],
    ["Product info request", "info"],
    ["Block reply", "info"],
    ["RFCOMM channel open", "info"],
  ])("marks %s as %s", (label, tone) => {
    expect(traceTone({ label })).toBe(tone);
  });
});
