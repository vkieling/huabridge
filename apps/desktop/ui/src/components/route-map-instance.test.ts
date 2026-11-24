/**
 * Offline behavioral tests for the MapLibre instance behind the route map, driven by a fake `Map`
 * and synthetic coordinates. Tiles are never requested: the fake only records the style and fires
 * the error the real library fires when a tile or the canvas fails.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { OSM_COPYRIGHT_URL, OSM_TILE_URL } from "../lib/map-tiles";
import type { GeoPoint, WorkoutSplit } from "../data/types";
import { mountRouteMap } from "./route-map-instance";

const mapLibre = vi.hoisted(() => {
  const state = { failNext: false };

  class FakeMap {
    static instances: FakeMap[] = [];

    options: Record<string, unknown>;
    handlers = new Map<string, Array<(event?: unknown) => void>>();
    layers = new Set<string>();
    /** Layer order, which the style spec depends on: the casing must precede the line. */
    order: string[] = [];
    sources = new Set<string>();
    paint = new Map<string, unknown>();
    removed = false;

    constructor(options: Record<string, unknown>) {
      if (state.failNext) throw new Error("no WebGL context");
      this.options = options;
      this.layers.add("ground");
      this.order.push("ground");
      FakeMap.instances.push(this);
    }

    on(event: string, handler: (event?: unknown) => void): void {
      this.handlers.set(event, [...(this.handlers.get(event) ?? []), handler]);
    }

    off(event: string, handler: (event?: unknown) => void): void {
      this.handlers.set(
        event,
        (this.handlers.get(event) ?? []).filter((candidate) => candidate !== handler),
      );
    }

    emit(event: string, payload?: unknown): void {
      for (const handler of this.handlers.get(event) ?? []) handler(payload);
    }

    addSource(id: string): void {
      this.sources.add(id);
    }

    getSource(id: string): object | undefined {
      return this.sources.has(id) ? {} : undefined;
    }

    removeSource(id: string): void {
      this.sources.delete(id);
    }

    addLayer(layer: { id: string; paint?: Record<string, unknown> }): void {
      this.layers.add(layer.id);
      this.order.push(layer.id);
      for (const [property, value] of Object.entries(layer.paint ?? {})) {
        this.paint.set(`${layer.id}.${property}`, value);
      }
    }

    getLayer(id: string): object | undefined {
      return this.layers.has(id) ? {} : undefined;
    }

    removeLayer(id: string): void {
      this.layers.delete(id);
    }

    setPaintProperty(layer: string, property: string, value: unknown): void {
      this.paint.set(`${layer}.${property}`, value);
    }

    fitBounds(): void {}

    remove(): void {
      this.removed = true;
    }
  }

  class FakeMarker {
    static instances: FakeMarker[] = [];

    element: HTMLElement;
    options: Record<string, unknown>;
    lngLat: [number, number] | null = null;
    map: unknown = null;
    removed = false;

    constructor(options: Record<string, unknown>) {
      this.element = options.element as HTMLElement;
      this.options = options;
    }

    setLngLat(lngLat: [number, number]): this {
      this.lngLat = lngLat;
      return this;
    }

    addTo(map: unknown): this {
      this.map = map;
      FakeMarker.instances.push(this);
      return this;
    }

    remove(): void {
      this.removed = true;
      this.map = null;
    }
  }

  return { state, FakeMap, FakeMarker };
});

vi.mock("maplibre-gl", () => ({ Map: mapLibre.FakeMap, Marker: mapLibre.FakeMarker }));

const ROUTE: GeoPoint[] = [
  { lat: 0, lon: 0, t: 0 },
  { lat: 0.01, lon: 0.02, t: 60 },
];

interface RasterSource {
  type: string;
  tiles?: string[];
  attribution?: string;
}

interface StyleLike {
  sources: Record<string, RasterSource>;
  layers: Array<{ id: string; type: string }>;
}

function fakeElement(tag: string): {
  tagName: string;
  className: string;
  textContent: string;
  title: string;
  attributes: Map<string, string>;
  setAttribute: (name: string, value: string) => void;
  getAttribute: (name: string) => string | null;
} {
  const attributes = new Map<string, string>();
  return {
    tagName: tag.toUpperCase(),
    className: "",
    textContent: "",
    title: "",
    attributes,
    setAttribute: (name, value) => attributes.set(name, value),
    getAttribute: (name) => attributes.get(name) ?? null,
  };
}

function container(layout?: { width: number; height: number }): {
  element: HTMLElement;
  style: { display: string };
} {
  const style = { display: "" };
  const element = {
    style,
    ownerDocument: { createElement: (tag: string) => fakeElement(tag) },
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
    clientWidth: layout?.width,
    clientHeight: layout?.height,
  } as unknown as HTMLElement;
  return { element, style };
}

