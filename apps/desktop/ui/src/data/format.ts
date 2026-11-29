/**
 * Display formatting. Numbers use the same shape everywhere a column or a KPI repeats them:
 * thousands separators, fixed decimals per metric and a unit as a separate, muted suffix.
 *
 * Times are read straight from the ISO string instead of through `Date`, so the screens show the
 * watch's local time whatever the machine's time zone is.
 */

import type { AlarmInfo, IsoDate, IsoInstant } from "./types";

const intFormatter = new Intl.NumberFormat("en-GB", { maximumFractionDigits: 0 });
const oneDecimal = new Intl.NumberFormat("en-GB", {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});
const twoDecimals = new Intl.NumberFormat("en-GB", {
  minimumFractionDigits: 2,
  maximumFractionDigits: 2,
});

const MONTHS_SHORT = [
  "Jan",
  "Feb",
  "Mar",
  "Apr",
  "May",
  "Jun",
  "Jul",
  "Aug",
  "Sep",
  "Oct",
  "Nov",
  "Dec",
];
const MONTHS_LONG = [
  "January",
  "February",
  "March",
  "April",
  "May",
  "June",
  "July",
  "August",
  "September",
  "October",
  "November",
  "December",
];
const WEEKDAYS_SHORT = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WEEKDAYS_LONG = [
  "Sunday",
  "Monday",
  "Tuesday",
  "Wednesday",
  "Thursday",
  "Friday",
  "Saturday",
];

export function formatInt(value: number): string {
  return intFormatter.format(Math.round(value));
}

export function formatDecimal(value: number): string {
  return oneDecimal.format(value);
}

export function formatFixed(value: number, digits: 1 | 2 = 2): string {
  return digits === 1 ? oneDecimal.format(value) : twoDecimals.format(value);
}

const KIB = 1024;
const MIB = 1024 * 1024;
const GIB = 1024 * 1024 * 1024;

/**
 * A binary byte size: `0 B`, `512 B`, `780 KB`, `3.3 MB`, `1.2 GB`.
 *
 * KB is a rounded integer; MB and GB keep one decimal below 100 and round to an integer at or above
 * it. The switch between units uses the raw byte count, so 1,048,575 bytes reads `1,024 KB` rather
 * than exposing a half-finished MB. MB/GB are rounded half-up to one decimal before formatting.
 * Sizes are non-negative; a negative or non-finite value reads `0 B`.
 */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const value = Math.round(bytes);
  if (value < KIB) return `${formatInt(value)} B`;
  if (value < MIB) return `${formatInt(Math.round(value / KIB))} KB`;
  if (value < GIB) {
    const megabytes = value / MIB;
    return `${megabytes < 100 ? formatDecimal(Math.round(megabytes * 10) / 10) : formatInt(megabytes)} MB`;
  }
  const gigabytes = value / GIB;
  return `${gigabytes < 100 ? formatDecimal(Math.round(gigabytes * 10) / 10) : formatInt(gigabytes)} GB`;
}

/** A signed change with its sign in the text, e.g. `+412` or `−38`. */
export function formatSigned(value: number, digits = 0): string {
  const rounded = digits === 0 ? Math.round(value) : Number(value.toFixed(digits));
  if (rounded === 0) return digits === 0 ? "0" : formatFixed(0, digits as 1 | 2);
  const text = digits === 0 ? formatInt(Math.abs(rounded)) : formatFixed(Math.abs(rounded), digits as 1 | 2);
  return `${rounded > 0 ? "+" : "−"}${text}`;
}

/** `1 h 04 m`, `42 m`, or `38 s`. */
export function formatDuration(totalSeconds: number): string {
  const seconds = Math.max(0, Math.round(totalSeconds));
  if (seconds < 60) return `${seconds} s`;
  const minutes = Math.round(seconds / 60);
  if (minutes < 60) return `${minutes} m`;
  const hours = Math.floor(minutes / 60);
  const rest = minutes % 60;
  return rest === 0 ? `${hours} h` : `${hours} h ${String(rest).padStart(2, "0")} m`;
}

/** `7 h 12 m` from a minute count. */
export function formatMinutes(minutes: number): string {
  return formatDuration(minutes * 60);
}

/** `5:42` — a pace as minutes and seconds, without the unit. */
export function formatPaceValue(secondsPerKm: number): string {
  const total = Math.max(0, Math.round(secondsPerKm));
  const minutes = Math.floor(total / 60);
  const seconds = total % 60;
  return `${minutes}:${String(seconds).padStart(2, "0")}`;
}

/** `5:42 /km`. */
export function formatPace(secondsPerKm: number | null): string {
  return secondsPerKm === null ? "—" : `${formatPaceValue(secondsPerKm)} /km`;
}

/** `12.43 km` over a kilometre, `840 m` under one. */
export function formatDistance(meters: number | null): string {
  if (meters === null) return "—";
  if (meters < 1000) return `${formatInt(meters)} m`;
  return `${formatFixed(meters / 1000, 2)} km`;
}

/** `09:12`, read from the ISO string's local clock part. */
export function isoClock(instant: string): string {
  const match = /T(\d{2}):(\d{2})/.exec(instant);
  return match ? `${match[1]}:${match[2]}` : "—";
}

export function isoDateOf(instant: string): string {
  return instant.slice(0, 10);
}

/** Minutes from midnight for an ISO instant's local clock, 0–1439. */
export function isoMinutes(instant: string): number {
  const match = /T(\d{2}):(\d{2})/.exec(instant);
  return match ? Number(match[1]) * 60 + Number(match[2]) : 0;
}

