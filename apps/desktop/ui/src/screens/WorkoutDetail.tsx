/**
 * One workout: was that session what it looked like?
 *
 * The summary numbers lead, then the two distributions the watch actually records — time in heart
 * rate zones and pace per kilometre — then the dense sample series and the route. The route map
 * loads no tiles until the user confirms the provider warning here (or turns them on in Settings),
 * so opening a workout reveals nothing to a server by default.
 */

import { useQuery } from "@tanstack/react-query";
import { lazy, Suspense, useState, type ReactNode } from "react";
import { Link, useParams } from "react-router-dom";

import { dataSource, errorMessage } from "../data";
import {
  formatDate,
  formatDay,
  formatDistance,
  formatDuration,
  formatInt,
  formatPace,
  formatPaceValue,
  isoClock,
  isoDateOf,
} from "../data/format";
import type { WorkoutDetail as WorkoutDetailModel, WorkoutSplit } from "../data/types";
import { keys } from "../lib/keys";
import { describeTileProvider } from "../lib/map-tiles";
import { usePrefs } from "../lib/prefs";
import { MapTilesWarning, TileAttribution } from "../components/MapTiles";
import { TimeSeriesChart } from "../components/charts/TimeSeriesChart";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  PanelLink,
} from "../components/ui";

// The map library is only needed when a route is on screen.
const RouteMap = lazy(() => import("../components/RouteMap").then((module) => ({ default: module.RouteMap })));

const ZONE_FILLS = [
  "var(--chart-1-20)",
  "var(--chart-1-40)",
  "var(--chart-1-60)",
  "var(--chart-1-80)",
  "var(--chart-1)",
];

