/**
 * Diagnostics shows the durable source row separately from the wire trace: the source name, its
 * last successful read and the reason the latest attempt has its state.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { SourceStatus } from "../data/types";
import { keys } from "../lib/keys";
import Diagnostics from "./Diagnostics";

function status(overrides: Partial<SourceStatus> = {}): SourceStatus {
  return {
    source: "sleep-basic",
    label: "Basic sleep",
    state: "ok",
    detail: null,
    origin: "07/0D",
    windowSince: "2026-10-23T16:32:04+01:00",
    windowUntil: "2026-11-22T16:32:04+01:00",
    attemptedAt: "2026-11-22T16:32:04+01:00",
    lastSuccessAt: "2026-11-22T16:32:04+01:00",
    lastSuccessOrigin: "07/0D",
    lastSuccessWindowSince: "2026-10-23T16:32:04+01:00",
    lastSuccessWindowUntil: "2026-11-22T16:32:04+01:00",
    ...overrides,
  };
}

describe("Diagnostics data sources", () => {
  it("prints each source's last successful read and its latest reason", () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(keys.trace, []);
    client.setQueryData(keys.sourceStatus, [
      status(),
      status({
        source: "files-sleep",
        label: "Detailed sleep",
        state: "failed",
        detail: "the connection was cut during the stress file",
        origin: null,
        lastSuccessAt: "2026-11-20T08:00:00+01:00",
        lastSuccessOrigin: "TruSleep dictionary",
      }),
      status({
        source: "stress",
        label: "Stress",
        state: "unrecognized",
        detail: "only version 3 is parsed",
        origin: null,
        lastSuccessAt: null,
        lastSuccessOrigin: null,
        lastSuccessWindowSince: null,
        lastSuccessWindowUntil: null,
      }),
    ]);

    const markup = renderToStaticMarkup(
      <QueryClientProvider client={client}>
        <MemoryRouter initialEntries={["/diagnostics"]}>
          <Diagnostics />
        </MemoryRouter>
      </QueryClientProvider>,
    );

    expect(markup).toContain("Data sources");
    expect(markup).toContain("Basic sleep");
    expect(markup).toContain("sleep-basic");
    expect(markup).toContain("22 Nov 2026 16:32");
    expect(markup).toContain("07/0D");
    expect(markup).toContain("the connection was cut during the stress file");
    expect(markup).toContain("Format not recognized");
    expect(markup).toContain("never");
  });
});
