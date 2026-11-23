/**
 * The device and data source a finished sync belongs to.
 *
 * A sync result is not global to the shell: the user can select another watch or switch between
 * the live watch and the simulator. An old run's records, failures or cancellation must not be
 * shown for that other selection; the saved `link.lastSync` of the current selection is the right
 * fallback instead.
 */

export interface SyncScope {
  deviceId: string;
  /** True when the run read the in-process simulator rather than the watch. */
  demo: boolean;
}

/** The scope for a selected device, or null when no watch has been chosen. */
export function syncScope(deviceId: string | null | undefined, demo: boolean): SyncScope | null {
  const id = deviceId?.trim();
  return id ? { deviceId: id, demo } : null;
}

/** True only for the same watch in the same data source. */
export function sameSyncScope(
  left: SyncScope | null | undefined,
  right: SyncScope | null | undefined,
): boolean {
  return (
    left !== null &&
    left !== undefined &&
    right !== null &&
    right !== undefined &&
    left.deviceId === right.deviceId &&
    left.demo === right.demo
  );
}

/** A terminal result kept with the scope that produced it. */
export interface ScopedValue<T> {
  scope: SyncScope;
  value: T;
}

/** The value only while it still belongs to the current selection. */
export function valueForScope<T>(
  scoped: ScopedValue<T> | null | undefined,
  current: SyncScope | null,
): T | null {
  return scoped && sameSyncScope(scoped.scope, current) ? scoped.value : null;
}
