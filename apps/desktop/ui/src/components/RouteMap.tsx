/**
 * Route map on MapLibre. No tile provider is contacted unless `tileUrl` is supplied: the default
 * style is a flat ground with the route drawn from the watch's GPS track, so a workout opens
 * without telling anyone where it happened. The route screen asks before it passes a URL here.
 *
 * The screen, not this component, owns failure and readiness state: a loaded raster tile texture
 * is reported through `onTilesReady`, any map failure through `onFailure`, and only then does the
 * panel say the tiles are on. A retry mounts a fresh instance only when the person asks for one.
 * The frame stays mounted across a failure so an expanded map does not collapse under the user.
 * Provider policy, readiness and CSP notes: docs/desktop-map-tiles.md.
 */

import { useEffect, useMemo, useRef } from "react";
import { setWorkerUrl } from "maplibre-gl";
// Vite emits MapLibre's worker as its own chunk; without this the library looks for a relative
// `maplibre-gl-worker.mjs` that a bundled build does not contain.
import mapWorkerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import "maplibre-gl/dist/maplibre-gl.css";

setWorkerUrl(mapWorkerUrl);

import type { GeoPoint, WorkoutSplit } from "../data/types";
import { describeTileProvider } from "../lib/map-tiles";
import type { MapFailure } from "../lib/route-map-state";
import { useTheme } from "../lib/theme";
import { RouteMapFrame } from "./RouteMapFrame";
import { mountRouteMap, type RouteMapInstance } from "./route-map-instance";
import { readToken, resolveColor } from "../lib/palette";

export function RouteMap({
  route,
  splits = [],
  tileUrl,
  height = 340,
  ariaLabel,
  routeColor,
  tilesReady = false,
  failure,
  onTilesLoading,
  onTilesReady,
  onFailure,
}: {
  route: GeoPoint[];
  /** Kilometre splits, placed on the route by time; none are drawn without them. */
  splits?: WorkoutSplit[];
  /** Absent means route-only: no network request and no attribution control. */
  tileUrl?: string;
  height?: number;
  ariaLabel: string;
  /** A CSS token or literal for the line; normally the workout's sport colour. */
  routeColor?: string;
  /** A raster tile texture is on the canvas; the screen may name the provider. */
  tilesReady?: boolean;
  /** The map was replaced by the sketch; the frame and its expansion stay mounted. */
  failure?: MapFailure | null;
  /** A new instance is starting, so any previous readiness no longer applies. */
  onTilesLoading?: () => void;
  onTilesReady?: () => void;
  /** The map canvas cannot be kept; the screen replaces it with the sketch. */
  onFailure: (kind: MapFailure) => void;
}) {
  const container = useRef<HTMLDivElement | null>(null);
  const mounted = useRef<RouteMapInstance | null>(null);
  const failureCallback = useRef(onFailure);
  const readyCallback = useRef(onTilesReady);
  const loadingCallback = useRef(onTilesLoading);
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
    loadingCallback.current = onTilesLoading;
  }, [onTilesLoading]);

  useEffect(() => {
    const element = container.current;
    if (!element || failure || route.length < 2) return;

    loadingCallback.current?.();
    const map = mountRouteMap({
      container: element,
      route,
      splits,
      tileUrl: tiles,
      ground: readToken("--map-ground"),
      routeColor: resolveColor(routeColor ?? "var(--map-route)"),
      casingColor: readToken("--map-route-casing"),
      onFailure: (kind) => failureCallback.current(kind),
      onTilesReady: () => readyCallback.current?.(),
    });
    mounted.current = map;

    return () => {
      mounted.current = null;
      map?.destroy();
    };
    // A route, split, sport-colour or tile-source change needs a new instance; theme changes
    // recolour in place below. The callbacks are read through refs so inline parent callbacks
    // cannot rebuild the map.
  }, [route, splits, tiles, failure, routeColor]);

  useEffect(() => {
    mounted.current?.setTheme(
      readToken("--map-ground"),
      resolveColor(routeColor ?? "var(--map-route)"),
      readToken("--map-route-casing"),
    );
  }, [resolved, routeColor]);

  useEffect(() => {
    const element = container.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(() => mounted.current?.resize());
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  let legend = "Route · drawn from the track, no tiles loaded";
  if (failure === "tiles") {
    legend = "Route · tiles did not load, drawn from the track";
  } else if (failure === "canvas") {
    legend = "Route · no map canvas, drawn from the track";
  } else if (route.length >= 2 && tiles) {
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
      splits={splits}
      height={height}
      ariaLabel={ariaLabel}
      routeColor={routeColor}
      legend={legend}
      canvas={failure ? undefined : <div className="map-canvas" ref={container} />}
      mapControls={
        failure ? undefined : (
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
        )
      }
    />
  );
}
