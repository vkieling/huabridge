/**
 * App settings: this machine's preferences, not the watch's.
 *
 * Theme, the live/demo data source and the route-map tile opt-in live here, so the screen works
 * without a connected watch and never asks the device command. The map section carries the id
 * `maps`, which is what the workout screens link to when they point at the tile preference.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { dataSource, errorMessage } from "../data";
import { switchDemoMode } from "../lib/demo";
import { keys } from "../lib/keys";
import { usePrefs } from "../lib/prefs";
import { refreshEveryQuery } from "../lib/refresh";
import { useTheme, type ThemeChoice } from "../lib/theme";
import { PageHeader, Panel, Pill, Segmented, Switch } from "../components/ui";

const THEME_OPTIONS: { value: ThemeChoice; label: string }[] = [
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
  { value: "system", label: "System" },
];

export default function AppSettings() {
  const { choice, setTheme } = useTheme();
  const [prefs, setPrefs] = usePrefs();

  return (
    <>
      <PageHeader
        title="App settings"
        subtitle="Preferences stored on this machine. These controls work without a watch."
      />

      <Panel title="Appearance" note="How this app looks on this machine. Stored locally.">
        <div className="settings-panel settings-panel-flat">
          <div className="settings-field">
            <div>
              <div className="settings-field-label">Theme</div>
              <div className="settings-field-hint">Light, dark, or follow the system setting.</div>
            </div>
            <Segmented label="Theme" value={choice} options={THEME_OPTIONS} onChange={setTheme} />
          </div>
        </div>
      </Panel>

      <div className="section">
        <DataSourcePanel />
      </div>

      <div className="section" id="maps" style={{ scrollMarginTop: 16 }}>
        <Panel
          title="Route map tiles"
          note="A workout route is always drawn without tiles. Tiles are an explicit opt-in stored on this machine."
        >
          <div className="settings-panel settings-panel-flat">
            <div className="notice notice-warning" role="note">
              <div>
                <strong>Turning tiles on shares where you were.</strong> The map then requests the
                visible area and zoom level from the tile provider, together with the app's request
                headers. The provider can infer the area around a route from those requests; the GPS
                track itself is not sent. Leaving tiles off makes no tile requests at all.
              </div>
            </div>

            <div className="settings-field">
              <div>
                <div className="settings-field-label">Load map tiles</div>
                <div className="settings-field-hint" id="map-tiles-note">
                  Off by default. Turning this on sends the area around each route to the tile provider,
                  which reveals where you were. The route is always drawn without tiles.
                </div>
              </div>
              <Switch
                checked={prefs.mapTiles}
                onChange={(next) => setPrefs({ mapTiles: next })}
                label="Load map tiles"
                describedBy="map-tiles-note"
              />
            </div>

            <div className="settings-field">
              <label className="settings-field-label" htmlFor="tile-url">
                Tile URL template
              </label>
              <input
                id="tile-url"
                className="input"
                value={prefs.tileUrl}
                onChange={(event) => setPrefs({ tileUrl: event.target.value })}
                disabled={!prefs.mapTiles}
                aria-describedby="tile-url-note"
                spellCheck={false}
              />
            </div>
            <p className="settings-field-hint" id="tile-url-note">
              Placeholders <span className="mono">{"{z}/{x}/{y}"}</span> are filled by the map. Changing this
              while tiles are off changes nothing until they are switched on.
            </p>
          </div>
        </Panel>
      </div>
    </>
  );
}

/**
 * The live/demo source, shared with the shell. Switching is the only control here that reaches a
 * backend command; the theme and tile values stay in local storage.
 */
function DataSourcePanel() {
  const queryClient = useQueryClient();
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const [switching, setSwitching] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const enabled = demo.data?.enabled === true;

  async function toggle(next: boolean) {
    setSwitching(true);
    setFailure(null);
    try {
      await switchDemoMode(next, {
        setDemoMode: (value) => dataSource.setDemoMode(value),
        invalidate: () => refreshEveryQuery(queryClient),
      });
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setSwitching(false);
    }
  }

  return (
    <Panel
      title="Data source"
      note="Reads come from the watch or from the in-process simulator. Switching reloads every screen."
    >
      <div className="settings-panel settings-panel-flat">
        <div className="settings-field">
          <div>
            <div className="settings-field-label">Current source</div>
            <div className="settings-field-hint" id="demo-source-note">
              {demo.isPending
                ? "Reading the source…"
                : demo.isError
                  ? errorMessage(demo.error)
                  : demo.data.label}
              {demo.data?.directory ? ` · ${demo.data.directory}` : ""}
            </div>
          </div>
          <Pill tone={enabled ? "accent" : "positive"}>{enabled ? "Demo" : "Live"}</Pill>
        </div>

        <div className="settings-field">
          <div>
            <div className="settings-field-label">Use demo data (simulator, no Bluetooth)</div>
            <div className="settings-field-hint" id="demo-toggle-note">
              Reads the synthetic Fit 4 into a throwaway store in a temporary directory. Nothing is sent to a
              watch, a phone or a server, and the simulator has no readings of yours. Turning it off returns to
              the watch and requires Bluetooth.
            </div>
          </div>
          <Switch
            checked={enabled}
            onChange={(next) => void toggle(next)}
            label="Use demo data (simulator, no Bluetooth)"
            describedBy="demo-toggle-note"
            disabled={demo.isPending || switching}
          />
        </div>

        {failure ? (
          <p className="settings-field-hint neg" role="alert">
            {failure}
          </p>
        ) : null}
      </div>
    </Panel>
  );
}
