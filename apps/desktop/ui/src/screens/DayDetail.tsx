/**
 * Day details: one calendar day at minute resolution.
 *
 * The charts share a 00:00–24:00 axis, a uPlot cursor and one x zoom, so a crosshair or a drag
 * selection on one chart is true for every chart. The screen only reads the stored day (the same
 * `day_detail` command as Today's summary); it never opens a connection. A metric with no rows
 * keeps its toggle chip and says "No data" instead of drawing a zero line.
 */

import { useQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useState } from "react";
import { Link, useSearchParams } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import {
  formatDay,
  formatDayLong,
  formatDistance,
  formatInt,
  formatMinutes,
} from "../data/format";
import type { DayDetail as DayDetailData } from "../data/types";
import { DayChart } from "../components/charts/DayChart";
import type { DayChartRun, DayChartSeries } from "../components/charts/DayChart";
import { IconArrowLeft, IconArrowRight } from "../components/icons";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  Pill,
} from "../components/ui";
import {
  cumulativeValues,
  DAY_DETAIL_LABELS,
  formatMinute,
  metricAt,
  minuteOfDay,
  minuteValues,
  readDetailVisibility,
  sleepAt,
  sleepStageRuns,
  stressAt,
  stressRuns,
  tableRows,
  valueAt,
  workoutRuns,
  writeDetailVisibility,
  type DayDetailMetric,
} from "../lib/day-detail";
import { dataScopeKey } from "../lib/data-scope";
import { keys } from "../lib/keys";
import {
  dayDetailHref,
  dayHref,
  isCalendarDate,
  nextDay,
  previousDay,
  selectDay,
} from "../lib/today-date";

const CHART_ORDER: DayDetailMetric[] = [
  "heartRate",
  "steps",
  "calories",
  "distance",
  "stress",
  "spo2",
  "sleep",
];

// Stable empty props: a fresh `[]` each render would make DayChart rebuild its uPlot instance
// on every cursor move.
const NO_RUNS: DayChartRun[] = [];
const NO_STAGE_ROWS: string[] = [];

interface DayModel {
  detail: DayDetailData;
  heart: (number | null)[];
  resting: (number | null)[];
  steps: (number | null)[];
  cumulative: (number | null)[];
  kcal: (number | null)[];
  distance: (number | null)[];
  spo2: (number | null)[];
  stress: ReturnType<typeof stressRuns>;
  sleep: ReturnType<typeof sleepStageRuns>;
  sleepRows: string[];
  workouts: ReturnType<typeof workoutRuns>;
  has: Record<DayDetailMetric, boolean>;
}

function hasValue(values: (number | null)[]): boolean {
  return values.some((value) => value !== null);
}

function buildModel(detail: DayDetailData): DayModel {
  const heart = minuteValues(detail, "heartRate");
  const resting = minuteValues(detail, "restingHeartRate");
  const steps = minuteValues(detail, "steps");
  const kcal = minuteValues(detail, "kcal");
  const distance = minuteValues(detail, "distanceMeters");
  const spo2 = minuteValues(detail, "spo2");
  const stress = stressRuns(detail);
  const sleep = sleepStageRuns(detail);
  const sleepRows = [...new Set(sleep.map((run) => run.label))];
  return {
    detail,
    heart,
    resting,
    steps,
    cumulative: cumulativeValues(steps),
    kcal,
    distance,
    spo2,
    stress,
    sleep,
    sleepRows,
    workouts: workoutRuns(detail),
    has: {
      heartRate: hasValue(heart) || hasValue(resting),
      steps: hasValue(steps),
      calories: hasValue(kcal),
      distance: hasValue(distance),
      stress: stress.length > 0,
      spo2: hasValue(spo2),
      sleep: sleep.length > 0,
    },
  };
}

