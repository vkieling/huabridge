/**
 * One 00:00–24:00 chart in the Day details stack.
 *
 * Every chart shares the same fixed x scale and the same uPlot sync key, so the cursor, drag zoom
 * and double-click reset move together. The series carry a full minute grid and `null` for a
 * missing reading: a gap therefore stays a gap instead of dropping to zero. Canvas fills cannot
 * read CSS variables, so token names are resolved through `readCssVar` when the theme changes.
 */

import { useEffect, useRef, useState } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";

import { useMeasure } from "../../lib/useMeasure";
import { useTheme } from "../../lib/theme";
import { formatMinute } from "../../lib/day-detail";
import { readCssVar } from "./scale";

const DAY_MINUTES = 24 * 60;

export interface DayChartSeries {
  key: string;
  label: string;
  /** One value per minute from 00:00; `null` is a gap. */
  values: (number | null)[];
  kind: "line" | "bars" | "points";
  /** CSS token or literal colour. */
  color: string;
  dashed?: boolean;
  /** Carry the previous point over a gap (only for a derived cumulative line). */
  connectGaps?: boolean;
  /** The right-hand axis, for a cumulative line beside per-minute bars. */
  scale?: "y" | "y2";
}

export interface DayChartSpan {
  start: number;
  end: number;
  label: string;
}

export interface DayChartRun extends DayChartSpan {
  label: string;
  score?: number;
  level?: "low" | "normal" | "high";
  row?: number;
}

export type DayChartRunMode = "stress" | "stage";

