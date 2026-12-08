// @vitest-environment jsdom

/**
 * Connect's nearby search wiring.
 *
 * The search is explicit, its results replace the paired list for that view, and choosing a found
 * watch starts the ordinary pair flow. The failure this catches: a search result is drawn but the
 * screen offers no way to pair it, so a watch macOS has never listed cannot be added at all.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { dataSource } from "../data";
import type { AboutInfo, AccountStatus, DemoStatus, DeviceSummary } from "../data/types";
import { keys } from "../lib/keys";
import Connect, { PHONE_DISCONNECTED_LABEL } from "./Connect";

const LIVE: DemoStatus = { enabled: false, label: "Live watch", directory: "" };
const ACCOUNT: AccountStatus = {
  configured: true,
  masked: "•••••••••0123",
  source: "app",
  pairingsAffected: 0,
};
const ABOUT: AboutInfo = {
  name: "HuaBridge",
  tagline: "An unofficial desktop and CLI companion for Huawei watches",
  version: "0.1.0",
  license: "AGPL-3.0-or-later",
  sourceUrl: "https://github.com/vkieling/huabridge",
  platform: "macos",
  liveWatchWrites: true,
  liveWriteBlockedReason: null,
};

const PAIRED: DeviceSummary = {
  id: "dev-paired",
  name: "HUAWEI WATCH FIT 4-EXAMPLE",
  model: "Huawei Watch Fit 4",
  firmware: "20.0.0.99",
  addressMasked: "FF:EE:DD:CC:BB:AA",
  pairing: "paired",
  lastSeen: "2026-11-21T09:15:00+01:00",
};

const NEARBY: DeviceSummary = {
  id: "AA:BB:CC:DD:EE:FF",
  name: "HONOR MagicWatch 2-C0FF",
  model: "Honor MagicWatch 2",
  firmware: "",
  addressMasked: "AA:BB:CC:xx:xx:xx",
  pairing: "nearby",
  lastSeen: null,
};

function client(devices: DeviceSummary[]): QueryClient {
  const queryClient = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  queryClient.setQueryData(keys.devices, devices);
  queryClient.setQueryData(keys.demo, LIVE);
  queryClient.setQueryData(keys.account, ACCOUNT);
  queryClient.setQueryData(keys.about, ABOUT);
  return queryClient;
}

function renderConnect(devices: DeviceSummary[]) {
  return render(
    <QueryClientProvider client={client(devices)}>
      <MemoryRouter initialEntries={["/connect"]}>
        <Connect />
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

describe("Connect nearby search", () => {
  it("pairs the watch the search found", async () => {
    vi.spyOn(dataSource, "scanNearbyDevices").mockResolvedValue([PAIRED, NEARBY]);
    vi.spyOn(dataSource, "listDevices").mockResolvedValue([PAIRED]);
    const pair = vi
      .spyOn(dataSource, "pair")
      .mockResolvedValue({ ok: true, deviceName: NEARBY.name, message: null });

    renderConnect([PAIRED]);
    fireEvent.click(screen.getByRole("button", { name: "Search nearby" }));

    // The paired watch sorts first, so choosing the found one is a real selection, not a default.
    const found = await screen.findByRole("radio", { name: new RegExp(NEARBY.name) });
    fireEvent.click(found);
    fireEvent.click(screen.getByLabelText(PHONE_DISCONNECTED_LABEL));
    fireEvent.click(screen.getByRole("button", { name: `Pair ${NEARBY.name}` }));

    await waitFor(() =>
      expect(pair).toHaveBeenCalledWith(NEARBY.id, expect.any(Function)),
    );
  });
});
