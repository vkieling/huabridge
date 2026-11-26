// @vitest-environment jsdom

/**
 * Background syncs from the shell.
 *
 * A screen can ask for the ordinary sync without the progress dialog. The run must still use the
 * one-operation lock, update the top-bar pill and busy flags, keep its history and stay cancellable
 * from the top bar; a normal openSync must keep opening the dialog exactly as before.
 */

import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { useAppActions } from "../app-context";
import { dataSource } from "../data";
import type {
  ConnectionSnapshot,
  DemoStatus,
  StartupStatus,
  SyncProgress,
  SyncRun,
} from "../data/types";
import { keys } from "../lib/keys";
import AppShell from "./AppShell";

vi.mock("../lib/theme", () => ({
  useTheme: () => ({ choice: "light", resolved: "light", setTheme: () => {} }),
}));

const CONNECTION: ConnectionSnapshot = {
  phase: "disconnected",
  deviceId: "AA:BB:CC:DD:EE:FF",
  deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
  since: "2026-11-22T16:00:00+01:00",
  detail: "No Bluetooth link; the saved pairing stays available",
  batteryPercent: 80,
  charging: false,
  pairing: "paired",
  lastSync: null,
};

const DEMO: DemoStatus = { enabled: false, label: "Live watch", directory: "" };

const STARTUP: StartupStatus = {
  knownWatch: true,
  checkOnOpen: false,
  automaticCheck: false,
  phase: "ready",
  detail: "",
  checkedAt: null,
};

const RUN: SyncRun = {
  id: "sync-background-test",
  startedAt: "2026-11-22T16:38:00+01:00",
  finishedAt: "2026-11-22T16:39:02+01:00",
  ok: true,
  trigger: "manual",
  deviceName: "HUAWEI WATCH FIT 4-EXAMPLE",
  areas: [{ area: "music", label: "Music", state: "done", records: 1, message: null }],
  records: 1,
  durationMs: 62_000,
  note: null,
};

const PROGRESS: SyncProgress = {
  id: "sync-background-test",
  startedAt: "2026-11-22T16:38:00+01:00",
  stage: "Reading Music",
  areas: [{ area: "music", label: "Music", state: "running", records: null, message: null }],
  fraction: 0.4,
};

function deferred<T>(): { promise: Promise<T>; resolve: (value: T) => void } {
  const box: { resolve?: (value: T) => void } = {};
  const promise = new Promise<T>((resolve) => {
    box.resolve = resolve;
  });
  return { promise, resolve: (value) => box.resolve?.(value) };
}

/** Buttons that exercise the shared app actions from inside the shell's Outlet. */
function Probe() {
  const { openSync, syncBusy, uploadBusy, manageBusy, startupBusy } = useAppActions();
  return (
    <div>
      <span data-testid="sync-busy">{String(syncBusy)}</span>
      <span data-testid="upload-busy">{String(uploadBusy)}</span>
      <span data-testid="manage-busy">{String(manageBusy)}</span>
      <span data-testid="startup-busy">{String(startupBusy)}</span>
      <button type="button" onClick={() => openSync(["music"], { background: true })}>
        Start background
      </button>
      <button type="button" onClick={() => openSync(["music"])}>
        Start normal
      </button>
    </div>
  );
}

function renderShell() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false, staleTime: Infinity } },
  });
  client.setQueryData(keys.connection, CONNECTION);
  client.setQueryData(keys.demo, DEMO);
  client.setQueryData(keys.startup, STARTUP);
  return render(
    <QueryClientProvider client={client}>
      <MemoryRouter initialEntries={["/"]}>
        <Routes>
          <Route element={<AppShell />}>
            <Route index element={<Probe />} />
          </Route>
        </Routes>
      </MemoryRouter>
    </QueryClientProvider>,
  );
}

let progressListener: ((progress: SyncProgress) => void) | null = null;
let startSync: ReturnType<typeof vi.spyOn>;
let cancelSync: ReturnType<typeof vi.spyOn>;

