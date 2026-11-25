/**
 * Device/store scoping for watch-data query keys.
 *
 * A switch must not reuse the previous watch's cached row while the new watch's read is pending.
 * The keys are different namespaces, and this test drives the deferred case directly through the
 * query cache.
 */

import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { describe, expect, it, vi } from "vitest";

import { keys } from "./keys";
import { dataScope, dataScopeKey } from "./data-scope";

const DATE = "2026-11-22";

describe("dataScopeKey", () => {
  it("keeps the source and the normalized device in one stable key part", () => {
    expect(dataScopeKey(dataScope(" AA:BB:CC:DD:EE:FF ", "live"))).toBe("live:AA:BB:CC:DD:EE:FF");
    expect(dataScopeKey(dataScope("", "demo"))).toBe("demo:none");
    expect(dataScopeKey(undefined)).toBe("unscoped");
  });
});

describe("scoped watch keys", () => {
  it("gives each watch and source its own day, window and workout namespace", () => {
    const a = dataScopeKey(dataScope("AA:BB:CC:DD:EE:FF", "live"));
    const b = dataScopeKey(dataScope("FF:FF:FF:xx:xx:xx", "live"));
    const demo = dataScopeKey(dataScope("AA:BB:CC:DD:EE:FF", "demo"));

    expect(keys.today(DATE, a)).not.toEqual(keys.today(DATE, b));
    expect(keys.today(DATE, a)).not.toEqual(keys.today(DATE, demo));
    expect(keys.dailyMetrics("2026-10-24", DATE, a)).not.toEqual(
      keys.dailyMetrics("2026-10-24", DATE, b),
    );
    expect(keys.workouts(a)).not.toEqual(keys.workouts(b));
    // Isolated screen tests keep the old unscoped shape, so existing providers need no scope.
    expect(keys.today(DATE)).toEqual(["day", DATE]);
    expect(keys.dailyMetrics("2026-10-24", DATE)).toEqual(["daily-metrics", "2026-10-24", DATE]);
    expect(keys.workouts()).toEqual(["workouts"]);
  });

  it("never shows watch A's cached row for watch B while B is deferred", async () => {
    const a = dataScopeKey(dataScope("AA:BB:CC:DD:EE:FF", "live"));
    const b = dataScopeKey(dataScope("FF:FF:FF:xx:xx:xx", "live"));
    const client = new QueryClient({
      defaultOptions: { queries: { retry: false, staleTime: Infinity } },
    });
    client.setQueryData(keys.today(DATE, a), { steps: 111, watch: "A" });

    let resolveB: (value: { steps: number; watch: string }) => void = () => {};
    const deferred = new Promise<{ steps: number; watch: string }>((resolve) => {
      resolveB = resolve;
    });
    const observer = new QueryObserver(client, {
      queryKey: keys.today(DATE, b),
      queryFn: () => deferred,
      staleTime: Infinity,
    });
    const seen: unknown[] = [];
    const unsubscribe = observer.subscribe((result) => seen.push(result.data));

    // A is still cached, but B starts pending with no data at all.
    expect(client.getQueryData(keys.today(DATE, a))).toEqual({ steps: 111, watch: "A" });
    expect(observer.getCurrentResult().isPending).toBe(true);
    expect(observer.getCurrentResult().data).toBeUndefined();
    expect(seen).not.toContainEqual({ steps: 111, watch: "A" });

    resolveB({ steps: 222, watch: "B" });
    await vi.waitFor(() => {
      expect(observer.getCurrentResult().data).toEqual({ steps: 222, watch: "B" });
    });
    expect(seen).not.toContainEqual({ steps: 111, watch: "A" });
    expect(client.getQueryData(keys.today(DATE, a))).toEqual({ steps: 111, watch: "A" });
    unsubscribe();
  });
});
