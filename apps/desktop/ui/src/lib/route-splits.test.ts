/**
 * Split-marker placement: interpolation on the route, and the rules that skip a marker instead of
 * guessing. Coordinates are synthetic; nothing here reads a watch or a sample.
 */

import { describe, expect, it } from "vitest";

import type { GeoPoint, WorkoutSplit } from "../data/types";
import {
  FINISH_MARKER_METRES,
  MAX_BRACKET_SECONDS,
  placeSplitsOnRoute,
  splitMarkerLabel,
} from "./route-splits";

function split(endSeconds: number, overrides: Partial<WorkoutSplit> = {}): WorkoutSplit {
  return {
    index: 1,
    endSeconds,
    distanceMeters: 1_000,
    seconds: endSeconds,
    paceSecondsPerKm: 300,
    elevationGainMeters: 0,
    avgHeartRate: 150,
    ...overrides,
  };
}

// Gaps are 50 s: below the 60 s interpolation bound, like a real one-second GPS track.
const ROUTE: GeoPoint[] = [
  { lat: 0, lon: 0, t: 0 },
  { lat: 0.01, lon: 0.02, t: 50 },
  { lat: 0.02, lon: 0.04, t: 100 },
];

describe("placeSplitsOnRoute", () => {
  it("interpolates a split between the two points that bracket its end time", () => {
    const markers = placeSplitsOnRoute(ROUTE, [split(25)]);

    expect(markers).toHaveLength(1);
    expect(markers[0].lat).toBeCloseTo(0.005, 9);
    expect(markers[0].lon).toBeCloseTo(0.01, 9);
    expect(markers[0].endSeconds).toBe(25);
  });

  it("lands exactly on a route point when the times match", () => {
    const markers = placeSplitsOnRoute(ROUTE, [split(50)]);

    expect(markers[0].lat).toBe(0.01);
    expect(markers[0].lon).toBe(0.02);
  });

  it("skips splits outside the route's time range", () => {
    expect(placeSplitsOnRoute(ROUTE, [split(-1), split(101)])).toHaveLength(0);
  });

  it("skips a split whose bracketing gap is longer than the bound", () => {
    const paused: GeoPoint[] = [
      { lat: 0, lon: 0, t: 0 },
      { lat: 0.01, lon: 0.02, t: MAX_BRACKET_SECONDS + 1 },
    ];

    expect(placeSplitsOnRoute(paused, [split(30)])).toHaveLength(0);
  });

  it("still places a split at exactly the largest accepted gap", () => {
    const track: GeoPoint[] = [
      { lat: 0, lon: 0, t: 0 },
      { lat: 0.01, lon: 0.02, t: MAX_BRACKET_SECONDS },
    ];

    expect(placeSplitsOnRoute(track, [split(30)])).toHaveLength(1);
  });

  it("sorts a reversed route without mutating the caller's array", () => {
    const reversed = [...ROUTE].reverse();
    const snapshot = reversed.map((point) => point.t);

    const markers = placeSplitsOnRoute(reversed, [split(25)]);

    expect(markers[0].lat).toBeCloseTo(0.005, 9);
    expect(reversed.map((point) => point.t)).toEqual(snapshot);
  });

  it("keeps every split marker away from the finish dot, including the last partial", () => {
    const track: GeoPoint[] = [
      { lat: 0, lon: 0, t: 0 },
      { lat: 0.01, lon: 0.02, t: 60 },
      { lat: 0.01, lon: 0.02, t: 120 },
    ];
    const splits = [split(60), split(120, { index: 2, distanceMeters: 300 })];

    const markers = placeSplitsOnRoute(track, splits);

    expect(markers.map((marker) => marker.index)).toEqual([1]);
  });

  it("keeps a final split that ends before the finish is reached", () => {
    const track: GeoPoint[] = [
      { lat: 0, lon: 0, t: 0 },
      { lat: 0.01, lon: 0.02, t: 60 },
      { lat: 0.02, lon: 0.04, t: 120 },
    ];
    const splits = [split(60), split(90, { index: 2, distanceMeters: 300 })];

    const markers = placeSplitsOnRoute(track, splits);

    expect(markers.map((marker) => marker.index)).toEqual([1, 2]);
  });

  it("uses the finish-distance rule, not just equal timestamps, for the final split", () => {
    const track: GeoPoint[] = [
      { lat: 0, lon: 0, t: 0 },
      { lat: 0.01, lon: 0.02, t: 100 },
      { lat: 0.01, lon: 0.02, t: 110 },
    ];
    // Ends 10 s before the track does, but at the same place: under the finish dot.
    const markers = placeSplitsOnRoute(track, [split(100)]);
    expect(markers).toHaveLength(0);

    // The bound is a distance, so a point just outside it is still drawn.
    const metresPerDegree = 111_320;
    const nudged = 0.01 - (FINISH_MARKER_METRES + 5) / metresPerDegree;
    const near: GeoPoint[] = [
      { lat: 0, lon: 0, t: 0 },
      { lat: nudged, lon: 0.02, t: 100 },
      { lat: 0.01, lon: 0.02, t: 110 },
    ];
    expect(placeSplitsOnRoute(near, [split(100)])).toHaveLength(1);
  });

  it("returns nothing without splits or with a route too short to interpolate", () => {
    expect(placeSplitsOnRoute(ROUTE, [])).toEqual([]);
    expect(placeSplitsOnRoute([], [split(10)])).toEqual([]);
    expect(placeSplitsOnRoute([ROUTE[0]], [split(0)])).toEqual([]);
  });

  it("places every split of a long run instead of thinning the set", () => {
    const track: GeoPoint[] = Array.from({ length: 23 }, (_, index) => ({
      lat: 52.5 + index * 0.0001,
      lon: 13.35 + index * 0.0001,
      t: index * 20,
    }));
    const splits = Array.from({ length: 21 }, (_, index) => split((index + 1) * 20, { index: index + 1 }));

    const markers = placeSplitsOnRoute(track, splits);

    expect(markers).toHaveLength(21);
    expect(markers.map((marker) => marker.index)).toEqual(
      Array.from({ length: 21 }, (_, index) => index + 1),
    );
  });
});

describe("splitMarkerLabel", () => {
  it("names a full kilometre by its split number and a partial remainder by distance", () => {
    expect(
      splitMarkerLabel({ index: 3, lat: 0, lon: 0, endSeconds: 900, distanceMeters: 1_000, final: false }),
    ).toBe("Split 3, km 3");
    expect(
      splitMarkerLabel({ index: 4, lat: 0, lon: 0, endSeconds: 1_200, distanceMeters: 300, final: true }),
    ).toBe("Split 4, final 0.30 km");
  });
});
