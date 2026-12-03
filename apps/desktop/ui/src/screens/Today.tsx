/**
 * Today: the selected day's activity, sleep, workouts and seven-day steps.
 *
 * Today is the undated route; `?date=YYYY-MM-DD` opens a past day without leaving the screen. All
 * reads are local store reads (the same `day_summary` and `daily_metrics` commands Trends uses);
 * nothing here opens a connection or starts a sync. The day band is the day's own per-minute
 * record, and the three lower blocks answer "how did I sleep", "what did I do" and "how does this
 * week compare" in that order on narrow screens.
 */

import { useQuery } from "@tanstack/react-query";
import type { UseQueryResult } from "@tanstack/react-query";
import { Link, useSearchParams } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { aggregateMetric, metricWindow, weekdayAverage } from "../data/derive";
import type { DayMetric } from "../data/derive";
import {
  addDays,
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
import type {
  DaySummary,
  MetricSeries,
  SleepNightSummary,
  WorkoutSummary,
} from "../data/types";
import { keys } from "../lib/keys";
import { dataScopeKey } from "../lib/data-scope";
import {
  dayDetailHref,
  dayHref,
  isCalendarDate,
  nextDay,
  previousDay,
  selectDay,
} from "../lib/today-date";
import { BarChart } from "../components/charts/BarChart";
import { DayBand } from "../components/charts/DayBand";
import type { DayBandWorkout } from "../components/charts/DayBand";
import { WorkoutKindIcon } from "../components/WorkoutKindIcon";
import { IconArrowLeft, IconArrowRight } from "../components/icons";
import { areaStyle } from "../components/areas";
import { sportColor, type AreaKey } from "../lib/palette";
import {
  EmptyState,
  ErrorBlock,
  Freshness,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  PanelLink,
  Pill,
  Stat,
} from "../components/ui";

const WEEKDAY_INITIALS = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

export default function Today() {
  const { openSync, syncBusy, uploadBusy, scope } = useAppActions();
  const scopeKey = scope ? dataScopeKey(scope) : undefined;
  const now = dataSource.now();
  const today = isoDateOf(now);
  const [search, setSearch] = useSearchParams();
  const selection = selectDay(search.get("date"), today);
  const selected = selection.date;
  const isToday = selected === today;

  const day = useQuery({
    queryKey: keys.today(selected, scopeKey),
    queryFn: () => dataSource.daySummary(selected),
  });
  // One raw read answers both the 30-day weekday comparison and the seven-day chart ending on the
  // selected day. It is a watch-data key, so the shared refresh path invalidates it after a sync.
  const history = useQuery({
    queryKey: keys.dailyMetrics(addDays(selected, -29), selected, scopeKey),
    queryFn: () => dataSource.dailyMetrics(addDays(selected, -29), selected),
  });
  const workouts = useQuery({
    queryKey: keys.workouts(scopeKey),
    queryFn: () => dataSource.workouts(),
  });
  function chooseDay(value: string) {
    if (!isCalendarDate(value) || value > today) return;
    const next = new URLSearchParams(search);
    if (value === today) next.delete("date");
    else next.set("date", value);
    setSearch(next);
  }

  const loading = day.isPending;
  const title = isToday
    ? "Today"
    : selected.slice(0, 4) === today.slice(0, 4)
      ? formatDayLong(selected)
      : `${formatDayLong(selected)} ${selected.slice(0, 4)}`;
  const subtitle = (() => {
    if (day.isError) {
      return isToday
        ? "Today's saved activity could not be read on this computer."
        : `The saved history for ${formatDayLong(selected)} could not be read on this computer.`;
    }
    if (loading) {
      return isToday
        ? "Reading today's activity, sleep and workouts saved on this computer."
        : `Reading ${formatDayLong(selected)} from the history saved on this computer.`;
    }
    const summary = day.data;
    const sleep = summary.sleep;
    if (isToday) {
      return (
        <>
          {formatDayLong(today)}
          {summary.batteryPercent !== null ? ` · battery ${summary.batteryPercent}%` : ""}
          {sleep
            ? ` · ${formatMinutes(sleep.asleepMinutes)} asleep${sleep.date === today ? "" : ` (${formatDay(sleep.date)})`}`
            : " · no sleep record"}
        </>
      );
    }
    return (
      <>
        A past day saved on this computer
        {sleep
          ? ` · ${formatMinutes(sleep.asleepMinutes)} asleep${sleep.date === selected ? "" : ` (${formatDay(sleep.date)})`}`
          : " · no sleep record"}
        .
      </>
    );
  })();

  const header = (
    <PageHeader
      title={title}
      subtitle={subtitle}
      freshness={<Freshness label={freshnessLabel(day, now)} onRefresh={() => openSync()} disabled={syncBusy || uploadBusy} />}
      actions={
        <Link className="btn" to="/trends">
          Open trends
        </Link>
      }
    />
  );
  const navigation = (
    <DayNavigation
      today={today}
      selected={selected}
      problem={selection.problem}
      requested={search.get("date")}
      onChoose={chooseDay}
    />
  );

  if (day.isError) {
    return (
      <>
        {header}
        {navigation}
        <div className="section today-layout">
          <Panel
            className="today-main dayband-panel"
            title="Through the day"
            footer={<PanelLink to={dayDetailHref(selected)}>Day details →</PanelLink>}
          >
            <ErrorBlock
              title={
                isToday
                  ? "Today's saved activity could not be read"
                  : "This day's saved history could not be read"
              }
              message={errorMessage(day.error)}
              onRetry={() => void day.refetch()}
            />
            <div className="note-text" style={{ marginTop: 12 }}>
              The screen reads the store saved on this computer. Open{" "}
              <Link className="link" to="/diagnostics">
                Diagnostics
              </Link>{" "}
              to see the last exchange, or{" "}
              <Link className="link" to="/connect">
                connect a watch
              </Link>{" "}
              and sync if this day has not been read yet.
            </div>
          </Panel>
          <Panel className="today-sleep" title="Sleep">
            <EmptyState title="Sleep was not read">
              Sleep comes with the same day summary that failed above, so no night is shown.
            </EmptyState>
          </Panel>
          <WorkoutsPanel
            workouts={workouts}
            selected={selected}
            isToday={isToday}
            onSync={() => openSync()}
            syncBusy={syncBusy || uploadBusy}
          />
          <WeekPanel
            history={history}
            selected={selected}
            isToday={isToday}
            onSelectDay={chooseDay}
          />
        </div>
      </>
    );
  }

  if (loading) {
    return (
      <>
        {header}
        {navigation}
        <TodaySkeleton isToday={isToday} />
      </>
    );
  }

  const summary = day.data;
  const sleep = summary.sleep;
  const coverage = readingCoverage(summary);
  const empty = !coverage.any;
  const month = monthSeries(history.data);
  const usual = month ? weekdayAverage(month, weekdayIndex(selected), selected) : null;
  const difference = usual === null ? null : summary.steps - usual;
  const weekdayName = formatDayLong(selected).split(" ")[0];
  const finding = findingText({
    isToday,
    weekdayName,
    steps: summary.steps,
    stepsRecorded: coverage.steps,
    empty,
    historyPending: history.isPending,
    historyFailed: history.isError,
    usual,
    difference,
  });
  const dayWorkouts = workoutsFor(workouts.data, selected);
  const workoutSpans = workoutSpansFor(dayWorkouts);

  return (
    <>
      {header}
      {navigation}

      <section
        aria-label={isToday ? "Today's totals" : `${formatDay(selected)} totals`}
        className="kpi-strip"
      >
        <Kpi
          to="/trends/steps"
          label="Steps"
          value={coverage.steps ? formatInt(summary.steps) : "—"}
          unit={coverage.steps ? "steps" : undefined}
          sub={stepsSub(summary.steps, summary.stepsGoal, coverage.steps, isToday)}
          area="activity"
          progress={coverage.steps ? summary.steps / summary.stepsGoal : null}
        />
        <Kpi
          to="/trends/calories"
          label="Calories"
          value={coverage.kcal ? formatInt(summary.kcal) : "—"}
          unit={coverage.kcal ? "kcal" : undefined}
          sub={coverage.kcal ? `${formatDistance(summary.distanceMeters)} walked` : "No data"}
          area="calories"
        />
        <Kpi
          to="/trends/heartRate"
          label="Heart rate"
          value={summary.heartRate.avg === null ? "—" : formatInt(summary.heartRate.avg)}
          unit={summary.heartRate.avg === null ? undefined : "bpm"}
          area="heart"
          sub={
            summary.heartRate.avg === null
              ? "No data"
              : `${summary.heartRate.min ?? "—"}–${summary.heartRate.max ?? "—"} · resting ${summary.heartRate.resting ?? "—"}`
          }
        />
        <Kpi
          to="/trends/stress"
          label="Stress"
          value={summary.stress === null ? "—" : formatInt(summary.stress.avg)}
          unit={summary.stress === null ? undefined : "/ 100"}
          area="stress"
          sub={
            summary.stress === null
              ? empty
                ? "No data"
                : "Not available from this watch"
              : `${summary.stress.level} · peak ${summary.stress.max}`
          }
        />
        <Kpi
          to="/trends/spo2"
          label="Blood oxygen"
          value={summary.spo2.avg === null ? "—" : formatInt(summary.spo2.avg)}
          unit={summary.spo2.avg === null ? undefined : "%"}
          area="spo2"
          sub={
            summary.spo2.avg === null
              ? "No data"
              : `min ${summary.spo2.min ?? "—"}% · latest ${summary.spo2.latest ?? "—"}%`
          }
        />
        <Kpi
          to={sleep ? `/sleep/${sleep.date}` : "/sleep"}
          label="Sleep score"
          value={sleep?.score !== null && sleep?.score !== undefined ? formatInt(sleep.score) : "—"}
          unit={sleep?.score !== null && sleep?.score !== undefined ? "/ 100" : undefined}
          area="sleep"
          sub={
            sleep
              ? sleep.score === null
                ? `${formatMinutes(sleep.asleepMinutes)} · times only`
                : `${sleep.date === selected ? "" : `${formatDay(sleep.date)} · `}${formatMinutes(sleep.asleepMinutes)} asleep · ${sleep.efficiency}% efficiency`
              : isToday
                ? "No night recorded"
                : "No night on this date"
          }
        />
      </section>

      <div className="section today-layout">
        <Panel
          className="today-main dayband-panel"
          title="Through the day"
          note={finding}
          actions={<span className="panel-note">Hour by hour</span>}
          footer={
            <>
              <span>
                {workoutSpans.length === 0
                  ? isToday
                    ? "No workout today"
                    : "No workout that day"
                  : `${workoutSpans.length} ${workoutSpans.length === 1 ? "workout" : "workouts"} marked in the band`}
              </span>
              <PanelLink to={dayDetailHref(selected)}>Day details →</PanelLink>
            </>
          }
        >
          {empty ? (
            <EmptyState
              title={isToday ? "Nothing recorded for today yet" : "Nothing recorded for this day"}
              action={
                isToday ? (
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => openSync()}
                    disabled={syncBusy || uploadBusy}
                  >
                    Sync the watch
                  </button>
                ) : undefined
              }
            >
              {isToday
                ? "No activity is saved for today yet. Connect the watch and sync, and the day appears here."
                : "No activity is saved on this computer for this date. A sync reads the last few days; older days come from the history already saved here."}
            </EmptyState>
          ) : (
            <>
              <DayBand
                hourly={summary.hourly}
                workouts={workoutSpans}
                stepsRecorded={coverage.steps}
                isToday={isToday}
              />
              <div className="stat-row" style={{ marginTop: 16 }}>
                <Stat
                  label="Distance"
                  area="activity"
                  value={coverage.distanceMeters ? formatDistance(summary.distanceMeters) : "—"}
                />
                <Stat
                  label="Active minutes"
                  area="activity"
                  value={coverage.steps ? formatInt(summary.activeMinutes) : "—"}
                />
                <Stat
                  label="Peak heart rate"
                  area="heart"
                  value={summary.heartRate.max === null ? "—" : formatInt(summary.heartRate.max)}
                  unit={summary.heartRate.max === null ? undefined : "bpm"}
                />
                <Stat
                  label="Workouts"
                  area="workouts"
                  value={workouts.data ? String(dayWorkouts.length) : "—"}
                  unit={isToday ? "today" : "that day"}
                />
              </div>
            </>
          )}
        </Panel>

        <SleepPanel sleep={sleep} selected={selected} today={today} />

        <WorkoutsPanel
          workouts={workouts}
          selected={selected}
          isToday={isToday}
          onSync={() => openSync()}
          syncBusy={syncBusy || uploadBusy}
        />

        <WeekPanel history={history} selected={selected} isToday={isToday} onSelectDay={chooseDay} />
      </div>
    </>
  );
}

