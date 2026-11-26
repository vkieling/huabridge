/**
 * Single-series line chart in SVG, for ranges of 7–31 points where a canvas chart is overkill.
 * Straight 2px segments, no point markers above 16 points, no fill, no legend, one dashed
 * reference line when a comparison exists, and a readout of the point under the cursor.
 */

import { useId, useState } from "react";

import { useMeasure } from "../../lib/useMeasure";
import type { AreaKey } from "../../lib/palette";
import { areaColor } from "../../lib/palette";
import { labelIndices, niceTicks } from "./scale";

export interface LineDatum {
  key: string;
  label: string;
  value: number | null;
}

export function LineChart({
  data,
  ariaLabel,
  height = 180,
  unit,
  digits = 0,
  reference,
  showDots,
  formatValue,
  area,
}: {
  data: LineDatum[];
  ariaLabel: string;
  height?: number;
  unit?: string;
  digits?: 0 | 1 | 2;
  reference?: { value: number; label: string } | null;
  showDots?: boolean;
  formatValue?: (value: number) => string;
  /** The area whose hue this series takes; without one it keeps the chart teal. */
  area?: AreaKey;
}) {
  const color = area ? areaColor(area) : "var(--chart-1)";
  const [ref, width] = useMeasure<HTMLDivElement>();
  const titleId = useId();
  const [hovered, setHovered] = useState<number | null>(null);
  const format = formatValue ?? ((value: number) => value.toFixed(digits));

  const margins = { top: 14, right: 8, bottom: 22, left: 40 };
  const plotWidth = Math.max(0, width - margins.left - margins.right);
  const plotHeight = height - margins.top - margins.bottom;
  const values = data.map((entry) => entry.value).filter((value): value is number => value !== null);
  const rawMin = Math.min(...values, reference?.value ?? Number.POSITIVE_INFINITY);
  const rawMax = Math.max(...values, reference?.value ?? 0, 1);
  const padding = Math.max(1, (rawMax - rawMin) * 0.12);
  const ticks = niceTicks(rawMax + padding, 4);
  const min = Math.max(0, Math.min(rawMin - padding, ticks[0]));
  const max = Math.max(ticks.at(-1) ?? rawMax, rawMax + padding);
  const labels = labelIndices(data.length, width < 520 ? 3 : 6);

  const x = (index: number) =>
    margins.left + (data.length <= 1 ? 0 : (index / (data.length - 1)) * plotWidth);
  const y = (value: number) => margins.top + plotHeight - ((value - min) / (max - min)) * plotHeight;

  const segments: string[] = [];
  let current: string[] = [];
  data.forEach((entry, index) => {
    if (entry.value === null) {
      if (current.length > 0) segments.push(current.join(" "));
      current = [];
      return;
    }
    current.push(`${current.length === 0 ? "M" : "L"}${x(index).toFixed(1)},${y(entry.value).toFixed(1)}`);
  });
  if (current.length > 0) segments.push(current.join(" "));

  const hoveredPoint = hovered !== null ? data[hovered] : null;

  return (
    <div className="chart" ref={ref}>
      <div className="chart-readout" aria-live="polite">
        {hoveredPoint ? (
          <>
            <strong>{hoveredPoint.label}</strong>
            <span>
              {hoveredPoint.value === null ? "No reading" : `${format(hoveredPoint.value)}${unit ? ` ${unit}` : ""}`}
            </span>
          </>
        ) : (
          <span aria-hidden="true">&nbsp;</span>
        )}
      </div>
      <svg
        width={width || 0}
        height={height}
        role="img"
        aria-label={ariaLabel}
        aria-describedby={titleId}
        onMouseLeave={() => setHovered(null)}
        onMouseMove={(event) => {
          if (data.length === 0) return;
          const bounds = event.currentTarget.getBoundingClientRect();
          const offset = event.clientX - bounds.left - margins.left;
          const index = Math.round((offset / Math.max(1, plotWidth)) * (data.length - 1));
          setHovered(Math.min(data.length - 1, Math.max(0, index)));
        }}
      >
        <desc id={titleId}>
          {data
            .filter((entry) => entry.value !== null)
            .map((entry) => `${entry.label}: ${format(entry.value as number)}${unit ? ` ${unit}` : ""}`)
            .join(". ")}
        </desc>

        {ticks.map((tick) => (
          <g key={tick}>
            <line
              x1={margins.left}
              x2={margins.left + plotWidth}
              y1={y(tick)}
              y2={y(tick)}
              style={{ stroke: "var(--grid)", strokeWidth: 1 }}
            />
            <text x={margins.left - 8} y={y(tick) + 3} textAnchor="end" className="chart-axis">
              {format(tick)}
            </text>
          </g>
        ))}

        {reference ? (
          <g>
            <line
              x1={margins.left}
              x2={margins.left + plotWidth}
              y1={y(reference.value)}
              y2={y(reference.value)}
              style={{ stroke: "var(--faint)", strokeWidth: 1, strokeDasharray: "4 3" }}
            />
            <text x={margins.left + 4} y={y(reference.value) - 5} className="chart-label">
              {reference.label}
            </text>
          </g>
        ) : null}

        {segments.map((path, index) => (
          <path
            key={index}
            d={path}
            fill="none"
            style={{ stroke: color, strokeWidth: 2, strokeLinejoin: "round", strokeLinecap: "round" }}
          />
        ))}

        {(showDots ?? data.length <= 14) &&
          data.map((entry, index) =>
            entry.value === null ? null : (
              <circle
                key={entry.key}
                cx={x(index)}
                cy={y(entry.value)}
                r={data.length <= 14 ? 2.2 : 1.6}
                style={{ fill: color }}
              />
            ),
          )}

        {hoveredPoint && hoveredPoint.value !== null ? (
          <g>
            <line
              x1={x(hovered as number)}
              x2={x(hovered as number)}
              y1={margins.top}
              y2={margins.top + plotHeight}
              className="chart-crosshair"
            />
            <circle cx={x(hovered as number)} cy={y(hoveredPoint.value)} r={4} className="chart-hover-dot" />
          </g>
        ) : null}

        <line
          x1={margins.left}
          x2={margins.left + plotWidth}
          y1={margins.top + plotHeight}
          y2={margins.top + plotHeight}
          style={{ stroke: "var(--control)", strokeWidth: 1 }}
        />

        {data.map((entry, index) =>
          labels.includes(index) ? (
            <text
              key={`label-${entry.key}`}
              x={x(index)}
              y={height - 6}
              textAnchor={index === 0 ? "start" : index === data.length - 1 ? "end" : "middle"}
              className="chart-axis"
            >
              {entry.label}
            </text>
          ) : null,
        )}
      </svg>
    </div>
  );
}
