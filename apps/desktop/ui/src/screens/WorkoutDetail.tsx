/**
 * One workout: was that session what it looked like?
 *
 * The summary numbers lead, then the two distributions the watch actually records — time in heart
 * rate zones and pace per kilometre — then the dense sample series and the route. The route map
 * loads no tiles until the user confirms the provider warning here (or turns them on in Settings),
 * so opening a workout reveals nothing to a server by default.
 */

import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { Link, useLocation, useParams } from "react-router-dom";

import { dataSource, errorMessage } from "../data";
import { HR_MAX_SOURCE_LABEL, HR_RESTING_SOURCE_LABEL, hrZoneMethodLabel } from "../data/derive";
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
import type { ExportFormat, WorkoutDetail as WorkoutDetailModel, WorkoutSplit } from "../data/types";
import { keys } from "../lib/keys";
import { usePrefs } from "../lib/prefs";
import { routePanelKey } from "../lib/route-map-state";
import ExportDialog from "../components/ExportDialog";
import { WorkoutRoutePanel } from "../components/WorkoutRoutePanel";
import { TimeSeriesChart } from "../components/charts/TimeSeriesChart";
import { areaStyle } from "../components/areas";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  PanelLink,
} from "../components/ui";
import { areaColor, areaTint, hrZoneColor, hrZoneSoftColor } from "../lib/palette";

const ZONE_FILLS = [1, 2, 3, 4, 5].map((zone) => hrZoneColor(zone));

export default function WorkoutDetail() {
  const params = useParams();
  const location = useLocation();
  const id = params.id ?? "";
  // The list keeps its filter, sort and range in the query string, so the way back restores them.
  const listHref = `/workouts${location.search}`;
  const [prefs, setPrefs] = usePrefs();
  const [exportOpen, setExportOpen] = useState(false);
  const workout = useQuery({ queryKey: keys.workout(id), queryFn: () => dataSource.workout(id) });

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
          <PanelLink to={listHref}>← All workouts</PanelLink>
        </div>
      </>
    );
  }

  const detail = workout.data;
  if (detail.number === 0) {
    return (
      <>
        <PageHeader title="Workout" subtitle="This session is not in the local store." />
        <EmptyState title="This workout is not in the store" action={<Link className="btn btn-sm" to={listHref}>Back to the list</Link>}>
          The local store has no workout with that reference. A session appears here once the
          Workouts area has stored it; older stored sessions stay reachable with All stored.
        </EmptyState>
      </>
    );
  }

  const hasSamples = detail.samples.some((sample) => sample.heartRate !== null);
  const hasUsableGps = detail.export.gpx;

  return (
    <>
      <div className="small" style={{ marginBottom: 10 }}>
        <Link className="link" to={listHref}>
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
          <>
            <button type="button" className="btn" onClick={() => setExportOpen(true)}>
              Export
            </button>
            {detail.hasRoute ? (
              <Link className="btn" to="/app-settings#maps">
                Map settings
              </Link>
            ) : null}
          </>
        }
      />

      <section className="kpi-strip" aria-label="Workout totals">
        <div className="kpi">
          <span className="kpi-label" style={areaStyle("activity")}>
            <span className="stat-area-dot" aria-hidden />
            Distance
          </span>
          <span className="kpi-value">{detail.distanceMeters > 0 ? formatDistance(detail.distanceMeters) : "—"}</span>
          <span className="kpi-sub">{detail.hasRoute ? "Route recorded" : "No track recorded"}</span>
        </div>
        <div className="kpi">
          <span className="kpi-label" style={areaStyle("activity")}>
            <span className="stat-area-dot" aria-hidden />
            Time
          </span>
          <span className="kpi-value">{formatDuration(detail.durationSeconds)}</span>
          <span className="kpi-sub">Total time</span>
        </div>
        <div className="kpi">
          <span className="kpi-label" style={areaStyle("activity")}>
            <span className="stat-area-dot" aria-hidden />
            Pace
          </span>
          <span className="kpi-value">
            {detail.paceSecondsPerKm === null ? "—" : formatPaceValue(detail.paceSecondsPerKm)}
            {detail.paceSecondsPerKm !== null ? <span className="unit">/km</span> : null}
          </span>
          <span className="kpi-sub">{detail.splits.length > 0 ? `${detail.splits.length} km splits` : "Not a distance session"}</span>
        </div>
        <div className="kpi">
          <span className="kpi-label" style={areaStyle("heart")}>
            <span className="stat-area-dot" aria-hidden />
            Average heart rate
          </span>
          <span className="kpi-value">
            {detail.avgHeartRate === null ? "—" : formatInt(detail.avgHeartRate)}
            {detail.avgHeartRate !== null ? <span className="unit">bpm</span> : null}
          </span>
          <span className="kpi-sub">
            {detail.minHeartRate ?? "—"}–{detail.maxHeartRate ?? "—"} bpm
          </span>
        </div>
        <div className="kpi">
          <span className="kpi-label" style={areaStyle("calories")}>
            <span className="stat-area-dot" aria-hidden />
            Calories
          </span>
          <span className="kpi-value">{formatInt(detail.kcal)}</span>
          <span className="kpi-sub">Active calories</span>
        </div>
        <div className="kpi">
          <span className="kpi-label" style={areaStyle("workouts")}>
            <span className="stat-area-dot" aria-hidden />
            VO₂max
          </span>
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
          note={`${detail.samples.length} samples at the watch's interval · one series, no smoothing${
            detail.zones.length > 0 ? "; shaded bands are the heart-rate zones" : ""
          }.`}
        >
          {hasSamples ? (
            <TimeSeriesChart
              points={detail.samples
                .filter((sample) => sample.heartRate !== null)
                .map((sample) => ({ t: sample.t, value: sample.heartRate }))}
              height={230}
              ariaLabel={`Heart rate during the ${detail.kindLabel.toLowerCase()}`}
              unit="bpm"
              color={areaColor("heart")}
              bands={detail.zones
                .filter((zone) => zone.maxBpm > zone.minBpm)
                .map((zone) => ({
                  from: zone.minBpm,
                  to: zone.maxBpm,
                  color: hrZoneSoftColor(zone.zone),
                }))}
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
          note={zoneReferenceNote(detail)}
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
        <WorkoutRoutePanel
          key={routePanelKey(detail.id, prefs.tileUrl, prefs.mapTiles)}
          detail={detail}
          prefs={prefs}
          onPrefsChange={setPrefs}
        />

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

      <ExportDialog
        open={exportOpen}
        onOpenChange={setExportOpen}
        title="Export workout"
        description={
          <>
            {detail.kindLabel} · {formatDay(isoDateOf(detail.start))} · {formatDuration(detail.durationSeconds)}
          </>
        }
        note="The saved file contains only what the watch recorded; absent heart rate, altitude or route stay absent. TCX needs a recorded distance and calorie count, so a missing one disables it instead of writing a fake zero."
        options={[
          {
            value: "gpx",
            label: "GPX · GPS track",
            description: "Position, altitude and time for map services.",
            disabled: !hasUsableGps,
            disabledReason: "This session has no usable GPS track.",
          },
          {
            value: "tcx",
            label: "TCX · training activity",
            description: "Time, heart rate and the route where each was recorded. Works indoors.",
            disabled: !detail.export.tcx,
            disabledReason: detail.export.tcxReason
              ? `TCX cannot be written: ${detail.export.tcxReason}.`
              : "TCX cannot represent this session's mandatory fields.",
          },
        ]}
        privacy={
          <>
            <strong>This file contains personal health data{hasUsableGps ? " and the recorded route" : ""}.</strong>{" "}
            HuaBridge writes it with owner-only permissions inside its private exports folder; share it deliberately.
          </>
        }
        onSave={(format) =>
          dataSource.exportWorkout(detail.id, (format === "gpx" ? "gpx" : "tcx") as ExportFormat)
        }
        onReveal={() => dataSource.revealExports()}
      />
    </>
  );
}

