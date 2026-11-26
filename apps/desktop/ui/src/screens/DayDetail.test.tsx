// @vitest-environment jsdom

/**
 * Day details interaction.
 *
 * uPlot needs a canvas and a ResizeObserver, neither of which jsdom implements, so these tests
 * drive the parts around it: the shared canvas-free model, the chips and their saved choice, the
 * day navigation, the keyboard cursor readout and the raw tables. The pixel result is checked in
 * the browser screenshots.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";

vi.hoisted(() => {
  // uPlot reads matchMedia at import time; jsdom does not implement it.
  if (typeof window !== "undefined" && typeof window.matchMedia !== "function") {
    window.matchMedia = ((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => {},
      removeListener: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => false,
    })) as typeof window.matchMedia;
  }
});
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
import { MOCK_TODAY, mockSource } from "../data/mock";
import type { DayDetail } from "../data/types";
import { DAY_DETAIL_STORAGE_KEY } from "../lib/day-detail";
import { keys } from "../lib/keys";
import DayDetailScreen from "./DayDetail";

beforeEach(() => {
  window.localStorage.clear();
  // The width hook observes the chart host; jsdom has no ResizeObserver, and the host has no
  // measured width anyway, so uPlot stays out of these tests.
  vi.stubGlobal(
    "ResizeObserver",
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
});

afterEach(() => {
  cleanup();
  window.localStorage.clear();
  vi.unstubAllGlobals();
});

function clientFor(date: string, detail?: DayDetail): QueryClient {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, retryOnMount: false, staleTime: Infinity } },
  });
  if (detail) client.setQueryData(keys.dayDetail(date), detail);
  return client;
}

function ui(client: QueryClient, entry: string) {
  return (
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[entry]}>
        <AppActionsContext.Provider
          value={{
            openSync: () => {},
            syncBusy: false,
            uploadBusy: false,
            manageBusy: false,
            scope: undefined,
          }}
        >
          <DayDetailScreen />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>
  );
}

async function ready(date = MOCK_TODAY): Promise<QueryClient> {
  const client = clientFor(date);
  client.setQueryData(keys.dayDetail(date), await mockSource.dayDetail(date));
  return client;
}

const EMPTY: DayDetail = {
  date: MOCK_TODAY,
  minutes: [],
  stress: [],
  sleep: null,
  workouts: [],
  workoutMinutes: [],
};

describe("Day details navigation", () => {
  it("reads the date from the query and offers previous, next and back", async () => {
    const client = await ready("2026-11-16");
    render(ui(client, "/today/detail?date=2026-11-16"));

    expect(screen.getByRole("heading", { name: "Day details" })).toBeTruthy();
    expect(screen.getByText(/Monday 16 November/)).toBeTruthy();
    expect(
      screen.getByLabelText("Previous day, Sun 15 Nov").getAttribute("href"),
    ).toBe("/today/detail?date=2026-11-15");
    expect(
      screen.getByLabelText("Next day, Tue 17 Nov").getAttribute("href"),
    ).toBe("/today/detail?date=2026-11-17");
    expect(
      screen.getByRole("link", { name: "Back to Today" }).getAttribute("href"),
    ).toBe("/?date=2026-11-16");
  });

  it("does not offer a future day from today and back goes to the undated Today route", async () => {
    const client = await ready();
    render(ui(client, "/today/detail"));

    expect((screen.getByRole("button", { name: "Next day" }) as HTMLButtonElement).disabled).toBe(true);
    expect(screen.getByRole("link", { name: "Back to Today" }).getAttribute("href")).toBe("/");
    expect(screen.getByText("Today")).toBeTruthy();
  });

  it("falls back to today for a future date and says why", async () => {
    const client = await ready();
    render(ui(client, "/today/detail?date=2099-01-01"));

    expect(screen.getByRole("status").textContent).toContain(
      "2099-01-01 is in the future, so today is shown instead.",
    );
    expect((screen.getByRole("button", { name: "Next day" }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("Day details charts", () => {
  it("lists every measure as a chip, keeps the chosen one visible and hides the rest", async () => {
    const client = await ready();
    const { unmount } = render(ui(client, "/today/detail"));

    const steps = screen.getByRole("button", { name: /Steps/ });
    expect(steps.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByLabelText(/Steps on/)).toBeTruthy();

    fireEvent.click(steps);
    expect(steps.getAttribute("aria-pressed")).toBe("false");
    expect(screen.queryByLabelText(/Steps on/)).toBeNull();
    expect(JSON.parse(window.localStorage.getItem(DAY_DETAIL_STORAGE_KEY) ?? "[]")).toContain(
      "steps",
    );

    // A fresh mount reads the saved choice rather than starting with every chart again.
    unmount();
    render(ui(await ready(), "/today/detail"));
    expect(
      screen.getByRole("button", { name: /Steps/ }).getAttribute("aria-pressed"),
    ).toBe("false");
    expect(screen.queryByLabelText(/Steps on/)).toBeNull();
  });

  it("keeps every chip, marks the no-data ones and can still open their empty chart", () => {
    const client = clientFor(MOCK_TODAY, EMPTY);
    render(ui(client, "/today/detail"));

    for (const label of [
      "Heart rate",
      "Steps",
      "Calories",
      "Distance",
      "Stress",
      "SpO₂",
      "Sleep",
    ]) {
      const chip = screen.getByRole("button", { name: new RegExp(label) });
      expect(chip.textContent).toContain("No data");
      expect(chip.getAttribute("aria-pressed")).toBe("false");
    }
    // Nothing with no data is drawn to begin with.
    expect(screen.queryByLabelText(/Heart rate on/)).toBeNull();
    expect(screen.queryByText("Show table")).toBeNull();

    // The chip is still an invitation: turning it on shows the honest empty state.
    fireEvent.click(screen.getByRole("button", { name: /Heart rate/ }));
    expect(screen.getByRole("button", { name: /Heart rate/ }).getAttribute("aria-pressed")).toBe(
      "true",
    );
    expect(screen.getByText(/The stored day has no heart rate reading/)).toBeTruthy();
  });

  it("starts a no-data chart hidden for this day only, without saving that choice", async () => {
    const day = "2026-11-20";
    const heartOnly: DayDetail = {
      date: day,
      minutes: [
        {
          ts: `${day}T08:00:00+01:00`,
          steps: null,
          kcal: null,
          distanceMeters: null,
          heartRate: 70,
          spo2: null,
          restingHeartRate: null,
        },
      ],
      stress: [],
      sleep: null,
      workouts: [],
      workoutMinutes: [],
    };
    const stepsOnly: DayDetail = {
      date: "2026-11-19",
      minutes: [
        {
          ts: "2026-11-19T08:00:00+01:00",
          steps: 120,
          kcal: 3,
          distanceMeters: 90,
          heartRate: null,
          spo2: null,
          restingHeartRate: null,
        },
      ],
      stress: [],
      sleep: null,
      workouts: [],
      workoutMinutes: [],
    };
    const client = clientFor(day, heartOnly);
    client.setQueryData(keys.dayDetail("2026-11-19"), stepsOnly);
    client.setQueryData(keys.dayDetail("2026-11-21"), EMPTY);
    render(ui(client, `/today/detail?date=${day}`));

    const steps = screen.getByRole("button", { name: /Steps/ });
    expect(steps.getAttribute("aria-pressed")).toBe("false");
    expect(steps.textContent).toContain("No data");
    // Hiding an empty chart is a display decision for this day, not a saved preference.
    expect(window.localStorage.getItem(DAY_DETAIL_STORAGE_KEY)).toBeNull();

    // A toggle on this day works and writes only the choice the user made.
    fireEvent.click(steps);
    expect(steps.getAttribute("aria-pressed")).toBe("true");
    expect(JSON.parse(window.localStorage.getItem(DAY_DETAIL_STORAGE_KEY) ?? "[]")).not.toContain(
      "steps",
    );
    expect(screen.getByText(/The stored day has no steps reading/)).toBeTruthy();

    // Another day computes its own answer: its steps data makes the chart visible again.
    fireEvent.click(screen.getByRole("link", { name: /Previous day/ }));
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: /Steps/ }).getAttribute("aria-pressed"),
      ).toBe("true"),
    );
    expect(screen.getByLabelText(/Steps on/)).toBeTruthy();

    // Returning to the heart-only day drops that day's toggle: no steps data, so it is hidden.
    fireEvent.click(screen.getByRole("link", { name: /Next day/ }));
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: /Steps/ }).getAttribute("aria-pressed"),
      ).toBe("false"),
    );
  });

  it("draws a workout fill only where the day is a gap and labels it from the workout", () => {
    const day = MOCK_TODAY;
    const filled: DayDetail = {
      date: day,
      minutes: [
        {
          ts: `${day}T00:05:00+01:00`,
          steps: null,
          kcal: null,
          distanceMeters: null,
          heartRate: null,
          spo2: null,
          restingHeartRate: null,
        },
        {
          ts: `${day}T00:06:00+01:00`,
          steps: 3,
          kcal: 1,
          distanceMeters: 2,
          heartRate: 70,
          spo2: null,
          restingHeartRate: null,
        },
      ],
      stress: [],
      sleep: null,
      workouts: [
        {
          id: "w-1",
          kind: "running",
          kindLabel: "Running",
          startTs: `${day}T00:05:00+01:00`,
          endTs: `${day}T00:07:00+01:00`,
          durationSeconds: 120,
          distanceMeters: 400,
          kcal: 9,
        },
      ],
      workoutMinutes: [
        { ts: `${day}T00:05:00+01:00`, heartRate: 120, steps: 50, kcal: 4 },
      ],
    };
    render(ui(clientFor(day, filled), `/today/detail?cursor=00:05`));

    expect(screen.getByText(/120 bpm from workout/)).toBeTruthy();
    expect(screen.getByText(/50 steps from workout/)).toBeTruthy();
    expect(screen.getByText(/4 kcal from workout/)).toBeTruthy();
    // A chart with only workout-backed values still has data and no "No data" chip.
    expect(
      screen.getByRole("button", { name: /Heart rate/ }).textContent,
    ).not.toContain("No data");
    // The summary counts stored minutes only and says so.
    expect(screen.getAllByText(/workout fill excluded/).length).toBeGreaterThan(0);
    expect(screen.queryByText(/No daily reading/)).toBeNull();
  });

  it("opens at a screenshot zoom and offers the shared reset", () => {
    render(ui(clientFor(MOCK_TODAY, EMPTY), "/today/detail?zoom=11:00-12:10"));

    expect(screen.getByText("11:00–12:10")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Reset zoom" }));
    expect(screen.queryByText("11:00–12:10")).toBeNull();
    expect(screen.queryByRole("button", { name: "Reset zoom" })).toBeNull();
  });

  it("keeps the stored reading when a workout sample covers the same minute", () => {
    const day = MOCK_TODAY;
    const filled: DayDetail = {
      ...EMPTY,
      date: day,
      minutes: [
        {
          ts: `${day}T00:06:00+01:00`,
          steps: 3,
          kcal: 1,
          distanceMeters: 2,
          heartRate: 70,
          spo2: null,
          restingHeartRate: null,
        },
      ],
      workoutMinutes: [
        { ts: `${day}T00:06:00+01:00`, heartRate: 150, steps: 90, kcal: 8 },
      ],
    };
    render(ui(clientFor(day, filled), `/today/detail?cursor=00:06`));

    const readout = document.querySelector(".day-detail-readout") as HTMLElement;
    expect(within(readout).getByText(/70 bpm/)).toBeTruthy();
    expect(within(readout).getByText(/3 steps/)).toBeTruthy();
    expect(within(readout).getByText(/1 kcal/)).toBeTruthy();
    expect(screen.queryByText(/from workout/)).toBeNull();
  });

  it("steps the shared cursor by one minute from the keyboard and writes it to the live region", async () => {
    const client = await ready();
    const { container } = render(ui(client, "/today/detail"));
    const readout = container.querySelector(".day-detail-readout");
    expect(readout).not.toBeNull();

    const chart = screen.getByLabelText(/Heart rate on/);
    fireEvent.keyDown(chart, { key: "ArrowRight" });
    expect(within(readout as HTMLElement).getByText("00:01")).toBeTruthy();

    fireEvent.keyDown(chart, { key: "ArrowRight" });
    expect(within(readout as HTMLElement).getByText("00:02")).toBeTruthy();

    fireEvent.keyDown(chart, { key: "ArrowLeft" });
    expect(within(readout as HTMLElement).getByText("00:01")).toBeTruthy();
    expect(readout?.getAttribute("aria-live")).toBe("polite");
  });

  it("offers a raw table per chart and opens it on request", async () => {
    const client = await ready();
    render(ui(client, "/today/detail"));

    const summaries = screen.getAllByText("Show table");
    expect(summaries).toHaveLength(7);
    fireEvent.click(summaries[0]);
    expect(summaries[0].closest("details")?.hasAttribute("open")).toBe(true);
    expect(screen.getAllByRole("table").length).toBeGreaterThan(0);
    expect(screen.getAllByRole("columnheader", { name: "Time" }).length).toBeGreaterThan(0);
  });

  it("marks the workout legend and the readout labels with area and sport cues", () => {
    const day = MOCK_TODAY;
    const detail: DayDetail = {
      ...EMPTY,
      date: day,
      minutes: [
        {
          ts: `${day}T08:00:00+01:00`,
          steps: 120,
          kcal: 4,
          distanceMeters: 90,
          heartRate: 70,
          spo2: null,
          restingHeartRate: null,
        },
      ],
      workouts: [
        {
          id: "w-1",
          kind: "running",
          kindLabel: "Running",
          startTs: `${day}T08:00:00+01:00`,
          endTs: `${day}T08:30:00+01:00`,
          durationSeconds: 1_800,
          distanceMeters: 5_000,
          kcal: 300,
        },
      ],
    };
    render(ui(clientFor(day, detail), `/today/detail?cursor=08:10`));

    const legend = document.querySelector(".day-detail-workouts") as HTMLElement;
    expect(legend.innerHTML).toContain('class="sport-dot"');
    expect(legend.innerHTML).toMatch(/background:\s*var\(--sport-run\)/);

    const readout = document.querySelector(".day-detail-readout") as HTMLElement;
    expect(readout.querySelectorAll(".day-detail-value .stat-area-dot").length).toBe(
      screen.getAllByRole("button", { pressed: true }).length,
    );
    expect(readout.innerHTML).toMatch(/--area-color:\s*var\(--area-activity\)/);
  });
});