export default function WorkoutDetail() {
  const params = useParams();
  const id = params.id ?? "";
  const [prefs, setPrefs] = usePrefs();
  const workout = useQuery({ queryKey: keys.workout(id), queryFn: () => dataSource.workout(id) });
  const [confirmTiles, setConfirmTiles] = useState(false);
  const [tileFailure, setTileFailure] = useState(false);
  const [tileRetry, setTileRetry] = useState(0);

  if (workout.isPending) {
    return (
      <>
        <PageHeader title="Workout" subtitle="Reading the summary, samples and route." />
        <Panel title="Workout">
          <LoadingBlock rows={4} />
        </Panel>
      </>
    );
  }

  if (workout.isError) {
    return (
      <>
        <PageHeader title="Workout" subtitle="The session could not be read." />
        <ErrorBlock message={errorMessage(workout.error)} onRetry={() => void workout.refetch()} />
        <div style={{ marginTop: 16 }}>
          <PanelLink to="/workouts">← All workouts</PanelLink>
        </div>
      </>
    );
  }

  const detail = workout.data;
  if (detail.number === 0) {
    return (
      <>
        <PageHeader title="Workout" subtitle="This session is not in the last 30 days." />
        <EmptyState title="This workout is not in the store" action={<Link className="btn btn-sm" to="/workouts">Back to the list</Link>}>
          The watch has no workout with that reference in the last 30 days.
        </EmptyState>
      </>
    );
  }

  const hasSamples = detail.samples.some((sample) => sample.heartRate !== null);
  const tileProvider = describeTileProvider(prefs.tileUrl);
  const tilesOn = prefs.mapTiles && tileProvider.kind !== "invalid";
  const tilesFailed = tilesOn && tileFailure;

  function setMapTiles(next: boolean): void {
    setPrefs({ mapTiles: next });
    setConfirmTiles(false);
    setTileFailure(false);
    setTileRetry(0);
  }

  let routeNote: ReactNode;
  if (!detail.hasRoute) {
    routeNote = "No track for this session.";
  } else if (tilesFailed) {
    routeNote = "Tiles did not load. The route is drawn on a plain ground.";
  } else if (tileProvider.kind === "invalid") {
    routeNote = prefs.mapTiles
      ? `Tiles are switched on, but the tile URL is not usable: ${tileProvider.reason} The route is drawn on a plain ground.`
      : "No tiles loaded. The route is drawn on a plain ground.";
  } else if (prefs.mapTiles) {
    routeNote = (
      <>
        Map tiles on: <TileAttribution provider={tileProvider} />. The provider sees the map area
        you view.
      </>
    );
  } else {
    routeNote = "No tiles loaded. The route is drawn on a plain ground.";
  }

  return (
    <>
      <div className="small" style={{ marginBottom: 10 }}>
        <Link className="link" to="/workouts">
          ← All workouts
        </Link>
      </div>
      <PageHeader
        title={`${detail.kindLabel} · ${formatDay(isoDateOf(detail.start))}`}
        subtitle={
          <>
            {formatDate(isoDateOf(detail.start))} at {isoClock(detail.start)} ·{" "}
            {formatDuration(detail.durationSeconds)}
            {detail.distanceMeters > 0 ? ` · ${formatDistance(detail.distanceMeters)}` : ""}
          </>
        }
        actions={
          detail.hasRoute ? (
            <Link className="btn" to="/settings">
              Map settings
            </Link>
          ) : undefined
        }
      />

      <section className="kpi-strip" aria-label="Workout totals">
        <div className="kpi">
          <span className="kpi-label">Distance</span>
          <span className="kpi-value">{detail.distanceMeters > 0 ? formatDistance(detail.distanceMeters) : "—"}</span>
          <span className="kpi-sub">{detail.hasRoute ? "Route recorded" : "No track recorded"}</span>
        </div>
        <div className="kpi">
          <span className="kpi-label">Time</span>
          <span className="kpi-value">{formatDuration(detail.durationSeconds)}</span>
          <span className="kpi-sub">Total time</span>
        </div>
        <div className="kpi">
          <span className="kpi-label">Pace</span>
          <span className="kpi-value">
            {detail.paceSecondsPerKm === null ? "—" : formatPaceValue(detail.paceSecondsPerKm)}
            {detail.paceSecondsPerKm !== null ? <span className="unit">/km</span> : null}
          </span>
          <span className="kpi-sub">{detail.splits.length > 0 ? `${detail.splits.length} km splits` : "Not a distance session"}</span>
        </div>
        <div className="kpi">
          <span className="kpi-label">Average heart rate</span>
          <span className="kpi-value">
            {detail.avgHeartRate === null ? "—" : formatInt(detail.avgHeartRate)}
            {detail.avgHeartRate !== null ? <span className="unit">bpm</span> : null}
          </span>
          <span className="kpi-sub">
            {detail.minHeartRate ?? "—"}–{detail.maxHeartRate ?? "—"} bpm
          </span>
        </div>
        <div className="kpi">
          <span className="kpi-label">Calories</span>
          <span className="kpi-value">{formatInt(detail.kcal)}</span>
          <span className="kpi-sub">Active calories</span>
        </div>
        <div className="kpi">
          <span className="kpi-label">VO₂max</span>
          <span className="kpi-value">
            {detail.vo2Max === null ? "—" : detail.vo2Max.toFixed(1)}
            {detail.vo2Max !== null ? <span className="unit">ml/kg/min</span> : null}
          </span>
          <span className="kpi-sub">
            {detail.vo2MaxBaseline === null ? "Estimated by the watch" : `Same-kind median ${detail.vo2MaxBaseline.toFixed(1)}`}
          </span>
        </div>
      </section>

      <div className="section">
        <Panel
          title="Heart rate"
          note={`${detail.samples.length} samples at the watch's interval · one series, no smoothing.`}
        >
          {hasSamples ? (
            <TimeSeriesChart
              points={detail.samples
                .filter((sample) => sample.heartRate !== null)
                .map((sample) => ({ t: sample.t, value: sample.heartRate }))}
              height={230}
              ariaLabel={`Heart rate during the ${detail.kindLabel.toLowerCase()}`}
              unit="bpm"
              formatX={(seconds) => formatDuration(seconds)}
              formatY={(value) => String(Math.round(value))}
              formatValue={(value) => `${formatInt(value)} bpm`}
              reference={detail.avgHeartRate !== null ? { value: detail.avgHeartRate, label: "Average" } : null}
            />
          ) : (
            <EmptyState title="No sample series for this workout">
              This workout was synced without its sample series, so only totals and splits are available.
            </EmptyState>
          )}
        </Panel>
      </div>

      <div className="section row cols-1-1">
        <Panel
          title="Time in heart-rate zones"
          note={`Share of the session at each % of the highest heart rate in the last 30 days (${detail.hrMaxBaseline ?? detail.maxHeartRate ?? "—"} bpm).`}
        >
          <ZoneBlock detail={detail} />
        </Panel>

        <Panel
          title="Splits"
          note={
            detail.splits.length > 0
              ? `${detail.splits.length} splits, last one ${formatDistance(detail.splits[detail.splits.length - 1].distanceMeters)}.`
              : "This session has no usable pace data."
          }
        >
          <SplitsBlock splits={detail.splits} />
        </Panel>
      </div>

      <div className="section row cols-2-1">
        <Panel
          title="Route"
          note={routeNote}
          actions={
            detail.hasRoute ? (
              prefs.mapTiles ? (
                <button type="button" className="btn btn-sm" onClick={() => setMapTiles(false)}>
                  Turn off map tiles
                </button>
              ) : tileProvider.kind !== "invalid" ? (
                <button
                  type="button"
                  className="btn btn-sm"
                  aria-expanded={confirmTiles}
                  onClick={() => setConfirmTiles((open) => !open)}
                >
                  Show map tiles
                </button>
              ) : (
                <Link className="btn btn-sm" to="/settings">
                  Fix tile URL
                </Link>
              )
            ) : undefined
          }
          footer={detail.hasRoute ? <PanelLink to="/settings">Tile provider and map settings</PanelLink> : undefined}
        >
          {confirmTiles && !prefs.mapTiles && tileProvider.kind !== "invalid" ? (
            <div style={{ marginBottom: 12 }}>
              <MapTilesWarning
                provider={tileProvider}
                onLoad={() => setMapTiles(true)}
                onCancel={() => setConfirmTiles(false)}
              />
            </div>
          ) : null}

          {tilesFailed ? (
            <div className="notice notice-warning" role="status" style={{ marginBottom: 12 }}>
              <div className="inline" style={{ gap: 10, justifyContent: "space-between", flexWrap: "wrap" }}>
                <span>
                  <strong>Map tiles did not load.</strong> The route below is drawn without a map.
                </span>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => {
                    setTileFailure(false);
                    setTileRetry((retry) => retry + 1);
                  }}
                >
                  Try again
                </button>
              </div>
            </div>
          ) : null}

          {detail.route.length >= 2 ? (
            <Suspense fallback={<div className="skeleton" style={{ height: 320 }} />}>
              <RouteMap
                key={`${detail.id}-${tileRetry}`}
                route={detail.route}
                tileUrl={tilesOn && !tilesFailed ? prefs.tileUrl : undefined}
                height={320}
                ariaLabel={`Route of the ${detail.kindLabel.toLowerCase()} on ${formatDay(isoDateOf(detail.start))}`}
                onTileFailure={() => setTileFailure(true)}
              />
            </Suspense>
          ) : (
            <EmptyState title="No route for this workout">
              The watch stores a route only for sessions that recorded one.
            </EmptyState>
          )}
        </Panel>

        <Panel title="Session notes" note="From the summary and the sample series">
          <div className="stack-sm">
            <dl className="kv">
              <div className="kv-row">
                <dt>Elevation gain</dt>
                <dd>{detail.elevation ? `${detail.elevation.gainMeters} m` : "—"}</dd>
              </div>
              <div className="kv-row">
                <dt>Elevation loss</dt>
                <dd>{detail.elevation ? `${detail.elevation.lossMeters} m` : "—"}</dd>
              </div>
              <div className="kv-row">
                <dt>Altitude range</dt>
                <dd>{detail.elevation ? `${detail.elevation.minMeters}–${detail.elevation.maxMeters} m` : "—"}</dd>
              </div>
              <div className="kv-row">
                <dt>Aerobic effect</dt>
                <dd>{detail.aerobicTe === null ? "—" : detail.aerobicTe.toFixed(1)}</dd>
              </div>
              <div className="kv-row">
                <dt>Anaerobic effect</dt>
                <dd>{detail.anaerobicTe === null ? "—" : detail.anaerobicTe.toFixed(1)}</dd>
              </div>
              <div className="kv-row">
                <dt>Training load</dt>
                <dd>{detail.load === null ? "—" : formatInt(detail.load)}</dd>
              </div>
            </dl>
            {detail.notes.length > 0 ? (
              <ul className="note-text" style={{ margin: 0, paddingLeft: 18 }}>
                {detail.notes.map((note) => (
                  <li key={note}>{note}</li>
                ))}
              </ul>
            ) : null}
            <p className="note-text">
              VO₂max is estimated from the effort the watch recorded; the watch does not report it directly.
              The distance is the session total, and the splits are measured from the recorded speed.
            </p>
          </div>
        </Panel>
      </div>
    </>
  );
}

