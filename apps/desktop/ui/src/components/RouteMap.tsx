/**
 * Route map on MapLibre. No tile provider is contacted unless `tileUrl` is supplied: the default
 * style is a flat ground with the route drawn from the watch's GPS track, so a workout opens
 * without telling anyone where it happened. The route screen asks before it passes a URL here.
 *
 * A tile that fails to load is not retried behind the user's back: the raster layer is removed,
 * the route stays drawn on the plain ground, and the screen offers a retry. A malformed custom
 * URL never reaches MapLibre at all. Provider policy and CSP notes: docs/desktop-map-tiles.md.
 */

import { useEffect, useMemo, useRef, useState } from "react";
import { Map as MapLibreMap, setWorkerUrl, type StyleSpecification } from "maplibre-gl";
// Vite emits MapLibre's worker as its own chunk; without this the library looks for a relative
// `maplibre-gl-worker.mjs` that a bundled build does not contain.
import mapWorkerUrl from "maplibre-gl/dist/maplibre-gl-worker.mjs?worker&url";
import "maplibre-gl/dist/maplibre-gl.css";

setWorkerUrl(mapWorkerUrl);

import type { GeoPoint } from "../data/types";
import { routeBounds } from "../data/derive";
import { describeTileProvider } from "../lib/map-tiles";
import { useTheme } from "../lib/theme";
import { RouteSketch } from "./RouteSketch";
import { readCssVar } from "./charts/scale";

const TILE_SOURCE = "tiles";
const TILE_LAYER = "raster-tiles";

export function RouteMap({
  route,
  tileUrl,
  height = 340,
  ariaLabel,
  onTileFailure,
}: {
  route: GeoPoint[];
  /** Absent means route-only: no network request and no attribution control. */
  tileUrl?: string;
  height?: number;
  ariaLabel: string;
  /** Called once when the raster layer is dropped after a tile error. */
  onTileFailure?: () => void;
}) {
  const container = useRef<HTMLDivElement | null>(null);
  const map = useRef<MapLibreMap | null>(null);
  const failureCallback = useRef(onTileFailure);
  const { resolved } = useTheme();
  const requested = tileUrl && tileUrl.length > 0 ? tileUrl : null;
  const provider = useMemo(() => (requested ? describeTileProvider(requested) : null), [requested]);
  // A bad URL is treated as no URL, so an invalid preference cannot produce a request.
  const tiles = requested && provider?.kind !== "invalid" ? requested : null;
  const [failed, setFailed] = useState(false);
  const [noCanvas, setNoCanvas] = useState(false);

  useEffect(() => {
    failureCallback.current = onTileFailure;
  }, [onTileFailure]);

  useEffect(() => {
    const element = container.current;
    if (!element || route.length < 2) return;

    setFailed(false);
    setNoCanvas(false);

    const ground = readCssVar("--map-ground", "#e9ece6");
    const routeColor = readCssVar("--route", "#1b6c80");
    const attribution = provider?.kind === "osm" || provider?.kind === "custom" ? provider.attribution : "";

    const style: StyleSpecification = {
      version: 8,
      sources: tiles
        ? {
            [TILE_SOURCE]: {
              type: "raster",
              tiles: [tiles],
              tileSize: 256,
              attribution,
            },
          }
        : {},
      layers: [
        { id: "ground", type: "background", paint: { "background-color": ground } },
        ...(tiles
          ? [
              {
                id: TILE_LAYER,
                type: "raster" as const,
                source: TILE_SOURCE,
                paint: { "raster-opacity": 0.82, "raster-saturation": -0.25 },
              },
            ]
          : []),
      ],
    };

    let instance: MapLibreMap;
    try {
      instance = new MapLibreMap({
        container: element,
        style,
        // OSM's policy asks for attribution that is visible, not collapsed behind a toggle.
        attributionControl: tiles ? { compact: false } : false,
        interactive: true,
        center: [route[0].lon, route[0].lat],
        zoom: 13,
        fadeDuration: 0,
      });
    } catch {
      // Let the effect finish first: a synchronous state update here would cascade renders.
      queueMicrotask(() => setNoCanvas(true));
      return;
    }
    map.current = instance;

    const interceptExternalLink = (event: MouseEvent) => {
      const target = event.target;
      if (!(target instanceof Element)) return;
      const anchor = target.closest("a[href]");
      if (!anchor) return;
      event.preventDefault();
      window.open(anchor.getAttribute("href") ?? "", "_blank", "noopener,noreferrer");
    };
    element.addEventListener("click", interceptExternalLink);

    let tileErrorSeen = false;
    instance.on("error", () => {
      if (!tiles || tileErrorSeen) return;
      tileErrorSeen = true;
      setFailed(true);
      failureCallback.current?.();
      // Drop the source so MapLibre stops asking for tiles behind the fallback.
      try {
        if (instance.getLayer(TILE_LAYER)) instance.removeLayer(TILE_LAYER);
        if (instance.getSource(TILE_SOURCE)) instance.removeSource(TILE_SOURCE);
      } catch {
        // The map may already be tearing down; the sketch and route line remain.
      }
    });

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
      element.removeEventListener("click", interceptExternalLink);
      instance.remove();
      map.current = null;
    };
    // A theme change rebuilds the style's ground colour; tiles changes rebuild the source.
    // The failure callback is read through a ref so an inline parent callback cannot rebuild the map.
  }, [route, tiles, provider, resolved]);

  let legend = "Route · drawn from the track, no tiles loaded";
  if (route.length >= 2) {
    if (noCanvas) {
      legend = "Route · no map canvas, drawn from the track";
    } else if (failed) {
      legend = "Route · tiles did not load, drawn from the track";
    } else if (tiles) {
      legend = provider?.kind === "osm" ? "Route · OpenStreetMap tiles" : `Route · tiles from ${provider?.host ?? "a custom server"}`;
    }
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