function mount(
  tileUrl: string | undefined,
  onFailure: (kind: "tiles" | "canvas") => void,
  extra: {
    onTilesReady?: () => void;
    layout?: { width: number; height: number };
    route?: GeoPoint[];
    splits?: WorkoutSplit[];
  } = {},
) {
  const { element, style } = container(extra.layout);
  const mounted = mountRouteMap({
    container: element,
    route: extra.route ?? ROUTE,
    splits: extra.splits,
    tileUrl,
    ground: "#e9ece6",
    routeColor: "#d1196a",
    casingColor: "#ffffff",
    onFailure,
    onTilesReady: extra.onTilesReady,
  });
  return { element, style, mounted };
}

function latest(): InstanceType<typeof mapLibre.FakeMap> {
  const map = mapLibre.FakeMap.instances[mapLibre.FakeMap.instances.length - 1];
  if (!map) throw new Error("fake map was not constructed");
  return map;
}

beforeEach(() => {
  mapLibre.state.failNext = false;
  mapLibre.FakeMap.instances.length = 0;
  mapLibre.FakeMarker.instances.length = 0;
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("route-only mounting", () => {
  it("creates no tile source and no attribution control without an opt-in URL", () => {
    const onFailure = vi.fn();
    mount(undefined, onFailure);

    const map = latest();
    const style = map.options.style as unknown as StyleLike;
    expect(style.sources).toEqual({});
    expect(style.layers.map((layer) => layer.id)).toEqual(["ground"]);
    expect(map.options.attributionControl).toBe(false);
    expect(onFailure).not.toHaveBeenCalled();
  });

  it("treats an invalid custom URL as route-only instead of contacting it", () => {
    const onFailure = vi.fn();
    mount("https://tiles.example.test/no-placeholders.png", onFailure);

    const style = latest().options.style as unknown as StyleLike;
    expect(style.sources).toEqual({});
    expect(onFailure).not.toHaveBeenCalled();
  });
});

describe("tile opt-in mounting", () => {
  it("adds the configured raster source with OSM attribution only after a URL is supplied", () => {
    const onFailure = vi.fn();
    mount(OSM_TILE_URL, onFailure);

    const map = latest();
    const style = map.options.style as unknown as StyleLike;
    expect(style.sources.tiles.tiles).toEqual([OSM_TILE_URL]);
    expect(style.sources.tiles.attribution).toContain("OpenStreetMap");
    expect(style.sources.tiles.attribution).toContain(OSM_COPYRIGHT_URL);
    expect(style.layers.some((layer) => layer.id === "raster-tiles")).toBe(true);
    expect(map.options.attributionControl).toEqual({ compact: false });
    expect(onFailure).not.toHaveBeenCalled();
  });
});

describe("basemap readiness", () => {
  it("does not call a map ready on a style load or tile request alone", () => {
    const onTilesReady = vi.fn();
    mount(OSM_TILE_URL, vi.fn(), { onTilesReady });
    const map = latest();

    map.emit("load");
    map.emit("data", { sourceId: "tiles", dataType: "source", sourceDataType: "content" });

    expect(onTilesReady).not.toHaveBeenCalled();
  });

  it("requires a loaded raster tile with a GPU texture", () => {
    const onTilesReady = vi.fn();
    mount(OSM_TILE_URL, vi.fn(), { onTilesReady });
    const map = latest();

    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "errored" } });
    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded" } });
    expect(onTilesReady).not.toHaveBeenCalled();

    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded", texture: {} } });

    expect(onTilesReady).toHaveBeenCalledTimes(1);
    // A later texture does not repeat the readiness transition.
    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded", texture: {} } });
    expect(onTilesReady).toHaveBeenCalledTimes(1);
  });

  it("tolerates a single missing tile and reports ready once another has a texture", () => {
    const onFailure = vi.fn();
    const onTilesReady = vi.fn();
    mount(OSM_TILE_URL, onFailure, { onTilesReady });
    const map = latest();

    map.emit("error", { sourceId: "tiles", tile: {} });
    expect(onFailure).not.toHaveBeenCalled();
    expect(onTilesReady).not.toHaveBeenCalled();

    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded", texture: {} } });

    expect(onTilesReady).toHaveBeenCalledTimes(1);
    expect(onFailure).not.toHaveBeenCalled();
  });

  it("gives up when several tiles fail before anything has a texture", () => {
    const onFailure = vi.fn();
    mount(OSM_TILE_URL, onFailure);
    const map = latest();
    map.layers.add("raster-tiles");
    map.sources.add("tiles");

    map.emit("error", { sourceId: "tiles", tile: {} });
    map.emit("error", { sourceId: "tiles", tile: {} });
    expect(onFailure).not.toHaveBeenCalled();
    map.emit("error", { sourceId: "tiles", tile: {} });

    expect(onFailure).toHaveBeenCalledTimes(1);
    expect(onFailure).toHaveBeenCalledWith("tiles");
  });

  it("keeps a rendered basemap when one later tile is missing", () => {
    const onFailure = vi.fn();
    mount(OSM_TILE_URL, onFailure, { onTilesReady: vi.fn() });
    const map = latest();
    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded", texture: {} } });

    map.emit("error", { sourceId: "tiles", tile: {} });

    expect(onFailure).not.toHaveBeenCalled();
  });

  it("falls back when no tile texture arrives within the bounded wait", () => {
    vi.useFakeTimers();
    const onFailure = vi.fn();
    const { mounted } = mount(OSM_TILE_URL, onFailure);
    const map = latest();
    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded" } });

    vi.advanceTimersByTime(10_000);

    expect(onFailure).toHaveBeenCalledWith("tiles");
    mounted?.destroy();
  });

  it("reports a canvas failure when the frame has no drawable size", () => {
    const onFailure = vi.fn();
    mount(OSM_TILE_URL, onFailure, { layout: { width: 0, height: 0 } });

    latest().emit("load");

    expect(onFailure).toHaveBeenCalledWith("canvas");
  });

  it("reports no readiness for a route-only map", () => {
    const onTilesReady = vi.fn();
    mount(undefined, vi.fn(), { onTilesReady });

    latest().emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded", texture: {} } });

    expect(onTilesReady).not.toHaveBeenCalled();
    expect((latest().options.style as unknown as StyleLike).sources).toEqual({});
  });

  it("does not report readiness after the instance was destroyed", () => {
    const onTilesReady = vi.fn();
    const mounted = mount(OSM_TILE_URL, vi.fn(), { onTilesReady }).mounted;
    const map = latest();
    mounted?.destroy();

    map.emit("data", { sourceId: "tiles", dataType: "source", tile: { state: "loaded", texture: {} } });

    expect(onTilesReady).not.toHaveBeenCalled();
  });

  it("recolours the same instance for a theme change", () => {
    const mounted = mount(OSM_TILE_URL, vi.fn()).mounted;
    const map = latest();
    map.layers.add("route-casing");
    map.layers.add("route-line");
    map.layers.add("route-ends");

    mounted?.setTheme("#101010", "#f0f0f0", "#0a0a0a");

    expect(mapLibre.FakeMap.instances).toHaveLength(1);
    expect(map.paint.get("ground.background-color")).toBe("#101010");
    expect(map.paint.get("route-casing.line-color")).toBe("#0a0a0a");
    expect(map.paint.get("route-line.line-color")).toBe("#f0f0f0");
    expect(map.paint.get("route-ends.circle-stroke-color")).toBe("#f0f0f0");
    expect(map.paint.get("route-ends.circle-color")).toEqual([
      "match",
      ["get", "kind"],
      "start",
      "#f0f0f0",
      "#0a0a0a",
    ]);
  });
});

