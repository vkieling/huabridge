import { describe, expect, it } from "vitest";

import { uploadRateKbPerSecond } from "./music";

describe("uploadRateKbPerSecond", () => {
  it("converts the bytes and elapsed milliseconds into KB/s", () => {
    // 212,992 bytes in 10 s is 20.8 KB/s.
    expect(uploadRateKbPerSecond(212_992, 10_000)).toBeCloseTo(20.8, 1);
    expect(uploadRateKbPerSecond(1_024, 1_000)).toBeCloseTo(1, 5);
  });

  it("reports no rate before any time has passed", () => {
    expect(uploadRateKbPerSecond(0, 0)).toBe(0);
    expect(uploadRateKbPerSecond(4_096, 0)).toBe(0);
    expect(uploadRateKbPerSecond(4_096, -1)).toBe(0);
  });
});
