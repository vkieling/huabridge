/**
 * Trends: which direction each measure is moving.
 *
 * The metric rail gives every measure its 30-day mean, so the screen answers "is this month normal"
 * before a chart is read; the main chart then shows the selected metric over week, month or year.
 * Resting heart rate and sleep consistency stay on the screen whatever the selection, because the
 * brief asks for them by name.
 */

import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Link, useParams, useSearchParams } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage, type DataSource } from "../data";
import {
  addDays,
  formatDay,
  formatDecimal,
  formatFixed,
  formatInt,
  formatMonth,
  isoDateOf,
} from "../data/format";
import { aggregateMetric, METRIC_CONFIG, type DayMetric } from "../data/derive";
import type { MetricId, MetricSeries, RangeKey, SourceStatus } from "../data/types";
import { dataScopeKey } from "../lib/data-scope";
import { metricArea } from "../lib/palette";
import { keys } from "../lib/keys";
import { findSourceStatus } from "../lib/source-status";
import { areaStyle } from "../components/areas";
import { SourceStatusChip } from "../components/SourceStatus";
import { BarChart, type BarDatum } from "../components/charts/BarChart";
import { LineChart, type LineDatum } from "../components/charts/LineChart";
import { SleepWindowChart } from "../components/charts/SleepWindowChart";
import ExportDialog from "../components/ExportDialog";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  Segmented,
  Stat,
} from "../components/ui";

/** The eight measures the rail summarises, in display order. */
export const TREND_METRICS: { id: MetricId; short: string }[] = [
  { id: "steps", short: "Steps" },
  { id: "calories", short: "Calories" },
  { id: "distance", short: "Distance" },
  { id: "heartRate", short: "Average heart rate" },
  { id: "restingHeartRate", short: "Resting heart rate" },
  { id: "stress", short: "Stress" },
  { id: "spo2", short: "Blood oxygen" },
  { id: "sleepScore", short: "Sleep score" },
];

const RANGE_LABEL: Record<RangeKey, string> = { week: "Last 7 days", month: "Last 30 days", year: "Last 12 months" };

const RANGE_OPTIONS: { value: RangeKey; label: string }[] = [
  { value: "week", label: "Week" },
  { value: "month", label: "Month" },
  { value: "year", label: "Year" },
];

function isMetric(value: string | undefined): value is MetricId {
  return TREND_METRICS.some((metric) => metric.id === value);
}

/** The window each range covers, matching `tauriSource.metricSeries`' store request. */
export const RANGE_DAYS: Record<RangeKey, number> = { week: 7, month: 30, year: 400 };

/** The window's first day, inclusive, for a range ending on `today`. */
export function rangeFrom(today: string, range: RangeKey): string {
  return addDays(today, -(RANGE_DAYS[range] - 1));
}

/**
 * One raw daily read per date window. The rail and both daily chart ranges derive from it, so a
 * month visit asks the store once instead of once per measure; the key is watch data, so the
 * shared refresh path invalidates it with every other stored read.
 */
export function trendDailyQuery(
  from: string,
  to: string,
  source: Pick<DataSource, "dailyMetrics"> = dataSource,
  scopeKey?: string,
) {
  return {
    queryKey: keys.dailyMetrics(from, to, scopeKey),
    queryFn: () => source.dailyMetrics(from, to),
  };
}

/**
 * Runs the same local aggregation `metricSeries` uses, after trimming the shared rows to the
 * selected range. Trimming keeps a stale week chart empty when the last stored day is older than a
 * week, exactly as the store's own seven-day request did.
 */
