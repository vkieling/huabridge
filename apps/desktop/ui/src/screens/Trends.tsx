/**
 * Trends: which direction each measure is moving.
 *
 * The metric rail gives every measure its 30-day mean, so the screen answers "is this month normal"
 * before a chart is read; the main chart then shows the selected metric over week, month or year.
 * Resting heart rate and sleep consistency stay on the screen whatever the selection, because the
 * brief asks for them by name.
 */

import { useQueries, useQuery } from "@tanstack/react-query";
import { Link, useParams, useSearchParams } from "react-router-dom";

import { dataSource, errorMessage, type DataSource } from "../data";
import {
  formatDay,
  formatDecimal,
  formatFixed,
  formatInt,
  formatMonth,
} from "../data/format";
import { METRIC_CONFIG } from "../data/derive";
import type { MetricId, MetricSeries, RangeKey } from "../data/types";
import { keys } from "../lib/keys";
import { BarChart, type BarDatum } from "../components/charts/BarChart";
import { LineChart, type LineDatum } from "../components/charts/LineChart";
import { SleepWindowChart } from "../components/charts/SleepWindowChart";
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

/**
 * One query per metric and range, so the rail and the chart can share a month read instead of
 * asking for the same rows twice. The key is the screen-wide `keys.series`, which also means a
 * watch refresh invalidates the rail and the chart together.
 */
export function trendSeriesQuery(
  metric: MetricId,
  range: RangeKey,
  source: Pick<DataSource, "metricSeries"> = dataSource,
): { queryKey: readonly ["series", MetricId, RangeKey]; queryFn: () => Promise<MetricSeries> } {
  return {
    queryKey: keys.series(metric, range),
    queryFn: () => source.metricSeries(metric, range),
  };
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
  const params = useParams();
  const [search, setSearch] = useSearchParams();
  const metric: MetricId = isMetric(params.metric) ? params.metric : "steps";
  const range: RangeKey = isRange(search.get("range")) ? (search.get("range") as RangeKey) : "month";

  // Eight independent month reads: a slow measure cannot hold back the chart or the other rows.
  // The selected metric's month read is the same query the chart asks for, so it is fetched once.
  const monthQueries = useQueries({
    queries: TREND_METRICS.map((entry) => trendSeriesQuery(entry.id, "month")),
  });
  const monthByMetric = Object.fromEntries(
    TREND_METRICS.map((entry, index) => [entry.id, monthQueries[index]]),
  ) as Record<MetricId, (typeof monthQueries)[number]>;

  const series = useQuery(trendSeriesQuery(metric, range));

  const consistency = useQuery({
    queryKey: keys.consistency(14),
    queryFn: () => dataSource.sleepConsistency(14),
  });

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
          <Segmented label="Time range" value={range} options={RANGE_OPTIONS} onChange={setRange} />
        }
      />

      <div className="row cols-1-3">
        <Panel className="trends-rail-panel" title="Measures" note="30-day mean">
          {monthQueries.every((query) => query.isPending) ? (
            <LoadingBlock rows={7} label="Loading the metric means" />
          ) : monthQueries.every((query) => query.isError) ? (
            <ErrorBlock
              message={errorMessage(monthQueries[0].error)}
              onRetry={() => monthQueries.forEach((query) => void query.refetch())}
            />
          ) : (
            <div className="rail" role="list" aria-label="Measures">
              {TREND_METRICS.map((entry) => {
                const query = monthByMetric[entry.id];
                const value = query.data?.average ?? null;
                return (
                  <Link
                    key={entry.id}
                    role="listitem"
                    className="rail-item"
                    to={`/trends/${entry.id}?range=${range}`}
                    aria-current={entry.id === metric ? "true" : undefined}
                  >
                    <span>{entry.short}</span>
                    <span className="rail-value">
                      {query.isPending ? (
                        <span className="skeleton skeleton-line" style={{ display: "inline-block", width: 34 }} aria-hidden="true" />
                      ) : query.isError ? (
                        <span title={errorMessage(query.error)}>—</span>
                      ) : (
                        <>
                          {formatMetric(value, entry.id)}
                          {value === null ? "" : entry.id === "distance" ? " km" : entry.id === "spo2" ? "%" : ""}
                        </>
                      )}
                    </span>
                  </Link>
                );
              })}
            </div>
          )}
          <div className="section">
            <div className="note-text">A measure with no reading in the window shows a dash.</div>
          </div>
        </Panel>

        <Panel
          title={`${config.label} · ${rangeLabel.toLowerCase()}`}
          note={
            series.data
              ? series.data.bucket === "month"
                ? "Monthly buckets; the current month is partial."
                : `${series.data.points.filter((point) => point.value !== null).length} days with a reading.`
              : undefined
          }
        >
          {series.isPending ? (
            <div className="stack-sm">
              <LoadingBlock rows={2} />
              <div className="skeleton" style={{ height: 240 }} />
            </div>
          ) : series.isError ? (
            <ErrorBlock message={errorMessage(series.error)} onRetry={() => void series.refetch()} />
          ) : (
            <SeriesBlock series={series.data} />
          )}
        </Panel>
      </div>

      <div className="section row cols-1-1">
        <Panel
          title="Resting heart rate"
          note="Last 30 days, with the 30-day mean as a dashed reference."
          footer={
            monthByMetric.restingHeartRate.data ? (
              <Link className="panel-link" to="/trends/restingHeartRate?range=month">
                Open resting heart rate →
              </Link>
            ) : undefined
          }
        >
          {monthByMetric.restingHeartRate.isPending ? (
            <LoadingBlock rows={3} />
          ) : monthByMetric.restingHeartRate.data ? (
            <RestingHrBlock series={monthByMetric.restingHeartRate.data} />
          ) : (
            <ErrorBlock
              message={errorMessage(monthByMetric.restingHeartRate.error)}
              onRetry={() => void monthByMetric.restingHeartRate.refetch()}
            />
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
                  value={`${consistency.data.withinHalfHour} of ${consistency.data.windowNights}`}
                />
                <Stat label="Median bedtime" value={clockFromOffset(consistency.data.medianBedMinutes)} />
                <Stat label="Median wake-up" value={clockFromOffset(consistency.data.medianWakeMinutes)} />
              </div>
              <SleepWindowChart consistency={consistency.data} />
            </div>
          )}
        </Panel>
      </div>
    </>
  );
}

