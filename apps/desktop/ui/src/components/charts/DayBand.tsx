/**
 * The day band: the screen's signature element. Three channels of one day (steps, heart rate,
 * stress) as small multiples on one midnight-to-midnight axis, with the workout's span marked
 * across all three. This is the shape only a watch read gives: per-minute samples, not a daily
 * total.
 */

import type { HourlySample } from "../../data/types";
import { formatInt } from "../../data/format";
import { useMeasure } from "../../lib/useMeasure";

const HEIGHT = 54;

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

export function DayBand({
  hourly,
  workout,
}: {
  hourly: HourlySample[];
  workout: { startHour: number; endHour: number; label: string } | null;
}) {
  const [ref, width] = useMeasure<HTMLDivElement>();
  const plotWidth = Math.max(0, width);
  const maxSteps = stepsMax(hourly);
  const [hrMin, hrMax] = valuesRange(hourly, "heartRate");
  const [stressMin, stressMax] = valuesRange(hourly, "stress");
  const spanStart = workout ? Math.max(0, workout.startHour) : 0;
  const spanEnd = workout ? Math.min(24, workout.endHour) : 0;
  const hasSpan = workout !== null && plotWidth > 0;

  const steps = hourly.map((hour) => hour.steps ?? null);
  const heart = hourly.map((hour) => hour.heartRate ?? null);
  const stress = hourly.map((hour) => hour.stress ?? null);

  return (
    <div className="dayband" ref={ref}>
      {workout ? (
        <div
          className="dayband-annotation"
          style={{ left: `${(spanStart / 24) * 100}%`, width: `${((spanEnd - spanStart) / 24) * 100}%` }}
        >
          <span>{workout.label}</span>
        </div>
      ) : null}

      <Channel
        label="Steps"
        value={`${formatInt(hourly.reduce((sum, hour) => sum + (hour.steps ?? 0), 0))}`}
        hint="per hour"
        width={plotWidth}
        values={steps}
        max={maxSteps}
        kind="bars"
        span={hasSpan ? [spanStart, spanEnd] : null}
      />
      <Channel
        label="Heart rate"
        value={`${hrMin}–${hrMax} bpm`}
        hint="per minute"
        width={plotWidth}
        values={heart}
        min={hrMin}
        max={hrMax}
        kind="line"
        span={hasSpan ? [spanStart, spanEnd] : null}
      />
      <Channel
        label="Stress"
        value={`${stressMin}–${stressMax} / 100`}
        hint="per hour"
        width={plotWidth}
        values={stress}
        min={0}
        max={100}
        kind="bars"
        span={hasSpan ? [spanStart, spanEnd] : null}
      />

      <div className="dayband-axis" aria-hidden>
        <span>00:00</span>
        <span>06:00</span>
        <span>12:00</span>
        <span>18:00</span>
        <span>24:00</span>
      </div>
      <div className="chart-readout">
        <span>
          {workout ? `${workout.label} is marked across all three rows.` : "No workout recorded today."}
        </span>
      </div>
    </div>
  );
}

function Channel({
  label,
  value,
  hint,
  width,
  values,
  min = 0,
  max,
  kind,
  span,
}: {
  label: string;
  value: string;
  hint: string;
  width: number;
  values: (number | null)[];
  min?: number;
  max: number;
  kind: "bars" | "line";
  span: [number, number] | null;
}) {
  const height = HEIGHT;
  const barStep = width / 24;
  const barWidth = Math.max(1, barStep - Math.min(5, barStep * 0.25));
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
      <svg
        width={Math.max(0, width)}
        height={height}
        aria-hidden
        style={{ display: "block", overflow: "visible" }}
      >
        <line x1={0} x2={width} y1={y(min)} y2={y(min)} style={{ stroke: "var(--grid)", strokeWidth: 1 }} />
        <line
          x1={0}
          x2={width}
          y1={height - 3}
          y2={height - 3}
          style={{ stroke: "var(--control)", strokeWidth: 1 }}
        />
        {span ? (
          <rect
            x={(span[0] / 24) * width}
            y={0}
            width={((span[1] - span[0]) / 24) * width}
            height={height}
            style={{ fill: "var(--accent-soft)" }}
          />
        ) : null}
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
                  style={{ fill: index === values.length - 1 ? "var(--chart-1)" : "var(--chart-1-60)" }}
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
            style={{ stroke: "var(--chart-1)", strokeWidth: 2, strokeLinecap: "round", strokeLinejoin: "round" }}
          />
        ) : null}
      </svg>
    </div>
  );
}
