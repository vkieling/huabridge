/**
 * The route frame's static shape: the sketch and legend are always present, the expand control
 * exists without a MapLibre canvas, and the frame keeps its requested height. Interaction
 * (Escape, focus restoration, the fixed overlay) is checked in a real headless browser because
 * this suite has no DOM.
 */

import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";

import type { GeoPoint } from "../data/types";
import { RouteMapFrame } from "./RouteMapFrame";

const ROUTE: GeoPoint[] = [
  { lat: 0, lon: 0, t: 0 },
  { lat: 0.01, lon: 0.02, t: 60 },
];

describe("RouteMapFrame", () => {
  it("offers an in-app expand control over the sketch-only frame", () => {
    const markup = renderToStaticMarkup(
      <RouteMapFrame route={ROUTE} height={320} ariaLabel="Route of the run" legend="Route · drawn from the track" />,
    );

    expect(markup).toContain('class="map"');
    expect(markup).toContain('style="height:320px"');
    expect(markup).toContain("Expand map");
    // A labelled region, not an image, so the button inside keeps its semantics.
    expect(markup).toContain('role="region"');
    expect(markup).not.toContain('role="img"');
    expect(markup).toContain("data-route-sketch");
    expect(markup).toContain("Route · drawn from the track");
    expect(markup).not.toContain('aria-modal');
  });

  it("renders map controls only when a live canvas is supplied", () => {
    const markup = renderToStaticMarkup(
      <RouteMapFrame
        route={ROUTE}
        height={320}
        ariaLabel="Route of the run"
        legend="Route · OpenStreetMap tiles"
        mapControls={<button type="button">Fit route</button>}
      />,
    );

    expect(markup).toContain("Map controls");
    expect(markup).toContain("Fit route");
  });
});