function freshnessLabel(day: UseQueryResult<DaySummary>, now: string): string {
  if (day.isPending) return "Reading the stored record";
  if (day.isError || !day.data) return "The stored record could not be read";
  return day.data.lastSyncAt ? `Synced ${formatRelative(day.data.lastSyncAt, now)}` : "Never synced";
}

interface ReadingCoverage {
  steps: boolean;
  kcal: boolean;
  distanceMeters: boolean;
  /** At least one activity or health measure exists for this day. */
  any: boolean;
}

/**
 * Per-metric presence for the selected day.
 *
 * The Rust DTO now carries each sum's own flag, so a recorded zero stays a reading and a metric
 * with no row stays missing. Health may make a day non-empty, but it never sets a step flag.
 */
function readingCoverage(summary: DaySummary): ReadingCoverage {
  const steps = summary.stepsRecorded;
  const kcal = summary.kcalRecorded;
  const distanceMeters = summary.distanceRecorded;
  const health =
    summary.heartRate.avg !== null ||
    summary.stress !== null ||
    summary.spo2.avg !== null ||
    summary.hourly.some(
      (hour) => hour.heartRate !== null || hour.stress !== null || hour.spo2 !== null,
    );
  return { steps, kcal, distanceMeters, any: steps || kcal || distanceMeters || health };
}