export default function DayDetail() {
  const { scope } = useAppActions();
  const scopeKey = scope ? dataScopeKey(scope) : undefined;
  const today = isoDateOfNow();
  const [search, setSearch] = useSearchParams();
  const selection = selectDay(search.get("date"), today);
  const selected = selection.date;
  const isToday = selected === today;

  const detail = useQuery({
    queryKey: keys.dayDetail(selected, scopeKey),
    queryFn: () => dataSource.dayDetail(selected),
  });

  // `?hide=` and `?cursor=` are screenshot states, like the mock's `?mock=` flags. The ordinary
  // path reads the saved choice and starts with no cursor.
  const [visible, setVisible] = useState(() => initialVisibility(search));
  const [cursorMinute, setCursorMinute] = useState<number | null>(() =>
    parseCursor(search.get("cursor")),
  );
  const [resetToken, setResetToken] = useState(0);

  useEffect(() => {
    writeDetailVisibility(visible);
  }, [visible]);

  // The whole chart model is memoised: a cursor move must not rebuild every uPlot instance.
  const model = useMemo(
    () => (detail.data ? buildModel(detail.data) : null),
    [detail.data],
  );
  const series = useMemo(() => {
    if (!model) return null;
    return {
      heartRate: [
        {
          key: "heart-rate",
          label: "Heart rate",
          values: model.heart,
          kind: "line",
          color: "var(--metric-heart)",
        } satisfies DayChartSeries,
        ...(hasValue(model.resting)
          ? [
              {
                key: "resting-heart-rate",
                label: "Resting",
                values: model.resting,
                kind: "line",
                color: "var(--faint)",
                dashed: true,
              } satisfies DayChartSeries,
            ]
          : []),
      ],
      steps: [
        {
          key: "steps",
          label: "Steps",
          values: model.steps,
          kind: "bars",
          color: "var(--chart-1)",
        } satisfies DayChartSeries,
        {
          key: "steps-total",
          label: "Running total",
          values: model.cumulative,
          kind: "line",
          color: "var(--chart-1-60)",
          connectGaps: true,
          scale: "y2",
        } satisfies DayChartSeries,
      ],
      calories: [
        {
          key: "calories",
          label: "Calories",
          values: model.kcal,
          kind: "bars",
          color: "var(--chart-1-60)",
        } satisfies DayChartSeries,
      ],
      distance: [
        {
          key: "distance",
          label: "Distance",
          values: model.distance,
          kind: "bars",
          color: "var(--chart-1-40)",
        } satisfies DayChartSeries,
      ],
      stress: [] as DayChartSeries[],
      spo2: [
        {
          key: "spo2",
          label: "SpO₂",
          values: model.spo2,
          kind: "points",
          color: "var(--chart-1)",
        } satisfies DayChartSeries,
      ],
      sleep: [] as DayChartSeries[],
    };
  }, [model]);

  const onCursor = useCallback((minute: number | null) => setCursorMinute(minute), []);
  const requestReset = useCallback(() => setResetToken((token) => token + 1), []);

  function chooseDay(value: string) {
    if (!isCalendarDate(value) || value > today) return;
    const next = new URLSearchParams(search);
    if (value === today) next.delete("date");
    else next.set("date", value);
    setSearch(next);
  }

  function toggleMetric(metric: DayDetailMetric) {
    setVisible((current) => ({ ...current, [metric]: !current[metric] }));
  }

  const previous = previousDay(selected);
  const later = nextDay(selected, today);

  const header = (
    <PageHeader
      title="Day details"
      subtitle={
        <>
          {formatDayLong(selected)}
          {selected.slice(0, 4) !== today.slice(0, 4) ? ` ${selected.slice(0, 4)}` : ""} · every
          stored minute, with the day's own gaps kept as gaps.
        </>
      }
      actions={
        <Link className="btn" to={dayHref(selected, today)}>
          Back to Today
        </Link>
      }
    />
  );

  const navigation = (
    <>
      <nav className="today-toolbar day-detail-toolbar" aria-label="Choose a day">
        <Link
          className="btn btn-sm"
          to={dayDetailHref(previous)}
          aria-label={`Previous day, ${formatDay(previous)}`}
        >
          <IconArrowLeft />
          Previous
        </Link>
        <label className="today-date-field">
          <span className="sr-only">Day</span>
          <input
            className="input"
            type="date"
            value={selected}
            max={today}
            aria-label="Day"
            onChange={(event) => chooseDay(event.target.value)}
          />
        </label>
        {later ? (
          <Link
            className="btn btn-sm"
            to={dayDetailHref(later)}
            aria-label={`Next day, ${formatDay(later)}`}
          >
            Next
            <IconArrowRight />
          </Link>
        ) : (
          <button type="button" className="btn btn-sm" disabled aria-label="Next day">
            Next
            <IconArrowRight />
          </button>
        )}
        {isToday ? (
          <Pill tone="accent">Today</Pill>
        ) : (
          <Link className="btn btn-sm" to="/">
            Today
          </Link>
        )}
        <span className="today-toolbar-note">
          Read from this Mac's stored history; nothing is synced by opening this screen.
        </span>
      </nav>
      {selection.problem ? (
        <div className="notice notice-warning today-date-notice" role="status">
          <div>
            {selection.problem === "future"
              ? `${search.get("date") ?? "That date"} is in the future, so today is shown instead.`
              : `${search.get("date") ?? "That value"} is not a calendar day, so today is shown instead.`}
          </div>
        </div>
      ) : null}
    </>
  );

  if (detail.isError) {
    return (
      <>
        {header}
        {navigation}
        <div className="section">
          <Panel title="The day could not be read">
            <ErrorBlock
              message={errorMessage(detail.error)}
              onRetry={() => void detail.refetch()}
            />
            <div className="note-text" style={{ marginTop: 12 }}>
              This screen reads the store saved on this Mac. Open{" "}
              <Link className="link" to="/diagnostics">
                Diagnostics
              </Link>{" "}
              to see the last exchange, or sync the watch for this day.
            </div>
          </Panel>
        </div>
      </>
    );
  }

  if (detail.isPending || !model || !series) {
    return (
      <>
        {header}
        {navigation}
        <DayDetailSkeleton />
      </>
    );
  }

  return (
    <>
      {header}
      {navigation}

      <section className="day-detail-controls" aria-label="Choose the measures to show">
        <div className="day-detail-chips">
          {CHART_ORDER.map((metric) => (
            <button
              key={metric}
              type="button"
              className="chip-toggle"
              aria-pressed={visible[metric]}
              aria-controls={`day-chart-${metric}`}
              onClick={() => toggleMetric(metric)}
            >
              <span className="chip-toggle-mark" aria-hidden>
                {visible[metric] ? "✓" : "○"}
              </span>
              {DAY_DETAIL_LABELS[metric]}
              {model.has[metric] ? null : <span className="chip-empty">No data</span>}
            </button>
          ))}
        </div>
        <div className="day-detail-hint small muted">
          Drag across a chart to zoom every chart; double-click to reset. A focused chart steps one
          minute with ← and →.
        </div>
      </section>

      <div className="day-detail-readout" aria-live="polite" aria-atomic="true">
        {cursorMinute === null ? (
          <span className="muted">
            Move across a chart, or focus one and use the arrow keys, to read a minute.
          </span>
        ) : (
          <>
            <strong className="day-detail-time">{formatMinute(cursorMinute)}</strong>
            {CHART_ORDER.filter((metric) => visible[metric]).map((metric) => (
              <span className="day-detail-value" key={metric}>
                <span className="day-detail-value-label">{DAY_DETAIL_LABELS[metric]}</span>
                {tooltipValue(model, metric, cursorMinute)}
              </span>
            ))}
          </>
        )}
      </div>

      {model.workouts.length > 0 ? (
        <div className="day-detail-workouts small muted">
          Shaded time: {model.workouts.map((workout) => workout.label).join(" · ")}
        </div>
      ) : (
        <div className="day-detail-workouts small muted">
          No workout is recorded on this day.
        </div>
      )}

      <div className="section day-detail-charts">
        {CHART_ORDER.filter((metric) => visible[metric]).map((metric) => (
          <MetricPanel
            key={metric}
            metric={metric}
            model={model}
            series={series[metric]}
            cursorMinute={cursorMinute}
            resetToken={resetToken}
            onCursor={onCursor}
            onRequestReset={requestReset}
          />
        ))}
      </div>
    </>
  );
}

