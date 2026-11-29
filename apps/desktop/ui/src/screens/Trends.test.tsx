/**
 * Trends reads one raw daily window and derives every measure from it.
 *
 * The command count is observed through a mocked Tauri `invoke`, so the test follows the real
 * `tauriSource.dailyMetrics` path rather than a hand-written data double. The rendered states are
 * seeded through the same React Query keys the screen uses.
 */

import { QueryClient, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: mocks.listen,
  once: vi.fn(),
  emit: vi.fn(),
  emitTo: vi.fn(),
}));

import type { DayMetric } from "../data/derive";
import { addDays } from "../data/format";
import { MOCK_TODAY, mockSource } from "../data/mock";
import { tauriSource } from "../data/tauri";
import { keys } from "../lib/keys";
import { refreshAfterWatchRead } from "../lib/refresh";
import Trends, {
  RANGE_DAYS,
  TREND_METRICS,
  rangeFrom,
  trendDailyQuery,
  trendSeriesFromDays,
} from "./Trends";

function newClient(): QueryClient {
  return new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: 20_000 } },
  });
}

function dailyRow(date: string, steps: number): DayMetric {
  return {
    date,
    steps,
    kcal: 200,
    distanceMeters: 3_000,
    stepsRecorded: true,
    kcalRecorded: true,
    distanceRecorded: true,
    heartRateAvg: 70,
    restingHeartRate: 55,
    stressAvg: 20,
    spo2Avg: 97,
    sleepScore: 80,
  };
}

beforeEach(() => {
  mocks.invoke.mockReset();
  mocks.listen.mockReset();
});