export function trendSeriesFromDays(
  days: DayMetric[],
  metric: MetricId,
  range: RangeKey,
  today: string,
): MetricSeries {
  const from = rangeFrom(today, range);
  const inRange = days.filter((day) => day.date >= from && day.date <= today);
  const series = aggregateMetric(inRange, metric, range);
  if (range !== "week") return series;
  // A week has only seven rows, but its reference line is the 30-day mean (derive.test.ts). The
  // shared read already holds those rows; read the baseline from them without widening the week.
  const monthFrom = rangeFrom(today, "month");
  const baseline = aggregateMetric(
    days.filter((day) => day.date >= monthFrom && day.date <= today),
    metric,
    "month",
  ).baseline;
  return { ...series, baseline };
}

function isRange(value: string | null): value is RangeKey {
  return value === "week" || value === "month" || value === "year";
}

function formatMetric(value: number | null, metric: MetricId): string {
  if (value === null) return "—";
  const config = METRIC_CONFIG[metric];
  if (metric === "distance") return formatFixed(value, 2);
  if (config.digits === 1) return formatDecimal(value);
  return formatInt(value);
}

export default function Trends() {
  const { scope } = useAppActions();
  const scopeKey = scope ? dataScopeKey(scope) : undefined;
  const params = useParams();
  const [search, setSearch] = useSearchParams();
  const metric: MetricId = isMetric(params.metric) ? params.metric : "steps";
  const range: RangeKey = isRange(search.get("range")) ? (search.get("range") as RangeKey) : "month";
  const [exportOpen, setExportOpen] = useState(false);

  // `dataSource.now` is the Tauri source's `localNow` (the clock `metricSeries` already used) and
  // the mock's fixed today, so the window and the demo rows agree.
  const now = dataSource.now();
  const today = isoDateOf(now);
  // The rail always needs the 30-day rows; the chart reuses them for week and month. A year view
  // adds the one wider read it needs, so a direct year visit is two store reads rather than nine.
  const month = useQuery(trendDailyQuery(rangeFrom(today, "month"), today, dataSource, scopeKey));
  const year = useQuery({
    ...trendDailyQuery(rangeFrom(today, "year"), today, dataSource, scopeKey),
    enabled: range === "year",
  });
  const monthByMetric = useMemo(
    () =>
      month.data
        ? (Object.fromEntries(
            TREND_METRICS.map((entry) => [entry.id, trendSeriesFromDays(month.data, entry.id, "month", today)]),
          ) as Record<MetricId, MetricSeries>)
        : null,
    [month.data, today],
  );

  const chartDays = range === "year" ? year : month;
  const series = useMemo(
    () => (chartDays.data ? trendSeriesFromDays(chartDays.data, metric, range, today) : null),
    [chartDays.data, metric, range, today],
  );

  const consistency = useQuery({
    queryKey: keys.consistency(14),
    queryFn: () => dataSource.sleepConsistency(14),
  });

  // Only the stress chart uses the durable source status; every other measure reads its own data.
  const sources = useQuery({
    queryKey: keys.sourceStatus,
    queryFn: () => dataSource.sourceStatus(),
    enabled: metric === "stress",
  });
  const stressStatus = metric === "stress" ? findSourceStatus(sources.data, "stress") : undefined;

  const config = METRIC_CONFIG[metric];
  const rangeLabel = RANGE_LABEL[range];

  function setRange(next: RangeKey) {
    const updated = new URLSearchParams(search);
    updated.set("range", next);
    setSearch(updated, { replace: true });
  }

  return (
    <>
      <PageHeader
        title="Trends"
        subtitle={`One measure at a time, with the 30-day mean beside it. ${rangeLabel.toLowerCase()}, read from the watch's per-day records.`}
        actions={
          <>
            <button type="button" className="btn" onClick={() => setExportOpen(true)}>
              Export CSV
            </button>
            <Segmented label="Time range" value={range} options={RANGE_OPTIONS} onChange={setRange} />
          </>
        }
      />

      <div className="row cols-1-3">
        <Panel className="trends-rail-panel" title="Measures" note="30-day mean">
          {month.isPending ? (
            <LoadingBlock rows={7} label="Loading the metric means" />
          ) : monthByMetric ? (
            <div className="rail" role="list" aria-label="Measures">
              {TREND_METRICS.map((entry) => {
                const value = monthByMetric[entry.id].average;
                return (
                  <Link
                    key={entry.id}
                    role="listitem"
                    className="rail-item"
                    to={`/trends/${entry.id}?range=${range}`}
                    aria-current={entry.id === metric ? "true" : undefined}
                  >
                    <span className="rail-name" style={areaStyle(metricArea(entry.id))}>
                      <span className="stat-area-dot" aria-hidden />
                      {entry.short}
                    </span>
                    <span className="rail-value">
                      {formatMetric(value, entry.id)}
                      {value === null ? "" : entry.id === "distance" ? " km" : entry.id === "spo2" ? "%" : ""}
                    </span>
                  </Link>
                );
              })}
            </div>
          ) : month.isError ? (
            <ErrorBlock message={errorMessage(month.error)} onRetry={() => void month.refetch()} />
          ) : null}
          <div className="section">
            <div className="note-text">A measure with no reading in the window shows a dash.</div>
          </div>
        </Panel>

        <Panel
          title={`${config.label} · ${rangeLabel.toLowerCase()}`}
          note={
            series
              ? series.bucket === "month"
                ? "Monthly buckets; the current month is partial."
                : `${series.points.filter((point) => point.value !== null).length} days with a reading.`
              : undefined
          }
        >
          {chartDays.isPending ? (
            <div className="stack-sm">
              <LoadingBlock rows={2} />
              <div className="skeleton" style={{ height: 240 }} />
            </div>
          ) : series ? (
            <SeriesBlock series={series} sourceStatus={stressStatus} now={now} />
          ) : chartDays.isError ? (
            <ErrorBlock message={errorMessage(chartDays.error)} onRetry={() => void chartDays.refetch()} />
          ) : null}
        </Panel>
      </div>

      <div className="section row cols-1-1">
        <Panel
          title="Resting heart rate"
          note="Last 30 days, with the 30-day mean as a dashed reference."
          footer={
            monthByMetric ? (
              <Link className="panel-link" to="/trends/restingHeartRate?range=month">
                Open resting heart rate →
              </Link>
            ) : undefined
          }
        >
          {month.isPending ? (
            <LoadingBlock rows={3} />
          ) : monthByMetric ? (
            <RestingHrBlock series={monthByMetric.restingHeartRate} />
          ) : (
            <ErrorBlock message={errorMessage(month.error)} onRetry={() => void month.refetch()} />
          )}
        </Panel>

        <Panel
          title="Sleep consistency"
          note="Bedtime and wake-up, last 14 nights."
          footer={<Link className="panel-link" to="/sleep">Open the nights →</Link>}
        >
          {consistency.isPending ? (
            <LoadingBlock rows={4} />
          ) : consistency.isError ? (
            <ErrorBlock message={errorMessage(consistency.error)} onRetry={() => void consistency.refetch()} />
          ) : consistency.data.nights.length === 0 ? (
            <EmptyState title="No nights in this window">Sleep needs a sync that reaches the sleep areas.</EmptyState>
          ) : (
            <div className="stack-sm">
              <div className="inline" style={{ gap: 24 }}>
                <Stat
                  label="Within 30 min of median"
                  area="sleep"
                  value={`${consistency.data.withinHalfHour} of ${consistency.data.windowNights}`}
                />
                <Stat
                  label="Median bedtime"
                  area="sleep"
                  value={clockFromOffset(consistency.data.medianBedMinutes)}
                />
                <Stat
                  label="Median wake-up"
                  area="sleep"
                  value={clockFromOffset(consistency.data.medianWakeMinutes)}
                />
              </div>
              <SleepWindowChart consistency={consistency.data} />
            </div>
          )}
        </Panel>
      </div>

      <ExportDialog
        open={exportOpen}
        onOpenChange={setExportOpen}
        title="Export daily CSV"
        description={`${rangeFrom(today, range)} to ${today} · one row per day`}
        note="The same daily rows this screen reads, with every measure in its own column. A day without a reading leaves that cell empty; a recorded zero stays zero."
        privacy={
          <>
            <strong>This file contains personal health data.</strong> It stays local and is written
            with owner-only permissions inside HuaBridge’s private exports folder; share it deliberately.
          </>
        }
        onSave={() => dataSource.exportDailyMetrics(rangeFrom(today, range), today)}
        onReveal={() => dataSource.revealExports()}
      />
    </>
  );
}

