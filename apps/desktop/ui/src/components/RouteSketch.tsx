/**
 * The route drawn straight into the panel, under the MapLibre canvas.
 *
 * It is the fallback the viewer always has: without WebGL, before MapLibre loads, or after tiles
 * fail, the track is still visible as the same shape. Synthetic coordinates make the geometry
 * testable without a map or a network.
 *
 * The line, its casing, the end dots and the split markers use the map-only colour tokens, so the
 * sketch and a live MapLibre canvas show the same colours and switches theme with CSS alone.
 */

import type { GeoPoint, WorkoutSplit } from "../data/types";
import { placeSplitsOnRoute } from "../lib/route-splits";

export function RouteSketch({ route, splits = [] }: { route: GeoPoint[]; splits?: WorkoutSplit[] }) {
  if (route.length < 2) return null;
  const lats = route.map((point) => point.lat);
  const lons = route.map((point) => point.lon);
  const minLat = Math.min(...lats);
  const maxLat = Math.max(...lats);
  const minLon = Math.min(...lons);
  const maxLon = Math.max(...lons);
  const spanLat = Math.max(0.0001, maxLat - minLat);
  const spanLon = Math.max(0.0001, maxLon - minLon);
  const span = Math.max(spanLat, spanLon);
  const project = (point: GeoPoint): [number, number] => [
    8 + ((point.lon - minLon) / span) * 84,
    6 + ((maxLat - point.lat) / span) * 28,
  ];
  const path = route
    .map((point, index) => `${index === 0 ? "M" : "L"}${project(point)[0].toFixed(2)},${project(point)[1].toFixed(2)}`)
    .join(" ");
  const start = project(route[0]);
  const end = project(route[route.length - 1]);
  const markers = placeSplitsOnRoute(route, splits);
  return (
    <svg
      aria-hidden
      data-route-sketch
      viewBox="0 0 100 40"
      preserveAspectRatio="xMidYMid meet"
      style={{ position: "absolute", inset: 0, width: "100%", height: "100%" }}
    >
      <path className="route-sketch-casing" data-route-casing d={path} />
      <path className="route-sketch-line" d={path} />
      {markers.map((marker) => {
        const [x, y] = project({ lat: marker.lat, lon: marker.lon, t: marker.endSeconds });
        return (
          <g key={marker.index} data-route-split={marker.index}>
            <circle className="route-split-dot" cx={x} cy={y} r={1.25} />
            <text className="route-split-number" x={x} y={y} textAnchor="middle" dominantBaseline="central">
              {marker.index}
            </text>
          </g>
        );
      })}
      <circle className="route-sketch-start" cx={start[0]} cy={start[1]} r={0.6} />
      <circle className="route-sketch-end" cx={end[0]} cy={end[1]} r={0.6} />
    </svg>
  );
}