describe("Trends daily reads", () => {
  it("asks Tauri for the month window once, then only for the wider year window", async () => {
    const version = { value: 0 };
    mocks.invoke.mockImplementation(async (command: string, args: { from: string; to: string }) => {
      expect(command).toBe("daily_metrics");
      return [dailyRow(args.to, 1_000 + version.value)];
    });
    const client = newClient();
    const monthFrom = rangeFrom(MOCK_TODAY, "month");
    const yearFrom = rangeFrom(MOCK_TODAY, "year");

    const monthDays = await client.fetchQuery(trendDailyQuery(monthFrom, MOCK_TODAY, tauriSource));
    expect(mocks.invoke).toHaveBeenCalledTimes(1);
    expect(mocks.invoke).toHaveBeenCalledWith(
      "daily_metrics",
      { from: monthFrom, to: MOCK_TODAY },
      undefined,
    );

    // Every rail measure and the week chart reuse the month rows.
    for (const entry of TREND_METRICS) trendSeriesFromDays(monthDays, entry.id, "month", MOCK_TODAY);
    const week = trendSeriesFromDays(monthDays, "steps", "week", MOCK_TODAY);
    expect(week.points).toHaveLength(7);
    expect(week.points.at(-1)?.value).toBe(1_000);
    expect(mocks.invoke).toHaveBeenCalledTimes(1);

    // Year is the one range the month window cannot cover.
    version.value = 9;
    const yearDays = await client.fetchQuery(trendDailyQuery(yearFrom, MOCK_TODAY, tauriSource));
    expect(mocks.invoke).toHaveBeenCalledTimes(2);
    expect(mocks.invoke).toHaveBeenLastCalledWith(
      "daily_metrics",
      { from: yearFrom, to: MOCK_TODAY },
      undefined,
    );
    expect(trendSeriesFromDays(yearDays, "steps", "year", MOCK_TODAY).points).toHaveLength(12);
    expect(RANGE_DAYS.month).toBe(30);
  });

  it("is free on a warm navigation and reads fresh rows after a watch read", async () => {
    const version = { value: 0 };
    mocks.invoke.mockImplementation(async (_command: string, args: { to: string }) => [
      dailyRow(args.to, 1_000 + version.value),
    ]);
    const client = newClient();
    const query = trendDailyQuery(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY, tauriSource);
    await client.fetchQuery(query);
    expect(mocks.invoke).toHaveBeenCalledTimes(1);

    await client.fetchQuery(query);
    expect(mocks.invoke).toHaveBeenCalledTimes(1);

    const observer = new QueryObserver(client, query);
    const unsubscribe = observer.subscribe(() => {});
    version.value = 7;
    await refreshAfterWatchRead(client);

    expect(mocks.invoke).toHaveBeenCalledTimes(2);
    expect(observer.getCurrentResult().data?.[0].steps).toBe(1_007);
    unsubscribe();
  });

  it("does not keep a first load whose refresh cancelled it", async () => {
    const pending: ((steps: number) => void)[] = [];
    mocks.invoke.mockImplementation(
      (_command: string, args: { to: string }) =>
        new Promise((resolve) => {
          pending.push((steps) => resolve([dailyRow(args.to, steps)]));
        }),
    );
    const client = newClient();
    const query = trendDailyQuery(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY, tauriSource);
    const observer = new QueryObserver(client, query);
    const unsubscribe = observer.subscribe(() => {});
    await vi.waitFor(() => expect(pending).toHaveLength(1));

    const refreshed = refreshAfterWatchRead(client);
    await vi.waitFor(() => expect(pending).toHaveLength(2));

    // The cancelled read answers late; only the post-refresh read may reach the observer.
    pending[0](1_000);
    pending[1](2_000);
    await refreshed;

    expect(observer.getCurrentResult().data?.[0].steps).toBe(2_000);
    unsubscribe();
  });

  it("derives the same series as the one-metric path for every range", async () => {
    const monthDays = await mockSource.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY);
    const yearDays = await mockSource.dailyMetrics(rangeFrom(MOCK_TODAY, "year"), MOCK_TODAY);
    for (const range of ["week", "month", "year"] as const) {
      const days = range === "year" ? yearDays : monthDays;
      // One sum, one mean and one measure whose unparsed source is null.
      for (const metric of ["steps", "heartRate", "stress"] as const) {
        expect(trendSeriesFromDays(days, metric, range, MOCK_TODAY)).toEqual(
          await mockSource.metricSeries(metric, range),
        );
      }
    }
  });

  it("matches the old Tauri metricSeries rows, apart from the intentional week baseline", async () => {
    const today = tauriSource.now().slice(0, 10);
    const rows = Array.from({ length: 400 }, (_, index) => dailyRow(addDays(today, index - 399), 1_000 + index));
    mocks.invoke.mockImplementation(async (_command: string, args: { from: string; to: string }) =>
      rows.filter((row) => row.date >= args.from && row.date <= args.to),
    );

    const monthDays = await tauriSource.dailyMetrics(rangeFrom(today, "month"), today);
    const yearDays = await tauriSource.dailyMetrics(rangeFrom(today, "year"), today);
    for (const metric of ["steps", "heartRate", "stress"] as const) {
      expect(trendSeriesFromDays(monthDays, metric, "month", today)).toEqual(
        await tauriSource.metricSeries(metric, "month"),
      );
      expect(trendSeriesFromDays(yearDays, metric, "year", today)).toEqual(
        await tauriSource.metricSeries(metric, "year"),
      );

      const week = trendSeriesFromDays(monthDays, metric, "week", today);
      const oldWeek = await tauriSource.metricSeries(metric, "week");
      expect({ ...week, baseline: oldWeek.baseline }).toEqual(oldWeek);
      // Intentional: the shared month rows give the week chart the 30-day reference the UI names,
      // where the old seven-row request could only average the week itself.
      expect(week.baseline).toBe(trendSeriesFromDays(monthDays, metric, "month", today).baseline);
    }
  });

  it("renders the rail and chart from the shared month rows", async () => {
    const client = newClient();
    const monthKey = keys.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY);
    client.setQueryData(monthKey, await mockSource.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY));
    client.setQueryData(keys.consistency(14), await mockSource.sleepConsistency(14));

    const markup = render(client);

    expect(markup).toContain("10,366");
    expect(markup).toContain("Steps, per day");
    expect(markup).toContain("Export CSV");
    expect(markup).toContain("Resting heart rate for the last 30 days");
    expect(markup).not.toContain("This read failed");
  });

  it("carries each measure's area into the rail and the tiles", async () => {
    const client = newClient();
    const monthKey = keys.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY);
    client.setQueryData(monthKey, await mockSource.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY));
    client.setQueryData(keys.consistency(14), await mockSource.sleepConsistency(14));

    const markup = render(client);
    const railStart = markup.indexOf('class="rail"');
    const rail = markup.slice(railStart, markup.indexOf("</div>", railStart));

    // The rail names the measure's area, so its dot and the chart series agree.
    for (const area of ["activity", "calories", "heart", "stress", "spo2", "sleep"]) {
      expect(markup).toContain(`--area-color:var(--area-${area})`);
    }
    expect(rail).toContain("rail-name");
    expect(rail).toContain("stat-area-dot");
    // The tile row repeats the selected measure's cue.
    expect(markup).toMatch(
      /class="stat-label" style="--area-color:var\(--area-activity\)[\s\S]*?class="stat-value">10,366/,
    );
  });

  it("names the stress source state instead of assuming an unparsed file", async () => {
    const client = newClient();
    const monthKey = keys.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY);
    const rows = Array.from({ length: 30 }, (_, index) =>
      dailyRow(addDays(MOCK_TODAY, index - 29), 1_000),
    ).map((row) => ({ ...row, stressAvg: null }));
    client.setQueryData(monthKey, rows);
    client.setQueryData(keys.consistency(14), await mockSource.sleepConsistency(14));
    client.setQueryData(keys.sourceStatus, [
      {
        source: "stress",
        label: "Stress",
        state: "unrecognized",
        detail: "only version 3 is parsed",
        origin: null,
        windowSince: "2026-10-23T16:32:04+01:00",
        windowUntil: "2026-11-22T16:32:04+01:00",
        attemptedAt: "2026-11-22T16:32:04+01:00",
        lastSuccessAt: null,
        lastSuccessOrigin: null,
        lastSuccessWindowSince: null,
        lastSuccessWindowUntil: null,
      },
    ]);

    const markup = render(client, "month", "stress");

    expect(markup).toContain("Not available from this watch");
    expect(markup).toContain("Format not recognized");
    expect(markup).toContain("does not parse");
  });

  it("calls a successful empty stress window empty, not a zero score", async () => {
    const client = newClient();
    const monthKey = keys.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY);
    const rows = Array.from({ length: 30 }, (_, index) =>
      dailyRow(addDays(MOCK_TODAY, index - 29), 1_000),
    ).map((row) => ({ ...row, stressAvg: null }));
    client.setQueryData(monthKey, rows);
    client.setQueryData(keys.consistency(14), await mockSource.sleepConsistency(14));
    client.setQueryData(keys.sourceStatus, [
      {
        source: "stress",
        label: "Stress",
        state: "empty",
        detail: "No stress intervals in this window.",
        origin: "rrisqi_data.bin",
        windowSince: "2026-11-20T16:32:04+01:00",
        windowUntil: "2026-11-22T16:32:04+01:00",
        attemptedAt: "2026-11-22T16:32:04+01:00",
        lastSuccessAt: "2026-11-22T16:32:04+01:00",
        lastSuccessOrigin: "rrisqi_data.bin",
        lastSuccessWindowSince: "2026-11-20T16:32:04+01:00",
        lastSuccessWindowUntil: "2026-11-22T16:32:04+01:00",
      },
    ]);

    const markup = render(client, "month", "stress");

    expect(markup).toContain("No stress in this window");
    expect(markup).toContain("That is not a zero stress score");
    expect(markup).toContain(">No data</span>");
  });

  it("does not present old-only stress records as a score for this window", async () => {
    const client = newClient();
    const monthKey = keys.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY);
    const rows = Array.from({ length: 30 }, (_, index) =>
      dailyRow(addDays(MOCK_TODAY, index - 29), 1_000),
    ).map((row) => ({ ...row, stressAvg: null }));
    client.setQueryData(monthKey, rows);
    client.setQueryData(keys.consistency(14), await mockSource.sleepConsistency(14));
    client.setQueryData(keys.sourceStatus, [
      {
        source: "stress",
        label: "Stress",
        state: "stale",
        detail: "The watch returned only stress intervals older than this window.",
        origin: "rrisqi_data.bin",
        windowSince: "2026-11-20T16:32:04+01:00",
        windowUntil: "2026-11-22T16:32:04+01:00",
        attemptedAt: "2026-11-22T16:32:04+01:00",
        lastSuccessAt: null,
        lastSuccessOrigin: null,
        lastSuccessWindowSince: null,
        lastSuccessWindowUntil: null,
      },
    ]);

    const markup = render(client, "month", "stress");

    expect(markup).toContain("Only older stress intervals");
    expect(markup).toContain(">Old data</span>");
    expect(markup).not.toContain("No stress in this window");
  });

  it("keeps a failed month read to the month panels and still draws a year chart", async () => {
    const client = newClient();
    const monthKey = keys.dailyMetrics(rangeFrom(MOCK_TODAY, "month"), MOCK_TODAY);
    const yearKey = keys.dailyMetrics(rangeFrom(MOCK_TODAY, "year"), MOCK_TODAY);
    client.setQueryDefaults(monthKey, { retryOnMount: false });
    await expect(
      client.fetchQuery({ queryKey: monthKey, queryFn: () => Promise.reject(new Error("The store did not answer.")) }),
    ).rejects.toThrow("The store did not answer.");
    client.setQueryData(yearKey, await mockSource.dailyMetrics(rangeFrom(MOCK_TODAY, "year"), MOCK_TODAY));
    client.setQueryData(keys.consistency(14), await mockSource.sleepConsistency(14));

    const markup = render(client, "year");

    // The rail and resting-HR panels report the failed month read; the year chart is independent.
    expect(markup.match(/This read failed/g)?.length ?? 0).toBe(2);
    expect(markup).toContain("Steps, per month");
  });
});

function render(
  client: QueryClient,
  range: "week" | "month" | "year" = "month",
  metric?: string,
): string {
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={[metric ? `/trends/${metric}?range=${range}` : `/trends?range=${range}`]}>
        <Routes>
          <Route path="/trends" element={<Trends />} />
          <Route path="/trends/:metric" element={<Trends />} />
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}
