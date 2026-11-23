/**
 * The route panel on a workout. The default preference has tiles off, so the screen must offer the
 * opt-in and must not put a tile URL anywhere in the markup until the user confirms the warning.
 * Coordinates are synthetic and the map library is never imported by this test.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { WorkoutDetail } from "../data/types";
import { keys } from "../lib/keys";
import WorkoutDetailScreen from "./WorkoutDetail";

const DETAIL: WorkoutDetail = {
  id: "w-test",
  number: 7,
  kind: "running",
  kindLabel: "Running",
  start: "2026-11-20T08:00:00+01:00",
  durationSeconds: 1_800,
  distanceMeters: 5_000,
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
  notes: [],
};

function render(detail: WorkoutDetail): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.workout(detail.id), detail);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[`/workouts/${detail.id}`]}>
        <Routes>
          <Route path="/workouts/:id" element={<WorkoutDetailScreen />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("WorkoutDetail route tiles", () => {
  it("opens route-only and offers an explicit opt-in", () => {
    const markup = render(DETAIL);

    expect(markup).toContain("No tiles loaded. The route is drawn on a plain ground.");
    expect(markup).toContain("Show map tiles");
    expect(markup).toContain('aria-expanded="false"');
    expect(markup).not.toContain("Nothing has been requested yet");
  });

  it("puts no tile host in the markup before the user confirms", () => {
    const markup = render(DETAIL);

    expect(markup).not.toContain("tile.openstreetmap.org");
    expect(markup).not.toContain("https://tile.");
    expect(markup).not.toContain("© OpenStreetMap");
    expect(markup).not.toContain("<img");
  });

  it("says there is no track for a session without a route", () => {
    const markup = render({ ...DETAIL, hasRoute: false, route: [] });

    expect(markup).toContain("No track for this session.");
    expect(markup).not.toContain("Show map tiles");
  });
});
