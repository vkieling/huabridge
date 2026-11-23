/**
 * The route map's tile choices: a warning that must be read before the first request, and the
 * provider attribution that is shown while tiles are on.
 *
 * The warning names the exact host MapLibre will contact. OpenStreetMap is named only when the
 * configured URL is the official host; any other URL is a custom server whose terms this app
 * cannot describe.
 */

import { OSM_COPYRIGHT_URL, OSM_FIX_THE_MAP_URL, type TileProvider } from "../lib/map-tiles";

export type UsableTileProvider = Exclude<TileProvider, { kind: "invalid" }>;

export function TileAttribution({ provider }: { provider: UsableTileProvider }) {
  if (provider.kind === "osm") {
    return (
      <a
        className="link"
        href={OSM_COPYRIGHT_URL}
        target="_blank"
        rel="noopener noreferrer"
        title={OSM_COPYRIGHT_URL}
      >
        © OpenStreetMap contributors
      </a>
    );
  }
  return <span>custom tiles from {provider.host}</span>;
}

/**
 * Shown after the user asks for tiles and before the preference is saved. Nothing has been
 * requested at this point: the map is still rendered without a tile source.
 */
export function MapTilesWarning({
  provider,
  onLoad,
  onCancel,
}: {
  provider: UsableTileProvider;
  onLoad: () => void;
  onCancel: () => void;
}) {
  const osm = provider.kind === "osm";
  return (
    <div className="notice notice-warning" role="note" aria-live="polite">
      <div>
        <strong>Load tiles from {osm ? "OpenStreetMap" : provider.host}?</strong>
        <p style={{ margin: "6px 0 0" }}>
          Nothing has been requested yet. Confirming sends the visible map area and zoom level to{" "}
          <span className="mono">{provider.host}</span>, together with the app's request headers
          (which identify HuaweiWatchDesktop). The provider learns which area this workout's map
          shows; the GPS track itself is not sent. The choice is saved on this machine and can be
          turned off here or in Settings.
        </p>
        <p style={{ margin: "6px 0 0" }}>
          Attribution shown with the map: <TileAttribution provider={provider} />
        </p>
        {osm ? (
          <p style={{ margin: "6px 0 0" }}>
            OpenStreetMap's public tile servers are donation-funded and best-effort, run under the{" "}
            <a
              className="link"
              href="https://operations.osmfoundation.org/policies/tiles/"
              target="_blank"
              rel="noopener noreferrer"
              title="https://operations.osmfoundation.org/policies/tiles/"
            >
              OSM tile usage policy
            </a>
            . Attribution stays visible on the map.{" "}
            <a
              className="link"
              href={OSM_FIX_THE_MAP_URL}
              target="_blank"
              rel="noopener noreferrer"
              title={OSM_FIX_THE_MAP_URL}
            >
              Report a map issue
            </a>
            .
          </p>
        ) : (
          <p style={{ margin: "6px 0 0" }}>
            This is a custom tile URL, not OpenStreetMap. This app cannot vouch for that server's
            privacy terms, attribution requirements or availability; check them before loading.
          </p>
        )}
        <div className="inline" style={{ gap: 8, marginTop: 10 }}>
          <button type="button" className="btn btn-sm" onClick={onLoad}>
            Load tiles
          </button>
          <button type="button" className="btn btn-sm" onClick={onCancel}>
            Keep tiles off
          </button>
        </div>
      </div>
    </div>
  );
}
