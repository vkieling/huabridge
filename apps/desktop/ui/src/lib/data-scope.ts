/**
 * The device and store a read belongs to.
 *
 * Query keys for watch data carry this scope. Invalidation alone is not enough during a switch:
 * the old query's data stays cached while the new read is pending, and React Query would show the
 * previous watch's day under the new selection. A different scope is a different key, so the new
 * watch starts pending instead of borrowing the old watch's data.
 */

export type DataSourceKind = "live" | "demo" | "mock";

export interface DataScope {
  /** The selected watch address, or null before a watch is known. */
  deviceId: string | null;
  /** Live watch, simulator, or the browser mock. */
  source: DataSourceKind;
}

/** Build a scope with a trimmed device id; an empty id means no watch is selected. */
export function dataScope(deviceId: string | null | undefined, source: DataSourceKind): DataScope {
  const id = deviceId?.trim();
  return { deviceId: id ? id : null, source };
}

/** A stable key part for query keys and test assertions. No address ever reaches a log or URL. */
export function dataScopeKey(scope: DataScope | null | undefined): string {
  if (!scope) return "unscoped";
  return `${scope.source}:${scope.deviceId ?? "none"}`;
}
