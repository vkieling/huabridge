/**
 * Provider naming and URL checks for the route map. These tests never contact a tile service: they
 * only assert which host a URL would name and whether the URL is allowed to become a request.
 */

import { describe, expect, it } from "vitest";

import tauriConfigRaw from "../../../src-tauri/tauri.conf.json?raw";

import {
  OSM_COPYRIGHT_URL,
  OSM_TILE_URL,
  describeTileProvider,
  tileHost,
  tileUrlProblem,
} from "./map-tiles";

describe("the default tile URL", () => {
  it("is the official OpenStreetMap raster URL", () => {
    const provider = describeTileProvider(OSM_TILE_URL);

    expect(provider.kind).toBe("osm");
    expect(provider.label).toBe("OpenStreetMap");
    expect(provider.host).toBe("tile.openstreetmap.org");
    expect(tileUrlProblem(OSM_TILE_URL)).toBeNull();
  });

  it("attributes OpenStreetMap with a link to the copyright page", () => {
    const provider = describeTileProvider(OSM_TILE_URL);

    expect(provider.kind).toBe("osm");
    if (provider.kind !== "osm") return;
    expect(provider.attribution).toContain("©");
    expect(provider.attribution).toContain("OpenStreetMap");
    expect(provider.attribution).toContain("contributors");
    expect(provider.attribution).toContain(`href="${OSM_COPYRIGHT_URL}"`);
  });

  it("tolerates surrounding whitespace", () => {
    const provider = describeTileProvider(`  ${OSM_TILE_URL}  `);

    expect(provider.kind).toBe("osm");
  });
});

describe("custom tile providers", () => {
  it("names the custom host and never claims OpenStreetMap", () => {
    const provider = describeTileProvider("https://tiles.example.test/{z}/{x}/{y}.png");

    expect(provider.kind).toBe("custom");
    expect(provider.host).toBe("tiles.example.test");
    expect(provider.label).toBe("Custom tile server");
    if (provider.kind !== "custom") return;
    expect(provider.attribution).toContain("tiles.example.test");
    expect(provider.attribution).not.toContain("OpenStreetMap");
    expect(provider.attribution).not.toContain("openstreetmap.org");
  });

  it("does not mistake an openstreetmap-looking host for the official service", () => {
    const provider = describeTileProvider("https://openstreetmap.example.test/{z}/{x}/{y}.png");

    expect(provider.kind).toBe("custom");
    expect(provider.host).toBe("openstreetmap.example.test");
  });

  it("treats an OSM subdomain as custom, because only the exact host is policy-approved", () => {
    const provider = describeTileProvider("https://a.tile.openstreetmap.org/{z}/{x}/{y}.png");

    expect(provider.kind).toBe("custom");
    expect(provider.host).toBe("a.tile.openstreetmap.org");
  });

  it("accepts plain HTTP only for a loopback server", () => {
    expect(tileUrlProblem("http://localhost:8080/{z}/{x}/{y}.png")).toBeNull();
    expect(tileUrlProblem("http://127.0.0.1:8080/{z}/{x}/{y}.png")).toBeNull();
    expect(tileUrlProblem("http://tile.openstreetmap.org/{z}/{x}/{y}.png")).toContain("https://");
    expect(describeTileProvider("http://localhost:8080/{z}/{x}/{y}.png")).toMatchObject({
      kind: "custom",
      host: "localhost:8080",
    });
  });
});

describe("unusable tile URLs", () => {
  it("rejects an empty URL", () => {
    const provider = describeTileProvider("   ");

    expect(provider.kind).toBe("invalid");
    if (provider.kind !== "invalid") return;
    expect(provider.reason).toContain("empty");
  });

  it("rejects a URL without all three placeholders", () => {
    expect(tileUrlProblem("https://tiles.example.test/{z}/{x}.png")).toContain("{y}");
    expect(tileUrlProblem("https://tiles.example.test/{x}/{y}.png")).toContain("{z}");
    const provider = describeTileProvider("https://tiles.example.test/{z}/{x}.png");
    expect(provider.kind).toBe("invalid");
  });

  it("rejects non-HTTP schemes and unparsable text", () => {
    expect(tileUrlProblem("file:///tmp/{z}/{x}/{y}.png")).toContain("https://");
    expect(tileUrlProblem("not a url {z}/{x}/{y}")).toContain("valid URL");
  });

  it("rejects credentials embedded in the URL", () => {
    expect(tileUrlProblem("https://user:secret@tiles.example.test/{z}/{x}/{y}.png")).toContain("username");
  });

  it("reports the host only when the URL parses", () => {
    expect(tileHost("https://tiles.example.test/{z}/{x}/{y}.png")).toBe("tiles.example.test");
    expect(tileHost("not a url")).toBeNull();
  });
});

describe("the desktop request identity", () => {
  it("gives the main window a stable app-identifying User-Agent for tile requests", () => {
    const config = JSON.parse(tauriConfigRaw) as {
      app?: { windows?: { label?: string; userAgent?: string }[] };
    };
    const main = config.app?.windows?.find((window) => window.label === "main");

    expect(main?.userAgent).toMatch(/^HuaweiWatchDesktop\/\d+\.\d+\.\d+$/);
  });
});
