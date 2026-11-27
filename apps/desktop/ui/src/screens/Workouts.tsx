/**
 * Workouts: the session list with a type filter and a sort, and one line per workout from the
 * summary. Identical peer rows are allowed here because the rows are the data; the numbers
 * are right-aligned tabular figures and the identity column gets the width.
 */

import { useQuery } from "@tanstack/react-query";
import { useMemo, useState } from "react";
import { Link, useNavigate } from "react-router-dom";

import { useAppActions } from "../app-context";
import { dataSource, errorMessage } from "../data";
import { formatDate, formatDay, formatDistance, formatDuration, formatInt, formatPace, isoClock, isoDateOf } from "../data/format";
import type { WorkoutKind, WorkoutSummary } from "../data/types";
import { dataScopeKey } from "../lib/data-scope";
import { sportColor } from "../lib/palette";
import { keys } from "../lib/keys";
import { selectionIncludes, useSyncSelection } from "../lib/sync-selection";
import {
  EmptyState,
  ErrorBlock,
  LoadingRows,
  PageHeader,
  Panel,
  Segmented,
} from "../components/ui";
import { WorkoutKindIcon } from "../components/WorkoutKindIcon";

type Filter = "all" | "running" | "walking" | "cycling" | "strength" | "other";
type Sort = "newest" | "longest" | "distance" | "vo2";

const FILTERS: { value: Filter; label: string }[] = [
  { value: "all", label: "All" },
  { value: "running", label: "Running" },
  { value: "walking", label: "Walking" },
  { value: "cycling", label: "Cycling" },
  { value: "strength", label: "Strength" },
  { value: "other", label: "Other" },
];

const SORTS: { value: Sort; label: string }[] = [
  { value: "newest", label: "Newest" },
  { value: "longest", label: "Longest" },
  { value: "distance", label: "Distance" },
  { value: "vo2", label: "VO₂max" },
];

/** The kind each filter stands for, so its small mark carries that sport's hue. */
const FILTER_KIND: Partial<Record<Filter, WorkoutKind>> = {
  running: "running",
  walking: "walking",
  cycling: "cycling",
  strength: "strengthTraining",
  other: "unknown",
};

const STRENGTH_KINDS = new Set(["strengthTraining", "hiit", "yoga", "rowingMachine", "elliptical"]);

function matchesFilter(workout: WorkoutSummary, filter: Filter): boolean {
  if (filter === "all") return true;
  if (filter === "running") return workout.kind === "running" || workout.kind === "trailRun" || workout.kind === "indoorRun";
  if (filter === "walking") return workout.kind === "walking" || workout.kind === "hiking";
  if (filter === "cycling") return workout.kind === "cycling" || workout.kind === "indoorCycle";
  if (filter === "strength") return STRENGTH_KINDS.has(workout.kind);
  return (
    !["running", "trailRun", "indoorRun", "walking", "hiking", "cycling", "indoorCycle"].includes(workout.kind) &&
    !STRENGTH_KINDS.has(workout.kind)
  );
}

function sum(workouts: WorkoutSummary[], pick: (workout: WorkoutSummary) => number): number {
  return workouts.reduce((total, workout) => total + pick(workout), 0);
}