function isoDateOfNow(): string {
  return dataSource.now().slice(0, 10);
}

/** The saved chip choice, optionally narrowed by a `?hide=steps,sleep` screenshot state. */
function initialVisibility(search: URLSearchParams): Record<DayDetailMetric, boolean> {
  const visible = readDetailVisibility();
  const hidden = search.get("hide");
  if (!hidden) return visible;
  const names = new Set(hidden.split(",").map((name) => name.trim()));
  for (const metric of CHART_ORDER) {
    if (names.has(metric)) visible[metric] = false;
  }
  return visible;
}

/** A `?cursor=HH:MM` screenshot state; malformed values leave the cursor unset. */
function parseCursor(raw: string | null): number | null {
  const match = /^(\d{1,2}):(\d{2})$/.exec(raw ?? "");
  if (!match) return null;
  const hour = Number(match[1]);
  const minute = Number(match[2]);
  if (hour > 23 || minute > 59) return null;
  return hour * 60 + minute;
}

function tooltipValue(model: DayModel, metric: DayDetailMetric, minute: number): string {
  if (metric === "heartRate") {
    const value = valueAt(model.heart, minute);
    const resting = valueAt(model.resting, minute);
    if (value === null && resting === null) return "No data";
    return `${value ?? "—"} bpm${resting !== null ? ` · resting ${resting}` : ""}`;
  }
  if (metric === "stress") {
    const interval = stressAt(model.detail, minute);
    if (!interval) return "No data";
    return `${formatMinute(interval.start)}–${formatMinute(interval.end)} · ${interval.score} / 100 · ${interval.level}`;
  }
  if (metric === "sleep") {
    return sleepAt(model.detail, minute) ?? "No data";
  }
  return metricAt(model.detail, metric, minute);
}

