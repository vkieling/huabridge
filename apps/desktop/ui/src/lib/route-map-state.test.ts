/**
 * The route panel's control/failure behavior without DOM, React or network: a warning only opens
 * on request, enabling/disabling starts a fresh view, and a failure never retries by itself.
 */

import { describe, expect, it } from "vitest";

import {
  initialRouteMapUiState,
  routeMapUiReducer,
  routePanelKey,
  type RouteMapUiState,
} from "./route-map-state";

function run(...actions: Parameters<typeof routeMapUiReducer>[1][]): RouteMapUiState {
  return actions.reduce(routeMapUiReducer, initialRouteMapUiState);
}

describe("route map opt-in", () => {
  it("starts closed and with no failure or retry", () => {
    expect(initialRouteMapUiState).toEqual({ confirming: false, failure: null, retry: 0 });
  });

  it("opens and closes the provider warning without changing the tile preference", () => {
    const asked = run({ type: "ask" });
    expect(asked.confirming).toBe(true);
    expect(asked.failure).toBeNull();

    expect(run({ type: "ask" }, { type: "cancel" })).toEqual(initialRouteMapUiState);
  });

  it("starts a fresh state when tiles are enabled or disabled", () => {
    const afterAsk = run({ type: "ask" });
    expect(routeMapUiReducer(afterAsk, { type: "enable" })).toEqual(initialRouteMapUiState);
    expect(routeMapUiReducer(afterAsk, { type: "disable" })).toEqual(initialRouteMapUiState);
  });
});

describe("route map failures", () => {
  it("records a tile failure, closes the warning, and does not retry", () => {
    const failed = run({ type: "ask" }, { type: "fail", kind: "tiles" });

    expect(failed).toEqual({ confirming: false, failure: "tiles", retry: 0 });
  });

  it("records a canvas failure and keeps the counter untouched", () => {
    const failed = run({ type: "fail", kind: "canvas" });

    expect(failed.failure).toBe("canvas");
    expect(failed.retry).toBe(0);
  });

  it("retries exactly once per person's request", () => {
    const failed = run({ type: "fail", kind: "tiles" });
    const retried = routeMapUiReducer(failed, { type: "retry" });

    expect(retried).toEqual({ confirming: false, failure: null, retry: 1 });
    expect(routeMapUiReducer(retried, { type: "retry" }).retry).toBe(2);
  });

  it("does not advance the retry counter when the retry fails again", () => {
    const retried = run({ type: "fail", kind: "tiles" }, { type: "retry" });
    const failedAgain = routeMapUiReducer(retried, { type: "fail", kind: "tiles" });

    expect(failedAgain.failure).toBe("tiles");
    expect(failedAgain.retry).toBe(1);
  });
});

describe("route panel identity", () => {
  const url = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";

  it("changes with the workout, provider URL or tile preference", () => {
    const base = routePanelKey("w-1", url, false);

    expect(routePanelKey("w-2", url, false)).not.toBe(base);
    expect(routePanelKey("w-1", "https://tiles.example.test/{z}/{x}/{y}.png", false)).not.toBe(base);
    expect(routePanelKey("w-1", url, true)).not.toBe(base);
  });

  it("stays the same for the same route view", () => {
    expect(routePanelKey("w-1", url, true)).toBe(routePanelKey("w-1", url, true));
  });
});
