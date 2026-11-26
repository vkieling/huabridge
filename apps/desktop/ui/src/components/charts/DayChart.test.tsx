// @vitest-environment jsdom

/**
 * Day chart x zoom: the visible range is lifted into the screen, every chart follows one drag, a
 * rebuild starts at the current range and a reset returns the whole day.
 *
 * jsdom has no canvas, so `uplot` is replaced by a small stand-in that records the options the
 * component builds, applies `setScale` and can fire the component's hooks the way uPlot does.
 */

import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useCallback, useState } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { DayChart, barPath, dayChartXRange } from "./DayChart";
import type { DayChartRun, DayChartSeries, DayChartZoom } from "./DayChart";

const uplotMock = vi.hoisted(() => {
  // uPlot and the theme helper read matchMedia while their modules load.
  if (typeof window !== "undefined" && typeof window.matchMedia !== "function") {
    window.matchMedia = ((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => {},
      removeListener: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => false,
    })) as typeof window.matchMedia;
  }

  type Hook = (self: FakePlot, key: string) => void;

  interface FakeOptions {
    scales: {
      x: {
        range: (
          self: unknown,
          min: number | null,
          max: number | null,
        ) => [number, number];
      };
    };
    hooks?: { setSelect?: Hook[]; setScale?: Hook[] };
  }

  class FakePlot {
    static instances: FakePlot[] = [];

    options: FakeOptions;
    data: unknown;
    host: HTMLElement;
    scales: Record<string, { min: number; max: number }>;
    setScaleCalls: { key: string; min: number; max: number }[] = [];
    bbox = { left: 0, top: 0, width: 480, height: 132 };
    cursor = { left: null as number | null, top: null as number | null };
    select = { width: 0 };
    destroyed = false;

    constructor(options: FakeOptions, data: unknown, host: HTMLElement) {
      this.options = options;
      this.data = data;
      this.host = host;
      const [min, max] = options.scales.x.range(this, null, null);
      this.scales = { x: { min, max } };
      FakePlot.instances.push(this);
    }

    setScale(key: string, opts: { min: number; max: number }) {
      this.setScaleCalls.push({ key, ...opts });
      this.scales[key] = { min: opts.min, max: opts.max };
      // uPlot fires the setScale hook from its deferred commit, like a real render.
      queueMicrotask(() => {
        for (const hook of this.options.hooks?.setScale ?? []) hook(this, key);
      });
    }

    destroy() {
      this.destroyed = true;
    }

    valToPos(value: number) {
      return value;
    }

    posToVal(value: number) {
      return value;
    }

    setCursor() {}
  }

  return { FakePlot };
});

vi.mock("uplot", () => ({ default: uplotMock.FakePlot }));

type FakePlotInstance = InstanceType<typeof uplotMock.FakePlot>;

const SERIES: DayChartSeries[] = [
  {
    key: "heart-rate",
    label: "Heart rate",
    values: Array.from({ length: 24 * 60 }, (_, index) => (index === 720 ? 64 : null)),
    kind: "line",
    color: "var(--metric-heart)",
  },
];

const SERIES_REBUILT: DayChartSeries[] = [
  ...SERIES,
  {
    key: "resting",
    label: "Resting",
    values: Array.from({ length: 24 * 60 }, () => null),
    kind: "line",
    color: "var(--faint)",
    dashed: true,
  },
];

const CLIP_RUNS: DayChartRun[] = [
  { start: 540, end: 700, label: "Crossing both edges", score: 50, level: "normal" },
  { start: 500, end: 560, label: "Before the zoom", score: 20, level: "low" },
  { start: 680, end: 720, label: "After the zoom", score: 80, level: "high" },
];

function ClipHarness() {
  return (
    <DayChart
      series={SERIES}
      ariaLabel="clip chart"
      formatY={(value) => String(value)}
      zoom={{ min: 600, max: 660 }}
      runs={CLIP_RUNS}
      runMode="stress"
      workouts={[{ start: 540, end: 720, label: "Running" }]}
      reference={{ value: 50, label: "Ref" }}
    />
  );
}

