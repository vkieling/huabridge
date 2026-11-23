/**
 * The route panel's tile warning and attribution. Static markup only: what matters is that the
 * warning names the host before anything loads, and that a custom server is never labelled as
 * OpenStreetMap.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import { OSM_COPYRIGHT_URL, OSM_TILE_URL, describeTileProvider } from "../lib/map-tiles";
import { MapTilesWarning, TileAttribution } from "./MapTiles";

function usable(url: string) {
  const provider = describeTileProvider(url);
  if (provider.kind === "invalid") throw new Error(`test URL should be usable: ${provider.reason}`);
  return provider;
}

describe("MapTilesWarning", () => {
  it("warns about OpenStreetMap before the first request", () => {
    const markup = renderToStaticMarkup(
      <MapTilesWarning provider={usable(OSM_TILE_URL)} onLoad={() => {}} onCancel={() => {}} />,
    );

    expect(markup).toContain('role="note"');
    expect(markup).toContain("Load tiles from OpenStreetMap?");
    expect(markup).toContain("Nothing has been requested yet");
    expect(markup).toContain("tile.openstreetmap.org");
    expect(markup).toContain("the GPS track itself is not sent");
    expect(markup).toContain("Load tiles");
    expect(markup).toContain("Keep tiles off");
    expect(markup).toContain(`href="${OSM_COPYRIGHT_URL}"`);
    expect(markup).toContain("https://operations.osmfoundation.org/policies/tiles/");
  });

  it("names a custom host and disclaims OpenStreetMap", () => {
    const markup = renderToStaticMarkup(
      <MapTilesWarning
        provider={usable("https://tiles.example.test/{z}/{x}/{y}.png")}
        onLoad={() => {}}
        onCancel={() => {}}
      />,
    );

    expect(markup).toContain("Load tiles from tiles.example.test?");
    expect(markup).toContain("This is a custom tile URL, not OpenStreetMap");
    expect(markup).toContain("Nothing has been requested yet");
    expect(markup).not.toContain("© OpenStreetMap");
    expect(markup).not.toContain(`href="${OSM_COPYRIGHT_URL}"`);
  });
});

describe("TileAttribution", () => {
  it("links OpenStreetMap contributors to the copyright page", () => {
    const markup = renderToStaticMarkup(<TileAttribution provider={usable(OSM_TILE_URL)} />);

    expect(markup).toContain(`href="${OSM_COPYRIGHT_URL}"`);
    expect(markup).toContain("© OpenStreetMap contributors");
    expect(markup).toContain('rel="noopener noreferrer"');
  });

  it("shows a custom provider by host without OSM attribution", () => {
    const markup = renderToStaticMarkup(
      <TileAttribution provider={usable("https://tiles.example.test/{z}/{x}/{y}.png")} />,
    );

    expect(markup).toContain("custom tiles from tiles.example.test");
    expect(markup).not.toContain("OpenStreetMap");
  });
});
