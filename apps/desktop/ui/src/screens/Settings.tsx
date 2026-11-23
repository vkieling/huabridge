/**
 * Watch settings: the current values the reads expose, read-only.
 *
 * Every watch control is disabled and the reason is visible once at the top of the screen and again
 * in each group. The notice is scoped to these entries: the app does support one watch write, a
 * music file upload, and points at that screen. The app's own preferences (data source, theme, map
 * tiles) live at the bottom and are the only controls on this screen that change anything.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { Link } from "react-router-dom";

import { dataSource, errorMessage } from "../data";
import { addDays, formatAlarmTime, formatDayLong, isoDateOf } from "../data/format";
import type { AlarmInfo, WatchSettingGroup } from "../data/types";
import { switchDemoMode } from "../lib/demo";
import { keys } from "../lib/keys";
import { refreshEveryQuery } from "../lib/refresh";
import { usePrefs } from "../lib/prefs";
import { useTheme, type ThemeChoice } from "../lib/theme";
import {
  EmptyState,
  ErrorBlock,
  LoadingBlock,
  PageHeader,
  Panel,
  Pill,
  Segmented,
  Switch,
} from "../components/ui";

const THEME_OPTIONS: { value: ThemeChoice; label: string }[] = [
  { value: "light", label: "Light" },
  { value: "dark", label: "Dark" },
  { value: "system", label: "System" },
];

export default function Settings() {
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });
  const { choice, setTheme } = useTheme();
  const [prefs, setPrefs] = usePrefs();

  return (
    <>
      <PageHeader
        title="Watch settings"
        subtitle="The values the reads expose, shown read-only. The one confirmed watch write is a music upload."
      />

      <div className="notice notice-warning" style={{ marginBottom: 20 }}>
        <div>
          <strong>Read-only snapshots.</strong> Every watch field below is disabled: this screen shows what the
          last read returned and cannot change it. That applies to these entries, not to every watch write — uploading
          one audio file to the watch's own music storage is confirmed and has its own screen:{" "}
          <Link className="link" to="/music">
            Open Music
          </Link>
          .
        </div>
      </div>

      {device.isPending ? (
        <Panel title="Watch values">
          <LoadingBlock rows={6} />
        </Panel>
      ) : device.isError ? (
        <ErrorBlock message={errorMessage(device.error)} onRetry={() => void device.refetch()} />
      ) : device.data.settings.length === 0 ? (
        <EmptyState title="No settings were readable">
          The device read returned no values. Connect the watch and sync before opening this screen.
        </EmptyState>
      ) : (
        <div className="settings">
          {device.data.settings.map((group) => {
            const describedBy = `group-${group.id}-note`;
            return (
              <section className="settings-row" key={group.id} aria-labelledby={`group-${group.id}`}>
                <div className="settings-label">
                  <h2 id={`group-${group.id}`} className="settings-title">
                    {group.title}
                  </h2>
                  <p className="settings-desc" id={describedBy}>
                    {groupDescription(group)}
                  </p>
                  {group.id === "alarms" ? <NextAlarm alarms={device.data.alarms} /> : null}
                  {group.id === "display" ? (
                    <p className="settings-desc">
                      Current face:{" "}
                      <strong>{device.data.watchfaces.find((face) => face.current)?.name ?? "not flagged"}</strong>
                    </p>
                  ) : null}
                  {group.id === "apps" ? (
                    <p className="settings-desc">
                      Installed: {device.data.apps.map((app) => `${app.name} ${app.version}`).join(", ") || "none read"}
                      <br />
                      Music storage has its own screen, where file upload is supported:{" "}
                      <Link className="link" to="/music">
                        Open Music
                      </Link>
                    </p>
                  ) : null}
                </div>

                <fieldset className="settings-panel" disabled aria-describedby={describedBy}>
                  <legend className="sr-only">{group.title} (read-only)</legend>
                  {group.rows.map((row) => {
                    const state = /(^|, )on\b/i.test(row.value)
                      ? true
                      : /(^|, )off\b/i.test(row.value)
                        ? false
                        : null;
                    return (
                      <div className="settings-field" key={row.label}>
                        <div>
                          <div className="settings-field-label">{row.label}</div>
                          {row.hint ? <div className="settings-field-hint">{row.hint}</div> : null}
                        </div>
                        <div className="settings-field-value">
                          <span>{row.value}</span>
                          {state !== null ? (
                            <Switch
                              checked={state}
                              onChange={() => {}}
                              label={`${row.label} (read-only)`}
                              disabled
                              describedBy={describedBy}
                            />
                          ) : null}
                        </div>
                      </div>
                    );
                  })}
                  <p className="settings-write-note">Read-only on this screen.</p>
                </fieldset>
              </section>
            );
          })}
        </div>
      )}

      <div className="section">
        <DataSourcePanel />
      </div>

      <div className="section">
        <Panel title="This app" note="Preferences stored on this machine only. No network requests.">
          <div className="settings-panel settings-panel-flat">
            <div className="settings-field">
              <div>
                <div className="settings-field-label">Theme</div>
                <div className="settings-field-hint">Light, dark, or follow the system setting.</div>
              </div>
              <Segmented label="Theme" value={choice} options={THEME_OPTIONS} onChange={setTheme} />
            </div>

            <div className="settings-field">
              <div>
                <div className="settings-field-label">Route map tiles</div>
                <div className="settings-field-hint" id="map-tiles-note">
                  Off by default. Turning this on sends the area around each route to the tile provider, which
                  reveals where you were. The route is always drawn without tiles.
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
              Placeholders <span className="mono">{"{z}/{x}/{y}"}</span> are filled by the map. Changing this while
              tiles are off changes nothing until they are switched on.
            </p>
          </div>
        </Panel>
      </div>
    </>
  );
}

/**
 * The connection group's source description says writes are unsupported "for this model"; that is
 * wider than this screen and wider than the app (a music upload is confirmed). Keep the copy scoped
 * here until the source description is changed.
 */
function groupDescription(group: WatchSettingGroup): string {
  return group.id === "connection"
    ? "Read from the watch; this screen does not write these values."
    : group.description;
}

/**
 * The live/demo source. It is deliberately the only control on this screen that is not read-only:
 * the watch's own values cannot be written, but which store the app reads is the user's choice.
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

function NextAlarm({ alarms }: { alarms: AlarmInfo[] }) {
  const enabled = alarms.filter((alarm) => alarm.enabled);
  if (enabled.length === 0) {
    return <p className="settings-desc">No alarm is enabled, so nothing will ring.</p>;
  }
  const first = enabled[0];
  const tomorrow = addDays(isoDateOf(dataSource.now()), 1);
  return (
    <p className="settings-desc">
      Next alarm: <strong>{formatAlarmTime(first.hour, first.minute)}</strong> tomorrow ({formatDayLong(tomorrow)}).
      The alarm's repeat days are not read by this build.
    </p>
  );
}
