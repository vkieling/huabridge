/**
 * The route sketch is the fallback a WebGL-less or tile-less viewer sees. The coordinates below
 * are synthetic; nothing here reads a watch, a sample or a network.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { GeoPoint, WorkoutSplit } from "../data/types";
import { RouteSketch } from "./RouteSketch";

const ROUTE: GeoPoint[] = [
  { lat: 0, lon: 0, t: 0 },
  { lat: 1, lon: 1, t: 60 },
];

function split(index: number, endSeconds: number, distanceMeters = 1_000): WorkoutSplit {
  return {
    index,
    endSeconds,
    distanceMeters,
    seconds: endSeconds,
    paceSecondsPerKm: 300,
    elevationGainMeters: 0,
    avgHeartRate: 150,
  };
}

describe("RouteSketch", () => {
  it("projects a synthetic two-point track into the sketch viewBox", () => {
    const markup = renderToStaticMarkup(<RouteSketch route={ROUTE} />);

    expect(markup).toContain("data-route-sketch");
    expect(markup).toContain('viewBox="0 0 100 40"');
    expect(markup).toContain('d="M8.00,34.00 L92.00,6.00"');
    expect(markup).toContain("<circle");
    expect(markup).toContain('aria-hidden="true"');
  });

  it("draws both a start and an end marker", () => {
    const markup = renderToStaticMarkup(<RouteSketch route={ROUTE} />);

    expect(markup.match(/<circle/g)).toHaveLength(2);
  });

  it("renders nothing for a track too short to draw", () => {
    expect(renderToStaticMarkup(<RouteSketch route={[]} />)).toBe("");
    expect(renderToStaticMarkup(<RouteSketch route={[ROUTE[0]]} />)).toBe("");
  });

  it("keeps the geometry finite when every point is identical", () => {
    const markup = renderToStaticMarkup(<RouteSketch route={[ROUTE[0], ROUTE[0]]} />);

    expect(markup).toContain("data-route-sketch");
    expect(markup).not.toContain("NaN");
    expect(markup).not.toContain("Infinity");
  });

  it("draws a casing under the route with the map colour tokens", () => {
    const markup = renderToStaticMarkup(<RouteSketch route={ROUTE} />);

    expect(markup).toContain('class="route-sketch-casing"');
    expect(markup).toContain('class="route-sketch-line"');
    expect(markup).toContain('class="route-sketch-start"');
    expect(markup).toContain('class="route-sketch-end"');
  });

  it("draws a numbered disc for each split at its interpolated position", () => {
    const markup = renderToStaticMarkup(
      <RouteSketch route={ROUTE} splits={[split(1, 30), split(2, 60, 500)]} />,
    );

    // The last split ends with the track, so only the first kilometre gets a disc.
    expect(markup.match(/data-route-split=/g)).toHaveLength(1);
    expect(markup).toContain('data-route-split="1"');
    expect(markup).toContain('class="route-split-dot"');
    expect(markup).toContain('class="route-split-number"');
    expect(markup).toContain(">1</text>");
    expect(markup).toContain('cx="50"');
    expect(markup).toContain('cy="20"');
  });
});
