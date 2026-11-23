/**
 * Route map on MapLibre. No tile provider is contacted unless `tileUrl` is supplied: the default
 * style is a flat ground with the route drawn from the watch's GPS track, so a workout opens
 * without telling anyone where it happened. The route screen asks before it passes a URL here.
 *
 * The screen, not this component, owns failure state: any map or tile error is reported through
 * `onFailure`, the canvas is hidden, and the screen swaps in the route sketch. A retry mounts a
 * fresh instance only when the person asks for one. Provider policy and CSP notes:
 * docs/desktop-map-tiles.md.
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
import { RouteSketch } from "./RouteSketch";
import { mountRouteMap } from "./route-map-instance";
import { readCssVar } from "./charts/scale";

export function RouteMap({
  route,
  tileUrl,
  height = 340,
  ariaLabel,
  onFailure,
}: {
  route: GeoPoint[];
  /** Absent means route-only: no network request and no attribution control. */
  tileUrl?: string;
  height?: number;
  ariaLabel: string;
  /** The map canvas cannot be kept; the screen replaces it with the sketch. */
  onFailure: (kind: MapFailure) => void;
}) {
  const container = useRef<HTMLDivElement | null>(null);
  const failureCallback = useRef(onFailure);
  const { resolved } = useTheme();
  const requested = tileUrl && tileUrl.length > 0 ? tileUrl : null;
  const provider = useMemo(() => (requested ? describeTileProvider(requested) : null), [requested]);
  const tiles = requested && provider?.kind !== "invalid" ? requested : null;

  useEffect(() => {
    failureCallback.current = onFailure;
  }, [onFailure]);

  useEffect(() => {
    const element = container.current;
    if (!element || route.length < 2) return;

    const mounted = mountRouteMap({
      container: element,
      route,
      tileUrl: tiles,
      ground: readCssVar("--map-ground", "#e9ece6"),
      routeColor: readCssVar("--route", "#1b6c80"),
      onFailure: (kind) => failureCallback.current(kind),
    });

    return () => mounted?.destroy();
    // A theme change rebuilds the style's ground colour; tiles changes rebuild the source.
    // The failure callback is read through a ref so an inline parent callback cannot rebuild the map.
  }, [route, tiles, resolved]);

  let legend = "Route · drawn from the track, no tiles loaded";
  if (route.length >= 2 && tiles) {
    legend = provider?.kind === "osm" ? "Route · OpenStreetMap tiles" : `Route · tiles from ${provider?.host ?? "a custom server"}`;
  }

  return (
    <div className="map" style={{ height }} role="img" aria-label={ariaLabel}>
      <RouteSketch route={route} />
      <div className="map-canvas" ref={container} />
      {route.length >= 2 ? (
        <div className="map-legend">
          <span className="swatch" aria-hidden />
          <span>{legend}</span>
        </div>
      ) : null}
    </div>
  );
}
