/**
 * The day band: the screen's signature element. Three channels of one day (steps, heart rate,
 * stress) as small multiples on one midnight-to-midnight axis, with the workout's span marked
 * across all three. This is the shape only a watch read gives: samples through the day, not a
 * daily total.
 *
 * Each channel is drawn in a fixed viewBox stretched to its own grid column, so a line can never
 * leave the panel: the label column is outside the drawing, not part of its width.
 */

import type { HourlySample } from "../../data/types";
import { formatInt } from "../../data/format";
import { areaColor, areaSoft, areaTint } from "../../lib/palette";

const HEIGHT = 72;
const VIEW_WIDTH = 240;

type ChannelKey = "steps" | "heartRate" | "stress";

/** Each channel has one hue family; the bar channels keep a strong/mid pair within it. */
const CHANNEL_COLORS: Record<ChannelKey, { strong: string; soft: string }> = {
  steps: { strong: areaColor("activity"), soft: areaTint("activity") },
  heartRate: { strong: areaColor("heart"), soft: areaTint("heart") },
  stress: { strong: areaColor("stress"), soft: areaTint("stress") },
};

function stepsMax(hourly: HourlySample[]): number {
  const max = Math.max(1, ...hourly.map((hour) => hour.steps ?? 0));
  const step = max > 800 ? 500 : max > 400 ? 250 : max > 200 ? 100 : 50;
  return Math.ceil(max / step) * step;
}

function valuesRange(hourly: HourlySample[], key: "heartRate" | "stress"): [number, number] {
  const values = hourly
    .map((hour) => hour[key])
    .filter((value): value is number => value !== null && value !== undefined);
  if (values.length === 0) return [0, 100];
  return [Math.min(...values), Math.max(...values)];
}

export interface DayBandWorkout {
  startHour: number;
  endHour: number;
  label: string;
}

export function DayBand({
  hourly,
  workout = null,
  workouts = [],
  stepsRecorded = true,
  isToday = true,
}: {
  hourly: HourlySample[];
  /** One workout span; kept for the single-workout callers and tests. */
  workout?: DayBandWorkout | null;
  /** Every workout recorded on the day, so two sessions shade two spans. */
  workouts?: DayBandWorkout[];
  /** False when the day has no saved steps; the channel then prints a dash, not a zero. */
  stepsRecorded?: boolean;
  /** Past days say "that day" rather than "today" in the readout. */
  isToday?: boolean;
}) {
  const spans = workouts.length > 0 ? workouts : workout ? [workout] : [];
  const maxSteps = stepsMax(hourly);
  const [hrMin, hrMax] = valuesRange(hourly, "heartRate");
  const [stressMin, stressMax] = valuesRange(hourly, "stress");

  const steps = stepsRecorded ? hourly.map((hour) => hour.steps ?? null) : hourly.map(() => null);
  const heart = hourly.map((hour) => hour.heartRate ?? null);
  const stress = hourly.map((hour) => hour.stress ?? null);
  const hasStress = stress.some((value) => value !== null);

  return (
    <div className="dayband">
      {spans.length > 0 ? (
        <div className="dayband-legend">
          <span className="dayband-legend-swatch" aria-hidden />
          {spans.length === 1
            ? `Workout · ${spans[0].label}`
            : `${spans.length} workouts · ${spans.map((span) => span.label).join(" · ")}`}
        </div>
      ) : null}

      <Channel
        label="Steps"
        channel="steps"
        value={
          stepsRecorded
            ? `${formatInt(hourly.reduce((sum, hour) => sum + (hour.steps ?? 0), 0))}`
            : "—"
        }
        hint={stepsRecorded ? "per hour" : "No data"}
        values={steps}
        max={maxSteps}
        kind="bars"
        spans={spans}
      />
      <Channel
        label="Heart rate"
        channel="heartRate"
        value={`${hrMin}–${hrMax} bpm`}
        hint="per minute"
        values={heart}
        min={hrMin}
        max={hrMax}
        kind="line"
        spans={spans}
      />
      {hasStress ? (
        <Channel
          label="Stress"
          channel="stress"
          value={`${stressMin}–${stressMax} / 100`}
          hint="per hour"
          values={stress}
          min={0}
          max={100}
          kind="bars"
          spans={spans}
        />
      ) : (
        <div className="dayband-row">
          <div className="dayband-label">
            <span className="dayband-name">Stress</span>
            <span className="dayband-value">—</span>
            <span className="dayband-hint">Not available from this watch</span>
          </div>
          <div className="dayband-plot" aria-hidden />
        </div>
      )}

      <div className="dayband-axis-row">
        <span className="dayband-axis-spacer" aria-hidden />
        <div className="dayband-axis" aria-hidden>
          <span>00:00</span>
          <span>06:00</span>
          <span>12:00</span>
          <span>18:00</span>
          <span>24:00</span>
        </div>
      </div>
      <div className="chart-readout">
        <span>
          {spans.length > 1
            ? "Shaded time is inside the workouts."
            : spans.length === 1
              ? "Shaded time is inside the workout."
              : isToday
                ? "No workout recorded today."
                : "No workout recorded that day."}
        </span>
      </div>
    </div>
  );
}

