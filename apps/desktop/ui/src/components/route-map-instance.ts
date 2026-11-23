/**
 * The MapLibre instance behind the route map, separated from React so the offline tests can drive
 * it with a fake `Map` and synthetic coordinates.
 *
 * The instance never retries on its own. A tile or style error hides the canvas, drops the raster
 * source and reports the failure once; the screen replaces the map with the route sketch and only
 * a person's retry mounts a new instance.
 *
 * Raster tiles go through a small protocol instead of MapLibre's built-in fetch so the app can
 * tell the screen when a real tile exists. The handler decodes the image, so readiness means a
 * non-empty, renderable bitmap reached MapLibre — not merely that tiles were preferred, requested
 * or that the style loaded. One failed tile is tolerated while others decode; several failures
 * with no decoded tile, or no tile at all within the bounded wait, fall back to the sketch.
 */

import { Map as MapLibreMap, addProtocol, type StyleSpecification } from "maplibre-gl";

import type { GeoPoint } from "../data/types";
import { routeBounds } from "../data/derive";
import { describeTileProvider } from "../lib/map-tiles";
import type { MapFailure } from "../lib/route-map-state";

const TILE_SOURCE = "tiles";
const TILE_LAYER = "raster-tiles";
/** Registered with MapLibre once; per-mount entries live in `tileProxies`. */
const TILE_PROTOCOL = "huawei-fit-tile";
/** A map that never decodes a tile must stop claiming the provider is in use. */
const TILE_READY_TIMEOUT_MS = 10_000;
/** More than one missing tile is normal at an edge; this many with nothing rendered is not. */
const MAX_TILE_FAILURES_BEFORE_READY = 3;

interface TileProxy {
  template: string;
  /** Called after a non-empty tile has been decoded into a bitmap MapLibre can draw. */
  onDecoded: () => void;
}

const tileProxies = new Map<string, TileProxy>();
let tileProxyCounter = 0;
let protocolInstalled = false;

function ensureTileProtocol(): void {
  if (protocolInstalled) return;
  protocolInstalled = true;
  addProtocol(TILE_PROTOCOL, async (parameters, abortController) => {
    const request = new URL(parameters.url);
    const proxy = tileProxies.get(request.hostname);
    if (!proxy) throw new Error("The route map closed before this tile request finished.");
    const placeholder = (name: string): string => request.searchParams.get(name) ?? "";
    // Keep the placeholders MapLibre itself expands, so a custom template that uses them still
    // works through the proxy. `{z}`, `{x}` and `{y}` are the ones the app's validator requires.
    const target = ["z", "x", "y", "ratio", "quadkey", "prefix", "bbox", "bbox-epsg-3857"].reduce(
      (url, name) => url.replaceAll(`{${name}}`, placeholder(name)),
      proxy.template,
    );

    let response: Response;
    try {
      response = await fetch(target, { signal: abortController.signal });
    } catch {
      // Deliberately no URL in the message: a custom tile URL can carry a private query token.
      throw new Error("The tile server could not be reached.");
    }
    if (!response.ok) throw new Error(`The tile server answered ${response.status}.`);
    const cacheControl = response.headers.get("cache-control") ?? undefined;
    const expires = response.headers.get("expires") ?? undefined;

    if (typeof createImageBitmap !== "function") {
      const data = await response.arrayBuffer();
      if (data.byteLength === 0) throw new Error("The tile server returned an empty tile.");
      proxy.onDecoded();
      return { data, cacheControl, expires };
    }

    let bitmap: ImageBitmap;
    try {
      // Decoding here is the readiness evidence: MapLibre only ever uploads a drawable texture.
      bitmap = await createImageBitmap(await response.blob());
    } catch {
      throw new Error("The tile image could not be decoded.");
    }
    proxy.onDecoded();
    return { data: bitmap, cacheControl, expires };
  });
}

export interface RouteMapInstanceOptions {
  container: HTMLElement;
  route: GeoPoint[];
  /** Absent or invalid means route-only; no tile source or attribution control is created. */
  tileUrl?: string | null;
  ground: string;
  routeColor: string;
  onFailure: (kind: MapFailure) => void;
  /** At least one configured raster tile is decoded and drawable. Fired at most once. */
  onTilesReady?: () => void;
}

export interface RouteMapInstance {
  destroy: () => void;
  resize: () => void;
  zoomIn: () => void;
  zoomOut: () => void;
  fitRoute: () => void;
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

  let failureReported = false;
  let readyReported = false;
  let decodedTiles = 0;
  let tileFailures = 0;
  let readyTimer: ReturnType<typeof setTimeout> | null = null;
  let proxyId: string | null = null;

  const clearReadyTimer = (): void => {
    if (readyTimer !== null) {
      clearTimeout(readyTimer);
      readyTimer = null;
    }
  };

  function reportReady(): void {
    if (readyReported || failureReported) return;
    readyReported = true;
    clearReadyTimer();
    onTilesReady?.();
  }

  function tileDecoded(): void {
    if (failureReported) return;
    decodedTiles += 1;
    reportReady();
  }

  let tileUrlTemplate: string | null = null;
  if (tiles) {
    ensureTileProtocol();
    proxyId = `t${(tileProxyCounter += 1)}`;
    tileProxies.set(proxyId, { template: tiles, onDecoded: tileDecoded });
    tileUrlTemplate = `${TILE_PROTOCOL}://${proxyId}/tile?z={z}&x={x}&y={y}&ratio={ratio}&quadkey={quadkey}&prefix={prefix}&bbox={bbox}&bbox-epsg-3857={bbox-epsg-3857}`;
  }

  const style: StyleSpecification = {
    version: 8,
    sources:
      tiles && tileUrlTemplate
        ? {
            [TILE_SOURCE]: {
              type: "raster",
              tiles: [tileUrlTemplate],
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
    if (failureReported) return;
    failureReported = true;
    clearReadyTimer();
    if (proxyId !== null) {
      tileProxies.delete(proxyId);
      proxyId = null;
    }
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

  const handleError = (event: unknown): void => {
    if (tiles && isTileError(event)) {
      if (failureReported) return;
      tileFailures += 1;
      // Missing tiles at the edge are normal. Only an unanswered basemap is a failure.
      if (decodedTiles === 0 && tileFailures >= MAX_TILE_FAILURES_BEFORE_READY) dropCanvas("tiles");
      return;
    }
    dropCanvas(tiles ? "tiles" : "canvas");
  };
  instance.on("error", handleError);

  if (tiles) {
    readyTimer = setTimeout(() => {
      readyTimer = null;
      if (decodedTiles === 0 && !failureReported) dropCanvas("tiles");
    }, TILE_READY_TIMEOUT_MS);
    // Node's test runner should not stay alive only for this bound; browsers return a number.
    (readyTimer as unknown as { unref?: () => void }).unref?.();
  }

  const fitRoute = (): void => {
    if (failureReported) return;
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
      clearReadyTimer();
      if (proxyId !== null) {
        tileProxies.delete(proxyId);
        proxyId = null;
      }
      instance.off("error", handleError);
      instance.remove();
    },
    resize: () => {
      if (!failureReported) instance.resize();
    },
    zoomIn: () => {
      if (!failureReported) instance.zoomIn();
    },
    zoomOut: () => {
      if (!failureReported) instance.zoomOut();
    },
    fitRoute,
  };
}

/** A MapLibre error that names a specific tile came from the raster basemap, not the style. */
function isTileError(event: unknown): boolean {
  if (typeof event !== "object" || event === null) return false;
  const tile = (event as { tile?: unknown }).tile;
  return tile !== undefined && tile !== null;
}
