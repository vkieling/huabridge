// @vitest-environment jsdom

/**
 * The compare flow in the real screen: picking a session limits the next pick to its sport, and
 * two readable sessions produce the side-by-side table from the stored detail read.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it } from "vitest";

import { AppActionsContext } from "../app-context";
import type {
  AreaSyncStatus,
  WorkoutDetail,
  WorkoutKind,
  WorkoutSummary,
} from "../data/types";
import { keys } from "../lib/keys";
import Workouts from "./Workouts";

const LABELS: Record<WorkoutKind, string> = {
  running: "Running",
  trailRun: "Trail run",
  indoorRun: "Indoor run",
  walking: "Walking",
  hiking: "Hiking",
  cycling: "Cycling",
  indoorCycle: "Indoor cycling",
  poolSwim: "Pool swim",
  openWaterSwim: "Open-water swim",
  strengthTraining: "Strength training",
  yoga: "Yoga",
  hiit: "HIIT",
  rowingMachine: "Rowing machine",
  elliptical: "Elliptical",
  unknown: "Unknown",
};

function summary(
  id: string,
  kind: WorkoutKind,
  start: string,
  overrides: Partial<WorkoutSummary> = {},
): WorkoutSummary {
  return {
    id,
    number: Number(id.replace(/\D/g, "")) || 1,
    kind,
    kindLabel: LABELS[kind],
    start,
    durationSeconds: 1_800,
    distanceMeters: 5_000,
    elevationGainMeters: 120,
    kcal: 300,
    avgHeartRate: 145,
    maxHeartRate: 170,
    minHeartRate: 98,
    paceSecondsPerKm: 360,
    vo2Max: 44,
    maxMet: 12,
    load: 70,
    aerobicTe: 3,
    anaerobicTe: 1,
    hasRoute: true,
    ...overrides,
  };
}

function detail(
  id: string,
  kind: WorkoutKind,
  start: string,
  overrides: Partial<WorkoutDetail> = {},
): WorkoutDetail {
  return {
    ...summary(id, kind, start),
    splits: [],
    zones: [],
    samples: [],
    route: [],
    sections: [],
    elevation: null,
    vo2MaxBaseline: null,
    hrMaxBaseline: null,
    hrZoneMethod: "mhr",
    hrZoneMethodSource: "fallback",
    recordedHrZoneMethod: null,
    hrMaxSource: "observed",
    restingHrSource: "auto",
    hrMaxReference: 0,
    hrMaxCorrection: 0,
    restingHrReference: 0,
    export: { gpx: true, tcx: true, tcxReason: null },
    notes: [],
    ...overrides,
  };
}

const STATUS: AreaSyncStatus = {
  area: "workouts",
  label: "workouts",
  finishedAt: "2026-11-22T16:32:04+01:00",
  outcome: "ok",
  records: 3,
  message: null,
  lastOkAt: "2026-11-22T16:32:04+01:00",
};

const RUN_A = summary("run-a", "running", "2026-11-20T08:00:00+01:00");
const RUN_B = summary("run-b", "running", "2026-11-19T08:00:00+01:00", {
  durationSeconds: 2_400,
  distanceMeters: 6_000,
  paceSecondsPerKm: 400,
  avgHeartRate: null,
  elevationGainMeters: null,
});
const RIDE = summary("ride-a", "cycling", "2026-11-21T10:00:00+01:00");

function renderList(workouts: WorkoutSummary[], details: WorkoutDetail[]) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.workouts(), workouts);
  client.setQueryData(keys.syncStatus, [STATUS]);
  for (const item of details) client.setQueryData(keys.workout(item.id), item);
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/workouts"]}>
        <AppActionsContext.Provider
          value={{ openSync: () => {}, syncBusy: false, uploadBusy: false, manageBusy: false }}
        >
          <Workouts />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => cleanup());

describe("Workouts comparison", () => {
  it("asks for a second same-sport session and disables other sports", async () => {
    renderList([RUN_A, RUN_B, RIDE], [
      detail("run-a", "running", RUN_A.start),
      detail("run-b", "running", RUN_B.start),
      detail("ride-a", "cycling", RIDE.start),
    ]);

    fireEvent.click(screen.getAllByLabelText("Compare Running on 20 Nov 2026 at 08:00")[0]);

    expect(await screen.findByText("Choose a second Running session")).toBeTruthy();
    const ride = screen.getAllByLabelText("Compare Cycling on 21 Nov 2026 at 10:00")[0] as HTMLInputElement;
    expect(ride.disabled).toBe(true);
    const runB = screen.getAllByLabelText("Compare Running on 19 Nov 2026 at 08:00")[0] as HTMLInputElement;
    expect(runB.disabled).toBe(false);
  });

  it("compares two readable running sessions and keeps missing measures as dashes", async () => {
    renderList([RUN_A, RUN_B, RIDE], [
      detail("run-a", "running", RUN_A.start, {
        splits: [
          {
            index: 1,
            distanceMeters: 1_000,
            seconds: 360,
            endSeconds: 360,
            paceSecondsPerKm: 360,
            elevationGainMeters: 0,
            avgHeartRate: 145,
          },
        ],
      }),
      detail("run-b", "running", RUN_B.start, {
        avgHeartRate: null,
        maxHeartRate: null,
        elevationGainMeters: null,
        paceSecondsPerKm: 400,
      }),
      detail("ride-a", "cycling", RIDE.start),
    ]);

    fireEvent.click(screen.getAllByLabelText("Compare Running on 20 Nov 2026 at 08:00")[0]);
    fireEvent.click(screen.getAllByLabelText("Compare Running on 19 Nov 2026 at 08:00")[0]);

    const table = await screen.findByRole("table", { name: "Same-sport workout comparison" });
    expect(within(table).getByText("6:00 /km")).toBeTruthy();
    expect(within(table).getByText("6:40 /km")).toBeTruthy();
    expect(within(table).getByText("1 split · fastest 6:00 /km")).toBeTruthy();
    expect(within(table).getAllByText("—").length).toBeGreaterThanOrEqual(3);
    expect(within(table).queryByText("0 bpm")).toBeNull();
  });
});
