/**
 * Today: how the day has gone so far and whether the watch is up to date.
 *
 * The screen's question is answered by the day band — the watch's own per-minute record across
 * midnight to midnight — with the totals as a divided strip above it. The finding under the
 * band's title is computed from the same 30-day series the strip and Trends read.
 */

import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { weekdayAverage } from "../data/derive";
import {
  formatDay,
  formatDayLong,
  formatDistance,
  formatDuration,
  formatInt,
  formatMinutes,
  formatRelative,
  isoClock,
  isoDateOf,
  weekdayIndex,
} from "../data/format";
import type { DaySummary, WorkoutSummary } from "../data/types";
import { keys } from "../lib/keys";
import { DayBand } from "../components/charts/DayBand";
import { BarChart } from "../components/charts/BarChart";
import { WorkoutKindIcon } from "../components/WorkoutKindIcon";
import {
  EmptyState,
  ErrorBlock,
  Freshness,
  LoadingBlock,
  PageHeader,
  Panel,
  PanelLink,
  Pill,
  Stat,
} from "../components/ui";

export default function Today() {
  const { openSync, syncBusy, uploadBusy } = useAppActions();
  const today = isoDateOf(dataSource.now());
  const now = dataSource.now();

  const day = useQuery({ queryKey: keys.today(today), queryFn: () => dataSource.daySummary(today) });
  const monthSteps = useQuery({ queryKey: keys.series("steps", "month"), queryFn: () => dataSource.metricSeries("steps", "month") });
  const workouts = useQuery({ queryKey: keys.workouts, queryFn: () => dataSource.workouts() });

  if (day.isPending || monthSteps.isPending) {
    return <TodaySkeleton />;
  }

  if (day.isError) {
    return (
      <>
        <PageHeader title="Today" subtitle="The watch's activity record for today." />
        <ErrorBlock
          title="Today's activity could not be read"
          message={errorMessage(day.error)}
          onRetry={() => void day.refetch()}
        />
        <div className="section row cols-2-1">
          <Panel title="What to try">
            <div className="note-text">
              <p>
                The app reads one part of the day at a time and keeps the rest of the screen when one part fails.
                Open Diagnostics to see the last exchange, then connect the watch if the session has dropped.
              </p>
              <p style={{ marginTop: 8 }}>
                <Link className="link" to="/diagnostics">
                  Open diagnostics
                </Link>{" "}
                ·{" "}
                <Link className="link" to="/connect">
                  Connect a watch
                </Link>
              </p>
            </div>
          </Panel>
          <Panel title="What this screen needs" note="Three reads from the watch">
            <dl className="kv">
              <div className="kv-row">
                <dt>Activity</dt>
                <dd>The day's steps, heart rate and stress</dd>
              </div>
              <div className="kv-row">
                <dt>Sleep</dt>
                <dd>Last night's stages and score</dd>
              </div>
              <div className="kv-row">
                <dt>Workouts</dt>
                <dd>The sessions recorded today</dd>
              </div>
            </dl>
          </Panel>
        </div>
      </>
    );
  }

  const summary = day.data;
  const sleep = summary.sleep;
  // The backend sends the most recent real night when today has none; keep its own date visible so
  // months-old sleep is not read as last night's.
  const sleepIsToday = sleep?.date === today;
  const stress = summary.stress;
  const empty = summary.steps === 0 && summary.hourly.length === 0;
  const usualSunday =
    monthSteps.data && !monthSteps.isError
      ? weekdayAverage(monthSteps.data, weekdayIndex(today), today)
      : null;
  const difference = usualSunday === null ? null : summary.steps - usualSunday;
  const weekdayName = formatDayLong(today).split(" ")[0];

  const todaysWorkout: WorkoutSummary | null =
    workouts.data?.find((workout) => isoDateOf(workout.start) === today) ?? null;
  const workoutSpan = todaysWorkout
    ? {
        startHour: Number(isoClock(todaysWorkout.start).slice(0, 2)),
        endHour:
          Number(isoClock(todaysWorkout.start).slice(0, 2)) + Math.ceil(todaysWorkout.durationSeconds / 3600),
        label: `${todaysWorkout.kindLabel} · ${todaysWorkout.distanceMeters > 0 ? `${(todaysWorkout.distanceMeters / 1000).toFixed(2)} km` : formatDuration(todaysWorkout.durationSeconds)}`,
      }
    : null;

  const finding =
    difference === null
      ? empty
        ? "No activity records for today yet."
        : "No other ${weekdayName} in the last 30 days to compare against."
      : difference === 0
        ? `Exactly a usual ${weekdayName}: ${formatInt(summary.steps)} steps so far.`
        : `${formatInt(summary.steps)} steps so far, ${formatInt(Math.abs(difference))} ${difference > 0 ? "ahead of" : "behind"} a usual ${weekdayName} (${formatInt(usualSunday as number)}).`;

  const freshness = summary.lastSyncAt ? `Synced ${formatRelative(summary.lastSyncAt, now)}` : "Never synced";

  return (
    <>
      <PageHeader
        title="Today"
        subtitle={
          <>
            {formatDayLong(today)}
            {summary.batteryPercent !== null ? ` · battery ${summary.batteryPercent}%` : ""}
            {sleep
              ? ` · ${formatMinutes(sleep.asleepMinutes)} asleep${sleepIsToday ? "" : ` (${formatDay(sleep.date)})`}`
              : " · no sleep record"}
          </>
        }
        freshness={<Freshness label={freshness} onRefresh={() => openSync()} disabled={syncBusy || uploadBusy} />}
        actions={
          <Link className="btn" to="/trends">
            Open trends
          </Link>
        }
      />

      <section aria-label="Today's totals" className="kpi-strip">
        <Kpi
          to="/trends/steps"
          label="Steps"
          value={formatInt(summary.steps)}
          unit="steps"
          sub={
            summary.steps === 0
              ? "No steps recorded yet"
              : summary.steps >= summary.stepsGoal
                ? `Goal reached · ${formatInt(summary.steps - summary.stepsGoal)} over`
                : `${formatInt(summary.stepsGoal - summary.steps)} to the 10,000 goal`
          }
        />
        <Kpi
          to="/trends/calories"
          label="Calories"
          value={formatInt(summary.kcal)}
          unit="kcal"
          sub={`${formatDistance(summary.distanceMeters)} walked`}
        />
        <Kpi
          to="/trends/heartRate"
          label="Heart rate"
          value={empty || summary.heartRate.avg === null ? "—" : formatInt(summary.heartRate.avg)}
          unit={empty || summary.heartRate.avg === null ? undefined : "bpm"}
          sub={
            empty || summary.heartRate.avg === null
              ? "No readings"
              : `${summary.heartRate.min ?? "—"}–${summary.heartRate.max ?? "—"} · resting ${summary.heartRate.resting ?? "—"}`
          }
        />
        <Kpi
          to="/trends/stress"
          label="Stress"
          value={stress === null || empty ? "—" : formatInt(stress.avg)}
          unit={stress === null || empty ? undefined : "/ 100"}
          sub={
            stress === null
              ? "Not available from this watch"
              : empty
                ? "No readings"
                : `${stress.level} · peak ${stress.max}`
          }
        />
        <Kpi
          to="/trends/spo2"
          label="Blood oxygen"
          value={empty || summary.spo2.avg === null ? "—" : formatInt(summary.spo2.avg)}
          unit={empty || summary.spo2.avg === null ? undefined : "%"}
          sub={
            empty || summary.spo2.avg === null
              ? "No readings"
              : `min ${summary.spo2.min ?? "—"}% · latest ${summary.spo2.latest ?? "—"}%`
          }
        />
        <Kpi
          to={sleep ? `/sleep/${sleep.date}` : "/sleep"}
          label="Sleep score"
          value={sleep?.score !== null && sleep?.score !== undefined ? formatInt(sleep.score) : "—"}
          unit={sleep?.score !== null && sleep?.score !== undefined ? "/ 100" : undefined}
          sub={
            sleep
              ? sleep.score === null
                ? `${formatMinutes(sleep.asleepMinutes)} · times only`
                : `${sleepIsToday ? "" : `${formatDay(sleep.date)} · `}${formatMinutes(sleep.asleepMinutes)} asleep · ${sleep.efficiency}% efficiency`
              : "No night recorded"
          }
        />
      </section>

      <div className="section row cols-2-1">
        <Panel
          className="dayband-panel"
          title="Through the day"
          note={finding}
          actions={<span className="panel-note">Minute by minute</span>}
          footer={
            <>
              <span>{workoutSpan ? "One workout marked in the band" : "No workout today"}</span>
              <PanelLink to="/trends/steps">Steps for the month →</PanelLink>
            </>
          }
        >
          {empty ? (
            <EmptyState
              title="Nothing recorded for today yet"
              action={
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => openSync()}
                  disabled={syncBusy || uploadBusy}
                >
                  Sync the watch
                </button>
              }
            >
              The watch stores per-minute steps, heart rate and stress. Connect it and sync, and the day appears
              here.
            </EmptyState>
          ) : (
            <>
              <DayBand hourly={summary.hourly} workout={workoutSpan} />
              <div className="stat-row" style={{ marginTop: 16 }}>
                <Stat label="Distance" value={formatDistance(summary.distanceMeters)} />
                <Stat label="Active minutes" value={formatInt(summary.activeMinutes)} />
                <Stat
                  label="Peak heart rate"
                  value={summary.heartRate.max === null ? "—" : formatInt(summary.heartRate.max)}
                  unit={summary.heartRate.max === null ? undefined : "bpm"}
                />
                <Stat
                  label="Workouts"
                  value={workouts.data ? String(workouts.data.filter((entry) => isoDateOf(entry.start) === today).length) : "—"}
                  unit="today"
                />
              </div>
            </>
          )}
        </Panel>

        <Panel
          title={sleep ? (sleepIsToday ? "Sleep, last night" : `Sleep, ${formatDay(sleep.date)}`) : "Sleep, last night"}
          actions={sleep ? <Pill tone="accent">{sleep.efficiency !== null ? `${sleep.efficiency}%` : "basic"}</Pill> : undefined}
          footer={sleep ? <PanelLink to={`/sleep/${sleep.date}`}>Open the night →</PanelLink> : undefined}
        >
          {sleep ? (
            <SleepMini summary={summary} />
          ) : (
            <EmptyState title="No night recorded">The watch has no sleep record for this date.</EmptyState>
          )}
        </Panel>

        <Panel title="What these reads cover" note="Limits that show in the numbers">
          <dl className="coverage">
            <div>
              <dt>Activity</dt>
              <dd>Steps, heart rate and blood oxygen</dd>
            </div>
            <div>
              <dt>Stress</dt>
              <dd>Recorded during the day; some versions cannot be read</dd>
            </div>
            <div>
              <dt>Sleep</dt>
              <dd>Detailed nights come from the watch&rsquo;s files area</dd>
            </div>
            <div>
              <dt>Not measured</dt>
              <dd>Skin temperature and ECG</dd>
            </div>
          </dl>
        </Panel>
      </div>

      <div className="section row cols-2-1">
        <Panel
          title="Recent workouts"
          note="From the watch's records"
          footer={<PanelLink to="/workouts">All workouts →</PanelLink>}
        >
          {workouts.isError ? (
            <ErrorBlock message={errorMessage(workouts.error)} onRetry={() => void workouts.refetch()} />
          ) : workouts.data && workouts.data.length > 0 ? (
            <RecentWorkouts workouts={workouts.data.slice(0, 3)} />
          ) : (
            <EmptyState title="No workouts in the window">The watch has no workouts in the last 30 days.</EmptyState>
          )}
        </Panel>

        <Panel
          title="This week"
          note={
            monthSteps.data?.best
              ? `Best day in the month: ${formatInt(monthSteps.data.best.value)} steps`
              : undefined
          }
          footer={<PanelLink to="/trends/steps">All trends →</PanelLink>}
        >
          {monthSteps.isError ? (
            <ErrorBlock message={errorMessage(monthSteps.error)} onRetry={() => void monthSteps.refetch()} />
          ) : (
            <WeekBars />
          )}
        </Panel>
      </div>
    </>
  );
}

