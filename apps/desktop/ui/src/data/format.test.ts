import { describe, expect, it } from "vitest";

import { formatBytes } from "./format";

describe("formatBytes", () => {
  it("uses binary units and the examples from the Music screens", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(780 * 1024)).toBe("780 KB");
    expect(formatBytes(3_424_000)).toBe("3.3 MB");
    expect(formatBytes(1.2 * 1024 ** 3)).toBe("1.2 GB");
  });

  it("rounds KB to a whole number and MB/GB to one decimal below 100", () => {
    expect(formatBytes(1_023)).toBe("1,023 B");
    expect(formatBytes(1_536)).toBe("2 KB");
    expect(formatBytes(1_640)).toBe("2 KB");
    expect(formatBytes(2_621_440)).toBe("2.5 MB");
    expect(formatBytes(2_726_297)).toBe("2.6 MB");
    expect(formatBytes(98 * 1024 ** 2)).toBe("98.0 MB");
    expect(formatBytes(99 * 1024 ** 2)).toBe("99.0 MB");
  });

  it("drops the decimal at 100 MB and above, and switches units on the raw size", () => {
    expect(formatBytes(100 * 1024 ** 2)).toBe("100 MB");
    expect(formatBytes(128 * 1024 ** 2)).toBe("128 MB");
    expect(formatBytes(100 * 1024 ** 3)).toBe("100 GB");
    expect(formatBytes(128 * 1024 ** 3)).toBe("128 GB");
    expect(formatBytes(1024 ** 2 - 1)).toBe("1,024 KB");
    expect(formatBytes(1024 ** 3 - 1)).toBe("1,024 MB");
  });

  it("treats a negative or non-finite value as zero", () => {
    expect(formatBytes(-1)).toBe("0 B");
    expect(formatBytes(Number.NaN)).toBe("0 B");
  });
});
