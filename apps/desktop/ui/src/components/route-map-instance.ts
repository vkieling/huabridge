/**
 * The MapLibre instance behind the route map, separated from React so the offline tests can drive
 * it with a fake `Map` and synthetic coordinates.
 *
 * The instance never retries on its own. A tile or style error hides the canvas, drops the raster
 * source and reports the failure once; the screen replaces the map with the route sketch and only
 * a person's retry mounts a new instance.
 *
 * Readiness is native MapLibre evidence: the map's `data` event names a raster tile only after the
 * tile reached `state: "loaded"` and its GPU texture exists. Merely preferring tiles, requesting
 * them, or loading the style is not enough. One missing tile is tolerated while others have
 * textures; several failures with no texture, or no texture within the bounded wait, fall back.
 */

import { Map as MapLibreMap, type StyleSpecification } from "maplibre-gl";

import type { GeoPoint } from "../data/types";
import { routeBounds } from "../data/derive";
import { describeTileProvider } from "../lib/map-tiles";
import type { MapFailure } from "../lib/route-map-state";

const TILE_SOURCE = "tiles";
const TILE_LAYER = "raster-tiles";
/** A map that never uploads a tile texture must stop claiming the provider is in use. */
const TILE_READY_TIMEOUT_MS = 10_000;
/** More than one missing tile is normal at an edge; this many with nothing rendered is not. */
const MAX_TILE_FAILURES_BEFORE_READY = 3;

export interface RouteMapInstanceOptions {
  container: HTMLElement;
  route: GeoPoint[];
  /** Absent or invalid means route-only; no tile source or attribution control is created. */
  tileUrl?: string | null;
  ground: string;
  routeColor: string;
  onFailure: (kind: MapFailure) => void;
  /** At least one configured raster tile has a loaded GPU texture. Fired at most once. */
  onTilesReady?: () => void;
}

export interface RouteMapInstance {
  destroy: () => void;
  resize: () => void;
  zoomIn: () => void;
  zoomOut: () => void;
  fitRoute: () => void;
  /** Recolour the existing style in place so a theme change does not remount the map. */
  setTheme: (ground: string, routeColor: string) => void;
}

export function mountRouteMap({
  container,
  route,
  tileUrl,
  ground,
  routeColor,
  onFailure,
  onTilesReady,
}: RouteMapInstanceOptions): RouteMapInstance | null {
  const requested = tileUrl && tileUrl.length > 0 ? tileUrl : null;
  const provider = requested ? describeTileProvider(requested) : null;
  const tiles = requested && provider?.kind !== "invalid" ? requested : null;
  const attribution = provider?.kind === "osm" || provider?.kind === "custom" ? provider.attribution : "";

  let destroyed = false;
  let failureReported = false;
  let readyReported = false;
  let texturedTiles = 0;
  let tileFailures = 0;
  let readyTimer: ReturnType<typeof setTimeout> | null = null;

  const clearReadyTimer = (): void => {
    if (readyTimer !== null) {
      clearTimeout(readyTimer);
      readyTimer = null;
    }
  };

  function reportReady(): void {
    if (destroyed || readyReported || failureReported) return;
    readyReported = true;
    clearReadyTimer();
    onTilesReady?.();
  }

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

  const dropCanvas = (kind: MapFailure): void => {
    if (failureReported || destroyed) return;
    failureReported = true;
    clearReadyTimer();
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

  const handleData = (event: unknown): void => {
    if (destroyed || !tiles || !isSourceEvent(event, TILE_SOURCE)) return;
    const tile = (event as { tile?: { state?: string; texture?: unknown } }).tile;
    // MapLibre marks a raster tile loaded only after its image became a texture the painter can
    // draw. This is the readiness evidence; a request or a style load is not.
    if (tile?.state === "loaded" && tile.texture) {
      texturedTiles += 1;
      reportReady();
    }
  };

  const handleError = (event: unknown): void => {
    if (destroyed) return;
    if (tiles && isTileError(event)) {
      if (failureReported) return;
      tileFailures += 1;
      // Missing tiles at the edge are normal. Only an unanswered basemap is a failure.
      if (texturedTiles === 0 && tileFailures >= MAX_TILE_FAILURES_BEFORE_READY) dropCanvas("tiles");
      return;
    }
    dropCanvas(tiles ? "tiles" : "canvas");
  };
  instance.on("data", handleData);
  instance.on("error", handleError);

  if (tiles) {
    readyTimer = setTimeout(() => {
      readyTimer = null;
      if (texturedTiles === 0 && !failureReported) dropCanvas("tiles");
    }, TILE_READY_TIMEOUT_MS);
    // Node's test runner should not stay alive only for this bound; browsers return a number.
    (readyTimer as unknown as { unref?: () => void }).unref?.();
  }

  const fitRoute = (): void => {
    if (failureReported || destroyed) return;
    const bounds = routeBounds(route);
    if (bounds) instance.fitBounds(bounds, { padding: 28, duration: 0 });
  };

  instance.on("load", () => {
    // A zero-sized frame cannot request or draw visible tiles; say so instead of showing a
    // provider name over the sketch. Tests drive a stand-in element without layout values.
    if (container.clientWidth === 0 || container.clientHeight === 0) {
      dropCanvas("canvas");
      return;
    }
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
    fitRoute();
  });

  return {
    destroy: () => {
      destroyed = true;
      clearReadyTimer();
      instance.off("data", handleData);
      instance.off("error", handleError);
      instance.remove();
    },
    resize: () => {
      if (!failureReported && !destroyed) instance.resize();
    },
    zoomIn: () => {
      if (!failureReported && !destroyed) instance.zoomIn();
    },
    zoomOut: () => {
      if (!failureReported && !destroyed) instance.zoomOut();
    },
    fitRoute,
    setTheme: (nextGround, nextRouteColor) => {
      if (failureReported || destroyed) return;
      try {
        instance.setPaintProperty("ground", "background-color", nextGround);
        if (instance.getLayer("route-line")) instance.setPaintProperty("route-line", "line-color", nextRouteColor);
        if (instance.getLayer("route-ends")) {
          instance.setPaintProperty("route-ends", "circle-stroke-color", nextRouteColor);
          instance.setPaintProperty("route-ends", "circle-color", [
            "match",
            ["get", "kind"],
            "start",
            nextRouteColor,
            "#ffffff",
          ]);
        }
      } catch {
        // A map between style chunks can reject a paint update; the next theme change retries.
      }
    },
  };
}

/** A MapLibre error that names a specific tile came from the raster basemap, not the style. */
function isTileError(event: unknown): boolean {
  if (typeof event !== "object" || event === null) return false;
  const tile = (event as { tile?: unknown }).tile;
  return tile !== undefined && tile !== null;
}

function isSourceEvent(event: unknown, sourceId: string): boolean {
  if (typeof event !== "object" || event === null) return false;
  const candidate = event as { sourceId?: unknown; dataType?: unknown };
  return candidate.sourceId === sourceId && candidate.dataType === "source";
}
