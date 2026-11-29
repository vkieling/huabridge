/**
 * The route panel on one workout.
 *
 * Its confirmation, readiness and failure state is local and the screen keys this component by
 * workout, provider and tile preference, so navigating between workouts cannot carry a warning or
 * a failed tile layer into the next route. Any MapLibre failure swaps the canvas for the route
 * sketch; only Try again mounts another map. The saved preference decides whether a map gets a
 * tile URL: tiles are on by default and only a person's off choice removes the URL, after which the
 * panel asks before loading again. The panel says tiles are on only after a decoded raster tile is
 * reported by the map.
 */

import { lazy, Suspense, useReducer, type ReactNode } from "react";

import { formatDay, isoDateOf } from "../data/format";
import type { WorkoutDetail as WorkoutDetailModel } from "../data/types";
import { OSM_TILE_URL, describeTileProvider } from "../lib/map-tiles";
import { sportColor } from "../lib/palette";
import type { Prefs } from "../lib/prefs";
import { initialRouteMapUiState, routeMapUiReducer } from "../lib/route-map-state";
import { MapTilesWarning, TileAttribution } from "./MapTiles";
import { EmptyState, Panel, PanelLink } from "./ui";

// The map library is only needed when a route is on screen.
const RouteMap = lazy(() => import("./RouteMap").then((module) => ({ default: module.RouteMap })));

const MAP_HEIGHT = 320;

export function WorkoutRoutePanel({
  detail,
  prefs,
  onPrefsChange,
}: {
  detail: WorkoutDetailModel;
  prefs: Prefs;
  onPrefsChange: (patch: Partial<Prefs>) => void;
}) {
  const [state, dispatch] = useReducer(routeMapUiReducer, initialRouteMapUiState);
  const tileProvider = describeTileProvider(prefs.tileUrl);
  const tilesOn = prefs.mapTiles && tileProvider.kind !== "invalid";
  const invalidUrl = tileProvider.kind === "invalid";
  const mapAriaLabel = `Route of the ${detail.kindLabel.toLowerCase()} on ${formatDay(isoDateOf(detail.start))}`;
  const failure = state.failure;

  function setMapTiles(next: boolean): void {
    onPrefsChange({ mapTiles: next });
    dispatch({ type: next ? "enable" : "disable" });
  }

  function resetTileUrl(): void {
    // A reset is a new provider choice, so it also leaves tiles off until the warning is accepted.
    onPrefsChange({ tileUrl: OSM_TILE_URL, mapTiles: false });
    dispatch({ type: "disable" });
  }

  let routeNote: ReactNode;
  if (!detail.hasRoute) {
    routeNote = "No track for this session.";
  } else if (failure === "tiles") {
    routeNote = "Tiles did not load. The route is drawn as a sketch.";
  } else if (failure === "canvas") {
    routeNote = "The map canvas could not start. The route is drawn as a sketch.";
  } else if (tileProvider.kind === "invalid") {
    routeNote = prefs.mapTiles
      ? `Tiles are switched on, but the tile URL is not usable: ${tileProvider.reason} Resetting turns tiles off until you opt in again.`
      : `Tiles are off. The saved tile URL is not usable: ${tileProvider.reason} Reset it or choose a provider in Settings.`;
  } else if (prefs.mapTiles && state.tilesReady) {
    routeNote = (
      <>
        Map tiles on: <TileAttribution provider={tileProvider} />. The provider sees the map area
        you view.
      </>
    );
  } else if (prefs.mapTiles) {
    routeNote = (
      <>
        Requesting map tiles from <span className="mono">{tileProvider.host}</span>. The provider
        sees the map area you view; the map names it only after a tile has actually loaded.
      </>
    );
  } else {
    routeNote = "Map tiles are off. The route is drawn on a plain ground.";
  }

  let actions: ReactNode;
  if (!detail.hasRoute) {
    actions = undefined;
  } else if (failure) {
    actions = prefs.mapTiles ? (
      <button type="button" className="btn btn-sm" onClick={() => setMapTiles(false)}>
        Turn off map tiles
      </button>
    ) : undefined;
  } else if (invalidUrl) {
    actions = (
      <button type="button" className="btn btn-sm" onClick={resetTileUrl}>
        Reset tile URL
      </button>
    );
  } else if (prefs.mapTiles) {
    actions = (
      <button type="button" className="btn btn-sm" onClick={() => setMapTiles(false)}>
        Turn off map tiles
      </button>
    );
  } else {
    actions = (
      <button
        type="button"
        className="btn btn-sm"
        aria-expanded={state.confirming}
        onClick={() => dispatch({ type: state.confirming ? "cancel" : "ask" })}
      >
        Show map tiles
      </button>
    );
  }

  return (
    <Panel
      title="Route"
      note={routeNote}
      actions={actions}
      footer={
        detail.hasRoute ? <PanelLink to="/app-settings#maps">Tile provider and map settings</PanelLink> : undefined
      }
    >
      {state.confirming && !prefs.mapTiles && tileProvider.kind !== "invalid" ? (
        <div style={{ marginBottom: 12 }}>
          <MapTilesWarning
            provider={tileProvider}
            onLoad={() => setMapTiles(true)}
            onCancel={() => dispatch({ type: "cancel" })}
          />
        </div>
      ) : null}

      {failure ? (
        <div className="notice notice-warning" role="status" style={{ marginBottom: 12 }}>
          <div className="inline" style={{ gap: 10, justifyContent: "space-between", flexWrap: "wrap" }}>
            <span>
              <strong>{failure === "tiles" ? "Map tiles did not load." : "The map canvas could not start."}</strong>{" "}
              The route below is drawn as a sketch.
            </span>
            <button type="button" className="btn btn-sm" onClick={() => dispatch({ type: "retry" })}>
              Try again
            </button>
          </div>
        </div>
      ) : null}

      {detail.route.length >= 2 ? (
        // The frame stays mounted across a failure, so an expanded map does not close when the
        // canvas falls back to the sketch.
        <Suspense fallback={<div className="skeleton" style={{ height: MAP_HEIGHT }} />}>
          <RouteMap
            key={state.retry}
            route={detail.route}
            splits={detail.splits}
            tileUrl={tilesOn ? prefs.tileUrl : undefined}
            height={MAP_HEIGHT}
            ariaLabel={mapAriaLabel}
            routeColor={sportColor(detail.kind)}
            tilesReady={state.tilesReady}
            failure={failure}
            onTilesLoading={() => dispatch({ type: "loading" })}
            onTilesReady={() => dispatch({ type: "ready" })}
            onFailure={(kind) => dispatch({ type: "fail", kind })}
          />
        </Suspense>
      ) : (
        <EmptyState title="No route for this workout">
          The watch stores a route only for sessions that recorded one.
        </EmptyState>
      )}
    </Panel>
  );
}
