/**
 * Route map on MapLibre. No tile provider is contacted by default: the style is a flat ground with
 * the route drawn from the watch's GPS track, so a workout opens without telling anyone where it
 * happened. Turning tiles on in Settings adds a raster source and a visible privacy note.
 */

import { useEffect, useRef } from "react";
import { Map as MapLibreMap, setWorkerUrl, type StyleSpecification } from "maplibre-gl";
// Vite emits MapLibre's worker as its own chunk; without this the library looks for a relative
// `maplibre-gl-worker.mjs` that a bundled build does not contain.
import mapWorkerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import "maplibre-gl/dist/maplibre-gl.css";

setWorkerUrl(mapWorkerUrl);

import type { GeoPoint } from "../data/types";
import { routeBounds } from "../data/derive";
import { readCssVar } from "./charts/scale";
import { useTheme } from "../lib/theme";

export function RouteMap({
  route,
  tileUrl,
  height = 340,
  ariaLabel,
}: {
  route: GeoPoint[];
  tileUrl?: string;
  height?: number;
  ariaLabel: string;
}) {
  const container = useRef<HTMLDivElement | null>(null);
  const map = useRef<MapLibreMap | null>(null);
  const { resolved } = useTheme();
  const tiles = tileUrl && tileUrl.length > 0 ? tileUrl : null;

  useEffect(() => {
    const element = container.current;
    if (!element || route.length < 2) return;
    const ground = readCssVar("--map-ground", "#e9ece6");
    const routeColor = readCssVar("--route", "#1b6c80");

    const style: StyleSpecification = {
      version: 8,
      sources: tiles
        ? {
            tiles: {
              type: "raster",
              tiles: [tiles],
              tileSize: 256,
              attribution: "© OpenStreetMap contributors",
            },
          }
        : {},
      layers: [
        { id: "ground", type: "background", paint: { "background-color": ground } },
        ...(tiles
          ? [
              {
                id: "raster-tiles",
                type: "raster" as const,
                source: "tiles",
                paint: { "raster-opacity": 0.82, "raster-saturation": -0.25 },
              },
            ]
          : []),
      ],
    };

    const instance = new MapLibreMap({
      container: element,
      style,
      attributionControl: tiles ? { compact: true } : false,
      interactive: true,
      center: [route[0].lon, route[0].lat],
      zoom: 13,
      fadeDuration: 0,
    });
    map.current = instance;

    instance.on("load", () => {
      instance.addSource("route", {
        type: "geojson",
        data: {
          type: "Feature",
          properties: {},
          geometry: { type: "LineString", coordinates: route.map((point) => [point.lon, point.lat]) },
        },
      });
      instance.addLayer({
        id: "route-line",
        type: "line",
        source: "route",
        layout: { "line-join": "round", "line-cap": "round" },
        paint: { "line-color": routeColor, "line-width": 2.5 },
      });
      instance.addSource("route-ends", {
        type: "geojson",
        data: {
          type: "FeatureCollection",
          features: [
            {
              type: "Feature",
              properties: { kind: "start" },
              geometry: { type: "Point", coordinates: [route[0].lon, route[0].lat] },
            },
            {
              type: "Feature",
              properties: { kind: "end" },
              geometry: { type: "Point", coordinates: [route[route.length - 1].lon, route[route.length - 1].lat] },
            },
          ],
        },
      });
      instance.addLayer({
        id: "route-ends",
        type: "circle",
        source: "route-ends",
        paint: {
          "circle-radius": 4,
          "circle-color": ["match", ["get", "kind"], "start", routeColor, "#ffffff"],
          "circle-stroke-color": routeColor,
          "circle-stroke-width": 1.5,
        },
      });
      const bounds = routeBounds(route);
      if (bounds) instance.fitBounds(bounds, { padding: 28, duration: 0 });
    });

    return () => {
      instance.remove();
      map.current = null;
    };
    // A theme change rebuilds the style's ground colour; tiles changes rebuild the source.
  }, [route, tiles, resolved]);

  return (
    <div className="map" style={{ height }} role="img" aria-label={ariaLabel}>
      <RouteSketch route={route} />
      <div className="map-canvas" ref={container} />
      {route.length >= 2 ? (
        <div className="map-legend">
          <span className="swatch" aria-hidden />
          <span>{tiles ? "Route · map tiles on" : "Route · drawn from the track, no tiles loaded"}</span>
        </div>
      ) : null}
    </div>
  );
}

/**
 * The track drawn straight into the panel, under the map. A viewer without WebGL (or a headless
 * screenshot) still sees the route; a working MapLibre canvas covers this with the same shape.
 */
function RouteSketch({ route }: { route: GeoPoint[] }) {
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
  const path = route.map((point, index) => `${index === 0 ? "M" : "L"}${project(point)[0].toFixed(2)},${project(point)[1].toFixed(2)}`).join(" ");
  const start = project(route[0]);
  const end = project(route[route.length - 1]);
  return (
    <svg
      aria-hidden
      viewBox="0 0 100 40"
      preserveAspectRatio="xMidYMid meet"
      style={{ position: "absolute", inset: 0, width: "100%", height: "100%" }}
    >
      <path d={path} fill="none" style={{ stroke: "var(--route)", strokeWidth: 0.35, strokeLinejoin: "round", strokeLinecap: "round" }} />
      <circle cx={start[0]} cy={start[1]} r={0.6} style={{ fill: "var(--route)" }} />
      <circle cx={end[0]} cy={end[1]} r={0.6} style={{ fill: "var(--surface)", stroke: "var(--route)", strokeWidth: 0.25 }} />
    </svg>
  );
}