function MetricPanel({
  metric,
  model,
  series,
  cursorMinute,
  resetToken,
  onCursor,
  onRequestReset,
}: {
  metric: DayDetailMetric;
  model: DayModel;
  series: DayChartSeries[];
  cursorMinute: number | null;
  resetToken: number;
  onCursor: (minute: number | null) => void;
  onRequestReset: () => void;
}) {
  const label = DAY_DETAIL_LABELS[metric];
  const hasData = model.has[metric];
  const runs: DayChartRun[] =
    metric === "stress"
      ? model.stress
      : metric === "sleep"
        ? model.sleep
        : NO_RUNS;
  const stageRows = metric === "sleep" ? model.sleepRows : NO_STAGE_ROWS;
  return (
    <Panel
      className="day-detail-panel"
      title={label}
      note={chartNote(metric, model)}
      actions={<span className="panel-note">{chartSummary(metric, model)}</span>}
    >
      <div id={`day-chart-${metric}`}>
        {hasData ? (
          <DayChart
            series={series}
            ariaLabel={`${label} on ${formatDay(model.detail.date)}`}
            runs={runs}
            runMode={metric === "stress" ? "stress" : metric === "sleep" ? "stage" : undefined}
            stageRows={stageRows}
            workouts={model.workouts}
            formatY={(value) => axisLabel(metric, model, value)}
            formatY2={metric === "steps" ? (value) => formatInt(value) : undefined}
            cursorMinute={cursorMinute}
            resetToken={resetToken}
            onCursor={onCursor}
            onRequestReset={onRequestReset}
            tooltip={(minute) => tooltipValue(model, metric, minute)}
          />
        ) : (
          <div className="day-detail-nodata" role="status">
            <EmptyState title="No data">
              {metric === "sleep"
                ? "No sleep record covers this day."
                : `The stored day has no ${label.toLowerCase()} reading.`}
            </EmptyState>
          </div>
        )}
      </div>
      <ChartTable metric={metric} model={model} />
    </Panel>
  );
}

function axisLabel(metric: DayDetailMetric, model: DayModel, value: number): string {
  if (metric === "sleep") return model.sleepRows[Math.round(value)] ?? "";
  if (metric === "steps" || metric === "calories") return formatInt(value);
  if (metric === "distance") return formatDistance(value);
  if (metric === "spo2") return `${Math.round(value)}%`;
  return String(Math.round(value));
}

function chartNote(metric: DayDetailMetric, model: DayModel): string {
  if (!model.has[metric]) return "No data";
  if (metric === "heartRate") return "One line, resting rate dashed";
  if (metric === "steps") return "Bars per minute; line is the running total";
  if (metric === "stress") return "Intervals coloured low, normal and high";
  if (metric === "sleep") return "The night that woke on this morning";
  return "Every stored minute; missing minutes stay gaps";
}

