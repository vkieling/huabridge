/**
 * Bedtime and wake time per night on one 18:00–12:00 axis, with the median bedtime as a dashed
 * reference. The bar's start is the bedtime and its end the wake-up, so a drifting schedule is
 * visible without reading each row.
 */

import type { SleepConsistency } from "../../data/types";
import { areaTint } from "../../lib/palette";
import { useMeasure } from "../../lib/useMeasure";

const SPAN = 18 * 60;

export function SleepWindowChart({ consistency }: { consistency: SleepConsistency }) {
  const [ref, width] = useMeasure<HTMLDivElement>();
  const rows = consistency.nights.slice(-14);
  const rowHeight = 16;
  const labelWidth = 44;
  const plotWidth = Math.max(0, width - labelWidth);
  const height = rows.length * rowHeight + 22;
  const x = (minutes: number) => labelWidth + (minutes / SPAN) * plotWidth;

  const ticks = [18, 21, 0, 3, 6, 9, 12].map((hour) => ({
    label: `${String(hour).padStart(2, "0")}:00`,
    minutes: ((hour + 24 - 18) % 24) * 60,
  }));

  return (
    <div className="chart" ref={ref}>
      <svg width={width || 0} height={height} role="img" aria-label="Bedtime and wake time for the last fourteen nights">
        {ticks.map((tick) => (
          <g key={tick.label}>
            <line
              x1={x(tick.minutes)}
              x2={x(tick.minutes)}
              y1={0}
              y2={rows.length * rowHeight}
              style={{ stroke: "var(--grid)", strokeWidth: 1 }}
            />
            <text x={x(tick.minutes)} y={height - 6} textAnchor="middle" className="chart-axis">
              {tick.label}
            </text>
          </g>
        ))}

        <line
          x1={x(consistency.medianBedMinutes)}
          x2={x(consistency.medianBedMinutes)}
          y1={0}
          y2={rows.length * rowHeight}
          style={{ stroke: "var(--faint)", strokeWidth: 1, strokeDasharray: "3 3" }}
        />

        {rows.map((night, index) => {
          const left = x(Math.max(0, night.bedMinutes));
          const right = x(Math.min(SPAN, night.wakeMinutes));
          return (
            <g key={night.date}>
              <text x={0} y={index * rowHeight + 11} className="chart-axis">
                {night.date.slice(8, 10)} Nov
              </text>
              <rect
                x={Math.max(labelWidth, left)}
                y={index * rowHeight + 3}
                width={Math.max(2, right - Math.max(labelWidth, left))}
                height={9}
                rx={2}
                style={{ fill: areaTint("sleep", 55) }}
              >
                <title>{`${night.date}: asleep ${Math.floor(night.asleepMinutes / 60)} h ${night.asleepMinutes % 60} m`}</title>
              </rect>
            </g>
          );
        })}
      </svg>
    </div>
  );
}