function zoneReferenceNote(detail: WorkoutDetailModel): string {
  const method =
    detail.hrZoneMethodSource === "workout"
      ? `${hrZoneMethodLabel(detail.hrZoneMethod)}, recorded in this workout`
      : detail.hrZoneMethodSource === "fallback"
        ? "maximum heart rate, because the workout recorded no method"
        : `${hrZoneMethodLabel(detail.hrZoneMethod)}, from App settings`;
  const correction =
    detail.hrMaxCorrection > 0 ? `, ${detail.hrMaxCorrection} bpm less for the posture` : "";
  return `Method: ${method}. Max ${detail.hrMaxReference} bpm (${HR_MAX_SOURCE_LABEL[detail.hrMaxSource]}${correction}); resting ${detail.restingHrReference} bpm (${HR_RESTING_SOURCE_LABEL[detail.restingHrSource]}).`;
}

function ZoneBlock({ detail }: { detail: WorkoutDetailModel }) {
  const total = detail.zones.reduce((sum, zone) => sum + zone.seconds, 0);
  if (total === 0) {
    const z1 = detail.zones[0]?.minBpm ?? 0;
    return (
      <EmptyState title="No zone time">
        {z1 > 0
          ? `The samples never reached ${z1} bpm, the start of Z1, so no zone time was counted.`
          : "This session has no heart-rate reference, so no zone time was counted."}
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
      <p className="note-text">
        A sample below Z1 sits outside the five zones and is not counted. Each sample counts the
        time until the next reading, capped at 60 seconds so a pause cannot inflate a zone.
      </p>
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
                    style={{
                      width: `${Math.round((fastest / split.paceSecondsPerKm) * 72)}px`,
                      background:
                        split.paceSecondsPerKm === fastest
                          ? areaColor("activity")
                          : areaTint("activity"),
                    }}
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
