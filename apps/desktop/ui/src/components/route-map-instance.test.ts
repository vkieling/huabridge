/**
 * Offline behavioral tests for the MapLibre instance behind the route map, driven by a fake `Map`
 * and synthetic coordinates. Tiles are never requested: the fake only records the style and fires
 * the error the real library fires when a tile or the canvas fails.
 */

import { beforeEach, describe, expect, it, vi } from "vitest";

import { OSM_COPYRIGHT_URL, OSM_TILE_URL } from "../lib/map-tiles";
import type { GeoPoint } from "../data/types";
import { mountRouteMap } from "./route-map-instance";

const mapLibre = vi.hoisted(() => {
  const state = { failNext: false };

  class FakeMap {
    static instances: FakeMap[] = [];

    options: Record<string, unknown>;
    handlers = new Map<string, Array<() => void>>();
    layers = new Set<string>();
    sources = new Set<string>();
    removed = false;

    constructor(options: Record<string, unknown>) {
      if (state.failNext) throw new Error("no WebGL context");
      this.options = options;
      this.layers.add("ground");
      FakeMap.instances.push(this);
    }

    on(event: string, handler: () => void): void {
      this.handlers.set(event, [...(this.handlers.get(event) ?? []), handler]);
    }

    off(event: string, handler: () => void): void {
      this.handlers.set(
        event,
        (this.handlers.get(event) ?? []).filter((candidate) => candidate !== handler),
      );
    }

    emit(event: string): void {
      for (const handler of this.handlers.get(event) ?? []) handler();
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

    addLayer(layer: { id: string }): void {
      this.layers.add(layer.id);
    }

    getLayer(id: string): object | undefined {
      return this.layers.has(id) ? {} : undefined;
    }

    removeLayer(id: string): void {
      this.layers.delete(id);
    }

    fitBounds(): void {}

    remove(): void {
      this.removed = true;
    }
  }

  return { state, FakeMap };
});

vi.mock("maplibre-gl", () => ({ Map: mapLibre.FakeMap }));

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

function container(): { element: HTMLElement; style: { display: string } } {
  const style = { display: "" };
  const element = {
    style,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  } as unknown as HTMLElement;
  return { element, style };
}

function mount(tileUrl: string | undefined, onFailure: (kind: "tiles" | "canvas") => void) {
  const { element, style } = container();
  const mounted = mountRouteMap({
    container: element,
    route: ROUTE,
    tileUrl,
    ground: "#e9ece6",
    routeColor: "#1b6c80",
    onFailure,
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
