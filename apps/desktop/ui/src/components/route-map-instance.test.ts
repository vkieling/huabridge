/**
 * Offline behavioral tests for the MapLibre instance behind the route map, driven by a fake `Map`
 * and synthetic coordinates. Tiles are never requested: the fake only records the style and fires
 * the error the real library fires when a tile or the canvas fails.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { OSM_COPYRIGHT_URL, OSM_TILE_URL } from "../lib/map-tiles";
import type { GeoPoint } from "../data/types";
import { mountRouteMap } from "./route-map-instance";

const mapLibre = vi.hoisted(() => {
  const state = { failNext: false };
  const protocol: {
    id: string | null;
    handler: ((parameters: { url: string }, controller: AbortController) => Promise<unknown>) | null;
  } = { id: null, handler: null };

  class FakeMap {
    static instances: FakeMap[] = [];

    options: Record<string, unknown>;
    handlers = new Map<string, Array<(event?: unknown) => void>>();
    layers = new Set<string>();
    sources = new Set<string>();
    removed = false;

    constructor(options: Record<string, unknown>) {
      if (state.failNext) throw new Error("no WebGL context");
      this.options = options;
      this.layers.add("ground");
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

  return { state, protocol, FakeMap };
});

vi.mock("maplibre-gl", () => ({
  Map: mapLibre.FakeMap,
  addProtocol: (id: string, handler: (parameters: { url: string }, controller: AbortController) => Promise<unknown>) => {
    mapLibre.protocol.id = id;
    mapLibre.protocol.handler = handler;
  },
}));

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

function container(layout?: { width: number; height: number }): {
  element: HTMLElement;
  style: { display: string };
} {
  const style = { display: "" };
  const element = {
    style,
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
  extra: { onTilesReady?: () => void; layout?: { width: number; height: number } } = {},
) {
  const { element, style } = container(extra.layout);
  const mounted = mountRouteMap({
    container: element,
    route: ROUTE,
    tileUrl,
    ground: "#e9ece6",
    routeColor: "#1b6c80",
    onFailure,
    onTilesReady: extra.onTilesReady,
  });
  return { element, style, mounted };
}

/** The style's protocol URL with one concrete z/x/y, as MapLibre expands it for a tile. */
function tileRequest(style: StyleLike): string {
  const template = style.sources.tiles.tiles?.[0];
  if (!template) throw new Error("no raster source in the style");
  return template
    .replace("{z}", "14")
    .replace("{x}", "8800")
    .replace("{y}", "5373")
    .replace("{ratio}", "");
}

async function decodeOneTile(style: StyleLike): Promise<void> {
  const handler = mapLibre.protocol.handler;
  if (!handler) throw new Error("tile protocol was not registered");
  await handler({ url: tileRequest(style) }, new AbortController());
}

function stubTileResponse(body: ArrayBuffer = new Uint8Array([1, 2, 3]).buffer): ReturnType<typeof vi.fn> {
  const fetchMock = vi.fn(
    async () => new Response(body, { status: 200, headers: { "cache-control": "max-age=60" } }),
  );
  vi.stubGlobal("fetch", fetchMock);
  // Node has no image decoder; the handler's bitmap branch is what the app uses.
  vi.stubGlobal("createImageBitmap", vi.fn(async () => ({ width: 256, height: 256 })));
  return fetchMock;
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
    const tiles = style.sources.tiles.tiles ?? [];
    // The provider URL stays inside the app's tile proxy; MapLibre sees a decoded bitmap instead.
    expect(tiles).toHaveLength(1);
    expect(tiles[0]).toContain("huawei-fit-tile://");
    expect(tiles[0]).not.toContain("tile.openstreetmap.org");
    expect(style.sources.tiles.attribution).toContain("OpenStreetMap");
    expect(style.sources.tiles.attribution).toContain(OSM_COPYRIGHT_URL);
    expect(style.layers.some((layer) => layer.id === "raster-tiles")).toBe(true);
    expect(map.options.attributionControl).toEqual({ compact: false });
    expect(onFailure).not.toHaveBeenCalled();
  });
});

describe("basemap readiness", () => {
  it("does not call a map ready until a tile has been decoded", async () => {
    const fetchMock = stubTileResponse();
    const onTilesReady = vi.fn();
    mount(OSM_TILE_URL, vi.fn(), { onTilesReady });
    const mapStyle = latest().options.style as unknown as StyleLike;

    expect(onTilesReady).not.toHaveBeenCalled();

    await decodeOneTile(mapStyle);

    expect(onTilesReady).toHaveBeenCalledTimes(1);
    // One request to the configured provider; the tile itself is handed over as a decoded bitmap.
    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(String(fetchMock.mock.calls[0]?.[0])).toContain("tile.openstreetmap.org/14/8800/5373.png");
  });

  it("tolerates a single missing tile and reports ready once another decodes", async () => {
    stubTileResponse();
    const onFailure = vi.fn();
    const onTilesReady = vi.fn();
    mount(OSM_TILE_URL, onFailure, { onTilesReady });
    const mapStyle = latest().options.style as unknown as StyleLike;

    latest().emit("error", { tile: {} });
    expect(onFailure).not.toHaveBeenCalled();
    expect(onTilesReady).not.toHaveBeenCalled();

    await decodeOneTile(mapStyle);

    expect(onTilesReady).toHaveBeenCalledTimes(1);
    expect(onFailure).not.toHaveBeenCalled();
  });

  it("gives up when several tiles fail before anything renders", () => {
    const onFailure = vi.fn();
    mount(OSM_TILE_URL, onFailure);
    const map = latest();
    map.layers.add("raster-tiles");
    map.sources.add("tiles");

    map.emit("error", { tile: {} });
    map.emit("error", { tile: {} });
    expect(onFailure).not.toHaveBeenCalled();
    map.emit("error", { tile: {} });

    expect(onFailure).toHaveBeenCalledTimes(1);
    expect(onFailure).toHaveBeenCalledWith("tiles");
  });

  it("keeps a rendered basemap when one later tile is missing", async () => {
    stubTileResponse();
    const onFailure = vi.fn();
    mount(OSM_TILE_URL, onFailure, { onTilesReady: vi.fn() });
    await decodeOneTile(latest().options.style as unknown as StyleLike);

    latest().emit("error", { tile: {} });

    expect(onFailure).not.toHaveBeenCalled();
  });

  it("falls back when no tile decodes within the bounded wait", () => {
    vi.useFakeTimers();
    const onFailure = vi.fn();
    const { mounted } = mount(OSM_TILE_URL, onFailure);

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

    expect(onTilesReady).not.toHaveBeenCalled();
    expect((latest().options.style as unknown as StyleLike).sources).toEqual({});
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
