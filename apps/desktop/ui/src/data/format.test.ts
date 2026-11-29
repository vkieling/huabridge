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

describe("month labels", () => {
  it("names a monthly key short and long, keeping its year", () => {
    expect(formatMonth("2026-11")).toBe("Nov 2026");
    expect(formatMonthLong("2026-11")).toBe("November 2026");
    expect(formatMonthLong("2026-01")).toBe("January 2026");
  });
});