function monthSeries(days: DayMetric[] | undefined): MetricSeries | null {
  return days && days.length > 0 ? aggregateMetric(days, "steps", "month") : null;
}

function stepsSub(steps: number, goal: number, recorded: boolean, isToday: boolean): string {
  if (!recorded) return "No data";
  if (steps === 0) return isToday ? "0 steps so far" : "Recorded 0 steps that day";
  if (steps >= goal) return `Goal reached · ${formatInt(steps - goal)} over`;
  return `${formatInt(goal - steps)} ${isToday ? "to" : "short of"} the 10,000 goal`;
}

function findingText({
  isToday,
  weekdayName,
  steps,
  stepsRecorded,
  empty,
  historyPending,
  historyFailed,
  usual,
  difference,
}: {
  isToday: boolean;
  weekdayName: string;
  steps: number;
  stepsRecorded: boolean;
  empty: boolean;
  historyPending: boolean;
  historyFailed: boolean;
  usual: number | null;
  difference: number | null;
}): string {
  if (empty) {
    return isToday ? "No activity saved for today yet." : "No activity saved for this day.";
  }
  if (!stepsRecorded) {
    return isToday ? "No steps saved for today." : "No steps saved for this day.";
  }
  const stepsLabel = isToday ? `${formatInt(steps)} steps so far` : `${formatInt(steps)} steps`;
  if (historyPending) return `${stepsLabel}; loading the 30-day comparison.`;
  if (historyFailed) return `${stepsLabel}; the 30-day comparison could not be read.`;
  if (usual === null || difference === null) {
    return `${stepsLabel}, with no other ${weekdayName} in the last 30 days to compare against.`;
  }
  if (difference === 0) return `Exactly a usual ${weekdayName}: ${stepsLabel}.`;
  return `${stepsLabel}, ${formatInt(Math.abs(difference))} ${difference > 0 ? "ahead of" : "behind"} a usual ${weekdayName} (${formatInt(usual)}).`;
}