function ZoneBlock({ detail }: { detail: WorkoutDetailModel }) {
  const total = detail.zones.reduce((sum, zone) => sum + zone.seconds, 0);
  if (total === 0) {
    return (
      <EmptyState title="No zone time">
        The samples never crossed half of the observed maximum heart rate ({detail.maxHeartRate ?? "—"} bpm).
      </EmptyState>
    );
  }
  return (
    <div className="stack-sm">
      <div className="zone-bar" aria-hidden>
        {detail.zones.map((zone, index) => (
          <span
            key={zone.zone}
            className="zone-seg"
            style={{ width: `${(zone.seconds / total) * 100}%`, background: ZONE_FILLS[index] }}
          />
        ))}
      </div>
      <div className="zone-cards">
        {detail.zones.map((zone, index) => (
          <div className="zone-card" key={zone.zone}>
            <div className="spread">
              <span className="inline" style={{ gap: 8 }}>
                <span
                  className="stage-swatch"
                  style={{ background: ZONE_FILLS[index], width: 10, height: 10, borderRadius: 2 }}
                  aria-hidden
                />
                {zone.label}
              </span>
              <span className="num">{formatDuration(zone.seconds)}</span>
            </div>
            <div className="list-sub">
              {zone.minBpm}–{zone.maxBpm} bpm · {Math.round((zone.seconds / total) * 100)}% of the session
            </div>
          </div>
        ))}
      </div>
      <table className="table zone-table">
        <caption className="sr-only">Time in each heart-rate zone</caption>
        <thead>
          <tr>
            <th scope="col">Zone</th>
            <th scope="col" className="num">Range</th>
            <th scope="col" className="num">Time</th>
            <th scope="col" className="num">Share</th>
          </tr>
        </thead>
        <tbody>
          {detail.zones.map((zone, index) => (
            <tr key={zone.zone}>
              <td>
                <span className="inline" style={{ gap: 8 }}>
                  <span
                    className="stage-swatch"
                    style={{ background: ZONE_FILLS[index], width: 10, height: 10, borderRadius: 2 }}
                    aria-hidden
                  />
                  {zone.label}
                </span>
              </td>
              <td className="num">
                {zone.minBpm}–{zone.maxBpm} bpm
              </td>
              <td className="num">{formatDuration(zone.seconds)}</td>
              <td className="num">{Math.round((zone.seconds / total) * 100)}%</td>
            </tr>
          ))}
        </tbody>
      </table>
      <p className="note-text">A sample below half of the observed maximum sits outside the five zones and is not counted.</p>
    </div>
  );
}