export function DayChart({
  series,
  height = 132,
  ariaLabel,
  formatY,
  formatY2,
  runs = [],
  runMode,
  stageRows = [],
  workouts = [],
  syncKey = "day-detail",
  cursorMinute = null,
  onCursor,
  resetToken = 0,
  onRequestReset,
  reference,
  tooltip,
}: {
  series: DayChartSeries[];
  height?: number;
  ariaLabel: string;
  formatY: (value: number) => string;
  formatY2?: (value: number) => string;
  runs?: DayChartRun[];
  runMode?: DayChartRunMode;
  stageRows?: string[];
  workouts?: DayChartSpan[];
  syncKey?: string;
  cursorMinute?: number | null;
  onCursor?: (minute: number | null) => void;
  resetToken?: number;
  onRequestReset?: () => void;
  reference?: { value: number; label: string } | null;
  /** The hovered chart's value, printed in a small tooltip beside the cursor. */
  tooltip?: (minute: number) => string;
}) {
  const [ref, width] = useMeasure<HTMLDivElement>();
  const plotRef = useRef<uPlot | null>(null);
  const firstReset = useRef(resetToken);
  const pointerInside = useRef(false);
  const [hover, setHover] = useState<{ left: number; top: number } | null>(null);
  const { resolved } = useTheme();

  useEffect(() => {
    const host = ref.current;
    if (!host || width < 40) return;
    const muted = readCssVar("--muted", "#5b615d");
    const grid = readCssVar("--grid", "#e7e9e2");
    const faint = readCssVar("--faint", "#6c726e");
    const ink = readCssVar("--ink", "#15171a");
    const font = `11px ${readCssVar("--font-sans", "sans-serif")}`;
    const workoutFill = readCssVar("--accent-soft", "#e8f1f2");
    const levelFill = {
      low: readCssVar("--positive", "#1e7b4f"),
      normal: readCssVar("--warning", "#92400e"),
      high: readCssVar("--negative", "#c4242a"),
    };
    const stageFill = (label: string) =>
      resolveToken(
        label === "Light"
          ? "var(--sleep-light)"
          : label === "Deep"
            ? "var(--sleep-deep)"
            : label === "REM"
              ? "var(--sleep-rem)"
              : label === "Awake"
                ? "var(--sleep-awake)"
                : label === "Nap"
                  ? "var(--sleep-nap)"
                  : "var(--sleep-unknown)",
      );
    const resolveSeries = (value: string) => resolveToken(value);

    const xs = Array.from({ length: DAY_MINUTES }, (_, minute) => minute);
    const data: uPlot.AlignedData = [
      xs,
      ...series.map((entry) => entry.values.map((value) => value ?? null)),
    ];

    const hasSecondAxis = series.some((entry) => entry.scale === "y2");
    const valuesOn = (scale: "y" | "y2") =>
      series
        .filter((entry) => (entry.scale ?? "y") === scale)
        .flatMap((entry) => entry.values.filter((value): value is number => value !== null));
    const runScores = runs
      .map((run) => run.score)
      .filter((score): score is number => typeof score === "number");
    const runRows = runs
      .map((run) => run.row)
      .filter((row): row is number => typeof row === "number");
    const first = valuesOn("y");
    const numeric = [
      ...first,
      ...(runMode === "stress" || runMode === "stage" ? [] : runScores),
      ...runRows,
    ];
    const dataMax = numeric.length > 0 ? Math.max(...numeric) : 1;
    const dataMin = numeric.length > 0 ? Math.min(...numeric) : 0;
    const pad = Math.max(1, (dataMax - dataMin) * 0.08);
    const second = valuesOn("y2");
    const secondMax = second.length > 0 ? Math.max(...second) : 1;
    const secondMin = second.length > 0 ? Math.min(...second) : 0;
    const yRange = (): [number, number] => {
      if (runMode === "stage") return [-0.5, Math.max(1, stageRows.length) - 0.5];
      if (runMode === "stress") return [0, 100];
      return [Math.max(0, dataMin - pad), dataMax + pad];
    };
    const y2Range = (): [number, number] => [Math.max(0, secondMin - 1), secondMax + 1];

    const overlay: uPlot.Plugin = {
      hooks: {
        draw: (self) => {
          const context = self.ctx;
          const top = self.bbox.top;
          const plotHeight = self.bbox.height;
          context.save();
          for (const span of workouts) {
            const left = self.valToPos(Math.max(0, span.start), "x", true);
            const right = self.valToPos(Math.min(DAY_MINUTES, span.end), "x", true);
            context.fillStyle = workoutFill;
            context.fillRect(left, top, Math.max(0, right - left), plotHeight);
          }
          if (runMode === "stress") {
            for (const run of runs) {
              const left = self.valToPos(run.start, "x", true);
              const right = self.valToPos(run.end, "x", true);
              const y = self.valToPos(run.score ?? 0, "y", true);
              context.fillStyle =
                run.level === "high"
                  ? levelFill.high
                  : run.level === "normal"
                    ? levelFill.normal
                    : levelFill.low;
              context.fillRect(left, y - 3, Math.max(1, right - left), 6);
            }
          }
          if (runMode === "stage" && stageRows.length > 0) {
            const rowHeight = plotHeight / stageRows.length;
            for (const run of runs) {
              const left = self.valToPos(run.start, "x", true);
              const right = self.valToPos(run.end, "x", true);
              const y = top + (run.row ?? 0) * rowHeight;
              context.fillStyle = stageFill(run.label);
              context.fillRect(left, y + 2, Math.max(1, right - left), Math.max(4, rowHeight - 4));
            }
          }
          context.restore();
        },
      },
    };

    const referencePlugin: uPlot.Plugin | null = reference
      ? {
          hooks: {
            draw: (self) => {
              const context = self.ctx;
              const y = self.valToPos(reference.value, "y", true);
              if (!Number.isFinite(y)) return;
              const left = self.bbox.left;
              const right = left + self.bbox.width;
              context.save();
              context.strokeStyle = faint;
              context.lineWidth = 1;
              context.setLineDash([4, 3]);
              context.beginPath();
              context.moveTo(left, y);
              context.lineTo(right, y);
              context.stroke();
              context.setLineDash([]);
              context.fillStyle = muted;
              context.font = font;
              context.textAlign = "right";
              context.fillText(reference.label, right - 4, y - 5);
              context.restore();
            },
          },
        }
      : null;

    // Every chart reserves the same left and right axis gutters, so 06:00, 12:00 and 18:00 land
    // on the same vertical line in the whole stack. The right gutter is empty on a chart without
    // a second scale; Steps uses it for the running total.
    const axes: uPlot.Axis[] = [
      {
        stroke: muted,
        font,
        size: 26,
        gap: 4,
        grid: { show: true, stroke: grid, width: 1 },
        ticks: { show: false },
        border: { show: false },
        splits: (_self, _axis, min, max) => {
          const span = max - min;
          const step = span > 720 ? 360 : span > 240 ? 120 : span > 60 ? 30 : 15;
          const start = Math.ceil(min / step) * step;
          const splits: number[] = [];
          for (let value = start; value <= max + 0.1; value += step) splits.push(value);
          return splits;
        },
        values: (_self, splits) => splits.map((value) => formatMinute(value)),
      },
      {
        stroke: muted,
        font,
        size: 48,
        gap: 6,
        grid: { show: true, stroke: grid, width: 1 },
        ticks: { show: false },
        border: { show: false },
        splits: runMode === "stage" ? () => stageRows.map((_, index) => index) : undefined,
        values: (_self, splits) => splits.map((value) => formatY(value)),
      },
      {
        scale: hasSecondAxis ? "y2" : "y",
        side: 1,
        stroke: muted,
        font,
        size: 48,
        gap: 6,
        grid: { show: false, stroke: grid, width: 1 },
        ticks: { show: false },
        border: { show: false },
        values: hasSecondAxis
          ? (_self, splits) => splits.map((value) => (formatY2 ?? formatY)(value))
          : () => [],
      },
    ];

    const options: uPlot.Options = {
      width,
      height,
      padding: [8, 14, 0, 0],
      cursor: {
        show: true,
        points: { show: false },
        drag: { x: true, y: false, setScale: true },
        y: false,
        sync: { key: syncKey, scales: ["x", null], setSeries: false },
      },
      legend: { show: false },
      scales: {
        x: { time: false, range: () => [0, DAY_MINUTES] },
        y: { range: yRange },
        ...(hasSecondAxis ? { y2: { range: y2Range } } : {}),
      },
      axes,
      series: [
        {},
        ...series.map((entry) => ({
          label: entry.label,
          scale: entry.scale ?? "y",
          stroke: resolveSeries(entry.color),
          width: entry.dashed ? 1 : 2,
          dash: entry.dashed ? [4, 3] : undefined,
          fill: entry.kind === "bars" ? resolveSeries(entry.color) : undefined,
          spanGaps: entry.connectGaps === true,
          points:
            entry.kind === "points"
              ? { show: true, size: 4, fill: resolveSeries(entry.color), stroke: ink }
              : { show: false },
          paths:
            entry.kind === "bars"
              ? barPath
              : entry.kind === "points"
                ? () => null
                : undefined,
        })),
      ],
      plugins: referencePlugin ? [overlay, referencePlugin] : [overlay],
      hooks: {
        setCursor: [
          (self) => {
            if (!pointerInside.current) return;
            const left = self.cursor.left;
            const top = self.cursor.top;
            // uPlot also calls this hook when the pointer leaves or while the chart mounts. Keep
            // the last read position then, so a keyboard or screenshot-selected minute survives.
            if (left === null || left === undefined || left < 0) return;
            const minute = Math.min(
              DAY_MINUTES - 1,
              Math.max(0, Math.round(self.posToVal(left, "x"))),
            );
            setHover({
              left: self.bbox.left + left,
              top: self.bbox.top + (top ?? self.bbox.height / 2),
            });
            onCursor?.(minute);
          },
        ],
      },
    };

    if (plotRef.current) {
      plotRef.current.destroy();
      plotRef.current = null;
    }
    host.replaceChildren();
    try {
      plotRef.current = new uPlot(options, data, host);
    } catch (cause) {
      const message = document.createElement("p");
      message.className = "small muted";
      message.textContent =
        cause instanceof Error ? cause.message : "The day chart could not be drawn.";
      host.append(message);
    }

    return () => {
      plotRef.current?.destroy();
      plotRef.current = null;
    };
    // `resolved` swaps the CSS variable values the chart reads.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [width, height, series, runs, workouts, stageRows, runMode, resolved, reference?.value, reference?.label]);

  // A cursor chosen by another chart (or by the keyboard) moves this chart too.
  useEffect(() => {
    const plot = plotRef.current;
    if (!plot || cursorMinute === null) return;
    const left = plot.valToPos(
      Math.min(DAY_MINUTES - 1, Math.max(0, cursorMinute)),
      "x",
      false,
    );
    plot.setCursor({ left, top: plot.bbox.top + plot.bbox.height / 2 }, true);
  }, [cursorMinute]);

  // A reset requested anywhere in the stack returns every chart to the whole day.
  useEffect(() => {
    if (resetToken === firstReset.current) return;
    firstReset.current = resetToken;
    plotRef.current?.setScale("x", { min: 0, max: DAY_MINUTES });
  }, [resetToken]);

  function stepCursor(delta: number) {
    if (!onCursor) return;
    const from = cursorMinute ?? 0;
    onCursor(Math.min(DAY_MINUTES - 1, Math.max(0, from + delta)));
  }

  const hoverText =
    hover && cursorMinute !== null && tooltip ? tooltip(cursorMinute) : null;
  const tooltipLeft = hover
    ? Math.max(4, Math.min(hover.left + 12, Math.max(4, width - 196)))
    : 0;
  const tooltipTop = hover
    ? Math.max(4, Math.min(hover.top - 34, Math.max(4, height - 30)))
    : 0;

  return (
    <div className="chart day-chart">
      <div className="day-chart-stage">
        <div
          ref={ref}
          className="uplot-host day-chart-plot"
          role="img"
          aria-label={`${ariaLabel}. Focus and use the left and right arrow keys to move the cursor one minute.`}
          tabIndex={0}
          style={{ height }}
          onMouseEnter={() => {
            pointerInside.current = true;
          }}
          onMouseMoveCapture={() => {
            // Set before uPlot's own mousemove handler runs, so its cursor hook may show the
            // floating tooltip on the very first move as well as on later ones.
            pointerInside.current = true;
          }}
          onMouseLeave={() => {
            pointerInside.current = false;
            setHover(null);
          }}
          onKeyDown={(event) => {
            if (event.key === "ArrowLeft") {
              event.preventDefault();
              stepCursor(-1);
            } else if (event.key === "ArrowRight") {
              event.preventDefault();
              stepCursor(1);
            } else if (event.key === "Home") {
              event.preventDefault();
              onCursor?.(0);
            } else if (event.key === "End") {
              event.preventDefault();
              onCursor?.(DAY_MINUTES - 1);
            }
          }}
          onDoubleClick={(event) => {
            event.preventDefault();
            onRequestReset?.();
            plotRef.current?.setScale("x", { min: 0, max: DAY_MINUTES });
          }}
        />
        {hoverText !== null && cursorMinute !== null ? (
          <div
            className="day-chart-tooltip"
            style={{ left: tooltipLeft, top: tooltipTop }}
            aria-hidden="true"
          >
            <strong>{formatMinute(cursorMinute)}</strong>
            <span>{hoverText}</span>
          </div>
        ) : null}
      </div>
    </div>
  );
}

/** Resolve a `var(--token)` string to the canvas-visible colour it names. */
function resolveToken(value: string): string {
  const match = /^var\((--[\w-]+)\)$/.exec(value.trim());
  if (!match) return value;
  return readCssVar(match[1], value);
}

/**
 * Bars at each minute with a fixed width in minutes.
 *
 * uPlot's stock bar builder scales a bar to the gap before the next point, so a lone point after
 * an hour-long gap would become a very wide block. A minute is always one minute wide here.
 */
const barPath: uPlot.Series.PathBuilder = (self, seriesIdx, idx0, idx1) => {
  const data = self.data as unknown as [number[], ...(number | null)[][]];
  const path = new Path2D();
  const zero = self.valToPos(0, "y", true);
  for (let index = idx0; index <= idx1; index += 1) {
    const x = data[0][index];
    const value = data[seriesIdx]?.[index];
    if (x === undefined || value === null || value === undefined) continue;
    const left = self.valToPos(x - 0.35, "x", true);
    const right = self.valToPos(x + 0.35, "x", true);
    const top = self.valToPos(value, "y", true);
    path.rect(
      left,
      Math.min(top, zero),
      Math.max(1, right - left),
      Math.max(1, Math.abs(zero - top)),
    );
  }
  return { fill: path };
};