function SeriesBlock({ series }: { series: MetricSeries }) {
  const present = series.points.filter((point) => point.value !== null);
  if (present.length === 0) {
    if (series.metric === "stress") {
      return (
        <EmptyState title="Not available from this watch">
          This watch reports a stress file version the app does not parse, so no stress score is shown.
        </EmptyState>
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
      <div className="stat-row">
        <Stat label={isBar ? "Daily average" : "Average"} value={formatMetric(series.average, series.metric)} unit={unit} />
        <Stat
          label={series.best ? `Best ${series.bucket === "month" ? "month" : "day"}` : "Best"}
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
        <Stat label="7-day mean" value={recent === null ? "—" : formatInt(recent)} unit="bpm" />
        <Stat
          label="Against the week before"
          value={delta === null ? "—" : `${delta > 0 ? "+" : ""}${formatDecimal(delta)}`}
          unit={delta === null ? undefined : "bpm"}
          sub={delta === null ? "No comparison" : delta > 0 ? "Higher is worse for this measure" : "Lower or level"}
        />
        <Stat label="Lowest day" value={series.best ? formatInt(series.best.value) : "—"} unit="bpm" />
      </div>
      <LineChart
        data={points.map((point) => ({
          key: point.date,
          label: formatDay(point.date).replace(/^[A-Za-z]{3} /, ""),
          value: point.value,
        }))}
        ariaLabel="Resting heart rate for the last 30 days"
        height={150}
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
