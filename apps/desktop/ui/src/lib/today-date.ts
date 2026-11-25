/**
 * Calendar-day selection for Today's history.
 *
 * Every date here is the watch's local `YYYY-MM-DD` calendar day, never an instant. Arithmetic
 * goes through `format.addDays`, which works on UTC calendar fields, so a day that has 23 or 25
 * hours (a DST change) still moves by exactly one date and never repeats or skips a day. The
 * backend's `day_bounds` turns the chosen string into local `[start, end)` instants with the same
 * rule.
 */

import { addDays } from "../data/format";

export type DayProblem = "malformed" | "future";

export interface DaySelection {
  /** The day to read: the requested one when it is valid and not in the future, else today. */
  date: string;
  /** Why a requested day was not used; null for a valid day or no request. */
  problem: DayProblem | null;
}

const ISO_DATE = /^(\d{4})-(\d{2})-(\d{2})$/;

/**
 * True for a real calendar day in `YYYY-MM-DD` form.
 *
 * The round trip through a UTC `Date` rejects overflow such as 2026-02-29 or 2026-04-31 without
 * consulting the machine's time zone. Years before 1000 are refused because a four-digit year is
 * part of the URL contract and `Date.UTC` treats 0–99 as 1900–1999.
 */
export function isCalendarDate(value: string | null | undefined): value is string {
  if (!value) return false;
  const match = ISO_DATE.exec(value);
  if (!match) return false;
  const year = Number(match[1]);
  const month = Number(match[2]);
  const day = Number(match[3]);
  if (year < 1000 || month < 1 || month > 12 || day < 1 || day > 31) return false;
  const date = new Date(Date.UTC(year, month - 1, day));
  return (
    date.getUTCFullYear() === year &&
    date.getUTCMonth() === month - 1 &&
    date.getUTCDate() === day
  );
}

/**
 * Resolve a `?date=` value against the local today.
 *
 * No request means today. A malformed or future request is not allowed to reach the store: the
 * screen reads today instead and says why. `today` is assumed to be a valid local date (it comes
 * from the data source's clock).
 */
export function selectDay(raw: string | null | undefined, today: string): DaySelection {
  if (!raw) return { date: today, problem: null };
  if (!isCalendarDate(raw)) return { date: today, problem: "malformed" };
  if (raw > today) return { date: today, problem: "future" };
  return { date: raw, problem: null };
}

/** The calendar day before `date`. */
export function previousDay(date: string): string {
  return addDays(date, -1);
}

/** The calendar day after `date`, or null when `date` is today (there is no future day to read). */
export function nextDay(date: string, today: string): string | null {
  return date < today ? addDays(date, 1) : null;
}

/**
 * The Today route for a day.
 *
 * Today is the undated route, so the sidebar's Today link and the back-to-today control both
 * reset the screen. A past day keeps its date in the query, which makes browser back and forward
 * walk the days the user visited.
 */
export function dayHref(date: string, today: string): string {
  return date === today ? "/" : `/?date=${date}`;
}

/**
 * The Day details route for a day.
 *
 * The date is always in the query, including today, so the route the user copies or returns to
 * names the day it opens.
 */
export function dayDetailHref(date: string): string {
  return `/today/detail?date=${date}`;
}
