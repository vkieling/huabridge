/**
 * Dense time series on uPlot (canvas), for the workout sample series where a 1,000+ point line
 * belongs. The styling follows the app rules: a 2px straight line in the one chart hue, four
 * faint horizontal gridlines, no y-axis line, 11px ticks, no legend for a single series, and a
 * readout above the plot for the point under the cursor.
 */

import { useEffect, useRef, useState } from "react";
import uPlot from "uplot";
import "uplot/dist/uPlot.min.css";

import { useMeasure } from "../../lib/useMeasure";
import { useTheme } from "../../lib/theme";
import { readCssVar } from "./scale";

export interface SeriesPoint {
  /** Seconds from the start of the workout. */
  t: number;
  value: number | null;
}

export function TimeSeriesChart({
  points,
  height = 220,
  ariaLabel,
  unit,
  formatX,
  formatY,
  formatValue,
  reference,
}: {
  points: SeriesPoint[];
  height?: number;
  ariaLabel: string;
  unit?: string;
  formatX: (seconds: number) => string;
  formatY: (value: number) => string;
  formatValue?: (value: number) => string;
  reference?: { value: number; label: string } | null;
}) {
  const [ref, width] = useMeasure<HTMLDivElement>();
  const plotRef = useRef<uPlot | null>(null);
  const { resolved } = useTheme();
  const [hover, setHover] = useState<{ t: number; value: number } | null>(null);

  useEffect(() => {
    const host = ref.current;
    if (!host || width < 40 || points.length === 0) return;
    const accent = readCssVar("--chart-1", "#1b6c80");
    const muted = readCssVar("--muted", "#5b615d");
    const grid = readCssVar("--grid", "#e7e9e2");
    const faint = readCssVar("--faint", "#6c726e");
    const font = `11px ${readCssVar("--font-sans", "sans-serif")}`;
    const xs = points.map((point) => point.t);
    const ys = points.map((point) => point.value);
    const finite = ys.filter((value): value is number => value !== null);
    const dataMax = finite.length > 0 ? Math.max(...finite) : 1;
    const dataMin = finite.length > 0 ? Math.min(...finite) : 0;
    const pad = Math.max(1, (dataMax - dataMin) * 0.12);

    const referencePlugin: uPlot.Plugin | null = reference
      ? {
          hooks: {
            draw: (self) => {
              const context = self.ctx;
              const top = self.valToPos(reference.value, "y", true);
              if (!Number.isFinite(top)) return;
              const left = self.bbox.left;
              const right = left + self.bbox.width;
              context.save();
              context.strokeStyle = faint;
              context.lineWidth = 1;
              context.setLineDash([4, 3]);
              context.beginPath();
              context.moveTo(left, top);
              context.lineTo(right, top);
              context.stroke();
              context.setLineDash([]);
              context.fillStyle = muted;
              context.font = font;
              context.textAlign = "right";
              context.fillText(reference.label, right - 4, top - 5);
              context.restore();
            },
          },
        }
      : null;

    const options: uPlot.Options = {
      width,
      height,
      padding: [8, 4, 0, 0],
      cursor: {
        show: true,
        points: { show: false },
        drag: { x: false, y: false },
        y: false,
      },
      legend: { show: false },
      scales: {
        x: { time: false },
        y: { range: () => [Math.max(0, dataMin - pad), dataMax + pad] },
      },
      axes: [
        {
          stroke: muted,
          font,
          size: 26,
          gap: 4,
          space: 60,
          grid: { show: true, stroke: grid, width: 1 },
          ticks: { show: false },
          border: { show: false },
          values: (_self, splits) => splits.map((value) => formatX(value)),
        },
        {
          stroke: muted,
          font,
          size: 44,
          gap: 6,
          grid: { show: true, stroke: grid, width: 1 },
          ticks: { show: false },
          border: { show: false },
          values: (_self, splits) => splits.map((value) => formatY(value)),
        },
      ],
      series: [
        {},
        {
          stroke: accent,
          width: 2,
          points: { show: false },
          spanGaps: false,
        },
      ],
      plugins: referencePlugin ? [referencePlugin] : [],
      hooks: {
        setCursor: [
          (self) => {
            const index = self.cursor.idx;
            if (index === null || index === undefined) {
              setHover(null);
              return;
            }
            const value = ys[index];
            setHover(value === null || value === undefined ? null : { t: xs[index], value });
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
      plotRef.current = new uPlot(options, [xs, ys], host);
    } catch (cause) {
      // uPlot failed to take the canvas; say so in place rather than showing an empty frame.
      const message = document.createElement("p");
      message.className = "small muted";
      message.textContent = cause instanceof Error ? cause.message : "The series could not be drawn.";
      host.append(message);
    }

    return () => {
      plotRef.current?.destroy();
      plotRef.current = null;
    };
    // `resolved` swaps the CSS variable values the chart reads.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [width, height, points, resolved, reference?.value, reference?.label]);

  return (
    <div className="chart">
      <div className="chart-readout" aria-live="polite">
        {hover ? (
          <>
            <strong>{formatX(hover.t)}</strong>
            <span>
              {(formatValue ?? formatY)(hover.value)}
              {unit ? ` ${unit}` : ""}
            </span>
          </>
        ) : (
          <span aria-hidden="true">&nbsp;</span>
        )}
      </div>
      <div ref={ref} className="uplot-host" role="img" aria-label={ariaLabel} style={{ height }} />
    </div>
  );
}
