/**
 * Workouts: the local session history with date presets, a kind filter, a sort, weekly training
 * totals by sport, summary-based personal bests and a same-sport comparison.
 *
 * The filter, sort and range live in the URL, so opening a session and coming back restores the
 * same view, and "All stored" reaches sessions older than the default window. Nothing here opens a
 * connection: every number comes from the local store the Workouts sync already filled.
 */

import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import {
  formatDate,
  formatDay,
  formatDistance,
  formatDuration,
  formatInt,
  formatPace,
  isoClock,
  isoDateOf,
} from "../data/format";
import type { WorkoutKind, WorkoutSummary } from "../data/types";
import { dataScopeKey } from "../lib/data-scope";
import { sportColor, sportForKind, type SportKey } from "../lib/palette";
import { keys } from "../lib/keys";
import { selectionIncludes, useSyncSelection } from "../lib/sync-selection";
import {
  DEFAULT_WORKOUT_KIND,
  DEFAULT_WORKOUT_RANGE,
  DEFAULT_WORKOUT_SORT,
  WORKOUT_FILTER_OPTIONS,
  WORKOUT_RANGE_OPTIONS,
  WORKOUT_SORT_OPTIONS,
  compareWorkouts,
  formatElevationGain,
  inWorkoutRange,
  isPeriodPreset,
  matchesWorkoutKind,
  parseWorkoutListQuery,
  personalBests,
  resolveWorkoutRange,
  sameWorkoutSport,
  sortedWorkouts,
  sportKeyColor,
  sportLabel,
  sportTrainingSummaries,
  workoutDetailHref,
  workoutListSearch,
  type SummaryBucket,
  type WorkoutKindFilter,
  type WorkoutRangePreset,
  type WorkoutSort,
  type SportTrainingRow,
} from "../lib/workouts";
import { IconArrowLeft, IconArrowRight } from "../components/icons";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  LoadingRows,
  PageHeader,
  Panel,
  Segmented,
} from "../components/ui";
import { WorkoutKindIcon } from "../components/WorkoutKindIcon";

const WORKOUT_TABS = [
  { value: "sessions", label: "Sessions" },
  { value: "bests", label: "Personal bests" },
] as const;

/** The kind each filter stands for, so its small mark carries that sport's hue. */
const FILTER_KIND: Partial<Record<WorkoutKindFilter, WorkoutKind>> = {
  running: "running",
  walking: "walking",
  cycling: "cycling",
  strength: "strengthTraining",
  other: "unknown",
};

