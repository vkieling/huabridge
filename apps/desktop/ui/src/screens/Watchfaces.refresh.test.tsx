// @vitest-environment jsdom

/**
 * The Watchfaces screen's immediate activation, inline error and confirmed delete.
 *
 * `Set as active` starts without a dialog, shows a per-row switching state and disables every action
 * while the watch is busy. An activation error is shown above the table and can be dismissed; the
 * refreshed list from the cache still replaces the stale one. Delete keeps its confirmation.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { waitFor } from "@testing-library/dom";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
import { dataSource } from "../data";
import type {
  DeviceInfo,
  WatchfaceInfo,
  WatchfaceManageResult,
  WatchfaceOperation,
} from "../data/types";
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
    firmware: "SIM-1.0.0.1",
    hardware: "SIM-HW-FIT4",
    packageName: "com.huawei.health.watch.fit4",
    region: "Europe",
    serialMasked: "FF:FF:FF:xx:xx:xx",
    batteryPercent: 76,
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
      face({
        name: "Kaleido",
        fileName: "face_c",
        active: active === "face_c",
        current: active === "face_c",
        kaleidoscope: true,
        kind: "other",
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

function result(
  operation: WatchfaceOperation,
  fileName: string,
  active: string,
): WatchfaceManageResult {
  return {
    operation,
    fileName,
    acknowledged: true,
    activeAfter: active,
    faces: device(active).watchfaces,
    elapsedMs: 420,
  };
}

function rowButton(faceName: string, label: string): HTMLButtonElement | undefined {
  const row = Array.from(document.querySelectorAll("tr")).find((candidate) =>
    candidate.textContent?.includes(faceName),
  );
  return Array.from(row?.querySelectorAll("button") ?? []).find(
    (candidate) => candidate.textContent?.trim() === label,
  ) as HTMLButtonElement | undefined;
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

function render(onData: (client: QueryClient) => void = () => {}) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.device, device("face_a"));
  onData(client);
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
  return client;
}

describe("Watchfaces actions", () => {
  it("starts Set as active without a dialog, shows Switching and disables every action", async () => {
    let resolveManage!: (value: WatchfaceManageResult) => void;
    const pending = new Promise<WatchfaceManageResult>((resolve) => {
      resolveManage = resolve;
    });
    const manage = vi
      .spyOn(dataSource, "manageWatchface")
      .mockReturnValue(pending);
    vi.spyOn(dataSource, "deviceInfo").mockResolvedValue(device("face_b"));
    render();

    act(() => rowButton("Trial bloom", "Set as active")?.click());
    await waitFor(() =>
      expect(manage).toHaveBeenCalledWith({
        fileName: "face_b",
        operation: "activate",
        confirmed: true,
        experimentalConfirmed: true,
      }),
    );
    expect(document.querySelector('[role="dialog"]')).toBeNull();
    expect(document.body.textContent).toContain("Switching…");
    expect(rowButton("Kaleido", "Set as active")?.disabled).toBe(true);
    expect(rowButton("Kaleido", "Delete")?.disabled).toBe(true);

    act(() => resolveManage(result("activate", "face_b", "face_b")));
    await waitFor(() =>
      expect(document.body.textContent).toContain("The watch now shows Trial bloom."),
    );
  });

  it("shows an activation error inline, dismisses it, and keeps the refreshed list", async () => {
    vi.spyOn(dataSource, "manageWatchface").mockRejectedValue(
      new Error(
        "The watch did not apply the activate operation (7f = 0x00000000). The list shows no change.",
      ),
    );
    vi.spyOn(dataSource, "deviceInfo").mockResolvedValue(device("face_b"));
    render();

    act(() => rowButton("Trial bloom", "Set as active")?.click());
    await waitFor(() =>
      expect(document.querySelector('[role="alert"]')?.textContent).toContain(
        "did not apply the activate operation",
      ),
    );
    // The error path invalidated the device query, so the refreshed list is shown.
    await waitFor(() => expect(document.body.textContent).toContain("active: Trial bloom"));

    const dismiss = Array.from(document.querySelectorAll("button")).find(
      (candidate) => candidate.textContent?.trim() === "Dismiss",
    );
    act(() => dismiss?.click());
    await waitFor(() => expect(document.querySelector('[role="alert"]')).toBeNull());
  });

  it("keeps the confirmation for Delete and sends nothing until it is confirmed", async () => {
    const manage = vi
      .spyOn(dataSource, "manageWatchface")
      .mockResolvedValue(result("delete", "face_c", "face_a"));
    vi.spyOn(dataSource, "deviceInfo").mockResolvedValue(device("face_a"));
    render();

    act(() => rowButton("Kaleido", "Delete")?.click());
    await waitFor(() => expect(document.querySelector('[role="dialog"]')).not.toBeNull());
    expect(manage).not.toHaveBeenCalled();

    const dialogButton = Array.from(
      document.querySelectorAll('[role="dialog"] button'),
    ).find((candidate) => candidate.textContent?.trim() === "Delete face");
    act(() => (dialogButton as HTMLButtonElement | undefined)?.click());
    await waitFor(() =>
      expect(manage).toHaveBeenCalledWith({
        fileName: "face_c",
        operation: "delete",
        confirmed: true,
        experimentalConfirmed: true,
      }),
    );
  });
});