function StressEmptyState({ status }: { status?: SourceStatus }) {
  switch (status?.state) {
    case "unrecognized":
      return (
        <EmptyState title="Not available from this watch">
          This watch reports a stress file version the app does not parse, so no stress score is
          shown.
        </EmptyState>
      );
    case "unsupported":
      return (
        <EmptyState title="Stress is not supported">
          This watch does not advertise its automatic stress file. No stress score is shown.
        </EmptyState>
      );
    case "empty":
      return (
        <EmptyState title="No stress in this window">
          The watch answered and reported no stress intervals for this window. That is not a zero
          stress score.
        </EmptyState>
      );
    case "stale":
      return (
        <EmptyState title="Only older stress intervals">
          The watch returned stress intervals for an older window only. Nothing from this window is
          shown as a score.
        </EmptyState>
      );
    case "failed":
      return (
        <EmptyState title="No complete stress file">
          The last stress file was not usable as a complete series. Diagnostics names its last
          successful read.
        </EmptyState>
      );
    case "notSynced":
      return (
        <EmptyState title="Stress has not been read yet">
          Sync the watch to read its stress file.
        </EmptyState>
      );
    case "ok":
    case undefined:
      return (
        <EmptyState title="No readings in this range">
          Nothing has come back for stress in this window. Sync the watch, then look again.
        </EmptyState>
      );
  }
}

