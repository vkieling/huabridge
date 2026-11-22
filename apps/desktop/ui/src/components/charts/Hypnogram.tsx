/**
 * Hypnogram: one row per stage, time across. Labels come from `stageLabel`: light and deep for the
 * basic periods (only 6/7 are sleep, `docs/data/sleep.md`) and Gadgetbridge's names for the
 * TruSleep dictionary's numbers (`light`, `REM`, `deep`, `awake`, `nap`). Breaks between runs are
 * the night's unlabelled awake gaps, not a stage this firmware reports.
 */

import { formatDuration, isoClock } from "../../data/format";
import { stageTotals } from "../../data/derive";
import type { SleepNight } from "../../data/types";
import { useMeasure } from "../../lib/useMeasure";

const ROW_HEIGHT = 26;
const LABEL_WIDTH = 76;
const AXIS_HEIGHT = 22;

const STAGE_FILLS = ["var(--chart-1)", "var(--chart-1-60)", "var(--chart-1-40)", "var(--chart-1-20)"];

export function Hypnogram({ night }: { night: SleepNight }) {
  const [ref, width] = useMeasure<HTMLDivElement>();
  const totals = stageTotals(night.stages);
  const labels = totals.map((entry) => entry.label);
  const heights = Math.max(ROW_HEIGHT * Math.max(1, totals.length), 72);
  const plotWidth = Math.max(0, width - LABEL_WIDTH);
  const height = heights + AXIS_HEIGHT;

  const start = Date.parse(night.bedTime);
  const end = Date.parse(night.wakeTime);
  // Read the clock in the watch's own offset rather than the machine's zone.
  const offset = /([+-]\d{2}:\d{2})$/.exec(night.bedTime)?.[1] ?? "+00:00";
  const sign = offset.startsWith("-") ? -1 : 1;
  const offsetMs = sign * (Number(offset.slice(1, 3)) * 60 + Number(offset.slice(4, 6))) * 60_000;
  const clock = (instant: number) => new Date(instant + offsetMs).toISOString().slice(11, 16);
  const span = Math.max(1, end - start);
  const x = (instant: string) => LABEL_WIDTH + ((Date.parse(instant) - start) / span) * plotWidth;

  const tickCount = width < 560 ? 4 : 6;
  const ticks = Array.from({ length: tickCount }, (_, index) => {
    const ratio = index / Math.max(1, tickCount - 1);
    return { ratio, instant: new Date(start + ratio * span) };
  });

  const rowY = (label: string) => {
    const index = Math.max(0, labels.indexOf(label));
    return index * ROW_HEIGHT;
  };

  return (
    <div className="chart" ref={ref}>
      <svg
        width={width || 0}
        height={height}
        role="img"
        aria-label={`Hypnogram for ${night.date}: ${totals
          .map((entry) => `${entry.label} ${formatDuration(entry.minutes * 60)}`)
          .join(", ")}`}
      >
        {ticks.map((tick) => {
          const tickX = LABEL_WIDTH + tick.ratio * plotWidth;
          return (
            <g key={tick.ratio}>
              <line
                x1={tickX}
                x2={tickX}
                y1={0}
                y2={heights}
                style={{ stroke: "var(--grid)", strokeWidth: 1 }}
              />
              <text
                x={tickX}
                y={heights + 14}
                textAnchor={tick.ratio === 0 ? "start" : tick.ratio === 1 ? "end" : "middle"}
                className="chart-axis"
              >
                {clock(tick.instant.getTime())}
              </text>
            </g>
          );
        })}

        {labels.map((label, index) => (
          <g key={label}>
            <text x={0} y={index * ROW_HEIGHT + 16} className="chart-axis">
              {label}
            </text>
            <line
              x1={LABEL_WIDTH}
              x2={LABEL_WIDTH + plotWidth}
              y1={index * ROW_HEIGHT + 10.5}
              y2={index * ROW_HEIGHT + 10.5}
              style={{ stroke: "var(--rule)", strokeWidth: 1 }}
            />
          </g>
        ))}

        {night.stages.map((stage, index) => {
          const fillIndex = Math.max(0, totals.findIndex((entry) => entry.label === stage.label));
          const left = Math.min(x(stage.start), x(stage.end));
          const right = Math.max(x(stage.start), x(stage.end));
          return (
            <rect
              key={`${stage.start}-${index}`}
              x={left}
              y={rowY(stage.label) + 4}
              width={Math.max(1.5, right - left)}
              height={13}
              rx={2}
              style={{ fill: STAGE_FILLS[fillIndex % STAGE_FILLS.length] }}
            >
              <title>
                {`${stage.label} ${isoClock(stage.start)}–${isoClock(stage.end)} (${formatDuration(
                  (Date.parse(stage.end) - Date.parse(stage.start)) / 1000,
                )})`}
              </title>
            </rect>
          );
        })}

        <line
          x1={LABEL_WIDTH}
          x2={LABEL_WIDTH + plotWidth}
          y1={heights}
          y2={heights}
          style={{ stroke: "var(--control)", strokeWidth: 1 }}
        />
      </svg>

      <div className="stage-key" style={{ marginTop: 10 }}>
        {totals.map((entry, index) => (
          <div className="stage-key-row" key={entry.label}>
            <span
              className="stage-swatch"
              style={{ background: STAGE_FILLS[index % STAGE_FILLS.length] }}
              aria-hidden
            />
            <span className="stage-name">{entry.label}</span>
            <span className="stage-minutes">{formatDuration(entry.minutes * 60)}</span>
          </div>
        ))}
      </div>
    </div>
  );
}