function workoutsFor(workouts: WorkoutSummary[] | undefined, date: string): WorkoutSummary[] {
  if (!workouts) return [];
  return workouts
    .filter((workout) => isoDateOf(workout.start) === date)
    .sort((a, b) => b.start.localeCompare(a.start));
}

function workoutSpansFor(workouts: WorkoutSummary[]): DayBandWorkout[] {
  return workouts.map((workout) => {
    const [hours, minutes] = isoClock(workout.start).split(":").map(Number);
    const startHour = hours + minutes / 60;
    const endHour = Math.min(24, startHour + workout.durationSeconds / 3600);
    return {
      startHour,
      endHour: Math.max(startHour, endHour),
      label: `${workout.kindLabel} · ${
        workout.distanceMeters > 0
          ? `${(workout.distanceMeters / 1000).toFixed(2)} km`
          : formatDuration(workout.durationSeconds)
      }`,
    };
  });
}

function DayNavigation({
  today,
  selected,
  problem,
  requested,
  onChoose,
}: {
  today: string;
  selected: string;
  problem: "malformed" | "future" | null;
  requested: string | null;
  onChoose: (value: string) => void;
}) {
  const earlier = previousDay(selected);
  const later = nextDay(selected, today);
  return (
    <>
      <nav className="today-toolbar" aria-label="Choose a day">
        <Link
          className="btn btn-sm"
          to={dayHref(earlier, today)}
          aria-label={`Previous day, ${formatDay(earlier)}`}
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
            onChange={(event) => onChoose(event.target.value)}
          />
        </label>
        {later ? (
          <Link
            className="btn btn-sm"
            to={dayHref(later, today)}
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
        {selected === today ? (
          <button type="button" className="btn btn-sm" aria-current="date" disabled>
            Today
          </button>
        ) : (
          <Link className="btn btn-sm" to="/">
            Today
          </Link>
        )}
      </nav>
      {problem ? (
        <div className="notice notice-warning today-date-notice" role="status">
          <div>
            {problem === "future"
              ? `${requested ?? "That date"} is in the future, so today is shown instead.`
              : `${requested ?? "That value"} is not a calendar day, so today is shown instead.`}
          </div>
        </div>
      ) : null}
    </>
  );
}

function Kpi({
  to,
  label,
  value,
  unit,
  sub,
  area,
  progress,
}: {
  to: string;
  label: string;
  value: string;
  unit?: string;
  sub: string;
  /** The measure's area cue before the label; the value stays ink. */
  area: AreaKey;
  /** A 0–1 fraction for a thin activity bar under the value. */
  progress?: number | null;
}) {
  return (
    <Link className="kpi" to={to}>
      <span className="kpi-label" style={areaStyle(area)}>
        <span className="stat-area-dot" aria-hidden />
        {label}
      </span>
      <span className="kpi-value">
        {value}
        {unit ? <span className="unit">{unit}</span> : null}
      </span>
      {progress !== null && progress !== undefined ? (
        <span className="kpi-progress" aria-hidden>
          <span style={{ width: `${Math.round(Math.min(1, Math.max(0, progress)) * 100)}%` }} />
        </span>
      ) : null}
      <span className="kpi-sub">{sub}</span>
    </Link>
  );
}

function SleepPanel({
  sleep,
  selected,
  today,
}: {
  sleep: SleepNightSummary | null;
  selected: string;
  today: string;
}) {
  const isToday = selected === today;
  const title = !sleep
    ? "Sleep"
    : sleep.date === today
      ? "Sleep, last night"
      : sleep.date === selected && !isToday
        ? "Sleep, that night"
        : `Sleep, ${formatDay(sleep.date)}`;
  return (
    <Panel
      className="today-sleep"
      title={title}
      actions={sleep ? <Pill tone="accent">{sleep.efficiency !== null ? `${sleep.efficiency}%` : "basic"}</Pill> : undefined}
      footer={sleep ? <PanelLink to={`/sleep/${sleep.date}`}>Open the night →</PanelLink> : undefined}
    >
      {sleep ? (
        <SleepMini sleep={sleep} selected={selected} />
      ) : (
        <EmptyState title={isToday ? "No night recorded" : "No sleep record for this date"}>
          The watch has no sleep record for {isToday ? "last night" : "this date"}.
        </EmptyState>
      )}
    </Panel>
  );
}

function SleepMini({ sleep, selected }: { sleep: SleepNightSummary; selected: string }) {
  return (
    <div className="stack-sm">
      <div className="inline" style={{ gap: 20 }}>
        <Stat
          label="Score"
          area="sleep"
          value={sleep.score === null ? "—" : formatInt(sleep.score)}
          unit={sleep.score === null ? undefined : "/ 100"}
        />
        <Stat label="Asleep" area="sleep" value={formatMinutes(sleep.asleepMinutes)} />
        <Stat
          label="Efficiency"
          area="sleep"
          value={sleep.efficiency === null ? "—" : `${sleep.efficiency}%`}
        />
      </div>
      <div className="small muted">
        {isoClock(sleep.bedTime)} → {isoClock(sleep.wakeTime)}
        {sleep.score === null ? " · times only, so no score" : " · recorded by the watch"}
      </div>
      {sleep.date !== selected ? (
        <div className="small muted">Most recent recorded night ({formatDay(sleep.date)}).</div>
      ) : null}
    </div>
  );
}

function WorkoutsPanel({
  workouts,
  selected,
  isToday,
  onSync,
  syncBusy,
}: {
  workouts: UseQueryResult<WorkoutSummary[]>;
  selected: string;
  isToday: boolean;
  onSync: () => void;
  syncBusy: boolean;
}) {
  const rows = workoutsFor(workouts.data, selected);
  const stored = workouts.data?.length ?? 0;
  return (
    <Panel
      className="today-workouts"
      title={isToday ? "Workouts today" : `Workouts, ${formatDay(selected)}`}
      note={rows.length > 0 ? `${rows.length} ${rows.length === 1 ? "session" : "sessions"}` : undefined}
      footer={<PanelLink to="/workouts">All workouts →</PanelLink>}
    >
      {workouts.isPending ? (
        <LoadingRows rows={3} label="Loading workouts" />
      ) : workouts.isError ? (
        <ErrorBlock message={errorMessage(workouts.error)} onRetry={() => void workouts.refetch()} />
      ) : rows.length > 0 ? (
        <WorkoutList workouts={rows} />
      ) : (
        <EmptyState
          title={
            stored === 0
              ? "No workouts stored"
              : isToday
                ? "No workouts yet today"
                : "No workouts on this day"
          }
          action={
            isToday ? (
              <button type="button" className="btn btn-sm" onClick={onSync} disabled={syncBusy}>
                Sync the watch
              </button>
            ) : undefined
          }
        >
          {stored === 0
            ? "The watch has no workouts on this computer yet. Sync the workouts area to read them."
            : isToday
              ? "No session has been recorded today. Earlier sessions stay in Workouts."
              : "The watch has no session recorded on this date."}
        </EmptyState>
      )}
    </Panel>
  );
}

function WorkoutList({ workouts }: { workouts: WorkoutSummary[] }) {
  return (
    <div className="list">
      {workouts.map((workout) => (
        <Link key={workout.id} className="list-row link-row" to={`/workouts/${workout.id}`}>
          <div className="grow">
            <div className="list-title workout-kind">
              <WorkoutKindIcon kind={workout.kind} color={sportColor(workout.kind)} />
              {workout.kindLabel}
            </div>
            <div className="list-sub">{isoClock(workout.start)}</div>
          </div>
          <div className="num muted small">
            {workout.distanceMeters > 0 ? `${(workout.distanceMeters / 1000).toFixed(2)} km` : "—"}
          </div>
          <div className="num small" style={{ minWidth: 52, textAlign: "right" }}>
            {formatDuration(workout.durationSeconds)}
          </div>
        </Link>
      ))}
    </div>
  );
}

function WeekPanel({
  history,
  selected,
  isToday,
  onSelectDay,
}: {
  history: UseQueryResult<DayMetric[]>;
  selected: string;
  isToday: boolean;
  onSelectDay: (value: string) => void;
}) {
  const best = history.data ? aggregateMetric(history.data, "steps", "month").best : null;
  const points = history.data ? metricWindow(history.data, "steps", selected, 7) : [];
  const hasReadings = points.some((point) => point.value !== null);
  return (
    <Panel
      className="today-week"
      title={isToday ? "This week" : `Seven days to ${formatDay(selected)}`}
      note={best ? `Best day in the last 30 days: ${formatInt(best.value)} steps` : undefined}
      footer={<PanelLink to="/trends/steps">All trends →</PanelLink>}
    >
      {history.isPending ? (
        <LoadingBlock rows={3} label="Loading this week's steps" />
      ) : history.isError ? (
        <ErrorBlock message={errorMessage(history.error)} onRetry={() => void history.refetch()} />
      ) : !hasReadings ? (
        <EmptyState
          title="No steps in these seven days"
          action={
            !isToday ? (
              <Link className="btn btn-sm" to="/">
                Back to today
              </Link>
            ) : undefined
          }
        >
          The activity records did not cover this week. A missing day is shown as a gap, not as a
          measured zero.
        </EmptyState>
      ) : (
        <BarChart
          data={points.map((point) => ({
            key: point.date,
            label: WEEKDAY_INITIALS[weekdayIndex(point.date)],
            value: point.value,
            detail:
              point.value === null
                ? "no reading"
                : isToday && point.date === selected
                  ? "today so far"
                  : formatDay(point.date),
          }))}
          ariaLabel={`Steps for the seven days to ${formatDay(selected)}`}
          height={132}
          unit="steps"
          goal={{ value: 10_000, label: "10,000" }}
          highlightKey={selected}
          onSelectKey={onSelectDay}
          area="activity"
          formatValue={(value) => formatInt(value)}
        />
      )}
    </Panel>
  );
}

function TodaySkeleton({ isToday }: { isToday: boolean }) {
  return (
    <>
      <p className="note-text" style={{ marginBottom: 12 }} aria-live="polite">
        Reading {isToday ? "today's" : "this day's"} saved activity, sleep and workouts on this computer…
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
      <div className="section today-layout" aria-busy="true" aria-label="Loading the day's layout">
        <Panel className="today-main dayband-panel" title="Through the day">
          <div className="skeleton" style={{ height: 214 }} />
        </Panel>
        <Panel className="today-sleep" title="Sleep">
          <LoadingBlock rows={2} />
        </Panel>
        <Panel className="today-workouts" title="Workouts">
          <LoadingRows rows={2} />
        </Panel>
        <Panel className="today-week" title="This week">
          <LoadingBlock rows={3} />
        </Panel>
      </div>
    </>
  );
}
