/**
 * Trends reads eight independent month series for the rail.
 *
 * The selected metric's month series is the same query the chart asks for, so a month visit costs
 * eight reads rather than nine, and one slow measure can neither hide the other rail rows nor hold
 * back the chart. The request count is observed through a counting source; the failure and partial
 * states are rendered from a seeded cache.
 */

import { QueryClient, QueryClientProvider, QueryObserver } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import { METRIC_CONFIG } from "../data/derive";
import { mockSource } from "../data/mock";
import type { DataSource } from "../data/source";
import type { MetricId, MetricSeries, RangeKey } from "../data/types";
import { keys } from "../lib/keys";
import { refreshAfterWatchRead } from "../lib/refresh";
import Trends, { TREND_METRICS, trendSeriesQuery } from "./Trends";

type Source = Pick<DataSource, "metricSeries">;

function newClient(): QueryClient {
  return new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: 20_000 } },
  });
}

/** A source that records every metric and range it is asked for, and can change its payload. */
function countingSource(): { source: Source; calls: [MetricId, RangeKey][]; setVersion: (value: number) => void } {
  const calls: [MetricId, RangeKey][] = [];
  let version = 0;
  return {
    calls,
    setVersion: (value) => {
      version = value;
    },
    source: {
      async metricSeries(metric, range) {
        calls.push([metric, range]);
        const series = await mockSource.metricSeries(metric, range);
        return { ...series, average: version };
      },
    },
  };
}

/** A small month series, enough for the chart to draw one point. */
function monthSeries(metric: MetricId): MetricSeries {
  const config = METRIC_CONFIG[metric];
  return {
    metric,
    label: config.label,
    unit: config.unit,
    range: "month",
    bucket: "day",
    points: [{ date: "2026-11-22", value: 8_100, bucketLabel: undefined }],
    average: 8_100,
    aggregate: config.aggregate,
    total: 8_100,
    best: { date: "2026-11-22", value: 8_100 },
    baseline: null,
    goal: config.goal,
  };
}

async function seedMonth(client: QueryClient, source: Source, failed?: MetricId): Promise<void> {
  for (const entry of TREND_METRICS) {
    const query = trendSeriesQuery(entry.id, "month", source);
    if (entry.id === failed) {
      await expect(client.fetchQuery(query)).rejects.toThrow();
    } else {
      await client.fetchQuery(query);
    }
  }
  client.setQueryData(keys.consistency(14), await mockSource.sleepConsistency(14));
}

function render(client: QueryClient): string {
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/trends"]}>
        <Trends />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Trends month series", () => {
  it("asks for eight month series and lets the chart reuse the selected one", async () => {
    const client = newClient();
    const { source, calls } = countingSource();

    await Promise.all(TREND_METRICS.map((entry) => client.fetchQuery(trendSeriesQuery(entry.id, "month", source))));
    expect(calls).toHaveLength(8);
    expect(calls.every(([, range]) => range === "month")).toBe(true);

    // The chart's query for the default month is the rail's steps query, not a ninth read.
    const chart = trendSeriesQuery("steps", "month", source);
    expect(chart.queryKey).toEqual(keys.series("steps", "month"));
    await client.fetchQuery(chart);
    expect(calls).toHaveLength(8);
  });

  it("keeps a warm navigation free and refetches all eight after a watch read", async () => {
    const client = newClient();
    const { source, calls, setVersion } = countingSource();
    const queries = TREND_METRICS.map((entry) => trendSeriesQuery(entry.id, "month", source));
    await Promise.all(queries.map((query) => client.fetchQuery(query)));
    expect(calls).toHaveLength(8);

    // A second visit inside the 20 s stale window reads nothing.
    await Promise.all(queries.map((query) => client.fetchQuery(query)));
    expect(calls).toHaveLength(8);

    // Active observers are what a mounted rail and resting-HR panel own.
    const observers = queries.map((query) => new QueryObserver(client, query));
    const unsubscribe = observers.map((observer) => observer.subscribe(() => {}));
    setVersion(7);

    await refreshAfterWatchRead(client);
    expect(calls).toHaveLength(16);
    expect(observers.every((observer) => observer.getCurrentResult().data?.average === 7)).toBe(true);
    unsubscribe.forEach((stop) => stop());
  });

  it("shows the answered rail row and the chart without waiting for the slower measures", () => {
    const client = newClient();
    client.setQueryData(keys.series("steps", "month"), monthSeries("steps"));
    client.setQueryData(keys.consistency(14), {
      nights: [],
      medianBedMinutes: 0,
      medianWakeMinutes: 0,
      withinHalfHour: 0,
      windowNights: 0,
    });

    const markup = render(client);

    // Steps is answered; the other seven rows keep their loading placeholders.
    expect(markup).toContain("Steps");
    expect(markup).toContain("8,100");
    expect(markup).toContain("Steps, per day");
    expect(markup).not.toContain("Loading the metric means");
    expect(markup).not.toContain("This read failed");
  });

  it("keeps one failed measure to its row instead of blanking the rail and chart", async () => {
    const client = newClient();
    const failing: Source = {
      async metricSeries(metric, range) {
        if (metric === "stress") throw new Error("Stress could not be read.");
        return mockSource.metricSeries(metric, range);
      },
    };
    await seedMonth(client, failing, "stress");
    // The render-only probe cannot let the failed observer retry on mount; a real screen does.
    client.setQueryDefaults(["series", "stress", "month"], { retryOnMount: false });

    const markup = render(client);

    expect(markup).toContain('title="Stress could not be read."');
    expect(markup).toContain("Steps");
    expect(markup).toContain("Steps, per day");
    expect(markup).toContain("Resting heart rate for the last 30 days");
    // One failed row must not turn the whole rail into its error block.
    expect(markup).not.toContain("Loading the metric means");
    expect(markup.match(/This read failed/g)?.length ?? 0).toBe(0);
  });
});