function Kpi({
  to,
  label,
  value,
  unit,
  sub,
}: {
  to: string;
  label: string;
  value: string;
  unit?: string;
  sub: string;
}) {
  return (
    <Link className="kpi" to={to}>
      <span className="kpi-label">{label}</span>
      <span className="kpi-value">
        {value}
        {unit ? <span className="unit">{unit}</span> : null}
      </span>
      <span className="kpi-sub">{sub}</span>
    </Link>
  );
}

function SleepMini({ summary }: { summary: DaySummary }) {
  const sleep = summary.sleep;
  if (!sleep) return null;
  const efficiency = sleep.efficiency;
  return (
    <div className="stack-sm">
      <div className="inline" style={{ gap: 20 }}>
        <Stat label="Score" value={sleep.score === null ? "—" : formatInt(sleep.score)} unit={sleep.score === null ? undefined : "/ 100"} />
        <Stat label="Asleep" value={formatMinutes(sleep.asleepMinutes)} />
        <Stat label="Efficiency" value={efficiency === null ? "—" : `${efficiency}%`} />
      </div>
      <div className="small muted">
        {isoClock(sleep.bedTime)} → {isoClock(sleep.wakeTime)}
        {sleep.score === null ? " · times only, so no score" : " · recorded by the watch"}
      </div>
    </div>
  );
}