function SplitsBlock({ splits }: { splits: WorkoutSplit[] }) {
  if (splits.length === 0) {
    return (
      <EmptyState title="No splits for this session">
        Splits are built from the per-second speed series, which a strength or yoga session does not carry.
      </EmptyState>
    );
  }
  const fastest = Math.min(...splits.map((split) => split.paceSecondsPerKm));
  return (
    <div>
      <div className="split-cards">
        {splits.map((split) => (
          <div className="split-card" key={split.index}>
            <div className="spread">
              <span className="list-title">Km {split.index}</span>
              <span className="num">{formatPace(split.paceSecondsPerKm)}</span>
            </div>
            <div className="list-sub">
              {formatDuration(split.seconds)} ·{" "}
              {split.elevationGainMeters > 0 ? `+${split.elevationGainMeters} m` : "flat"} ·{" "}
              {split.avgHeartRate === null ? "no heart rate" : `${split.avgHeartRate} bpm`}
            </div>
          </div>
        ))}
      </div>
      <div className="table-wrap split-table">
      <table className="table">
        <caption className="sr-only">Pace per kilometre</caption>
        <thead>
          <tr>
            <th scope="col">Km</th>
            <th scope="col">Pace</th>
            <th scope="col" className="num">Split</th>
            <th scope="col" className="num">Elev.</th>
            <th scope="col" className="num">Avg HR</th>
          </tr>
        </thead>
        <tbody>
          {splits.map((split) => (
            <tr key={split.index}>
              <td className="num">{split.index}</td>
              <td>
                <span className="inline" style={{ gap: 8 }}>
                  <span
                    className={`bar-line${split.paceSecondsPerKm === fastest ? " top" : ""}`}
                    style={{ width: `${Math.round((fastest / split.paceSecondsPerKm) * 72)}px` }}
                    aria-hidden
                  />
                  <span className="num">{formatPace(split.paceSecondsPerKm)}</span>
                </span>
              </td>
              <td className="num">{formatDuration(split.seconds)}</td>
              <td className="num">{split.elevationGainMeters > 0 ? `+${split.elevationGainMeters} m` : "—"}</td>
              <td className="num">{split.avgHeartRate === null ? "—" : `${split.avgHeartRate} bpm`}</td>
            </tr>
          ))}
        </tbody>
      </table>
      </div>
      <div className="table-foot">
        <span>Fastest split draws the longest bar.</span>
        <span>{formatDuration(splits.reduce((sum, split) => sum + split.seconds, 0))} in splits</span>
      </div>
    </div>
  );
}
