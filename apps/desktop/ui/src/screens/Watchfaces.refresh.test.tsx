// @vitest-environment jsdom

/**
 * A not-applied watchface change must still show the watch's real list.
 *
 * The backend caches the post-operation list before returning the not-applied error. The screen
 * invalidates the device query in its error path, so the refreshed active face appears behind the
 * dialog while the dialog explains that the code did not decide the outcome.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { waitFor } from "@testing-library/dom";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
import { dataSource } from "../data";
import type { DeviceInfo, WatchfaceInfo } from "../data/types";
import { keys } from "../lib/keys";
import Watchfaces from "./Watchfaces";

function face(overrides: Partial<WatchfaceInfo>): WatchfaceInfo {
  return {
    name: "Synthetic face",
    fileName: "face_a",
    current: false,
    active: false,
    version: "1.0",
    factory: false,
    editable: false,
    photo: false,
    video: false,
    trial: false,
    kaleidoscope: false,
    kind: "other",
    ...overrides,
  };
}

function device(active: string): DeviceInfo {
  return {
    deviceId: "dev-fit4-01",
    productModel: "Watch Fit 4",
    firmware: "20.0.0.58",
    hardware: "FT4-A",
    packageName: "com.huawei.health.watch.fit4",
    region: "Europe",
    serialMasked: "FF:FF:FF:xx:xx:xx",
    batteryPercent: 93,
    charging: false,
    serviceCount: 27,
    watchfaces: [
      face({
        name: "Digital grid",
        fileName: "face_a",
        active: active === "face_a",
        current: active === "face_a",
        factory: true,
        kind: "factory",
      }),
      face({
        name: "Trial bloom",
        fileName: "face_b",
        active: active === "face_b",
        current: active === "face_b",
        trial: true,
        kind: "trial",
      }),
    ],
    apps: [],
    music: { tracks: 0, playlists: [], availableSpaceMb: 0 },
    contacts: { supported: false, capacity: null },
    alarms: [],
    smartAlarmSupported: false,
    wearStatus: "On the wrist",
    settings: [],
    readAt: "2026-11-22T16:38:00+01:00",
  };
}

let container: HTMLDivElement | null = null;
let root: Root | null = null;

afterEach(() => {
  act(() => root?.unmount());
  root = null;
  container?.remove();
  container = null;
  vi.restoreAllMocks();
});

describe("Watchfaces refresh after a not-applied change", () => {
  it("refetches the cached list and shows the watch's real active face", async () => {
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(keys.device, device("face_a"));
    vi.spyOn(dataSource, "deviceInfo").mockResolvedValue(device("face_b"));
    vi.spyOn(dataSource, "manageWatchface").mockRejectedValue(
      new Error(
        "The watch did not apply the activate operation (7f = 0x00000000). The list shows no change.",
      ),
    );

    container = document.createElement("div");
    document.body.append(container);
    root = createRoot(container);
    act(() => {
      root?.render(
        <QueryClientProvider client={client}>
          <MemoryRouter initialEntries={["/watchfaces"]}>
            <AppActionsContext.Provider
              value={{ openSync: vi.fn(), syncBusy: false, uploadBusy: false, manageBusy: false }}
            >
              <Watchfaces />
            </AppActionsContext.Provider>
          </MemoryRouter>
        </QueryClientProvider>,
      );
    });

    // Open the dialog from Trial bloom's row and confirm.
    const rowButton = Array.from(document.querySelectorAll("button")).find(
      (candidate) => candidate.textContent?.trim() === "Set as active",
    );
    expect(rowButton, "a row action").toBeDefined();
    act(() => rowButton?.click());
    await waitFor(() => expect(document.querySelector('[role="dialog"]')).not.toBeNull());
    const dialogButton = Array.from(
      document.querySelectorAll('[role="dialog"] button'),
    ).find((candidate) => candidate.textContent?.trim() === "Set as active");
    act(() => (dialogButton as HTMLButtonElement | undefined)?.click());

    await waitFor(() =>
      expect(document.querySelector('[role="alert"]')?.textContent).toContain(
        "did not apply the activate operation",
      ),
    );
    // The error path invalidated the device query, so the refreshed list is behind the dialog.
    await waitFor(() => expect(document.body.textContent).toContain("active: Trial bloom"));
    expect(document.body.textContent).toContain("Digital grid");
  });
});
