/**
 * The route panel on a workout. Tiles are on by default, so the screen must request the default
 * OpenStreetMap provider without waiting for a confirmation; an explicit off choice brings back the
 * opt-in warning. Coordinates are synthetic and the map library is never imported by this test.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { WorkoutDetail } from "../data/types";
import { keys } from "../lib/keys";
import { OSM_TILE_URL } from "../lib/map-tiles";
import type { Prefs } from "../lib/prefs";
import { WorkoutRoutePanel } from "../components/WorkoutRoutePanel";
import WorkoutDetailScreen from "./WorkoutDetail";

const DETAIL: WorkoutDetail = {
  id: "w-test",
  number: 7,
  kind: "running",
  kindLabel: "Running",
  start: "2026-11-20T08:00:00+01:00",
  durationSeconds: 1_800,
  distanceMeters: 5_000,
  elevationGainMeters: null,
  kcal: 320,
  avgHeartRate: 148,
  maxHeartRate: 166,
  minHeartRate: 101,
  paceSecondsPerKm: 360,
  vo2Max: 45.2,
  maxMet: 846_000,
  load: 82,
  aerobicTe: 3.1,
  anaerobicTe: 0.6,
  hasRoute: true,
  splits: [],
  zones: [],
  samples: [],
  route: [
    { lat: 52.5, lon: 13.35, t: 0 },
    { lat: 52.505, lon: 13.36, t: 300 },
    { lat: 52.51, lon: 13.355, t: 600 },
  ],
  sections: [],
  elevation: null,
  vo2MaxBaseline: null,
  hrMaxBaseline: null,
  export: { gpx: true, tcx: true, tcxReason: null },
  notes: [],
};

function render(detail: WorkoutDetail, entry = `/workouts/${detail.id}`): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.workout(detail.id), detail);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[entry]}>
        <Routes>
          <Route path="/workouts/:id" element={<WorkoutDetailScreen />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("WorkoutDetail export action", () => {
  it("offers the local export from a stored workout", () => {
    const markup = render(DETAIL);
    expect(markup).toContain(">Export</button>");
  });
});

describe("WorkoutDetail colour cues", () => {
  it("puts an area cue before each summary label", () => {
    const markup = render(DETAIL);

    expect(markup.match(/stat-area-dot/g)?.length).toBeGreaterThanOrEqual(6);
    expect(markup).toContain("--area-color:var(--area-activity)");
    expect(markup).toContain("--area-color:var(--area-heart)");
    expect(markup).toContain("--area-color:var(--area-calories)");
    expect(markup).toContain("--area-color:var(--area-workouts)");
  });

  it("draws the zone bar, swatches and table from the heart-rate zone tokens", () => {
    const zones = [1, 2, 3, 4, 5].map((zone) => ({
      zone: zone as 1 | 2 | 3 | 4 | 5,
      label: `Zone ${zone}`,
      minBpm: 100 + (zone - 1) * 20,
      maxBpm: 119 + (zone - 1) * 20,
      seconds: zone * 60,
    }));
    const markup = render({ ...DETAIL, zones });

    expect(markup).toContain('class="zone-bar"');
    for (const zone of [1, 2, 3, 4, 5]) {
      expect(markup).toContain(`background:var(--hr-zone-${zone})`);
    }
  });
});

describe("WorkoutDetail navigation", () => {
  it("returns to the list with its filter, sort and range", () => {
    const entry =
      "/workouts/w-test?range=custom&from=2026-10-01&to=2026-10-31&kind=running&sort=distance";
    const markup = render(DETAIL, entry);

    expect(markup).toContain(
      'href="/workouts?range=custom&amp;from=2026-10-01&amp;to=2026-10-31&amp;kind=running&amp;sort=distance"',
    );
  });
});

describe("WorkoutDetail route tiles", () => {
  it("opens with the default OpenStreetMap tiles and an off switch", () => {
    const markup = render(DETAIL);

    expect(markup).toContain("Requesting map tiles from");
    expect(markup).toContain("tile.openstreetmap.org");
    expect(markup).toContain("Turn off map tiles");
    expect(markup).not.toContain("Nothing has been requested yet");
  });

  it("does not claim OpenStreetMap loaded before a tile texture is reported", () => {
    const markup = render(DETAIL);

    expect(markup).toContain("tile.openstreetmap.org");
    expect(markup).not.toContain("© OpenStreetMap");
    expect(markup).not.toContain("<img");
  });

  it("says there is no track for a session without a route", () => {
    const markup = render({ ...DETAIL, hasRoute: false, route: [] });

    expect(markup).toContain("No track for this session.");
    expect(markup).not.toContain("Show map tiles");
    // No route means no map frame, so there is nothing to expand either.
    expect(markup).not.toContain("Expand map");
  });
});

function renderPanel(prefs: Prefs): string {
  return renderToStaticMarkup(
    <MemoryRouter>
      <WorkoutRoutePanel detail={DETAIL} prefs={prefs} onPrefsChange={() => {}} />
    </MemoryRouter>,
  );
}

describe("WorkoutRoutePanel provider states", () => {
  it("gives an unusable stored URL a reset action and a Settings path", () => {
    const markup = renderPanel({ mapTiles: false, tileUrl: "not a tile url" });

    expect(markup).toContain("The saved tile URL is not usable");
    expect(markup).toContain("Reset tile URL");
    expect(markup).toContain('href="/app-settings#maps"');
    expect(markup).not.toContain("Show map tiles");
  });

  it("says tiles are being requested without claiming the provider before one loads", () => {
    const markup = renderPanel({ mapTiles: true, tileUrl: OSM_TILE_URL });

    expect(markup).toContain("Requesting map tiles from");
    expect(markup).toContain("tile.openstreetmap.org");
    expect(markup).toContain("only after a tile has actually loaded");
    expect(markup).not.toContain("Map tiles on");
    expect(markup).not.toContain("© OpenStreetMap");
    expect(markup).toContain("Turn off map tiles");
    expect(markup).not.toContain("Load tiles from OpenStreetMap?");
  });

  it("names the reset as turning tiles off when the stored URL is invalid and on", () => {
    const markup = renderPanel({ mapTiles: true, tileUrl: "not a tile url" });

    expect(markup).toContain("Tiles are switched on, but the tile URL is not usable");
    expect(markup).toContain("Resetting turns tiles off until you opt in again.");
    expect(markup).toContain("Reset tile URL");
  });

  it("offers the opt-in warning only after a person turned tiles off", () => {
    const markup = renderPanel({ mapTiles: false, mapTilesChosen: true, tileUrl: OSM_TILE_URL });

    expect(markup).toContain("Map tiles are off. The route is drawn on a plain ground.");
    expect(markup).toContain("Show map tiles");
    expect(markup).not.toContain("Requesting map tiles");
  });
});
