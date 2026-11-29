/**
 * Mapping tests for `tauri.ts`, with the Tauri IPC mocked.
 *
 * The generated bindings call `invoke` and `listen`; mocking those two modules exercises the real
 * command names, argument keys and event wiring instead of a hand-written command double.
 */

import { beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), listen: vi.fn() }));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/event", () => ({
  listen: mocks.listen,
  once: vi.fn(),
  emit: vi.fn(),
  emitTo: vi.fn(),
}));

import { tauriSource } from "./tauri";

const handlers = new Map<string, (event: { payload: unknown }) => void>();
const unlisten = vi.fn();

beforeEach(() => {
  handlers.clear();
  mocks.invoke.mockReset();
  mocks.listen.mockReset();
  unlisten.mockReset();
  mocks.listen.mockImplementation((name: string, handler: (event: { payload: unknown }) => void) => {
    handlers.set(name, handler);
    return Promise.resolve(unlisten);
  });
});

describe("tauriSource", () => {
  it("passes the command names and argument keys through to invoke", async () => {
    mocks.invoke.mockResolvedValue({ ok: true, profile: "debug" });
    const result = await tauriSource.daySummary("2026-11-22");
    expect(result).toEqual({ ok: true, profile: "debug" });
    // `invoke` is called by the generated binding with the Tauri command name.
    expect(mocks.invoke).toHaveBeenCalledWith("day_summary", { date: "2026-11-22" }, undefined);
  });

  it("aggregates daily metrics with derive.aggregateMetric", async () => {
    const now = new Date();
    const pad = (value: number) => String(value).padStart(2, "0");
    const today = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
    mocks.invoke.mockResolvedValue([
      {
        date: today,
        steps: 4_000,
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
      },
    ]);

    const series = await tauriSource.metricSeries("steps", "week");
    expect(series.metric).toBe("steps");
    expect(series.points).toHaveLength(7);
    expect(series.total).toBe(4_000);
    expect(series.points.at(-1)?.date).toBe(today);
    const [command, args] = mocks.invoke.mock.calls[0] as [string, { from: string; to: string }];
    expect(command).toBe("daily_metrics");
    expect(args.to).toBe(today);
    expect(args.from < today).toBe(true);
  });

  it("reads the raw daily window once for all metrics", async () => {
    mocks.invoke.mockResolvedValue([
      {
        date: "2026-11-22",
        steps: 4_000,
        kcal: 200,
        distanceMeters: 3_000,
        stepsRecorded: true,
        kcalRecorded: true,
        distanceRecorded: true,
        heartRateAvg: 70,
        restingHeartRate: 55,
        stressAvg: null,
        spo2Avg: 97,
        sleepScore: 80,
      },
    ]);

    const days = await tauriSource.dailyMetrics("2026-10-24", "2026-11-22");

    expect(mocks.invoke).toHaveBeenCalledTimes(1);
    expect(mocks.invoke).toHaveBeenCalledWith(
      "daily_metrics",
      { from: "2026-10-24", to: "2026-11-22" },
      undefined,
    );
    expect(days[0].stressAvg).toBeNull();
    expect(days[0].steps).toBe(4_000);
  });

  it("keeps an unparsed stress file null instead of a fabricated zero", async () => {
    const now = new Date();
    const pad = (value: number) => String(value).padStart(2, "0");
    const today = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
    mocks.invoke.mockResolvedValue([
      {
        date: today,
        steps: 1_000,
        kcal: 50,
        distanceMeters: 700,
        stepsRecorded: true,
        kcalRecorded: true,
        distanceRecorded: true,
        heartRateAvg: null,
        restingHeartRate: null,
        stressAvg: null,
        spo2Avg: null,
        sleepScore: null,
      },
    ]);

    const series = await tauriSource.metricSeries("stress", "week");
    expect(series.average).toBeNull();
    expect(series.best).toBeNull();
    expect(series.points.every((point) => point.value === null)).toBe(true);
  });

  it("derives workout splits and zones and keeps the baselines", async () => {
    mocks.invoke.mockResolvedValue({
      summary: {
        id: "7",
        number: 7,
        kind: "running",
        kindLabel: "Running",
        start: "2026-11-21T08:00:00+01:00",
        durationSeconds: 1_200,
        distanceMeters: 4_000,
        kcal: 300,
        avgHeartRate: 150,
        maxHeartRate: 180,
        minHeartRate: 90,
        paceSecondsPerKm: 300,
        vo2Max: 51.8,
        maxMet: 969_101,
        load: 90,
        aerobicTe: 3.5,
        anaerobicTe: 1.2,
        hasRoute: true,
      },
      samples: [
        { t: 0, heartRate: 100, speedMps: 3.3, altitudeMeters: 10, cadence: 80 },
        { t: 1, heartRate: 160, speedMps: 3.3, altitudeMeters: 12, cadence: 81 },
        { t: 2, heartRate: 170, speedMps: 3.3, altitudeMeters: 12, cadence: 82 },
      ],
      route: [
        { lat: 48.1, lon: 11.2, t: 0 },
        { lat: 48.2, lon: 11.3, t: 2 },
      ],
      sections: [{ index: 1, label: "Section 1", seconds: 1_200, distanceMeters: 4_000, avgHeartRate: 150 }],
      elevation: { gainMeters: 12, lossMeters: 4, minMeters: 10, maxMeters: 12 },
      vo2MaxBaseline: 50.1,
      hrMaxBaseline: 190,
      export: { gpx: true, tcx: true, tcxReason: null },
      notes: ["Synthetic test note"],
    });

    const detail = await tauriSource.workout("7");
    expect(detail.id).toBe("7");
    expect(detail.vo2MaxBaseline).toBe(50.1);
    expect(detail.hrMaxBaseline).toBe(190);
    expect(detail.samples).toHaveLength(3);
    expect(detail.zones).toHaveLength(5);
    expect(detail.route).toHaveLength(2);
    expect(detail.sections).toHaveLength(1);
    expect(mocks.invoke).toHaveBeenCalledWith("workout", { id: "7" }, undefined);
  });

  it("maps the sleep source strings the screens switch on", async () => {
    mocks.invoke.mockResolvedValue([
      {
        date: "2026-11-21",
        score: null,
        efficiency: null,
        asleepMinutes: 420,
        bedTime: "2026-11-21T23:00:00+01:00",
        wakeTime: "2026-11-22T07:00:00+01:00",
        source: "basic",
        stageSource: "basic",
        awakeMinutes: 0,
        latencyMinutes: 0,
        restingHr: null,
        spo2: null,
        breathRate: null,
        hrv: null,
        stages: [],
        notes: [],
      },
    ]);
    const nights = await tauriSource.sleepNights(1);
    expect(nights[0].source).toBe("basic");
    expect(nights[0].stageSource).toBe("basic");
  });

  it("subscribes to sync progress and unsubscribes", async () => {
    const listener = vi.fn();
    const stop = tauriSource.onSyncProgress(listener);
    expect(mocks.listen).toHaveBeenCalled();
    const handler = handlers.get("sync-progress");
    expect(handler).toBeDefined();
    handler?.({
      payload: {
        id: "sync-1",
        startedAt: "2026-11-22T16:00:00+01:00",
        stage: "Reading activity",
        fraction: 0.5,
        areas: [
          { area: "activity", label: "Activity", state: "running", records: null, message: null },
        ],
      },
    });
    expect(listener).toHaveBeenCalledWith(
      expect.objectContaining({ id: "sync-1", fraction: 0.5 }),
    );
    expect(listener.mock.calls[0][0].areas[0].area).toBe("activity");
    stop();
    await Promise.resolve();
    expect(unlisten).toHaveBeenCalled();
  });

  it("subscribes before pairing and passes the explicit confirmation", async () => {
    mocks.invoke.mockResolvedValue({ ok: true, deviceName: "SIM Fit 4 (demo)", message: null });
    const progress = vi.fn();
    const outcome = await tauriSource.pair("AA:BB:CC:DD:EE:FF", progress);
    expect(outcome.ok).toBe(true);
    expect(mocks.listen.mock.calls.some(([name]) => name === "pair-progress")).toBe(true);
    expect(mocks.invoke).toHaveBeenCalledWith(
      "pair",
      { deviceId: "AA:BB:CC:DD:EE:FF", confirmed: true },
      undefined,
    );
  });

  it("switches the demo source through the generated bindings", async () => {
    mocks.invoke.mockResolvedValue({
      enabled: true,
      label: "Simulator · demo data",
      directory: "/tmp/huabridge-desktop-demo-example",
    });
    const status = await tauriSource.setDemoMode(true);
    expect(status.enabled).toBe(true);
    expect(status.label).toBe("Simulator · demo data");
    expect(mocks.invoke).toHaveBeenCalledWith("set_demo_mode", { enabled: true, model: null }, undefined);

    mocks.invoke.mockResolvedValue({ enabled: false, label: "Live watch", directory: "" });
    expect((await tauriSource.demoStatus()).enabled).toBe(false);
    expect(mocks.invoke).toHaveBeenCalledWith("demo_status", undefined, undefined);
  });

  it("turns a rejected command into a DataSourceError", async () => {
    mocks.invoke.mockRejectedValue("the watch did not answer");
    await expect(tauriSource.capabilities()).rejects.toThrow("the watch did not answer");
    mocks.invoke.mockRejectedValue(new Error("store locked"));
    await expect(tauriSource.capabilities()).rejects.toThrow("store locked");
  });
});