function WeekBars() {
  const today = isoDateOf(dataSource.now());
  const week = useQuery({ queryKey: keys.series("steps", "week"), queryFn: () => dataSource.metricSeries("steps", "week") });
  if (week.isPending) return <LoadingBlock rows={3} label="Loading this week's steps" />;
  if (week.isError) return <ErrorBlock message={errorMessage(week.error)} onRetry={() => void week.refetch()} />;
  const series = week.data;
  if (series.points.every((point) => point.value === null)) {
    return <EmptyState title="No steps in the last seven days">The activity records did not cover this week.</EmptyState>;
  }
  const data = series.points.map((point) => {
    const date = new Date(`${point.date}T00:00:00Z`);
    const label = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"][date.getUTCDay()];
    return {
      key: point.date,
      label,
      value: point.value,
      detail: point.value === null ? undefined : point.date === today ? "today so far" : undefined,
    };
  });
  return (
    <BarChart
      data={data}
      ariaLabel="Steps for the last seven days"
      height={132}
      unit="steps"
      goal={{ value: 10_000, label: "10,000" }}
      highlightKey={today}
      formatValue={(value) => formatInt(value)}
    />
  );
}

function RecentWorkouts({ workouts }: { workouts: WorkoutSummary[] }) {
  return (
    <div className="list">
      {workouts.map((workout) => (
        <Link key={workout.id} className="list-row link-row" to={`/workouts/${workout.id}`}>
          <div className="grow">
            <div className="list-title workout-kind">
              <WorkoutKindIcon kind={workout.kind} />
              {workout.kindLabel}
            </div>
            <div className="list-sub">
              {formatDayLong(isoDateOf(workout.start)).split(" ").slice(0, 3).join(" ")} ·{" "}
              {isoClock(workout.start)}
            </div>
          </div>
          <div className="num muted small">{workout.distanceMeters > 0 ? `${(workout.distanceMeters / 1000).toFixed(2)} km` : "—"}</div>
          <div className="num small" style={{ minWidth: 52, textAlign: "right" }}>
            {formatDuration(workout.durationSeconds)}
          </div>
        </Link>
      ))}
    </div>
  );
}

function TodaySkeleton() {
  return (
    <>
      <PageHeader title="Today" subtitle="Reading the watch's activity, sleep and workouts." />
      <p className="note-text" style={{ marginBottom: 12 }} aria-live="polite">
        Reading today's activity, sleep and workouts from the watch…
      </p>
      <div className="kpi-strip" aria-busy="true" aria-label="Loading today's totals">
        {Array.from({ length: 6 }, (_, index) => (
          <div className="kpi" key={index}>
            <div className="skeleton skeleton-line" style={{ width: "56%" }} />
            <div className="skeleton skeleton-value" style={{ width: "72%" }} />
            <div className="skeleton skeleton-line" style={{ width: "88%" }} />
          </div>
        ))}
      </div>
      <div className="section row cols-2-1">
        <Panel title="Through the day">
          <div className="skeleton" style={{ height: 214 }} />
        </Panel>
        <div className="stack">
          <Panel title="Sleep, last night">
            <LoadingBlock rows={2} />
          </Panel>
          <Panel title="This week">
            <LoadingBlock rows={3} />
          </Panel>
        </div>
      </div>
    </>
  );
}
