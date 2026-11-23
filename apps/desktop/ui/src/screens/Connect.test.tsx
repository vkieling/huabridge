/**
 * The Connect screen's first-run offer: on a live app with no watch the registry knows, the empty
 * list offers the demo simulator as a secondary action.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it } from "vitest";

import type { DemoStatus, DeviceSummary } from "../data/types";
import { keys } from "../lib/keys";
import { DEFAULT_SYNC_AREAS } from "../app-context";
import Connect, { FIRST_SYNC_AREAS } from "./Connect";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const DEMO: DemoStatus = { enabled: true, label: "Simulator · demo data", directory: "/tmp/demo" };

function watch(model: string, paired = true): DeviceSummary {
  return {
    id: "AA:BB:CC:DD:EE:FF",
    name: "HUAWEI WATCH FIT 4-EXAMPLE",
    model,
    firmware: "",
    addressMasked: "AA:BB:CC:DD:EE:FF",
    paired,
    lastSeen: "2026-11-22T16:38:00+01:00",
  };
}

function render(status: DemoStatus, devices: DeviceSummary[]): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.demo, status);
  client.setQueryData(keys.devices, devices);
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/connect"]}>
        <Connect />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

describe("Connect demo offer", () => {
  it("offers the simulator when live and the list is empty", () => {
    const markup = render(LIVE, []);

    expect(markup).toContain("No paired watch found");
    expect(markup).toContain("Explore with demo data");
  });

  it("offers the simulator when every listed model is unknown", () => {
    const markup = render(LIVE, [watch("Unknown")]);

    expect(markup).toContain("None of these is a watch this build recognises.");
    expect(markup).toContain("Explore with demo data");
  });

  it("does not offer the simulator once a known watch is listed", () => {
    const markup = render(LIVE, [watch("HUAWEI WATCH FIT 4")]);

    expect(markup).not.toContain("Explore with demo data");
    expect(markup).toContain("HUAWEI WATCH FIT 4");
  });

  it("does not offer the simulator while demo data is already on", () => {
    const markup = render(DEMO, []);

    expect(markup).not.toContain("Explore with demo data");
    expect(markup).toContain("Demo data · no Bluetooth is used");
  });
});

describe("Connect pairing evidence", () => {
  it("marks only a saved verified credential as Paired", () => {
    const markup = render(LIVE, [watch("HUAWEI WATCH FIT 4", false), watch("HUAWEI WATCH FIT 4", true)]);

    expect(markup).toContain("Not paired");
    expect(markup).toContain("Paired");
    expect(markup).toContain("macOS pairing alone does not let it read");
  });

  it("says macOS pairing alone is not enough", () => {
    const markup = render(LIVE, [watch("HUAWEI WATCH FIT 4", false)]);

    expect(markup).not.toContain("pill-positive");
    expect(markup).toContain("Not paired");
  });
});

describe("Connect first sync", () => {
  it("reads workouts and files as part of the first sync", () => {
    expect(FIRST_SYNC_AREAS).toEqual(DEFAULT_SYNC_AREAS);
    expect(FIRST_SYNC_AREAS).toContain("device");
    expect(FIRST_SYNC_AREAS).toContain("activity");
    expect(FIRST_SYNC_AREAS).toContain("sleep");
    expect(FIRST_SYNC_AREAS).toContain("workouts");
    // The TruSleep dictionary only arrives with the files area.
    expect(FIRST_SYNC_AREAS).toContain("files");
  });
});
