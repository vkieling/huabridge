/**
 * Calendar-day selection for Today: real dates only, no future, and one-day steps that do not
 * depend on the machine's time zone or on how many hours a local day happens to have.
 */

import { describe, expect, it } from "vitest";

import {
  dayDetailHref,
  dayHref,
  isCalendarDate,
  nextDay,
  previousDay,
  selectDay,
} from "./today-date";

describe("isCalendarDate", () => {
  it("accepts real calendar days, including a leap day", () => {
    expect(isCalendarDate("2024-02-29")).toBe(true);
    expect(isCalendarDate("2026-11-22")).toBe(true);
    expect(isCalendarDate("2026-01-01")).toBe(true);
  });

  it("rejects overflow, malformed and short dates", () => {
    expect(isCalendarDate("2026-02-29")).toBe(false);
    expect(isCalendarDate("2026-04-31")).toBe(false);
    expect(isCalendarDate("2026-13-01")).toBe(false);
    expect(isCalendarDate("2026-00-10")).toBe(false);
    expect(isCalendarDate("2026-1-1")).toBe(false);
    expect(isCalendarDate("22 Nov 2026")).toBe(false);
    expect(isCalendarDate("")).toBe(false);
    expect(isCalendarDate(null)).toBe(false);
  });
});

describe("selectDay", () => {
  const today = "2026-11-22";

  it("uses today when the URL has no date", () => {
    expect(selectDay(null, today)).toEqual({ date: today, problem: null });
    expect(selectDay("", today)).toEqual({ date: today, problem: null });
  });

  it("reads a past day as itself", () => {
    expect(selectDay("2026-11-16", today)).toEqual({ date: "2026-11-16", problem: null });
  });

  it("refuses a future day without sending it to the store", () => {
    expect(selectDay("2026-11-23", today)).toEqual({ date: today, problem: "future" });
  });

  it("refuses a malformed day", () => {
    expect(selectDay("2026-02-29", today)).toEqual({ date: today, problem: "malformed" });
    expect(selectDay("tomorrow", today)).toEqual({ date: today, problem: "malformed" });
  });
});

describe("one-day steps", () => {
  it("walks across a DST start, a DST end and a leap day", () => {
    // 2026-03-29 and 2026-10-25 are the European DST changes; the date strings never repeat.
    expect(previousDay("2026-03-29")).toBe("2026-03-28");
    expect(nextDay("2026-03-29", "2026-03-30")).toBe("2026-03-30");
    expect(previousDay("2026-10-25")).toBe("2026-10-24");
    expect(nextDay("2026-10-25", "2026-10-26")).toBe("2026-10-26");
    expect(previousDay("2024-03-01")).toBe("2024-02-29");
    expect(nextDay("2024-02-28", "2024-03-01")).toBe("2024-02-29");
  });

  it("crosses midnight as a calendar step", () => {
    expect(previousDay("2026-01-01")).toBe("2025-12-31");
    expect(nextDay("2026-12-31", "2027-01-01")).toBe("2027-01-01");
  });

  it("has no next day from today", () => {
    expect(nextDay("2026-11-22", "2026-11-22")).toBeNull();
  });
});

describe("dayHref", () => {
  const today = "2026-11-22";

  it("keeps today on the undated route so the sidebar link resets it", () => {
    expect(dayHref(today, today)).toBe("/");
  });

  it("gives a past day its own history entry", () => {
    expect(dayHref("2026-11-16", today)).toBe("/?date=2026-11-16");
  });
});

describe("dayDetailHref", () => {
  const today = "2026-11-22";

  it("names today's date in the Day details route", () => {
    expect(dayDetailHref(today)).toBe("/today/detail?date=2026-11-22");
  });

  it("keeps a past day's date in the Day details route", () => {
    expect(dayDetailHref("2026-11-16")).toBe("/today/detail?date=2026-11-16");
  });
});
