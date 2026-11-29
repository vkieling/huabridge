/**
 * App settings: this machine's preferences, not the watch's.
 *
 * Theme, the live/demo data source and the route-map tile choice live here, so the screen works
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
import { startupSettingHint } from "../lib/startup";
import { useTheme, type ThemeChoice } from "../lib/theme";
import { PageHeader, Panel, Pill, Segmented, Switch } from "../components/ui";
import AccountSettingsPanel from "./AccountSettings";

const THEME_OPTIONS: { value: ThemeChoice; label: string }[] = [
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
  { value: "system", label: "System" },
];

const DEMO_MODEL_OPTIONS: { value: string; label: string }[] = [
  { value: "watch-fit-4", label: "Fit 4" },
  { value: "fit3", label: "Fit 3" },
  { value: "fit4pro", label: "Fit 4 Pro" },
  { value: "fit5", label: "Fit 5" },
  { value: "fit5pro", label: "Fit 5 Pro" },
  { value: "magicwatch2", label: "MagicWatch 2" },
];

const DEMO_MODEL_LABELS: Record<string, string> = {
  "watch-fit-4": "Watch Fit 4",
  fit3: "Watch Fit 3",
  fit4pro: "Watch Fit 4 Pro",
  fit5: "Watch Fit 5",
  fit5pro: "Watch Fit 5 Pro",
  magicwatch2: "MagicWatch 2",
};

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
        <StartupPanel />
      </div>

      <div className="section">
        <AccountSettingsPanel />
      </div>

      <div className="section">
        <DataSourcePanel />
      </div>

      <div className="section" id="maps" style={{ scrollMarginTop: 16 }}>
        <Panel title="Route map tiles">
          <div className="settings-panel settings-panel-flat">
            <div className="settings-field">
              <div>
                <div className="settings-field-label">Load map tiles</div>
                <div className="settings-field-hint" id="map-tiles-note">
                  On by default. While tiles are on, opening a route map sends the map areas you
                  view to the tile provider, which reveals where you were. The GPS track itself
                  stays on this machine. Turn this off and the route is still drawn from the track.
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
                aria-describedby="tile-url-note"
                spellCheck={false}
              />
            </div>
            <p className="settings-field-hint" id="tile-url-note">
              Placeholders <span className="mono">{"{z}/{x}/{y}"}</span> are filled by the map. The
              provider is saved here even while tiles are off; requests go to this host whenever
              tiles are on.
            </p>
          </div>
        </Panel>
      </div>
    </>
  );
}

/**
 * The remembered watch and its one startup check. The setting is an explicit opt-in for a newly
 * remembered watch and keeps whatever value the user already saved; the check itself is read-only,
 * never pairs and never keeps a link open.
 */
function StartupPanel() {
  const queryClient = useQueryClient();
  const startup = useQuery({ queryKey: keys.startup, queryFn: () => dataSource.startupStatus() });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const status = startup.data;
  const demoOn = demo.data?.enabled === true;
  const disabled =
    demoOn || !status?.knownWatch || status.phase === "checking" || startup.isPending || saving;

  async function toggle(next: boolean) {
    setSaving(true);
    setFailure(null);
    try {
      queryClient.setQueryData(keys.startup, await dataSource.setStartupCheck(next));
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Panel
      title="Startup"
      note="The last watch that actually paired or authenticated is restored before Bluetooth starts."
    >
      <div className="settings-panel settings-panel-flat">
        <div className="settings-field">
          <div>
            <div className="settings-field-label">Check the saved watch when HuaBridge opens</div>
            <div className="settings-field-hint" id="startup-check-note">
              {startup.isError
                ? errorMessage(startup.error)
                : startupSettingHint(status, demoOn)}
            </div>
            {status?.detail ? (
              <div className="settings-field-hint">{status.detail}</div>
            ) : null}
          </div>
          <Switch
            checked={status?.checkOnOpen === true}
            onChange={(next) => void toggle(next)}
            label="Check the saved watch when HuaBridge opens"
            describedBy="startup-check-note"
            disabled={disabled}
          />
        </div>
        <p className="settings-field-hint">
          A failed check leaves the saved pairing, the last sync and every cached screen alone.
          The recovery actions are on the screen you land on.
        </p>
        {failure ? (
          <p className="settings-field-hint neg" role="alert">
            {failure}
          </p>
        ) : null}
      </div>
    </Panel>
  );
}

/**
 * The live/demo source, shared with the shell. Switching is the only control here that reaches a
 * backend command; the theme and tile values stay in local storage.
 */
function DataSourcePanel() {
  const queryClient = useQueryClient();
  const [prefs, setPrefs] = usePrefs();
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const [switching, setSwitching] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const enabled = demo.data?.enabled === true;
  const model = prefs.demoModel ?? "watch-fit-4";
  const modelLabel = DEMO_MODEL_LABELS[model] ?? DEMO_MODEL_LABELS["watch-fit-4"];

  async function switchModel(next: boolean, nextModel: string) {
    setSwitching(true);
    setFailure(null);
    try {
      await switchDemoMode(
        next,
        {
          setDemoMode: (value, requested) => dataSource.setDemoMode(value, requested),
          invalidate: () => refreshEveryQuery(queryClient),
        },
        nextModel,
      );
    } catch (error) {
      setFailure(errorMessage(error));
    } finally {
      setSwitching(false);
    }
  }

  async function toggle(next: boolean) {
    await switchModel(next, model);
  }

  async function changeModel(nextModel: string) {
    setPrefs({ demoModel: nextModel });
    if (enabled) {
      // The demo workspace seeds its credential for the model, so switching recreates it.
      await switchModel(true, nextModel);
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
            <div className="settings-field-label">Demo watch model</div>
            <div className="settings-field-hint" id="demo-model-note">
              The simulator model demo mode reads. The Watch Fit 4 is the verified development
              watch. The Fit 3, Fit 4 Pro, Fit 5 and Fit 5 Pro are experimental models that reuse
              its protocol; their registry rows are unverified, so watch writes stay disabled in
              demo mode too. The MagicWatch 2 is a plaintext-transaction model. Changing this
              while demo mode is on recreates the throwaway store.
            </div>
          </div>
          <Segmented
            label="Demo watch model"
            value={model}
            options={DEMO_MODEL_OPTIONS}
            onChange={(next) => void changeModel(next)}
          />
        </div>

        <div className="settings-field">
          <div>
            <div className="settings-field-label">Use demo data (simulator, no Bluetooth)</div>
            <div className="settings-field-hint" id="demo-toggle-note">
              Reads the synthetic {modelLabel} into a throwaway store in a temporary directory.
              Nothing is sent to a watch, a phone or a server, and the simulator has no readings of
              yours. Turning it off returns to the watch and requires Bluetooth.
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
