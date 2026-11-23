/**
 * The route panel's small state machine: asking before tiles, recording a decoded basemap, a map
 * failure, and retrying only when the user asks.
 *
 * No action starts a tile request by itself. `ready` is only dispatched after the map reports a
 * decoded raster tile. `fail` never increments `retry`, so a failed map or a failed tile load
 * cannot restart requests until the person presses Try again. The panel is keyed by workout,
 * provider and tile preference, so state from one route never carries into the next one;
 * `routePanelKey` is that identity.
 */

export type MapFailure = "tiles" | "canvas";

export interface RouteMapUiState {
  /** The provider warning is open and nothing has been requested yet. */
  confirming: boolean;
  /** Why the map was replaced by the route sketch, if it was. */
  failure: MapFailure | null;
  /** Bumped only by an explicit retry; the component remounts the map with it. */
  retry: number;
  /** A decoded raster tile is drawable; only then may the panel say tiles are on. */
  tilesReady: boolean;
}

export type RouteMapUiAction =
  | { type: "ask" }
  | { type: "cancel" }
  | { type: "enable" }
  | { type: "disable" }
  | { type: "loading" }
  | { type: "ready" }
  | { type: "fail"; kind: MapFailure }
  | { type: "retry" };

export const initialRouteMapUiState: RouteMapUiState = {
  confirming: false,
  failure: null,
  retry: 0,
  tilesReady: false,
};

export function routeMapUiReducer(state: RouteMapUiState, action: RouteMapUiAction): RouteMapUiState {
  switch (action.type) {
    case "ask":
      return { ...state, confirming: true };
    case "cancel":
      return { ...state, confirming: false };
    case "enable":
    case "disable":
      // A new tile preference is a new view: no old warning or failure belongs to it.
      return { ...initialRouteMapUiState };
    case "loading":
      // A new map instance has not produced a raster texture yet.
      return state.failure ? state : { ...state, tilesReady: false };
    case "ready":
      // Only a decoded tile moves the panel from requesting to on.
      return state.failure ? state : { ...state, tilesReady: true };
    case "fail":
      // Deliberately leaves `retry` alone; only a person may ask for another attempt.
      return { ...state, confirming: false, failure: action.kind, tilesReady: false };
    case "retry":
      return { confirming: false, failure: null, retry: state.retry + 1, tilesReady: false };
  }
}

/**
 * Identity that makes React discard confirmation/failure state when the workout, storage URL or
 * tile preference changes. Route navigation reuses the same screen component, so this key is what
 * keeps one workout's failed tiles from sticking to the next.
 */
export function routePanelKey(workoutId: string, tileUrl: string, mapTiles: boolean): string {
  return JSON.stringify([workoutId, tileUrl, mapTiles]);
}