export default function Workouts() {
  const { openSync, syncBusy, uploadBusy, scope } = useAppActions();
  const scopeKey = scope ? dataScopeKey(scope) : undefined;
  const [filter, setFilter] = useState<Filter>("all");
  const [sort, setSort] = useState<Sort>("newest");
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

  const filtered = useMemo(() => {
    if (!workouts.data) return [];
    const rows = workouts.data.filter((workout) => matchesFilter(workout, filter));
    const sorted = [...rows];
    sorted.sort((a, b) => {
      if (sort === "longest") return b.durationSeconds - a.durationSeconds;
      if (sort === "distance") return b.distanceMeters - a.distanceMeters;
      if (sort === "vo2") return (b.vo2Max ?? 0) - (a.vo2Max ?? 0);
      return b.start.localeCompare(a.start);
    });
    return sorted;
  }, [workouts.data, filter, sort]);

  const all = workouts.data ?? [];
  const totalTime = sum(all, (workout) => workout.durationSeconds);
  const totalDistance = sum(all, (workout) => workout.distanceMeters);
  const filterOptions = FILTERS.map((option) => {
    const kind = FILTER_KIND[option.value];
    return {
      ...option,
      mark: kind ? (
        <span className="segmented-dot" style={{ background: sportColor(kind) }} />
      ) : undefined,
    };
  });

  return (
    <>
      <PageHeader
        title="Workouts"
        subtitle={
          all.length > 0
            ? `${all.length} sessions in the last 30 days · ${formatDuration(totalTime)} · ${formatDistance(totalDistance)}. ${
                all.filter((workout) => workout.hasRoute).length
              } have a route.`
            : "Sessions recorded by the watch."
        }
      />

      <div className="section-head" style={{ marginTop: 0 }}>
        <Segmented label="Workout type" value={filter} options={filterOptions} onChange={setFilter} />
        <div className="inline">
          <label className="small muted" htmlFor="workout-sort">
            Sort
          </label>
          <select
            id="workout-sort"
            className="input"
            value={sort}
            onChange={(event) => setSort(event.target.value as Sort)}
            style={{ height: 32 }}
          >
            {SORTS.map((option) => (
              <option key={option.value} value={option.value}>
                {option.label}
              </option>
            ))}
          </select>
        </div>
      </div>

      <Panel
        title="Sessions"
        note={
          filtered.length === all.length
            ? `${filtered.length} in the window`
            : `${filtered.length} of ${all.length} shown`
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
              The watch returned no workouts for the last 30 days.
            </EmptyState>
          )
        ) : filtered.length === 0 ? (
          <EmptyState
            title="No sessions of that kind"
            action={
              <button type="button" className="btn btn-sm" onClick={() => setFilter("all")}>
                Show all workouts
              </button>
            }
          >
            The filter is narrowing every row; {all.length} sessions are in the window.
          </EmptyState>
        ) : (
          <>
          <div className="workout-cards">
            {filtered.map((workout) => (
              <Link key={workout.id} className="workout-card" to={`/workouts/${workout.id}`}>
                <div className="spread">
                  <span className="list-title workout-kind">
                    <WorkoutKindIcon kind={workout.kind} color={sportColor(workout.kind)} />
                    {workout.kindLabel}
                  </span>
                  <span className="num" style={{ fontWeight: 500 }}>
                    {workout.distanceMeters > 0 ? formatDistance(workout.distanceMeters) : formatDuration(workout.durationSeconds)}
                  </span>
                </div>
                <div className="list-sub">
                  {formatDate(isoDateOf(workout.start))} · {isoClock(workout.start)} · {formatDuration(workout.durationSeconds)}
                </div>
                <div className="list-sub">
                  {workout.paceSecondsPerKm === null ? "No pace" : formatPace(workout.paceSecondsPerKm)} ·{" "}
                  {workout.avgHeartRate === null ? "No heart rate" : `${formatInt(workout.avgHeartRate)} bpm`} ·{" "}
                  {workout.vo2Max === null ? "No VO₂max" : `VO₂max ${workout.vo2Max.toFixed(1)}`}
                </div>
              </Link>
            ))}
          </div>
          <div className="table-wrap workout-table" style={{ maxHeight: 640, overflowY: "auto" }}>
            <table className="table">
              <caption className="sr-only">Workouts, newest first unless sorted otherwise</caption>
              <thead>
                <tr>
                  <th scope="col" className="num col-date">Date</th>
                  <th scope="col" className="col-kind">Workout</th>
                  <th scope="col" className="num">Distance</th>
                  <th scope="col" className="num">Time</th>
                  <th scope="col" className="num">Pace</th>
                  <th scope="col" className="num">Avg HR</th>
                  <th scope="col" className="num col-vo2">VO₂max</th>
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
                      void navigate(`/workouts/${workout.id}`);
                    }}
                    style={{ cursor: "pointer" }}
                  >
                    <td className="num col-date">
                      <Link className="row-link" to={`/workouts/${workout.id}`}>
                        {formatDate(isoDateOf(workout.start))}
                      </Link>
                    </td>
                    <td className="identity col-kind">
                      <span className="workout-kind">
                        <WorkoutKindIcon kind={workout.kind} color={sportColor(workout.kind)} />
                        <Link to={`/workouts/${workout.id}`}>{workout.kindLabel}</Link>
                      </span>
                      <div className="sub">
                        {isoClock(workout.start)}
                        {workout.hasRoute ? " · GPS track" : ""}
                      </div>
                    </td>
                    <td className="num">{workout.distanceMeters > 0 ? formatDistance(workout.distanceMeters) : "—"}</td>
                    <td className="num">{formatDuration(workout.durationSeconds)}</td>
                    <td className="num">{workout.paceSecondsPerKm === null ? "—" : formatPace(workout.paceSecondsPerKm)}</td>
                    <td className="num">{workout.avgHeartRate === null ? "—" : `${formatInt(workout.avgHeartRate)} bpm`}</td>
                    <td className="num col-vo2">{workout.vo2Max === null ? "—" : workout.vo2Max.toFixed(1)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          </>
        )}
        {all.length > 0 ? (
          <div className="table-foot">
            <span>
              {formatDay(isoDateOf(all[all.length - 1].start))} – {formatDay(isoDateOf(all[0].start))}
            </span>
            <span>
              {formatDuration(totalTime)} · {formatDistance(totalDistance)}
            </span>
          </div>
        ) : null}
      </Panel>
    </>
  );
}