function Harness() {
  const [zoom, setZoom] = useState<DayChartZoom | null>(null);
  const [resetToken, setResetToken] = useState(0);
  const [rebuilt, setRebuilt] = useState(false);
  const [zoomReports, setZoomReports] = useState(0);
  const onZoom = useCallback((next: DayChartZoom | null) => {
    setZoom(next);
    setZoomReports((count) => count + 1);
  }, []);
  const reset = useCallback(() => {
    setZoom(null);
    setResetToken((token) => token + 1);
  }, []);
  return (
    <>
      <button type="button" onClick={reset}>
        reset
      </button>
      <button type="button" onClick={() => setRebuilt((value) => !value)}>
        rebuild
      </button>
      <span data-testid="zoom-reports">{zoomReports}</span>
      {["first", "second"].map((key) => (
        <DayChart
          key={key}
          series={rebuilt ? SERIES_REBUILT : SERIES}
          ariaLabel={`${key} chart`}
          formatY={(value) => String(value)}
          zoom={zoom}
          onZoom={onZoom}
          resetToken={resetToken}
          onRequestReset={reset}
        />
      ))}
    </>
  );
}

beforeEach(() => {
  uplotMock.FakePlot.instances.length = 0;
  if (typeof window.matchMedia !== "function") {
    window.matchMedia = ((query: string) => ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => {},
      removeListener: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => false,
    })) as typeof window.matchMedia;
  }
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(private readonly callback: ResizeObserverCallback) {}
      observe() {
        this.callback(
          [{ contentRect: { width: 480 } } as ResizeObserverEntry],
          this as unknown as ResizeObserver,
        );
      }
      unobserve() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    width: 480,
    height: 132,
    top: 0,
    left: 0,
    right: 480,
    bottom: 132,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  } as DOMRect);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

async function mount(): Promise<FakePlotInstance[]> {
  render(<Harness />);
  await waitFor(() => expect(uplotMock.FakePlot.instances).toHaveLength(2));
  return uplotMock.FakePlot.instances;
}

/** A drag is a selection followed by uPlot's setScale on mouseup. */
function drag(plot: FakePlotInstance, min: number, max: number) {
  plot.select = { width: 200 };
  plot.options.hooks?.setSelect?.[0]?.(plot, "x");
  plot.scales.x = { min, max };
  act(() => {
    plot.options.hooks?.setScale?.[0]?.(plot, "x");
  });
}

describe("day chart x range", () => {
  it("honours a requested min and max and clamps them to the day", () => {
    expect(dayChartXRange(null, 600, 660)).toEqual([600, 660]);
    expect(dayChartXRange({ min: 600, max: 660 })).toEqual([600, 660]);
    expect(dayChartXRange(null, -30, 30)).toEqual([0, 30]);
    expect(dayChartXRange(null, 1_430, 1_500)).toEqual([1_425, 1_440]);
    expect(dayChartXRange(null, 700, 705)).toEqual([695, 710]);
    // uPlot's auto-range offers the data's last minute, which is still the whole day.
    expect(dayChartXRange(null, 0, 1_439)).toEqual([0, 1_440]);
  });

  it("shows the whole day when neither a drag nor a zoom asks for a range", () => {
    expect(dayChartXRange(null)).toEqual([0, 1_440]);
    expect(dayChartXRange(null, null, null)).toEqual([0, 1_440]);
  });
});

describe("day chart shared zoom", () => {
  it("reports a drag on one chart and moves every chart to that range", async () => {
    const [first, second] = await mount();
    drag(first, 600, 660);

    // The chart's own range callback honours the drag's requested bounds.
    expect(first.options.scales.x.range(first, 600, 660)).toEqual([600, 660]);

    await waitFor(() => {
      expect(first.scales.x).toEqual({ min: 600, max: 660 });
      expect(second.scales.x).toEqual({ min: 600, max: 660 });
    });
    expect(screen.getByTestId("zoom-reports").textContent).toBe("1");

    // The programmatic follow-up must not bounce back as another user zoom.
    await act(async () => {});
    expect(screen.getByTestId("zoom-reports").textContent).toBe("1");
  });

  it("starts a rebuilt chart at the current zoom", async () => {
    const [first] = await mount();
    drag(first, 600, 660);
    await waitFor(() => expect(uplotMock.FakePlot.instances[1].scales.x).toEqual({ min: 600, max: 660 }));

    const before = uplotMock.FakePlot.instances.length;
    fireEvent.click(screen.getByText("rebuild"));
    await waitFor(() => expect(uplotMock.FakePlot.instances).toHaveLength(before + 2));
    const rebuilt = uplotMock.FakePlot.instances.slice(-2);
    for (const plot of rebuilt) {
      expect(plot.scales.x).toEqual({ min: 600, max: 660 });
      expect(plot.options.scales.x.range(plot, null, null)).toEqual([600, 660]);
    }
  });

  it("resets every chart to the whole day from the shared reset", async () => {
    const [first] = await mount();
    drag(first, 600, 660);
    await waitFor(() => expect(uplotMock.FakePlot.instances[1].scales.x).toEqual({ min: 600, max: 660 }));

    fireEvent.click(screen.getByText("reset"));
    await waitFor(() => {
      for (const plot of uplotMock.FakePlot.instances) {
        expect(plot.scales.x).toEqual({ min: 0, max: 1_440 });
      }
    });
    expect(screen.getByTestId("zoom-reports").textContent).toBe("1");
  });
});