describe("route colour and split markers", () => {
  // Gaps stay under the 60 s interpolation bound, like a one-second GPS track.
  const LONG_ROUTE: GeoPoint[] = [
    { lat: 0, lon: 0, t: 0 },
    { lat: 0.01, lon: 0.02, t: 50 },
    { lat: 0.02, lon: 0.04, t: 100 },
  ];

  function split(index: number, endSeconds: number, distanceMeters: number): WorkoutSplit {
    return {
      index,
      endSeconds,
      distanceMeters,
      seconds: endSeconds,
      paceSecondsPerKm: 300,
      elevationGainMeters: 0,
      avgHeartRate: 150,
    };
  }

  it("puts the casing layer under the line and draws the route at the map colour", () => {
    mount(undefined, vi.fn(), { route: LONG_ROUTE, splits: [split(1, 50, 1_000)] });
    const map = latest();
    map.emit("load");

    expect(map.order).toEqual(["ground", "route-casing", "route-line", "route-ends"]);
    expect(map.paint.get("route-casing.line-color")).toBe("#ffffff");
    expect(map.paint.get("route-casing.line-width")).toBe(5.5);
    expect(map.paint.get("route-line.line-color")).toBe("#d1196a");
    expect(map.paint.get("route-line.line-width")).toBe(3.5);
    const style = map.options.style as unknown as { glyphs?: unknown; sources: Record<string, unknown> };
    // No glyph URL and no tile source: labels are HTML, so the map requests nothing beyond CSS.
    expect(style.glyphs).toBeUndefined();
    expect(style.sources).toEqual({});
  });

  it("adds one numbered marker per split, labelled for a screen reader", () => {
    mount(undefined, vi.fn(), {
      route: LONG_ROUTE,
      splits: [split(1, 50, 1_000), split(2, 100, 500)],
    });
    latest().emit("load");

    // The final split ends with the track, so its marker stays off the finish dot.
    expect(mapLibre.FakeMarker.instances).toHaveLength(1);
    const marker = mapLibre.FakeMarker.instances[0];
    expect(marker.element.textContent).toBe("1");
    expect(marker.element.className).toBe("route-split-marker");
    expect(marker.element.getAttribute("role")).toBe("img");
    expect(marker.element.getAttribute("aria-label")).toBe("Split 1, km 1");
    // The marker is pointer-events: none, so a title tooltip would be unreachable.
    expect(marker.element.title).toBe("");
    expect(marker.element.getAttribute("title")).toBeNull();
    expect(marker.lngLat).toEqual([0.02, 0.01]);
  });

  it("names a final partial split by its distance", () => {
    mount(undefined, vi.fn(), {
      route: LONG_ROUTE,
      splits: [split(1, 50, 1_000), split(2, 70, 300)],
    });
    latest().emit("load");

    const labels = mapLibre.FakeMarker.instances.map((marker) =>
      marker.element.getAttribute("aria-label"),
    );
    expect(labels).toEqual(["Split 1, km 1", "Split 2, final 0.30 km"]);
  });

  it("recolours the casing and line without recreating markers on a theme change", () => {
    const mounted = mount(undefined, vi.fn(), {
      route: LONG_ROUTE,
      splits: [split(1, 50, 1_000), split(2, 70, 300)],
    }).mounted;
    const map = latest();
    map.emit("load");
    const markers = [...mapLibre.FakeMarker.instances];

    mounted?.setTheme("#1b1d1e", "#df1470", "#14161a");

    expect(mapLibre.FakeMap.instances).toHaveLength(1);
    expect(mapLibre.FakeMarker.instances).toEqual(markers);
    expect(markers.every((marker) => !marker.removed)).toBe(true);
    expect(map.paint.get("route-casing.line-color")).toBe("#14161a");
    expect(map.paint.get("route-line.line-color")).toBe("#df1470");
    // Class-based CSS variables are the marker's colour source; no inline colour is written.
    expect(markers[0].element.className).toBe("route-split-marker");
  });

  it("removes every marker when the instance is destroyed", () => {
    const mounted = mount(undefined, vi.fn(), {
      route: LONG_ROUTE,
      splits: [split(1, 50, 1_000), split(2, 70, 300)],
    }).mounted;
    latest().emit("load");
    const markers = [...mapLibre.FakeMarker.instances];
    expect(markers).toHaveLength(2);

    mounted?.destroy();

    expect(markers.every((marker) => marker.removed)).toBe(true);
  });

  it("draws no markers when splits are absent or the route cannot hold them", () => {
    mount(undefined, vi.fn(), { route: LONG_ROUTE });
    latest().emit("load");
    expect(mapLibre.FakeMarker.instances).toHaveLength(0);
  });
});