export default function Workouts() {
  const { openSync, syncBusy, uploadBusy, scope } = useAppActions();
  const scopeKey = scope ? dataScopeKey(scope) : undefined;
  const [search, setSearch] = useSearchParams();
  const tab = search.get("tab") === "bests" ? "bests" : "sessions";
  const query = useMemo(() => parseWorkoutListQuery(search), [search]);
  const [selection, setSelection] = useState<string[]>([]);
  const navigate = useNavigate();
  const workouts = useQuery({
    queryKey: keys.workouts(scopeKey),
    queryFn: () => dataSource.workouts(),
  });
  const syncStatus = useQuery({ queryKey: keys.syncStatus, queryFn: () => dataSource.syncStatus() });
  const workoutsStatus = syncStatus.data?.find((row) => row.area === "workouts");
  // `lastOkAt` asks "was this area ever read?": a later failed run must not send the screen back to
  // "not synced" while the sessions it read are still stored.
  const workoutsSynced =
    workoutsStatus?.outcome === "ok" || (workoutsStatus?.lastOkAt ?? null) !== null;
  const workoutsNeverSynced = syncStatus.isSuccess && !workoutsSynced;
  // A deselected area has never been read on purpose, not because the watch failed; the empty state
  // must say so instead of asking for a sync that the saved selection leaves out again.
  const [syncSelection] = useSyncSelection();
  const workoutsIncluded = selectionIncludes(syncSelection, "workouts");

  const today = isoDateOf(dataSource.now());
  const all = useMemo(() => workouts.data ?? [], [workouts.data]);
  const range = useMemo(
    () => resolveWorkoutRange(query, all, today),
    [query, all, today],
  );
  const inRange = useMemo(
    () => all.filter((workout) => inWorkoutRange(workout, range.from, range.to)),
    [all, range.from, range.to],
  );
  const filtered = useMemo(() => {
    const rows = inRange.filter((workout) => matchesWorkoutKind(workout, query.kind));
    return sortedWorkouts(rows, query.sort);
  }, [inRange, query.kind, query.sort]);
  const training = useMemo(
    () =>
      tab === "sessions" && all.length > 0
        ? sportTrainingSummaries(all, range, today, query.kind)
        : [],
    [all, range, today, query.kind, tab],
  );
  const bests = useMemo(() => personalBests(all), [all]);
  const selectedWorkouts = selection
    .map((id) => all.find((workout) => workout.id === id))
    .filter((workout): workout is WorkoutSummary => workout !== undefined);
  const selectedSport = selectedWorkouts[0] ? sportForKind(selectedWorkouts[0].kind) : null;

  const totalTime = filtered.reduce((total, workout) => total + workout.durationSeconds, 0);
  const totalDistance = filtered.reduce((total, workout) => total + workout.distanceMeters, 0);
  const filterOptions = WORKOUT_FILTER_OPTIONS.map((option) => {
    const kind = FILTER_KIND[option.value];
    return {
      ...option,
      mark: kind ? (
        <span className="segmented-dot" style={{ background: sportColor(kind) }} />
      ) : undefined,
    };
  });

  function replaceSearch(next: URLSearchParams) {
    setSearch(next, { replace: true });
  }

  function setKind(next: WorkoutKindFilter) {
    const params = new URLSearchParams(search);
    if (next === DEFAULT_WORKOUT_KIND) params.delete("kind");
    else params.set("kind", next);
    replaceSearch(params);
  }

  function setSort(next: WorkoutSort) {
    const params = new URLSearchParams(search);
    if (next === DEFAULT_WORKOUT_SORT) params.delete("sort");
    else params.set("sort", next);
    replaceSearch(params);
  }

  function setRange(next: WorkoutRangePreset) {
    const params = new URLSearchParams(search);
    params.delete("at");
    params.delete("from");
    params.delete("to");
    if (next === DEFAULT_WORKOUT_RANGE) params.delete("range");
    else params.set("range", next);
    if (next === "custom") {
      params.set("from", range.from);
      params.set("to", range.to);
    }
    replaceSearch(params);
  }

  /** Steps a week/month/year window, dropping `at` again once the current period is back. */
  function stepPeriod(direction: 1 | -1) {
    const target = direction < 0 ? range.previousAt : range.nextAt;
    if (target === "") return;
    const stepped = resolveWorkoutRange({ ...query, at: target }, all, today);
    const params = new URLSearchParams(search);
    if (query.range === DEFAULT_WORKOUT_RANGE) params.delete("range");
    else params.set("range", query.range);
    if (stepped.periodStart) params.set("at", stepped.periodStart);
    else params.delete("at");
    replaceSearch(params);
  }

  function applyCustomRange(from: string, to: string) {
    if (from === "" || to === "" || from > to) return;
    const params = new URLSearchParams(search);
    params.set("range", "custom");
    params.set("from", from);
    params.set("to", to);
    replaceSearch(params);
  }

  function toggleComparison(workout: WorkoutSummary) {
    setSelection((previous) => {
      if (previous.includes(workout.id)) {
        return previous.filter((id) => id !== workout.id);
      }
      const first = all.find((row) => row.id === previous[0]);
      if (previous.length === 0) return [workout.id];
      if (first && !sameWorkoutSport(first, workout)) return previous;
      if (previous.length === 1) return [previous[0], workout.id];
      return [previous[0], workout.id];
    });
  }

  function compareDisabled(workout: WorkoutSummary): boolean {
    if (selection.includes(workout.id)) return false;
    if (selection.length === 0) return false;
    if (selection.length >= 2) return true;
    const first = selectedWorkouts[0];
    return first ? !sameWorkoutSport(first, workout) : true;
  }

  const detailHref = (id: string) => {
    const params = new URLSearchParams(workoutListSearch(query));
    if (tab === "bests") params.set("tab", tab);
    return workoutDetailHref(id, params.toString());
  };
  const rangeMeta = `${range.label} · ${filtered.length} ${
    filtered.length === 1 ? "session" : "sessions"
  }`;
  const hasCustomDates = query.from !== "" && query.to !== "";

  const sessions = tab === "sessions" ? (
    <>
      {query.range === "custom" ? (
        <div className="section" style={{ marginTop: 0 }}>
          <CustomRangeFields
            key={`${range.from}:${range.to}`}
            from={hasCustomDates ? query.from : range.from}
            to={hasCustomDates ? query.to : range.to}
            today={today}
            invalid={range.invalid}
            onApply={applyCustomRange}
          />
        </div>
      ) : null}

      <div className="section-head">
        <Segmented
          label="Workout type"
          value={query.kind}
          options={filterOptions}
          onChange={setKind}
        />
        <div className="inline">
          <label className="small muted" htmlFor="workout-sort">
            Sort
          </label>
          <select
            id="workout-sort"
            className="input"
            value={query.sort}
            onChange={(event) => setSort(event.target.value as WorkoutSort)}
            style={{ height: 32 }}
          >
            {WORKOUT_SORT_OPTIONS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </div>
      </div>

      <div className="section">
        <SportTrainingPanel rows={training} bucket={range.bucket} />
      </div>

      <Panel
        className="section"
        title="Sessions"
        note={
          selectedWorkouts.length > 0
            ? comparisonNote(selectedWorkouts.length, selectedSport)
            : filtered.length === inRange.length
              ? `${filtered.length} in the window`
              : `${filtered.length} of ${inRange.length} shown`
        }
        actions={
          selectedWorkouts.length > 0 ? (
            <button type="button" className="btn btn-ghost btn-sm" onClick={() => setSelection([])}>
              Clear comparison
            </button>
          ) : undefined
        }
      >
        {workouts.isPending ? (
          <LoadingRows rows={8} label="Loading workouts" />
        ) : workouts.isError ? (
          <ErrorBlock message={errorMessage(workouts.error)} onRetry={() => void workouts.refetch()} />
        ) : all.length === 0 ? (
          workoutsNeverSynced ? (
            <EmptyState
              title={
                workoutsIncluded
                  ? "Workouts have not been synced yet"
                  : "Workouts are not in your sync selection"
              }
              action={
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => openSync(["workouts"])}
                  disabled={syncBusy || uploadBusy}
                >
                  Sync workouts
                </button>
              }
            >
              {workoutsIncluded
                ? "The watch records its sessions in a separate area from steps and sleep, and that area has no successful read on this Mac yet. Sync workouts to list them here."
                : "Your saved sync selection leaves out the workouts area, so it has never been read on this Mac. Sync workouts reads it once, or add Workouts in the top bar’s Sync now."}
            </EmptyState>
          ) : (
            <EmptyState
              title="No workouts in the window"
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
              The watch returned no workouts for the selected date range.
            </EmptyState>
          )
        ) : inRange.length === 0 ? (
          <EmptyState
            title="No workouts in this date range"
            action={
              <button type="button" className="btn btn-sm" onClick={() => setRange("all")}>
                Show all stored workouts
              </button>
            }
          >
            {all.length} stored {all.length === 1 ? "session is" : "sessions are"} outside the
            selected dates. All stored reaches older history without opening a connection.
          </EmptyState>
        ) : filtered.length === 0 ? (
          <EmptyState
            title="No sessions of that kind"
            action={
              <button type="button" className="btn btn-sm" onClick={() => setKind("all")}>
                Show all workouts
              </button>
            }
          >
            The filter is narrowing every row; {inRange.length} sessions are in the window.
          </EmptyState>
        ) : (
          <>
            <div className="workout-cards">
              {filtered.map((workout) => (
                <div key={workout.id} className="workout-card">
                  <div className="workout-card-pick">
                    <label className="workout-pick">
                      <input
                        type="checkbox"
                        checked={selection.includes(workout.id)}
                        disabled={compareDisabled(workout)}
                        aria-label={compareLabel(workout)}
                        onChange={() => toggleComparison(workout)}
                      />
                      <span>Compare</span>
                    </label>
                  </div>
                  <Link className="workout-card-link" to={detailHref(workout.id)}>
                    <div className="spread">
                      <span className="list-title workout-kind">
                        <WorkoutKindIcon kind={workout.kind} color={sportColor(workout.kind)} />
                        {workout.kindLabel}
                      </span>
                      <span className="num" style={{ fontWeight: 500 }}>
                        {workout.distanceMeters > 0
                          ? formatDistance(workout.distanceMeters)
                          : formatDuration(workout.durationSeconds)}
                      </span>
                    </div>
                    <div className="list-sub">
                      {formatDate(isoDateOf(workout.start))} · {isoClock(workout.start)} ·{" "}
                      {formatDuration(workout.durationSeconds)}
                    </div>
                    <div className="list-sub">
                      {workout.paceSecondsPerKm === null
                        ? "No pace"
                        : formatPace(workout.paceSecondsPerKm)}{" "}
                      ·{" "}
                      {workout.avgHeartRate === null
                        ? "No heart rate"
                        : `${formatInt(workout.avgHeartRate)} bpm`}{" "}
                      ·{" "}
                      {workout.vo2Max === null
                        ? "No VO₂max"
                        : `VO₂max ${workout.vo2Max.toFixed(1)}`}
                    </div>
                  </Link>
                </div>
              ))}
            </div>
            <div className="table-wrap workout-table" style={{ maxHeight: 640, overflowY: "auto" }}>
              <table className="table">
                <caption className="sr-only">
                  Workouts, newest first unless sorted otherwise
                </caption>
                <thead>
                  <tr>
                    <th scope="col" className="num col-date">Date</th>
                    <th scope="col" className="col-kind">Workout</th>
                    <th scope="col" className="num">Distance</th>
                    <th scope="col" className="num">Time</th>
                    <th scope="col" className="num">Pace</th>
                    <th scope="col" className="num">Avg HR</th>
                    <th scope="col" className="num col-vo2">VO₂max</th>
                    <th scope="col" className="col-pick">
                      Compare
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {filtered.map((workout) => (
                    <tr
                      key={workout.id}
                      onClick={() => {
                        // The row is a second target for the same link. The route has no loader,
                        // so the push is deliberately not awaited; the Link remains the accessible
                        // navigation and this click is only a convenience.
                        void navigate(detailHref(workout.id));
                      }}
                      style={{ cursor: "pointer" }}
                    >
                      <td className="num col-date">
                        <Link className="row-link" to={detailHref(workout.id)}>
                          {formatDate(isoDateOf(workout.start))}
                        </Link>
                      </td>
                      <td className="identity col-kind">
                        <span className="workout-kind">
                          <WorkoutKindIcon kind={workout.kind} color={sportColor(workout.kind)} />
                          <Link to={detailHref(workout.id)}>{workout.kindLabel}</Link>
                        </span>
                        <div className="sub">
                          {isoClock(workout.start)}
                          {workout.hasRoute ? " · GPS track" : ""}
                        </div>
                      </td>
                      <td className="num">
                        {workout.distanceMeters > 0 ? formatDistance(workout.distanceMeters) : "—"}
                      </td>
                      <td className="num">{formatDuration(workout.durationSeconds)}</td>
                      <td className="num">
                        {workout.paceSecondsPerKm === null
                          ? "—"
                          : formatPace(workout.paceSecondsPerKm)}
                      </td>
                      <td className="num">
                        {workout.avgHeartRate === null
                          ? "—"
                          : `${formatInt(workout.avgHeartRate)} bpm`}
                      </td>
                      <td className="num col-vo2">
                        {workout.vo2Max === null ? "—" : workout.vo2Max.toFixed(1)}
                      </td>
                      <td className="col-pick">
                        <input
                          type="checkbox"
                          checked={selection.includes(workout.id)}
                          disabled={compareDisabled(workout)}
                          aria-label={compareLabel(workout)}
                          onClick={(event) => event.stopPropagation()}
                          onChange={() => toggleComparison(workout)}
                        />
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </>
        )}
        {filtered.length > 0 ? (
          <div className="table-foot">
            <span>
              {formatDay(range.from)} – {formatDay(range.to)}
            </span>
            <span>
              {totalTime > 0 ? formatDuration(totalTime) : "—"} ·{" "}
              {totalDistance > 0 ? formatDistance(totalDistance) : "—"}
            </span>
          </div>
        ) : null}
      </Panel>

      {selectedWorkouts.length > 0 ? (
        <div className="section">
          <WorkoutComparisonPanel
            selection={selectedWorkouts}
            detailHref={detailHref}
            onClear={() => setSelection([])}
          />
        </div>
      ) : null}
    </>
  ) : null;

  function setTab(next: (typeof WORKOUT_TABS)[number]["value"]) {
    const params = new URLSearchParams(search);
    if (next === "sessions") params.delete("tab");
    else params.set("tab", next);
    replaceSearch(params);
  }

  return (
    <>
      <PageHeader
        title="Workouts"
        subtitle={
          tab === "bests" ? "Records across all stored workouts."
          : filtered.length > 0
            ? `${rangeMeta} · ${
                totalTime > 0 ? formatDuration(totalTime) : "—"
              } · ${totalDistance > 0 ? formatDistance(totalDistance) : "—"}. ${
                filtered.filter((workout) => workout.hasRoute).length
              } have a route.`
            : `${range.label} · No matching sessions.`
        }
        actions={tab === "sessions" ? (
          <div className="workout-range">
            {isPeriodPreset(range.preset) ? (
              <div className="period-stepper">
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  aria-label={`Previous ${range.preset}`}
                  onClick={() => stepPeriod(-1)}
                >
                  <IconArrowLeft />
                </button>
                <span className="period-label">{range.label}</span>
                <button
                  type="button"
                  className="btn btn-sm btn-ghost"
                  aria-label={`Next ${range.preset}`}
                  disabled={range.nextAt === ""}
                  onClick={() => stepPeriod(1)}
                >
                  <IconArrowRight />
                </button>
              </div>
            ) : null}
            <Segmented
              label="Workout date range"
              value={query.range}
              options={WORKOUT_RANGE_OPTIONS}
              onChange={setRange}
            />
          </div>
        ) : undefined}
      />
      <div className="tabs" role="tablist" aria-label="Workouts view">
        {WORKOUT_TABS.map(({ value, label }) => (
          <button
            key={value}
            type="button"
            role="tab"
            className="tab"
            id={`workouts-tab-${value}`}
            aria-controls={`workouts-panel-${value}`}
            aria-selected={tab === value}
            tabIndex={tab === value ? 0 : -1}
            onClick={() => setTab(value)}
            onKeyDown={(event) => {
              const next = event.key === "Home" ? "sessions"
                : event.key === "End" ? "bests"
                : event.key === "ArrowLeft" || event.key === "ArrowRight"
                  ? (value === "sessions" ? "bests" : "sessions")
                  : null;
              if (next === null) return;
              event.preventDefault();
              setTab(next);
              event.currentTarget.parentElement?.querySelector<HTMLButtonElement>(
                `#workouts-tab-${next}`,
              )?.focus();
            }}
          >
            {label}
          </button>
        ))}
      </div>
      {WORKOUT_TABS.map(({ value }) => (
        <div
          key={value}
          role="tabpanel"
          className="workout-tab-panel"
          id={`workouts-panel-${value}`}
          aria-labelledby={`workouts-tab-${value}`}
          hidden={tab !== value}
          tabIndex={0}
        >
          {value === "sessions" ? sessions : tab === "bests" ? (
            workouts.isPending ? <LoadingRows rows={3} label="Loading personal bests" /> :
              workouts.isError ? (
                <ErrorBlock message={errorMessage(workouts.error)} onRetry={() => void workouts.refetch()} />
              ) : <PersonalBestsPanel bests={bests} detailHref={detailHref} />
          ) : null}
        </div>
      ))}
    </>
  );
}

function comparisonNote(count: number, sport: SportKey | null): string {
  if (count === 1 && sport) return `1 selected · choose another ${sportLabel(sport)} session`;
  if (count >= 2 && sport) return `2 selected · ${sportLabel(sport)} comparison below`;
  return "Sessions in the selected range";
}

function compareLabel(workout: WorkoutSummary): string {
  return `Compare ${workout.kindLabel} on ${formatDate(isoDateOf(workout.start))} at ${isoClock(workout.start)}`;
}

function CustomRangeFields({
  from,
  to,
  today,
  invalid,
  onApply,
}: {
  from: string;
  to: string;
  today: string;
  invalid: boolean;
  onApply: (from: string, to: string) => void;
}) {
  const [start, setStart] = useState(from);
  const [end, setEnd] = useState(to);
  const valid = start !== "" && end !== "" && start <= end;
  return (
    <Panel
      title="Custom range"
      note="Local watch dates, inclusive. Start and end may be in the past or today."
      actions={
        <button
          type="button"
          className="btn btn-sm"
          disabled={!valid}
          onClick={() => onApply(start, end)}
        >
          Apply range
        </button>
      }
    >
      <div className="workout-range-fields">
        <label className="field">
          <span className="field-label">From</span>
          <input
            className="input"
            type="date"
            value={start}
            max={end || today}
            onChange={(event) => setStart(event.target.value)}
          />
        </label>
        <label className="field">
          <span className="field-label">To</span>
          <input
            className="input"
            type="date"
            value={end}
            min={start || undefined}
            max={today}
            onChange={(event) => setEnd(event.target.value)}
          />
        </label>
      </div>
      {invalid || !valid ? (
        <p className="note-text" role="alert">
          Choose a start date on or before the end date. Until then the screen shows the current
          week.
        </p>
      ) : null}
    </Panel>
  );
}

/** The summary above the sessions table, grouped by the selected range's calendar bucket. */
function SportTrainingPanel({ rows, bucket }: { rows: SportTrainingRow[]; bucket: SummaryBucket }) {
  const unit = bucket === "week" ? "week" : bucket === "month" ? "month" : "year";
  const unitLabel = unit === "week" ? "Week" : unit === "month" ? "Month" : "Year";
  const unitPlural = unit === "week" ? "weeks" : unit === "month" ? "months" : "years";
  const note =
    bucket === "week"
      ? "Monday–Sunday weeks, clipped to the selected range. Each prior figure covers the same days one week earlier; a clipped week is marked partial."
      : bucket === "month"
        ? "Calendar months. Each prior figure covers the same days one month earlier; a clipped month is marked partial."
        : "Calendar years. Each prior figure covers the same days one year earlier; a clipped year is marked partial.";
  return (
    <Panel title="By sport" note={note}>
      {rows.length === 0 ? (
        <EmptyState title="No training in this range">
          The selected dates have no stored session and no comparable session one {unit} earlier.
        </EmptyState>
      ) : (
        <div className="table-wrap training-table" style={{ maxHeight: 420, overflowY: "auto" }}>
          <table className="table">
            <caption className="sr-only">Training totals by sport</caption>
            <thead>
              <tr>
                <th scope="col" className="col-week">{unitLabel}</th>
                <th scope="col">Sport</th>
                <th scope="col" className="num">Sessions</th>
                <th scope="col" className="num">Recorded time</th>
                <th scope="col" className="num">Distance</th>
                <th scope="col" className="num">Elevation</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row) => (
                <tr key={`${row.bucketStart}:${row.sport}`}>
                  <td className="col-week">
                    <span className="list-title">{row.label}</span>
                    <div className="list-sub">
                      {row.current ? `This ${unit}` : unitLabel}
                      {row.partial ? " · partial" : ""}
                    </div>
                  </td>
                  <td>
                    <span className="workout-kind">
                      <span
                        className="segmented-dot"
                        style={{ background: sportKeyColor(row.sport) }}
                        aria-hidden
                      />
                      {sportLabel(row.sport)}
                    </span>
                  </td>
                  <td className="num">
                    {formatInt(row.sessions)}
                    <div className="sub">{priorLabel(row, formatInt(row.priorSessions))}</div>
                  </td>
                  <td className="num">
                    {formatDurationOrDash(row.recordedSeconds)}
                    <div className="sub">
                      {priorLabel(row, formatDurationOrDash(row.priorRecordedSeconds))}
                    </div>
                  </td>
                  <td className="num">
                    {formatDistanceOrDash(row.distanceMeters)}
                    <div className="sub">
                      {priorLabel(row, formatDistanceOrDash(row.priorDistanceMeters))}
                    </div>
                  </td>
                  <td className="num">
                    {formatElevationGain(row.elevationGainMeters)}
                    <div className="sub">
                      {priorLabel(row, formatElevationGain(row.priorElevationGainMeters))}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <p className="note-text">
        Recorded time is the watch summary duration, not moving time, so pauses may be included.
        {rows.some((row) => row.partial)
          ? ` A partial ${unit} only compares the days that were in view, against the same span one ${unit} earlier.`
          : ` ${unitPlural[0].toUpperCase()}${unitPlural.slice(1)} are complete; a missing measure is shown as a dash, not as a zero.`}
        {rows.some((row) => !row.priorKnown)
          ? " A prior period with no stored history for that sport shows — rather than a measured zero."
          : ""}
      </p>
    </Panel>
  );
}

function priorLabel(row: SportTrainingRow, value: string): string {
  return row.priorKnown ? `prior ${value}` : "prior —";
}

function formatDurationOrDash(seconds: number | null): string {
  return seconds === null ? "—" : formatDuration(seconds);
}

function formatDistanceOrDash(meters: number | null): string {
  return meters === null ? "—" : formatDistance(meters);
}

function PersonalBestsPanel({
  bests,
  detailHref,
}: {
  bests: ReturnType<typeof personalBests>;
  detailHref: (id: string) => string;
}) {
  return (
    <Panel
      title="Personal bests"
      note="From the stored workout summaries: the longest recorded run and ride distances, and the biggest recorded climb."
    >
      <div className="list">
        <PersonalBestRow
          label="Longest run"
          fallbackKind="running"
          workout={bests.longestRun}
          detailHref={detailHref}
          value={(workout) => formatDistance(workout.distanceMeters)}
          sub={(workout) =>
            `${formatDate(isoDateOf(workout.start))} · ${
              workout.durationSeconds > 0
                ? formatDuration(workout.durationSeconds)
                : "no recorded time"
            }`
          }
          empty="No stored run has a recorded distance."
        />
        <PersonalBestRow
          label="Longest ride"
          fallbackKind="cycling"
          workout={bests.longestRide}
          detailHref={detailHref}
          value={(workout) => formatDistance(workout.distanceMeters)}
          sub={(workout) =>
            `${formatDate(isoDateOf(workout.start))} · ${
              workout.durationSeconds > 0
                ? formatDuration(workout.durationSeconds)
                : "no recorded time"
            }`
          }
          empty="No stored ride has a recorded distance."
        />
        <PersonalBestRow
          label="Biggest climb"
          fallbackKind="hiking"
          workout={bests.biggestClimb}
          detailHref={detailHref}
          value={(workout) => formatElevationGain(workout.elevationGainMeters)}
          sub={(workout) =>
            `${formatDate(isoDateOf(workout.start))} · ${workout.kindLabel} elevation gain`
          }
          empty="No run, walk, hike or ride stored an elevation gain."
        />
      </div>
      <p className="note-text">
        Run and ride records use the recorded distance, including indoor sessions when the watch
        stored one. These are summary records, not estimated race times or recovery scores. The
        watch records elevation only for outdoor sessions that carried altitude samples.
      </p>
    </Panel>
  );
}

function PersonalBestRow({
  label,
  fallbackKind,
  workout,
  detailHref,
  value,
  sub,
  empty,
}: {
  label: string;
  fallbackKind: WorkoutKind;
  workout: WorkoutSummary | null;
  detailHref: (id: string) => string;
  value: (workout: WorkoutSummary) => string;
  sub: (workout: WorkoutSummary) => string;
  empty: string;
}) {
  const kind = workout?.kind ?? fallbackKind;
  const title = (
    <span className="list-title workout-kind">
      <WorkoutKindIcon kind={kind} color={sportColor(kind)} />
      {label}
    </span>
  );
  if (!workout) {
    return (
      <div className="list-row">
        <span className="grow">
          {title}
          <div className="list-sub">{empty}</div>
        </span>
        <span className="num muted">—</span>
      </div>
    );
  }
  return (
    <Link className="list-row link-row" to={detailHref(workout.id)}>
      <span className="grow">
        {title}
        <div className="list-sub">{sub(workout)}</div>
      </span>
      <span className="num">{value(workout)}</span>
    </Link>
  );
}

function WorkoutComparisonPanel({
  selection,
  detailHref,
  onClear,
}: {
  selection: WorkoutSummary[];
  detailHref: (id: string) => string;
  onClear: () => void;
}) {
  const leftId = selection[0]?.id ?? "";
  const rightId = selection[1]?.id ?? "";
  const left = useQuery({
    queryKey: keys.workout(leftId),
    queryFn: () => dataSource.workout(leftId),
    enabled: leftId !== "",
  });
  const right = useQuery({
    queryKey: keys.workout(rightId),
    queryFn: () => dataSource.workout(rightId),
    enabled: rightId !== "",
  });
  const comparison = compareWorkouts(left.data ?? null, right.data ?? null);
  const sport = selection[0] ? sportForKind(selection[0].kind) : null;

  return (
    <Panel
      title="Compare two sessions"
      note={
        sport
          ? `${sportLabel(sport)} only; duration, distance, pace or speed, heart rate, elevation and splits are shown where the watch recorded them.`
          : undefined
      }
      actions={
        <button type="button" className="btn btn-ghost btn-sm" onClick={onClear}>
          Clear comparison
        </button>
      }
    >
      {selection.length < 2 || !sport ? (
        <EmptyState title={`Choose a second ${sport ? sportLabel(sport) : "same-sport"} session`}>
          Pick another session of the same sport in the list. A session of another sport stays
          disabled so the comparison never mixes running with a ride.
        </EmptyState>
      ) : left.isPending || right.isPending ? (
        <LoadingBlock rows={4} label="Reading both sessions" />
      ) : left.isError || right.isError ? (
        <ErrorBlock
          message={errorMessage(left.error ?? right.error)}
          onRetry={() => {
            void left.refetch();
            void right.refetch();
          }}
        />
      ) : !comparison ? (
        <EmptyState title="These sessions are not the same sport">
          Choose two sessions of the same sport to compare their recorded measures.
        </EmptyState>
      ) : (
        <>
          <div className="compare-sessions">
            {selection.slice(0, 2).map((workout, index) => (
              <div className="compare-session" key={workout.id}>
                <span className="small muted">{index === 0 ? "A" : "B"}</span>
                <Link className="list-title" to={detailHref(workout.id)}>
                  {workout.kindLabel}
                </Link>
                <div className="list-sub">
                  {formatDate(isoDateOf(workout.start))} · {isoClock(workout.start)}
                </div>
              </div>
            ))}
          </div>
          <div className="table-wrap">
            <table className="table compare-table">
              <caption className="sr-only">Same-sport workout comparison</caption>
              <thead>
                <tr>
                  <th scope="col">Measure</th>
                  <th scope="col" className="num">A</th>
                  <th scope="col" className="num">B</th>
                </tr>
              </thead>
              <tbody>
                {comparison.rows.map((row) => (
                  <tr key={row.label}>
                    <th scope="row">{row.label}</th>
                    <td className="num">{row.left}</td>
                    <td className="num">{row.right}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </>
      )}
    </Panel>
  );
}