describe("day chart overlay clipping", () => {
  const bbox = { left: 50, top: 10, width: 300, height: 100 };

  it("clips workout shading, stress runs and the reference line to the plot", async () => {
    render(<ClipHarness />);
    await waitFor(() => expect(uplotMock.FakePlot.instances).toHaveLength(1));
    const plot = uplotMock.FakePlot.instances[0];

    const clipRects: number[][] = [];
    const fillRects: number[][] = [];
    const ctx = {
      save: () => {},
      restore: () => {},
      beginPath: () => {},
      rect: (x: number, y: number, width: number, height: number) =>
        clipRects.push([x, y, width, height]),
      clip: () => {},
      fillRect: (x: number, y: number, width: number, height: number) =>
        fillRects.push([x, y, width, height]),
      moveTo: () => {},
      lineTo: () => {},
      stroke: () => {},
      setLineDash: () => {},
      fillText: () => {},
      fillStyle: "",
      strokeStyle: "",
      lineWidth: 1,
      font: "",
      textAlign: "",
    };
    const xMin = 600;
    const xMax = 660;
    const self = {
      ctx,
      bbox,
      scales: { x: { min: xMin, max: xMax }, y: { min: 0, max: 100 } },
      valToPos: (value: number, key: string) =>
        key === "x"
          ? bbox.left + ((value - xMin) / (xMax - xMin)) * bbox.width
          : bbox.top + (1 - value / 100) * bbox.height,
    };
    type Hook = (self: unknown) => void;
    const plugins = (
      plot.options as unknown as {
        plugins?: { hooks?: { drawClear?: Hook | Hook[]; draw?: Hook | Hook[] } }[];
      }
    ).plugins ?? [];
    for (const plugin of plugins) {
      for (const hook of [plugin.hooks?.drawClear, plugin.hooks?.draw]) {
        if (Array.isArray(hook)) hook.forEach((entry) => entry(self));
        else hook?.(self);
      }
    }

    // Every plugin confines its painting to the plot rectangle.
    expect(clipRects.length).toBeGreaterThanOrEqual(2);
    for (const [x, y, width, height] of clipRects) {
      expect([x, y, width, height]).toEqual([bbox.left, bbox.top, bbox.width, bbox.height]);
    }
    // The workout covers the whole visible range after clamping, not the minutes outside it.
    expect(fillRects).toContainEqual([bbox.left, bbox.top, bbox.width, bbox.height]);
    for (const [x, y, width, height] of fillRects) {
      expect(x).toBeGreaterThanOrEqual(bbox.left);
      expect(y).toBeGreaterThanOrEqual(bbox.top);
      expect(x + width).toBeLessThanOrEqual(bbox.left + bbox.width);
      expect(y + height).toBeLessThanOrEqual(bbox.top + bbox.height);
    }
    // A run wholly before or after the zoom draws nothing at all.
    expect(fillRects).toHaveLength(2);
  });

  it("clamps a bar at the visible edge instead of overdrawing the axis", () => {
    const rects: number[][] = [];
    class RecordPath {
      rect(x: number, y: number, width: number, height: number) {
        rects.push([x, y, width, height]);
      }
    }
    vi.stubGlobal("Path2D", RecordPath);

    const xs = [599, 600, 601, 659, 660, 661];
    const values = xs.map(() => 10);
    const self = {
      data: [xs, values],
      bbox,
      valToPos: (value: number, key: string) =>
        key === "x"
          ? bbox.left + ((value - 600) / 60) * bbox.width
          : bbox.top + bbox.height - value * 5,
    };
    barPath(self as never, 1, 0, xs.length - 1);

    expect(rects).toHaveLength(4);
    for (const [x, , width] of rects) {
      expect(x).toBeGreaterThanOrEqual(bbox.left);
      expect(x + width).toBeLessThanOrEqual(bbox.left + bbox.width);
    }
  });
});
