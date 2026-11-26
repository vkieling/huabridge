/**
 * Column chart, drawn in SVG from the app-screens rules: square corners, one hue, four faint
 * gridlines, no y-axis line, 4–7 flat x labels, a dashed reference where there is a target, and
 * the bar for the current period in the full hue while the rest sit one step lighter.
 */

import { useId, useState } from "react";
import type { KeyboardEvent } from "react";

import { useMeasure } from "../../lib/useMeasure";
import type { AreaKey } from "../../lib/palette";
import { areaColor, areaTint } from "../../lib/palette";
import { labelIndices, niceTicks } from "./scale";

export interface BarDatum {
  key: string;
  label: string;
  value: number | null;
  /** Longer description for the tooltip, e.g. `612 steps`. */
  detail?: string;
}

export function BarChart({
  data,
  ariaLabel,
  height = 200,
  unit,
  digits = 0,
  goal,
  highlightKey,
  onSelectKey,
  formatValue,
  area,
}: {
  data: BarDatum[];
  ariaLabel: string;
  height?: number;
  unit?: string;
  digits?: 0 | 1 | 2;
  goal?: { value: number; label: string } | null;
  highlightKey?: string;
  /** Makes every bar a keyboard-operable shortcut for the day it represents. */
  onSelectKey?: (key: string) => void;
  formatValue?: (value: number) => string;
  /** The area whose hue this series takes; without one it keeps the chart teal. */
  area?: AreaKey;
}) {
  const color = area ? areaColor(area) : "var(--chart-1)";
  const softColor = area ? areaTint(area) : "var(--chart-1-60)";
  const [ref, width] = useMeasure<HTMLDivElement>();
  const titleId = useId();
  const [hovered, setHovered] = useState<number | null>(null);

  const margins = { top: 14, right: 6, bottom: 22, left: 44 };
  const plotWidth = Math.max(0, width - margins.left - margins.right);
  const plotHeight = height - margins.top - margins.bottom;
  const values = data.map((entry) => entry.value).filter((value): value is number => value !== null);
  const rawMax = Math.max(...values, goal?.value ?? 0, 1);
  const ticks = niceTicks(rawMax, 4);
  const max = ticks.at(-1) ?? rawMax;
  const format = formatValue ?? ((value: number) => value.toFixed(digits));
  const labels = labelIndices(data.length, width < 520 ? 4 : 7);
  const barStep = data.length > 0 ? plotWidth / data.length : plotWidth;
  const barWidth = Math.max(1.5, Math.min(18, barStep - Math.min(8, barStep * 0.3)));

  const x = (index: number) => margins.left + index * barStep + barStep / 2;
  const y = (value: number) => margins.top + plotHeight - (value / max) * plotHeight;

  // Put the goal's label on the side where no bar reaches the line, so text never sits on data.
  const lastValue = [...data].reverse().find((entry) => entry.value !== null)?.value ?? 0;
  const firstValue = data.find((entry) => entry.value !== null)?.value ?? 0;
  const goalLabelOnLeft = goal ? lastValue > goal.value && firstValue <= goal.value : false;

  return (
    <div className="chart" ref={ref}>
      <div className="chart-readout" aria-live="polite">
        {hovered !== null && data[hovered] ? (
          <>
            <strong>{data[hovered].label}</strong>
            <span>
              {data[hovered].value === null
                ? "No reading"
                : `${format(data[hovered].value as number)}${unit ? ` ${unit}` : ""}`}
            </span>
            {data[hovered].detail ? <span>· {data[hovered].detail}</span> : null}
          </>
        ) : (
          <span aria-hidden="true">&nbsp;</span>
        )}
      </div>
      <svg
        width={width || 0}
        height={height}
        role={onSelectKey ? "group" : "img"}
        aria-label={ariaLabel}
        aria-describedby={titleId}
        onMouseLeave={() => setHovered(null)}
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

        {goal ? (
          <g>
            <line
              x1={margins.left}
              x2={margins.left + plotWidth}
              y1={y(goal.value)}
              y2={y(goal.value)}
              style={{ stroke: "var(--faint)", strokeWidth: 1, strokeDasharray: "4 3" }}
            />
            <text
              x={goalLabelOnLeft ? margins.left + 4 : margins.left + plotWidth}
              y={y(goal.value) - 5}
              textAnchor={goalLabelOnLeft ? "start" : "end"}
              className="chart-label"
            >
              {goal.label}
            </text>
          </g>
        ) : null}

        {data.map((entry, index) => {
          const highlighted = highlightKey !== undefined && entry.key === highlightKey;
          const valueLabel =
            entry.value === null ? "No reading" : `${format(entry.value)}${unit ? ` ${unit}` : ""}`;
          const title = `${entry.label}: ${valueLabel}${entry.detail ? `, ${entry.detail}` : ""}`;
          const interactive = onSelectKey !== undefined;
          return (
            <g
              key={entry.key}
              onMouseEnter={() => setHovered(index)}
              onMouseLeave={() => setHovered(null)}
              {...(interactive
                ? {
                    role: "button" as const,
                    tabIndex: 0,
                    "aria-label": `${title}. Show this day`,
                    style: { cursor: "pointer" as const },
                    onClick: () => onSelectKey(entry.key),
                    onKeyDown: (event: KeyboardEvent<SVGGElement>) => {
                      if (event.key !== "Enter" && event.key !== " ") return;
                      event.preventDefault();
                      onSelectKey(entry.key);
                    },
                  }
                : {})}
            >
              {entry.value === null ? null : (
                <rect
                  x={x(index) - barWidth / 2}
                  y={y(entry.value)}
                  width={barWidth}
                  height={Math.max(1, margins.top + plotHeight - y(entry.value))}
                  rx={0}
                  style={{
                    fill: highlighted ? color : softColor,
                    opacity: hovered === null || hovered === index ? 1 : 0.72,
                  }}
                />
              )}
              <rect
                x={x(index) - barStep / 2}
                y={margins.top}
                width={barStep}
                height={plotHeight}
                fill="transparent"
              >
                <title>{title}</title>
              </rect>
            </g>
          );
        })}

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