describe("failure fallback", () => {
  it("reports one tile failure, drops the raster layer and hides the canvas", () => {
    const onFailure = vi.fn();
    const { style } = mount(OSM_TILE_URL, onFailure);
    const map = latest();
    map.layers.add("raster-tiles");
    map.sources.add("tiles");

    map.emit("error");
    map.emit("error");

    expect(onFailure).toHaveBeenCalledTimes(1);
    expect(onFailure).toHaveBeenCalledWith("tiles");
    expect(style.display).toBe("none");
    expect(map.layers.has("raster-tiles")).toBe(false);
    expect(map.sources.has("tiles")).toBe(false);
    // No automatic remount or retry: the helper creates exactly the one instance.
    expect(mapLibre.FakeMap.instances).toHaveLength(1);
  });

  it("reports a canvas failure when the constructor cannot start", () => {
    mapLibre.state.failNext = true;
    const onFailure = vi.fn();
    const { style, mounted } = mount(OSM_TILE_URL, onFailure);

    expect(mounted).toBeNull();
    expect(onFailure).toHaveBeenCalledWith("canvas");
    expect(style.display).toBe("none");
    expect(mapLibre.FakeMap.instances).toHaveLength(0);
  });

  it("reports a canvas failure for a map error when tiles are off", () => {
    const onFailure = vi.fn();
    mount(undefined, onFailure);

    latest().emit("error");

    expect(onFailure).toHaveBeenCalledWith("canvas");
  });

  it("destroys the instance on unmount without another attempt", () => {
    const mounted = mount(OSM_TILE_URL, vi.fn()).mounted;
    const map = latest();

    mounted?.destroy();

    expect(map.removed).toBe(true);
    expect(mapLibre.FakeMap.instances).toHaveLength(1);
  });
});