function Channel({
  label,
  channel,
  value,
  hint,
  values,
  min = 0,
  max,
  kind,
  spans,
}: {
  label: string;
  channel: ChannelKey;
  value: string;
  hint: string;
  values: (number | null)[];
  min?: number;
  max: number;
  kind: "bars" | "line";
  spans: DayBandWorkout[];
}) {
  const height = HEIGHT;
  const colors = CHANNEL_COLORS[channel];
  const barStep = VIEW_WIDTH / 24;
  const barWidth = barStep - 2.5;
  const y = (value: number) => height - 3 - ((value - min) / Math.max(1, max - min)) * (height - 10);

  const path: string[] = [];
  values.forEach((value, index) => {
    if (value === null) return;
    path.push(`${path.length === 0 ? "M" : "L"}${(index + 0.5) * barStep},${y(value)}`);
  });

  return (
    <div className="dayband-row">
      <div className="dayband-label">
        <span className="dayband-name">{label}</span>
        <span className="dayband-value">{value}</span>
        <span className="dayband-hint">{hint}</span>
      </div>
      <div className="dayband-plot">
        <svg
          viewBox={`0 0 ${VIEW_WIDTH} ${height}`}
          preserveAspectRatio="none"
          width="100%"
          height={height}
          aria-hidden
          focusable="false"
        >
          <line
            x1={0}
            x2={VIEW_WIDTH}
            y1={y(min)}
            y2={y(min)}
            vectorEffect="non-scaling-stroke"
            style={{ stroke: "var(--grid)", strokeWidth: 1 }}
          />
          <line
            x1={0}
            x2={VIEW_WIDTH}
            y1={height - 3}
            y2={height - 3}
            vectorEffect="non-scaling-stroke"
            style={{ stroke: "var(--control)", strokeWidth: 1 }}
          />
          {spans.map((span, index) => {
            const start = Math.max(0, span.startHour);
            const end = Math.min(24, span.endHour);
            if (end <= start) return null;
            return (
              <rect
                key={`${start}-${end}-${index}`}
                x={(start / 24) * VIEW_WIDTH}
                y={0}
                width={((end - start) / 24) * VIEW_WIDTH}
                height={height}
                style={{ fill: areaSoft("workouts") }}
              />
            );
          })}
          {kind === "bars"
            ? values.map((value, index) =>
                value === null ? null : (
                  <rect
                    key={index}
                    x={index * barStep + (barStep - barWidth) / 2}
                    y={y(value)}
                    width={barWidth}
                    height={Math.max(1, height - 3 - y(value))}
                    rx={0}
                    style={{ fill: index === values.length - 1 ? colors.strong : colors.soft }}
                  >
                    <title>{`${String(index).padStart(2, "0")}:00 · ${value}`}</title>
                  </rect>
                ),
              )
            : null}
          {kind === "line" ? (
            <path
              d={path.join(" ")}
              fill="none"
              vectorEffect="non-scaling-stroke"
              style={{ stroke: colors.strong, strokeWidth: 2, strokeLinecap: "round", strokeLinejoin: "round" }}
            />
          ) : null}
        </svg>
      </div>
    </div>
  );
}
