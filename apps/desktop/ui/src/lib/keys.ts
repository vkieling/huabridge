/** Query keys in one place so a mutation can invalidate only what changed. */

import type { IsoDate, MetricId, RangeKey } from "../data/types";

export const keys = {
  devices: ["devices"] as const,
  connection: ["connection"] as const,
  demo: ["demo-status"] as const,
  today: (date: IsoDate) => ["day", date] as const,
  series: (metric: MetricId, range: RangeKey) => ["series", metric, range] as const,
  /** Kept for the lane 3 refresh fixture; Trends no longer calls it. */
  allSeries: (range: RangeKey) => ["series", "all", range] as const,
  /** Raw per-day rows for a window; Trends derives every measure from one of these reads. */
  dailyMetrics: (from: IsoDate, to: IsoDate) => ["daily-metrics", from, to] as const,
  consistency: (limit: number) => ["sleep-consistency", limit] as const,
  nights: (limit: number) => ["sleep-nights", limit] as const,
  night: (date: IsoDate) => ["sleep-night", date] as const,
  workouts: ["workouts"] as const,
  workout: (id: string) => ["workout", id] as const,
  device: ["device"] as const,
  capabilities: ["capabilities"] as const,
  music: ["music"] as const,
  syncLog: (limit: number) => ["sync-log", limit] as const,
  syncStatus: ["sync-status"] as const,
  trace: ["trace"] as const,
};
