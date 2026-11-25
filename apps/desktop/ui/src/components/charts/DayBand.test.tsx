/**
 * The day band keeps its three channels visually separate: steps stay in the teal family, heart
 * rate is a muted rose line, and stress is a neutral bar series. When stress is absent the channel
 * keeps its label and hint instead of inventing a mark.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { HourlySample } from "../../data/types";
import { DayBand } from "./DayBand";

const hourly: HourlySample[] = [
  { hour: 8, steps: 120, kcal: 5, distanceMeters: 86, heartRate: 72, stress: 24, spo2: 97 },
  { hour: 9, steps: 640, kcal: 27, distanceMeters: 460, heartRate: 96, stress: 38, spo2: 96 },
  { hour: 10, steps: 410, kcal: 17, distanceMeters: 295, heartRate: 84, stress: 31, spo2: 97 },
];

function rendered(values: HourlySample[], workout = false): string {
  return renderToStaticMarkup(
    <DayBand
      hourly={values}
      workout={workout ? { startHour: 9, endHour: 10, label: "Running · 6.87 km" } : null}
    />,
  );
}

function count(markup: string, token: string): number {
  return markup.split(token).length - 1;
}

describe("DayBand series styling", () => {
  it("keeps steps teal while heart rate and stress use their semantic tokens", () => {
    const markup = rendered(hourly);

    expect(count(markup, "fill:var(--chart-1-80)")).toBe(2);
    expect(count(markup, "fill:var(--chart-1)")).toBe(1);
    expect(count(markup, "stroke:var(--metric-heart)")).toBe(1);
    expect(count(markup, "fill:var(--metric-stress-soft)")).toBe(2);
    expect(count(markup, "fill:var(--metric-stress)")).toBe(1);
    expect(markup).not.toContain("var(--chart-1-60)");
    expect(markup).not.toContain("var(--negative)");
  });

  it("keeps the workout span a quiet band under every channel", () => {
    const markup = rendered(hourly, true);

    expect(count(markup, "fill:var(--accent-soft)")).toBe(3);
    expect(markup).toContain("Workout · Running · 6.87 km");
    expect(markup).toContain("Shaded time is inside the workout.");
  });

  it("shades every workout on a day with more than one session", () => {
    const markup = renderToStaticMarkup(
      <DayBand
        hourly={hourly}
        workouts={[
          { startHour: 8, endHour: 9, label: "Running · 5.40 km" },
          { startHour: 17, endHour: 18, label: "Walking · 2.10 km" },
        ]}
      />,
    );

    expect(count(markup, "fill:var(--accent-soft)")).toBe(6);
    expect(markup).toContain("2 workouts · Running · 5.40 km · Walking · 2.10 km");
    expect(markup).toContain("Shaded time is inside the workouts.");
  });

  it("says that day rather than today on a past day", () => {
    const markup = renderToStaticMarkup(<DayBand hourly={hourly} isToday={false} />);

    expect(markup).toContain("No workout recorded that day.");
    expect(markup).not.toContain("No workout recorded today.");
  });

  it("prints a dash and draws no step bars when steps were not recorded", () => {
    const markup = renderToStaticMarkup(<DayBand hourly={hourly} stepsRecorded={false} />);

    expect(markup).toContain('<span class="dayband-name">Steps</span><span class="dayband-value">—</span>');
    expect(markup).toContain('<span class="dayband-hint">No data</span>');
    // Only the heart-rate line and stress bars remain; the steps channel has no bar rects.
    expect(markup).not.toContain("fill:var(--chart-1-80)");
  });

  it("names the absent stress channel without drawing a stress mark", () => {
    const markup = rendered(hourly.map((sample) => ({ ...sample, stress: null })));

    expect(markup).toContain("Not available from this watch");
    expect(markup).not.toContain("var(--metric-stress");
  });
});