function parts(date: string): { year: number; month: number; day: number } {
  const [year, month, day] = date.split("-").map(Number);
  return { year, month, day };
}

function toUtc(date: string): Date {
  const { year, month, day } = parts(date);
  return new Date(Date.UTC(year, month - 1, day));
}

export function addDays(date: string, days: number): string {
  const utc = toUtc(date);
  utc.setUTCDate(utc.getUTCDate() + days);
  return utc.toISOString().slice(0, 10);
}

export function daysBetween(from: string, to: string): number {
  return Math.round((toUtc(to).getTime() - toUtc(from).getTime()) / 86_400_000);
}

export function weekdayIndex(date: string): number {
  return toUtc(date).getUTCDay();
}

/** `Sun 22 Nov`. */
export function formatDay(date: string): string {
  const { month, day } = parts(date);
  return `${WEEKDAYS_SHORT[weekdayIndex(date)]} ${day} ${MONTHS_SHORT[month - 1]}`;
}

/** `Sunday 22 November`. */
export function formatDayLong(date: string): string {
  const { month, day } = parts(date);
  return `${WEEKDAYS_LONG[weekdayIndex(date)]} ${day} ${MONTHS_LONG[month - 1]}`;
}

/** `22 Nov 2026`. */
export function formatDate(date: string): string {
  const { year, month, day } = parts(date);
  return `${day} ${MONTHS_SHORT[month - 1]} ${year}`;
}

/** `Nov 2026` for a monthly bucket key (`2026-11`). */
export function formatMonth(key: string): string {
  const [year, month] = key.split("-").map(Number);
  return `${MONTHS_SHORT[month - 1]} ${year}`;
}

/** `November 2026` for a monthly key, for a period label that has the width for it. */
export function formatMonthLong(key: string): string {
  const [year, month] = key.split("-").map(Number);
  return `${MONTHS_LONG[month - 1]} ${year}`;
}

export function monthKey(date: string): string {
  return date.slice(0, 7);
}

/** `just now`, `8 min ago`, `2 h ago`, `yesterday`. */
export function formatRelative(instant: string | null, now: IsoInstant): string {
  if (!instant) return "never";
  const minutes = Math.round((Date.parse(now) - Date.parse(instant)) / 60_000);
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.round(hours / 24);
  return days === 1 ? "yesterday" : `${days} days ago`;
}

/** `0x17/0x08` → `17/08`. */
export function shortCommand(value: string | null): string {
  if (!value) return "—";
  return value.replace(/0x/gi, "").toUpperCase();
}

/** `MEDIAN`, `24`, `08:30` — a stable label for an ISO instant's calendar day. */
export function formatAlarmTime(hour: number, minute: number): string {
  return `${String(hour).padStart(2, "0")}:${String(minute).padStart(2, "0")}`;
}

/**
 * The weekdays an alarm repeats on: `once`, `weekdays`, `weekends`, `every day`, `Mon, Wed`.
 *
 * Day numbers are the wire mapping, 1 = Monday … 7 = Sunday. An unknown number is ignored rather
 * than guessed.
 */
export function formatRepeatDays(days: number[]): string {
  if (days.length === 0) return "once";
  if (days.join() === "1,2,3,4,5") return "weekdays";
  if (days.join() === "6,7") return "weekends";
  if (days.join() === "1,2,3,4,5,6,7") return "every day";
  return days
    .filter((day) => day >= 1 && day <= 7)
    .map((day) => WEEKDAYS_SHORT[day % 7])
    .join(", ");
}

/** The next occurrence the repeat days actually describe. */
export interface NextAlarm {
  hour: number;
  minute: number;
  /** The calendar day, or `null` when the alarm has no repeat days and the watch reports no date. */
  date: IsoDate | null;
  /** Enabled one-shot alarms whose date the watch does not report. */
  undatedSingles: number;
}

/**
 * The next alarm the watch's reported repeat masks allow.
 *
 * A repeating alarm's next occurrence is computed from `now` (the app's clock) and its weekday
 * mask, so it is truthful for the current week. An alarm with no repeat days has no date in the
 * watch's data; its time is returned with `date: null` and `undatedSingles` counts it, instead of
 * guessing "tomorrow".
 */
export function nextAlarm(alarms: AlarmInfo[], now: IsoInstant): NextAlarm | null {
  const today = isoDateOf(now);
  const currentMinutes = isoMinutes(now);
  let best: { date: IsoDate; minutes: number } | null = null;
  let undatedSingles = 0;

  for (const alarm of alarms) {
    if (!alarm.enabled) continue;
    const minutes = alarm.hour * 60 + alarm.minute;
    if (alarm.repeatDays.length === 0) {
      undatedSingles += 1;
      continue;
    }
    for (let offset = 0; offset <= 7; offset += 1) {
      const date = addDays(today, offset);
      const weekday = ((weekdayIndex(date) + 6) % 7) + 1;
      if (!alarm.repeatDays.includes(weekday)) continue;
      if (offset === 0 && minutes <= currentMinutes) continue;
      if (best === null || date < best.date || (date === best.date && minutes < best.minutes)) {
        best = { date, minutes };
      }
      break;
    }
  }

  if (best !== null) {
    return {
      hour: Math.floor(best.minutes / 60),
      minute: best.minutes % 60,
      date: best.date,
      undatedSingles,
    };
  }
  const single = alarms.find((alarm) => alarm.enabled && alarm.repeatDays.length === 0);
  if (single !== undefined) {
    return {
      hour: single.hour,
      minute: single.minute,
      date: null,
      undatedSingles,
    };
  }
  return null;
}
