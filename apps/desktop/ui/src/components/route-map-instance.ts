/**
 * The MapLibre instance behind the route map, separated from React so the offline tests can drive
 * it with a fake `Map` and synthetic coordinates.
 *
 * The instance never retries on its own. A tile or style error hides the canvas, drops the raster
 * source and reports the failure once; the screen replaces the map with the route sketch and only
 * a person's retry mounts a new instance.
 */

import { Map as MapLibreMap, type StyleSpecification } from "maplibre-gl";

import type { GeoPoint } from "../data/types";
import { routeBounds } from "../data/derive";
import { describeTileProvider } from "../lib/map-tiles";
import type { MapFailure } from "../lib/route-map-state";

const TILE_SOURCE = "tiles";
const TILE_LAYER = "raster-tiles";

export interface RouteMapInstanceOptions {
  container: HTMLElement;
  route: GeoPoint[];
  /** Absent or invalid means route-only; no tile source or attribution control is created. */
  tileUrl?: string | null;
  ground: string;
  routeColor: string;
  onFailure: (kind: MapFailure) => void;
}

export interface RouteMapInstance {
  destroy: () => void;
}

export function mountRouteMap({
  container,
  route,
  tileUrl,
  ground,
  routeColor,
  onFailure,
}: RouteMapInstanceOptions): RouteMapInstance | null {
  const requested = tileUrl && tileUrl.length > 0 ? tileUrl : null;
  const provider = requested ? describeTileProvider(requested) : null;
  const tiles = requested && provider?.kind !== "invalid" ? requested : null;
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
      container,
      style,
      // OSM's policy asks for attribution that is visible, not collapsed behind a toggle.
      attributionControl: tiles ? { compact: false } : false,
      interactive: true,
      center: [route[0].lon, route[0].lat],
      zoom: 13,
      fadeDuration: 0,
    });
  } catch {
    container.style.display = "none";
    onFailure("canvas");
    return null;
  }

  let failureReported = false;
  const dropCanvas = (kind: MapFailure): void => {
    if (failureReported) return;
    failureReported = true;
    // Hide the canvas immediately so a half-initialised map cannot cover the SVG sketch while
    // React replaces this component.
    container.style.display = "none";
    if (tiles) {
      try {
        if (instance.getLayer(TILE_LAYER)) instance.removeLayer(TILE_LAYER);
        if (instance.getSource(TILE_SOURCE)) instance.removeSource(TILE_SOURCE);
      } catch {
        // The map may already be tearing down; the sketch is the authoritative fallback.
      }
    }
    onFailure(kind);
  };

  const handleError = (): void => dropCanvas(tiles ? "tiles" : "canvas");
  instance.on("error", handleError);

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

  return {
    destroy: () => {
      instance.off("error", handleError);
      instance.remove();
    },
  };
}
