/**
 * Route map on MapLibre. No tile provider is contacted unless `tileUrl` is supplied: the default
 * style is a flat ground with the route drawn from the watch's GPS track, so a workout opens
 * without telling anyone where it happened. The route screen asks before it passes a URL here.
 *
 * The screen, not this component, owns failure and readiness state: a decoded raster tile is
 * reported through `onTilesReady`, any map failure through `onFailure`, and only then does the
 * panel call the tiles loaded. A retry mounts a fresh instance only when the person asks for one.
 * Provider policy, readiness and CSP notes: docs/desktop-map-tiles.md.
 */

import { useEffect, useMemo, useRef } from "react";
import { setWorkerUrl } from "maplibre-gl";
// Vite emits MapLibre's worker as its own chunk; without this the library looks for a relative
// `maplibre-gl-worker.mjs` that a bundled build does not contain.
import mapWorkerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import "maplibre-gl/dist/maplibre-gl.css";

setWorkerUrl(mapWorkerUrl);

import type { GeoPoint } from "../data/types";
import { describeTileProvider } from "../lib/map-tiles";
import type { MapFailure } from "../lib/route-map-state";
import { useTheme } from "../lib/theme";
import { RouteMapFrame } from "./RouteMapFrame";
import { mountRouteMap, type RouteMapInstance } from "./route-map-instance";
import { readCssVar } from "./charts/scale";

export function RouteMap({
  route,
  tileUrl,
  height = 340,
  ariaLabel,
  tilesReady = false,
  onTilesReady,
  onFailure,
}: {
  route: GeoPoint[];
  /** Absent means route-only: no network request and no attribution control. */
  tileUrl?: string;
  height?: number;
  ariaLabel: string;
  /** A decoded raster tile is on the canvas; the screen may name the provider. */
  tilesReady?: boolean;
  onTilesReady?: () => void;
  /** The map canvas cannot be kept; the screen replaces it with the sketch. */
  onFailure: (kind: MapFailure) => void;
}) {
  const container = useRef<HTMLDivElement | null>(null);
  const mounted = useRef<RouteMapInstance | null>(null);
  const failureCallback = useRef(onFailure);
  const readyCallback = useRef(onTilesReady);
  const { resolved } = useTheme();
  const requested = tileUrl && tileUrl.length > 0 ? tileUrl : null;
  const provider = useMemo(() => (requested ? describeTileProvider(requested) : null), [requested]);
  const tiles = requested && provider?.kind !== "invalid" ? requested : null;

  useEffect(() => {
    failureCallback.current = onFailure;
  }, [onFailure]);

  useEffect(() => {
    readyCallback.current = onTilesReady;
  }, [onTilesReady]);

  useEffect(() => {
    const element = container.current;
    if (!element || route.length < 2) return;

    const map = mountRouteMap({
      container: element,
      route,
      tileUrl: tiles,
      ground: readCssVar("--map-ground", "#e9ece6"),
      routeColor: readCssVar("--route", "#1b6c80"),
      onFailure: (kind) => failureCallback.current(kind),
      onTilesReady: () => readyCallback.current?.(),
    });
    mounted.current = map;

    return () => {
      mounted.current = null;
      map?.destroy();
    };
    // A theme change rebuilds the style's ground colour; tiles changes rebuild the source.
    // The callbacks are read through refs so inline parent callbacks cannot rebuild the map.
  }, [route, tiles, resolved]);

  useEffect(() => {
    const element = container.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => mounted.current?.resize());
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  let legend = "Route · drawn from the track, no tiles loaded";
  if (route.length >= 2 && tiles) {
    if (!tilesReady) {
      legend = `Route · loading tiles from ${provider?.host ?? "the tile server"}`;
    } else {
      legend =
        provider?.kind === "osm"
          ? "Route · OpenStreetMap tiles"
          : `Route · tiles from ${provider?.host ?? "a custom server"}`;
    }
  }

  return (
    <RouteMapFrame
      route={route}
      height={height}
      ariaLabel={ariaLabel}
      legend={legend}
      canvas={<div className="map-canvas" ref={container} />}
      mapControls={
        <>
          <button
            type="button"
            className="btn btn-sm"
            aria-label="Zoom in"
            title="Zoom in"
            onClick={() => mounted.current?.zoomIn()}
          >
            +
          </button>
          <button
            type="button"
            className="btn btn-sm"
            aria-label="Zoom out"
            title="Zoom out"
            onClick={() => mounted.current?.zoomOut()}
          >
            −
          </button>
          <button type="button" className="btn btn-sm" onClick={() => mounted.current?.fitRoute()}>
            Fit route
          </button>
        </>
      }
    />
  );
}
