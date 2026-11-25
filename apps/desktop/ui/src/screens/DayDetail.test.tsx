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
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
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

  it("keeps every chip and says No data when a measure has no points", () => {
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
      expect(screen.getByRole("button", { name: new RegExp(label) })).toBeTruthy();
    }
    expect(screen.getAllByText("No data").length).toBeGreaterThan(0);
    expect(screen.getAllByRole("status").length).toBeGreaterThan(0);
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
});
