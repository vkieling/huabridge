/**
 * The Watchfaces screen's two readable states.
 *
 * The screen is read-only and renders the cached `27/02` + `27/06` result through the device query,
 * so the tests seed that query and render static markup like the Device tests do.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router-dom";
import { describe, expect, it, vi } from "vitest";

import { AppActionsContext } from "../app-context";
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

const FACES: WatchfaceInfo[] = [
  face({
    name: "Digital grid",
    fileName: "face_a",
    active: true,
    current: true,
    version: "2.10.5",
    factory: true,
    kind: "factory",
  }),
  face({
    name: "Street photo",
    fileName: "face_b",
    version: "2.3.10",
    factory: true,
    editable: true,
    photo: true,
    kind: "photo",
  }),
  face({
    name: "Trial bloom",
    fileName: "face_c",
    version: "2.1.1",
    trial: true,
    kind: "trial",
  }),
];

function device(watchfaces: WatchfaceInfo[]): DeviceInfo {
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
    watchfaces,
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

function render(watchfaces: WatchfaceInfo[], busy = false): string {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.device, device(watchfaces));
  const openSync = vi.fn();
  return renderToStaticMarkup(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/watchfaces"]}>
        <AppActionsContext.Provider
          value={{ openSync, syncBusy: busy, uploadBusy: false, manageBusy: false }}
        >
          <Watchfaces />
        </AppActionsContext.Provider>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

function buttonLabels(markup: string): string[] {
  return Array.from(markup.matchAll(/<button[^>]*>([^<]*)<\/button>/g)).map((match) =>
    match[1].trim(),
  );
}

describe("Watchfaces", () => {
  it("lists each installed face with its version and flag bits", () => {
    const markup = render(FACES);

    expect(markup).toContain("3 installed faces");
    expect(markup).toContain("Digital grid");
    expect(markup).toContain("2.10.5");
    expect(markup).toContain("face_b");
    expect(markup).toContain("Street photo");
    expect(markup).toContain("Factory");
    expect(markup).toContain("Editable");
    expect(markup).toContain("Photo");
    expect(markup).toContain("Trial");
    expect(markup).toContain("Active");
    expect(markup).toContain("Activating or deleting a face changes the watch.");
  });

  it("marks the active face with the watchfaces area badge and its neutral flag pills", () => {
    const markup = render(FACES);

    expect(markup).toContain('class="pill pill-area"');
    expect(markup).toContain("--area-color:var(--area-watchfaces)");
    expect(markup).toContain("--area-soft:var(--area-watchfaces-soft)");
    // Factory and the other flags stay neutral outline chips.
    expect(markup).toContain('class="pill pill-outline">Factory</span>');
  });

  it("offers Set as active on every non-current face and Delete only on user faces", () => {
    const markup = render(FACES);
    // Digital grid is current, so it has no action; Street photo is a factory face (activate
    // only); Trial bloom is a user face (both actions).
    expect(buttonLabels(markup).filter((label) => label === "Set as active")).toHaveLength(2);
    expect(buttonLabels(markup).filter((label) => label === "Delete")).toHaveLength(1);
    expect(markup).toContain("Showing");
  });

  it("disables every face action while the watch is busy", () => {
    const markup = render(FACES, true);
    const actionButtons = Array.from(markup.matchAll(/<button[^>]*>([^<]*)<\/button>/g))
      .filter((match) => match[1].trim() === "Set as active" || match[1].trim() === "Delete")
      .map((match) => match[0]);
    expect(actionButtons).toHaveLength(3);
    for (const button of actionButtons) {
      expect(button).toContain("disabled");
    }
  });

  it("shows no named flag when tag 05 carries only the unnamed bit", () => {
    const markup = render([face({ name: "Unnamed bits", fileName: "face_d" })]);

    expect(markup).toContain("Unnamed bits");
    expect(markup).toContain("No named flag");
    expect(markup).not.toContain("Factory</span>");
  });

  it("points at the opt-in watchfaces read when the snapshot is empty", () => {
    const markup = render([]);

    expect(markup).toContain("No watchfaces have been read");
    expect(markup).toContain("Read the watchface area");
    expect(markup).toContain("opt-in in the sync selection");
  });
});
