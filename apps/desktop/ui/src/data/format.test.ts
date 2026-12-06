import { describe, expect, it } from "vitest";

import {
  formatAlarmTime,
  formatBytes,
  formatMonth,
  formatMonthLong,
  formatRepeatDays,
  nextAlarm,
} from "./format";
import type { AlarmInfo } from "./types";

function alarm(
  index: number,
  enabled: boolean,
  hour: number,
  minute: number,
  repeatDays: number[],
): AlarmInfo {
  return { index, enabled, hour, minute, repeatDays, name: `Alarm ${index + 1}` };
}

describe("alarm display", () => {
  it("names the weekday mask from Monday bit zero", () => {
    expect(formatRepeatDays([])).toBe("once");
    expect(formatRepeatDays([1, 2, 3, 4, 5])).toBe("weekdays");
    expect(formatRepeatDays([6, 7])).toBe("weekends");
    expect(formatRepeatDays([1, 2, 3, 4, 5, 6, 7])).toBe("every day");
    expect(formatRepeatDays([2, 4])).toBe("Tue, Thu");
    expect(formatRepeatDays([0, 8])).toBe("");
    expect(formatAlarmTime(7, 5)).toBe("07:05");
  });

  it("computes the next repeating occurrence from the weekday mask", () => {
    // 2026-11-29 is a Sunday.
    const now = "2026-11-29T06:00:00+01:00";
    expect(nextAlarm([alarm(0, true, 6, 45, [1, 2, 3, 4, 5])], now)).toEqual({
      hour: 6,
      minute: 45,
      date: "2026-11-30",
      undatedSingles: 0,
    });
    expect(nextAlarm([alarm(0, true, 8, 0, [7])], now)).toEqual({
      hour: 8,
      minute: 0,
      date: "2026-11-29",
      undatedSingles: 0,
    });
  });

  it("uses the same day when the time is still ahead and skips a passed time", () => {
    const monday = "2026-11-30T06:00:00+01:00";
    expect(nextAlarm([alarm(0, true, 6, 45, [1])], monday)?.date).toBe("2026-11-30");
    const later = "2026-11-30T07:00:00+01:00";
    expect(nextAlarm([alarm(0, true, 6, 45, [1])], later)?.date).toBe("2026-12-07");
  });

  it("never invents a date for a one-shot alarm", () => {
    const now = "2026-11-29T06:00:00+01:00";
    expect(nextAlarm([alarm(0, true, 6, 45, [])], now)).toEqual({
      hour: 6,
      minute: 45,
      date: null,
      undatedSingles: 1,
    });
    expect(nextAlarm([alarm(0, false, 6, 45, [])], now)).toBeNull();
  });

  it("keeps repeating and one-shot alarms distinguishable in the result", () => {
    const now = "2026-11-29T06:00:00+01:00";
    const next = nextAlarm(
      [alarm(0, true, 6, 45, [1, 2, 3, 4, 5]), alarm(1, true, 9, 0, [])],
      now,
    );
    expect(next?.date).toBe("2026-11-30");
    expect(next?.undatedSingles).toBe(1);
  });
});

describe("formatBytes", () => {
  it.each<[number, string]>([
    [0, "0 B"],
    [512, "512 B"],
    [780 * 1024, "780 KB"],
    [3_424_000, "3.3 MB"],
    [1.2 * 1024 ** 3, "1.2 GB"],
    [1_023, "1,023 B"],
    [1_536, "2 KB"],
    [1_640, "2 KB"],
    [2_621_440, "2.5 MB"],
    [2_726_297, "2.6 MB"],
    [98 * 1024 ** 2, "98.0 MB"],
    [99 * 1024 ** 2, "99.0 MB"],
    [100 * 1024 ** 2, "100 MB"],
    [128 * 1024 ** 2, "128 MB"],
    [100 * 1024 ** 3, "100 GB"],
    [128 * 1024 ** 3, "128 GB"],
    [1024 ** 2 - 1, "1,024 KB"],
    [1024 ** 3 - 1, "1,024 MB"],
  ])("formats %d bytes as %s", (bytes, text) => {
    expect(formatBytes(bytes)).toBe(text);
  });

  it("treats a negative or non-finite value as zero", () => {
    expect(formatBytes(-1)).toBe("0 B");
    expect(formatBytes(Number.NaN)).toBe("0 B");
  });
});

describe("month labels", () => {
  it("names a monthly key short and long, keeping its year", () => {
    expect(formatMonth("2026-11")).toBe("Nov 2026");
    expect(formatMonthLong("2026-11")).toBe("November 2026");
  });
});