function chartSummary(metric: DayDetailMetric, model: DayModel): string {
  const detail = model.detail;
  if (metric === "heartRate") {
    const values = model.heart.filter((value): value is number => value !== null);
    if (values.length === 0) return "No data";
    const resting = model.resting.filter((value): value is number => value !== null);
    const restingText =
      resting.length > 0
        ? ` · resting ${Math.round(resting.reduce((sum, value) => sum + value, 0) / resting.length)}`
        : "";
    return `${Math.min(...values)}–${Math.max(...values)} bpm${restingText}`;
  }
  if (metric === "steps") {
    const values = model.steps.filter((value): value is number => value !== null);
    if (values.length === 0) return "No data";
    return `${formatInt(values.reduce((sum, value) => sum + value, 0))} steps · ${values.length} minutes`;
  }
  if (metric === "calories") {
    const values = model.kcal.filter((value): value is number => value !== null);
    if (values.length === 0) return "No data";
    return `${formatInt(values.reduce((sum, value) => sum + value, 0))} kcal`;
  }
  if (metric === "distance") {
    const values = model.distance.filter((value): value is number => value !== null);
    if (values.length === 0) return "No data";
    return `${formatDistance(values.reduce((sum, value) => sum + value, 0))} · ${values.length} minutes`;
  }
  if (metric === "stress") {
    if (model.stress.length === 0) return "No data";
    const average = Math.round(
      model.stress.reduce((sum, run) => sum + run.score, 0) / model.stress.length,
    );
    return `${model.stress.length} intervals · avg ${average} / 100`;
  }
  if (metric === "spo2") {
    const values = model.spo2.filter((value): value is number => value !== null);
    if (values.length === 0) return "No data";
    return `${values.length} readings · min ${Math.min(...values)}%`;
  }
  if (!detail.sleep) return "No data";
  const score = detail.sleep.score === null ? "no score" : `${detail.sleep.score} / 100`;
  return `${score} · ${formatMinutes(detail.sleep.asleepMinutes)} asleep`;
}

function ChartTable({ metric, model }: { metric: DayDetailMetric; model: DayModel }) {
  const detail = model.detail;
  if (metric === "heartRate") {
    const rows = detail.minutes
      .map((minute) => ({
        minute: minute.ts,
        heart: minute.heartRate,
        resting: minute.restingHeartRate,
      }))
      .filter((row) => row.heart !== null || row.resting !== null);
    return (
      <ChartTableShell
        columns={["Time", "Heart rate", "Resting"]}
        rows={rows.map((row) => [
          formatMinute(minuteOfDay(row.minute, detail.date)),
          row.heart === null ? "—" : `${row.heart} bpm`,
          row.resting === null ? "—" : `${row.resting} bpm`,
        ])}
        empty={rows.length === 0}
      />
    );
  }
  if (metric === "stress") {
    return (
      <ChartTableShell
        columns={["From", "To", "Score", "Band"]}
        rows={model.stress.map((run) => [
          formatMinute(run.start),
          formatMinute(run.end),
          `${run.score} / 100`,
          run.level,
        ])}
        empty={model.stress.length === 0}
      />
    );
  }
  if (metric === "sleep") {
    return (
      <ChartTableShell
        columns={["Stage", "From", "To"]}
        rows={model.sleep.map((run) => [
          run.label,
          formatMinute(run.start),
          formatMinute(run.end),
        ])}
        empty={model.sleep.length === 0}
      />
    );
  }
  const measure =
    metric === "steps"
      ? "steps"
      : metric === "calories"
        ? "kcal"
        : metric === "distance"
          ? "distanceMeters"
          : "spo2";
  const unit = metric === "steps" ? "steps" : metric === "calories" ? "kcal" : metric === "distance" ? "m" : "%";
  const rows = tableRows(detail, measure);
  return (
    <ChartTableShell
      columns={["Time", unit]}
      rows={rows.map((row) => [formatMinute(row.minute), formatInt(row.value)])}
      empty={rows.length === 0}
    />
  );
}

function ChartTableShell({
  columns,
  rows,
  empty,
}: {
  columns: string[];
  rows: (string | number)[][];
  empty: boolean;
}) {
  return (
    <details className="day-chart-table">
      <summary>Show table</summary>
      {empty ? (
        <p className="small muted">No points are stored for this measure.</p>
      ) : (
        <div className="day-chart-table-scroll">
          <table>
            <thead>
              <tr>
                {columns.map((column) => (
                  <th key={column} scope="col">
                    {column}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {rows.map((row, index) => (
                <tr key={index}>
                  {row.map((cell, cellIndex) => (
                    <td key={cellIndex}>{cell}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </details>
  );
}

function DayDetailSkeleton() {
  return (
    <>
      <div className="section day-detail-charts" aria-busy="true" aria-label="Loading the day details">
        <Panel title="Heart rate">
          <LoadingBlock rows={2} />
        </Panel>
        <Panel title="Steps">
          <LoadingBlock rows={2} />
        </Panel>
        <Panel title="Stress">
          <LoadingBlock rows={2} />
        </Panel>
      </div>
    </>
  );
}

