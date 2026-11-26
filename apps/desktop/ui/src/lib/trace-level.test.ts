import { describe, expect, it } from "vitest";

import { traceTone } from "./trace-level";

describe("traceTone", () => {
  it("marks a failed or rejected step negative", () => {
    expect(traceTone({ label: "Session failed" })).toBe("error");
    expect(traceTone({ label: "Pairing rejected" })).toBe("error");
    expect(traceTone({ label: "Account submission refused" })).toBe("error");
  });

  it("marks a busy link or a retry request as a warning", () => {
    expect(traceTone({ label: "Watch busy, retry in 250 ms" })).toBe("warning");
    expect(traceTone({ label: "Block request timed out" })).toBe("warning");
    expect(traceTone({ label: "Music area skipped" })).toBe("warning");
  });

  it("keeps ordinary requests and replies neutral", () => {
    expect(traceTone({ label: "Product info request" })).toBe("info");
    expect(traceTone({ label: "Block reply" })).toBe("info");
    expect(traceTone({ label: "RFCOMM channel open" })).toBe("info");
  });
});