function SeriesBlock({
  series,
  sourceStatus,
  now,
}: {
  series: MetricSeries;
  sourceStatus?: SourceStatus;
  now: string;
}) {
  const present = series.points.filter((point) => point.value !== null);
  if (present.length === 0) {
    if (series.metric === "stress") {
      return (
        <div className="stack-sm">
          <SourceStatusChip status={sourceStatus} now={now} />
          <StressEmptyState status={sourceStatus} />
        </div>
      );
    }
    return (
      <EmptyState title="No readings in this range">
        Nothing has come back for {series.label.toLowerCase()} in this window. Sync the watch, then look again.
      </EmptyState>
    );
  }
  const config = METRIC_CONFIG[series.metric];
  const data: (BarDatum | LineDatum)[] = series.points.map((point) => ({
    key: point.date,
    label: point.bucketLabel ?? formatDay(point.date).replace(/^[A-Za-z]{3} /, ""),
    value: point.value,
  }));

  const isBar = series.aggregate === "sum";
  const unit = config.unit;
  const formatValue = (value: number) => formatMetric(value, series.metric);

  return (
    <div className="stack-sm">
      {series.metric === "stress" ? <SourceStatusChip status={sourceStatus} now={now} /> : null}
      <div className="stat-row">
        <Stat
          label={isBar ? "Daily average" : "Average"}
          area={metricArea(series.metric)}
          value={formatMetric(series.average, series.metric)}
          unit={unit}
        />
        <Stat
          label={series.best ? `Best ${series.bucket === "month" ? "month" : "day"}` : "Best"}
          area={metricArea(series.metric)}
          value={series.best ? formatMetric(series.best.value, series.metric) : "—"}
          unit={unit}
          sub={
            series.best
              ? series.bucket === "month"
                ? formatMonth(series.best.date.slice(0, 7))
                : formatDay(series.best.date)
              : undefined
          }
        />
        <Stat
          label={isBar ? "Total" : "Readings"}
          area={metricArea(series.metric)}
          value={isBar ? formatMetric(series.total, series.metric) : String(present.length)}
          unit={isBar ? unit : "days"}
        />
      </div>

      {isBar ? (
        <BarChart
          data={data as BarDatum[]}
          ariaLabel={`${series.label}, ${series.bucket === "month" ? "per month" : "per day"}`}
          height={252}
          unit={unit}
          digits={config.digits}
          formatValue={formatValue}
          highlightKey={series.points.at(-1)?.date}
          area={metricArea(series.metric)}
          goal={series.metric === "steps" && series.bucket === "day" ? { value: 10_000, label: "10,000" } : null}
        />
      ) : (
        <LineChart
          data={data as LineDatum[]}
          ariaLabel={`${series.label}, ${series.bucket === "month" ? "per month" : "per day"}`}
          height={252}
          unit={unit}
          digits={config.digits}
          formatValue={formatValue}
          area={metricArea(series.metric)}
          reference={
            series.baseline !== null
              ? { value: series.baseline, label: "30-day mean" }
              : null
          }
        />
      )}
      <div className="note-text">
        {series.metric === "spo2"
          ? "Blood oxygen is the per-day mean of the watch's spot readings, not a continuous measurement."
          : series.metric === "heartRate"
            ? "Average of the samples the watch recorded while worn; a day with fewer samples is noisier."
            : series.metric === "sleepScore"
              ? "Nights with only start and end times have no score, so the day is left blank."
              : series.metric === "steps"
                ? "Counted by the watch through the day."
                : series.metric === "calories"
                  ? "Estimated from the day's activity."
                  : series.metric === "distance"
                    ? "Distance as the watch recorded it through the day."
                    : "Averaged from the samples the watch recorded."}
      </div>
    </div>
  );
}