beforeEach(() => {
  progressListener = null;
  vi.spyOn(dataSource, "connection").mockResolvedValue(CONNECTION);
  vi.spyOn(dataSource, "demoStatus").mockResolvedValue(DEMO);
  vi.spyOn(dataSource, "startupStatus").mockResolvedValue(STARTUP);
  vi.spyOn(dataSource, "onConnectionChange").mockImplementation(() => () => {});
  vi.spyOn(dataSource, "onSyncProgress").mockImplementation((listener) => {
    progressListener = listener;
    return () => {
      progressListener = null;
    };
  });
  cancelSync = vi.spyOn(dataSource, "cancelSync").mockResolvedValue();
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

async function beginBackground() {
  const gate = deferred<SyncRun>();
  startSync = vi.spyOn(dataSource, "startSync").mockReturnValue(gate.promise);
  const view = renderShell();
  fireEvent.click(screen.getByRole("button", { name: "Start background" }));
  await waitFor(() => expect(startSync).toHaveBeenCalledTimes(1));
  expect(startSync).toHaveBeenCalledWith({
    deviceId: "AA:BB:CC:DD:EE:FF",
    areas: ["music"],
    sinceDays: 7,
    fullResync: false,
  });
  return { view, gate };
}

describe("background sync", () => {
  it("sets the busy flags and top-bar state without opening the dialog", async () => {
    const { view, gate } = await beginBackground();

    expect(screen.getByTestId("sync-busy").textContent).toBe("true");
    expect(screen.getByTestId("upload-busy").textContent).toBe("false");
    expect(screen.getByTestId("manage-busy").textContent).toBe("false");
    expect(screen.getByTestId("startup-busy").textContent).toBe("false");
    expect(screen.getAllByText("Syncing").length).toBeGreaterThan(0);
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByText("Syncing the watch")).toBeNull();

    // The one-operation lock still refuses a second request in either form.
    fireEvent.click(screen.getByRole("button", { name: "Start background" }));
    fireEvent.click(screen.getByRole("button", { name: "Start normal" }));
    expect(startSync).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog")).toBeNull();

    await act(async () => {
      gate.resolve(RUN);
    });
    await waitFor(() => expect(screen.getByTestId("sync-busy").textContent).toBe("false"));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(screen.queryByText("Sync finished")).toBeNull();
    expect(view.container.textContent).toContain("Synced");
  });

  it("keeps Cancel available from the top bar while the read runs", async () => {
    const { gate } = await beginBackground();

    const cancel = screen.getByRole("button", { name: "Cancel sync" }) as HTMLButtonElement;
    expect(cancel.disabled).toBe(true);

    act(() => progressListener?.(PROGRESS));
    await waitFor(() => {
      const enabled = screen.getByRole("button", {
        name: "Cancel sync",
      }) as HTMLButtonElement;
      expect(enabled.disabled).toBe(false);
    });
    fireEvent.click(screen.getByRole("button", { name: "Cancel sync" }));
    expect(cancelSync).toHaveBeenCalledTimes(1);

    await act(async () => {
      gate.resolve(RUN);
    });
  });

  it("keeps the normal openSync dialog unchanged", async () => {
    const gate = deferred<SyncRun>();
    startSync = vi.spyOn(dataSource, "startSync").mockReturnValue(gate.promise);
    renderShell();

    fireEvent.click(screen.getByRole("button", { name: "Start normal" }));
    await waitFor(() => expect(startSync).toHaveBeenCalledTimes(1));
    expect(await screen.findByRole("dialog")).toBeTruthy();
    expect(screen.getByText("Syncing the watch")).toBeTruthy();
    expect(screen.getByTestId("sync-busy").textContent).toBe("true");
    // The normal path keeps cancel inside its dialog; no second top-bar control appears.
    expect(screen.getAllByRole("button", { name: "Cancel sync" })).toHaveLength(1);

    await act(async () => {
      gate.resolve(RUN);
    });
    await waitFor(() => expect(screen.getByTestId("sync-busy").textContent).toBe("false"));
    expect(screen.getByText("Sync finished")).toBeTruthy();
  });
});
