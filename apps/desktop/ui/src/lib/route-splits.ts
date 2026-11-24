/**
 * Where the kilometre splits sit on the GPS track.
 *
 * A split ends at a time (`WorkoutSplit.endSeconds`), and the route is a sparse series of points
 * with the same workout-relative time origin. The marker position is a straight-line interpolation
 * between the two points bracketing that time, which is exact enough for a map label and needs no
 * projection or geodesic maths.
 *
 * Two rules keep the markers honest:
 *
 * - A time outside the route's own range, or a bracketing pair more than `MAX_BRACKET_SECONDS`
 *   apart (the track pauses, or GPS was lost), is skipped instead of guessing a position.
 * - The last split is omitted when its end is within `FINISH_MARKER_METRES` of the finish point:
 *   it would sit under the finish dot, and the dot already says where the route ends. This is the
 *   usual case when the last split is the full remainder and ends with the track.
 *
 * The route is sorted by `t` on a copy; callers' arrays are never mutated. Pure, so the SVG sketch
 * and the MapLibre markers place the same numbers in the same places.
 */

import type { GeoPoint, WorkoutSplit } from "../data/types";

/** A gap this long means the track stopped; interpolation across it would invent a position. */
export const MAX_BRACKET_SECONDS = 60;

/** A last split ending this close to the finish would be hidden by the finish dot. */
export const FINISH_MARKER_METRES = 10;

export interface RouteSplitMarker {
  /** 1-based kilometre index, also the number drawn in the marker. */
  index: number;
  lat: number;
  lon: number;
  endSeconds: number;
  distanceMeters: number;
  /** The last split in the set, partial or not. */
  final: boolean;
}

/** Metres between two coordinates, close enough for a marker-collision rule at route scale. */
function metresBetween(a: GeoPoint, b: GeoPoint): number {
  const metresPerDegree = 111_320;
  const midLat = ((a.lat + b.lat) / 2) * (Math.PI / 180);
  const east = (b.lon - a.lon) * Math.cos(midLat) * metresPerDegree;
  const north = (b.lat - a.lat) * metresPerDegree;
  return Math.hypot(east, north);
}

/**
 * Place every split that has a defensible spot on the route.
 *
 * @param route GPS points; order is not trusted and the array is not mutated.
 * @param splits BuildSplits output; order is not trusted either. A split needs `endSeconds`.
 */
export function placeSplitsOnRoute(
  route: GeoPoint[],
  splits: WorkoutSplit[],
): RouteSplitMarker[] {
  if (route.length < 2 || splits.length === 0) return [];

  const sortedRoute = route
    .filter(
      (point) =>
        Number.isFinite(point.lat) &&
        Number.isFinite(point.lon) &&
        Number.isFinite(point.t),
    )
    .slice()
    .sort((left, right) => left.t - right.t);
  if (sortedRoute.length < 2) return [];

  const first = sortedRoute[0];
  const last = sortedRoute[sortedRoute.length - 1];
  const finalEnd = Math.max(...splits.map((split) => split.endSeconds));
  const markers: RouteSplitMarker[] = [];

  for (const split of splits) {
    const time = split.endSeconds;
    if (!Number.isFinite(time) || time < first.t || time > last.t) continue;

    // First point at or after the split time; the one before it brackets the marker.
    let low = 0;
    let high = sortedRoute.length - 1;
    while (low < high) {
      const middle = (low + high) >> 1;
      if (sortedRoute[middle].t < time) low = middle + 1;
      else high = middle;
    }
    const upper = sortedRoute[low];
    const lower = sortedRoute[Math.max(0, low - 1)];

    let lat: number;
    let lon: number;
    if (upper.t === time) {
      lat = upper.lat;
      lon = upper.lon;
    } else {
      const gap = upper.t - lower.t;
      if (gap <= 0 || gap > MAX_BRACKET_SECONDS) continue;
      const share = (time - lower.t) / gap;
      lat = lower.lat + (upper.lat - lower.lat) * share;
      lon = lower.lon + (upper.lon - lower.lon) * share;
    }

    const final = time === finalEnd;
    if (final && metresBetween({ lat, lon, t: time }, last) <= FINISH_MARKER_METRES) continue;

    markers.push({
      index: split.index,
      lat,
      lon,
      endSeconds: time,
      distanceMeters: split.distanceMeters,
      final,
    });
  }

  return markers;
}

/** Screen-reader label for a split marker, naming the partial remainder by distance. */
export function splitMarkerLabel(marker: RouteSplitMarker): string {
  const kilometres = marker.distanceMeters / 1000;
  if (kilometres < 1) {
    return `Split ${marker.index}, final ${kilometres.toFixed(2)} km`;
  }
  return `Split ${marker.index}, km ${marker.index}`;
}