function RestingHrBlock({ series }: { series: MetricSeries }) {
  const points = series.points;
  const lastSeven = points.slice(-7).filter((point) => point.value !== null);
  const previousSeven = points.slice(-14, -7).filter((point) => point.value !== null);
  const mean = (values: { value: number | null }[]) =>
    values.length === 0
      ? null
      : values.reduce((sum, point) => sum + (point.value ?? 0), 0) / values.length;
  const recent = mean(lastSeven);
  const prior = mean(previousSeven);
  const delta = recent !== null && prior !== null ? recent - prior : null;

  return (
    <div className="stack-sm">
      <div className="inline" style={{ gap: 24 }}>
        <Stat
          label="7-day mean"
          area="heart"
          value={recent === null ? "—" : formatInt(recent)}
          unit="bpm"
        />
        <Stat
          label="Against the week before"
          area="heart"
          value={delta === null ? "—" : `${delta > 0 ? "+" : ""}${formatDecimal(delta)}`}
          unit={delta === null ? undefined : "bpm"}
          sub={delta === null ? "No comparison" : delta > 0 ? "Higher is worse for this measure" : "Lower or level"}
        />
        <Stat
          label="Lowest day"
          area="heart"
          value={series.best ? formatInt(series.best.value) : "—"}
          unit="bpm"
        />
      </div>
      <LineChart
        data={points.map((point) => ({
          key: point.date,
          label: formatDay(point.date).replace(/^[A-Za-z]{3} /, ""),
          value: point.value,
        }))}
        ariaLabel="Resting heart rate for the last 30 days"
        height={150}
        area="heart"
        unit="bpm"
        digits={0}
        reference={series.average !== null ? { value: series.average, label: "30-day mean" } : null}
      />
      <p className="note-text">
        Resting heart rate comes from the watch's own resting value for the day. A day without one is
        left blank rather than filled from the minute minimum.
      </p>
    </div>
  );
}

function clockFromOffset(minutesFrom18: number): string {
  const total = (18 * 60 + minutesFrom18) % (24 * 60);
  return `${String(Math.floor(total / 60)).padStart(2, "0")}:${String(total % 60).padStart(2, "0")}`;
}
