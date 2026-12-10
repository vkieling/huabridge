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
import {
  HR_MAX_SOURCE_LABEL,
  HR_RESTING_SOURCE_LABEL,
  hrZoneBounds,
  hrZoneMethodLabel,
  resolveHrZoneReference,
  zoneConfigFromPrefs,
} from "../data/derive";
import type { HrMaxSource, HrZoneMethodChoice, RestingHrSource } from "../data/types";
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

export default function AppSettings() {
  const { choice, setTheme } = useTheme();
  const [prefs, setPrefs] = usePrefs();

  return (
    <>
      <PageHeader title="App settings" subtitle="Stored on this machine. Works without a watch." />

      <Panel title="Appearance">
        <div className="settings-panel settings-panel-flat">
          <div className="settings-field">
            <div>
              <div className="settings-field-label">Theme</div>
            </div>
            <Segmented label="Theme" value={choice} options={THEME_OPTIONS} onChange={setTheme} />
          </div>
        </div>
      </Panel>

      <div className="section">
        <HeartRateZonesPanel />
      </div>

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
                  On by default. While on, the map areas you view go to the tile provider, which
                  reveals where you were; your GPS track stays on this machine.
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
              Requests go to this host whenever tiles are on.
            </p>
          </div>
        </Panel>
      </div>
    </>
  );
}

/**
 * Heart-rate zone preferences: method, the max/resting references and a live bpm preview.
 *
 * These are display settings; the watch keeps its own zone summary. The observed and automatic
 * references come from the newest stored workout, so the preview fills in once one exists. A
 * workout that recorded its own method supplies it when the preference says "recorded".
 */
function HeartRateZonesPanel() {
  const [prefs, setPrefs] = usePrefs();
  const workouts = useQuery({ queryKey: keys.workouts(), queryFn: () => dataSource.workouts() });
  const newest = workouts.data?.[0] ?? null;
  const workout = useQuery({
    queryKey: keys.workout(newest?.id ?? ""),
    queryFn: () => dataSource.workout(newest!.id),
    enabled: newest !== null,
  });
  const latest = workout.data ?? null;
  // The same config a workout card builds, so the preview cannot drift from the card's numbers.
  const reference = resolveHrZoneReference(
    zoneConfigFromPrefs(prefs, {
      recordedMethod: latest?.recordedHrZoneMethod ?? null,
      observedMaxHeartRate: latest?.hrMaxBaseline ?? null,
      sessionMaxHeartRate: latest?.maxHeartRate ?? null,
      autoRestingHeartRate: latest?.minHeartRate ?? null,
      postureType: latest?.postureType ?? null,
      workoutKind: latest?.kind ?? null,
    }),
  );
  const zones = hrZoneBounds(
    reference.method,
    reference.maxHeartRate,
    reference.restingHeartRate,
    prefs.zoneThresholds,
  );
  const preview = reference.maxHeartRate > 0;

  return (
    <Panel
      title="Heart-rate zones"
      note="How workout heart rate is split into Z1–Z5. The watch's own summary is not changed."
    >
      <div className="settings-panel settings-panel-flat">
        <div className="settings-field">
          <label className="settings-field-label" htmlFor="zone-method">
            Method
            <span className="settings-field-hint">
              {HR_ZONE_METHOD_DESCRIPTION[prefs.zoneMethod]}
            </span>
          </label>
          <select
            id="zone-method"
            className="input"
            value={prefs.zoneMethod}
            onChange={(event) =>
              setPrefs({ zoneMethod: event.target.value as HrZoneMethodChoice })
            }
          >
            <option value="recorded">Recorded in the workout (fallback: max HR)</option>
            <option value="mhr">Percent of maximum heart rate</option>
            <option value="hrr">Heart-rate reserve</option>
            <option value="lthr">Lactate threshold</option>
          </select>
        </div>

        <div className="settings-field">
          <label className="settings-field-label" htmlFor="max-hr-source">
            Maximum heart rate
          </label>
          <select
            id="max-hr-source"
            className="input"
            value={prefs.maxHeartRateSource}
            onChange={(event) =>
              setPrefs({ maxHeartRateSource: event.target.value as HrMaxSource })
            }
          >
            <option value="age">Age estimate (220 − age)</option>
            <option value="observed">Highest recent workout reading (30 days, spikes dropped)</option>
            <option value="manual">Manual bpm</option>
          </select>
        </div>

        {prefs.maxHeartRateSource === "age" ? (
          <div className="settings-field">
            <label className="settings-field-label" htmlFor="max-hr-age">
              Age
              <span className="settings-field-hint">
                Huawei Health uses the same 220 − age base. Without an age the highest recent
                workout reading is used instead.
              </span>
            </label>
            <input
              id="max-hr-age"
              className="input"
              type="number"
              min={10}
              max={100}
              value={prefs.maxHeartRateAge ?? ""}
              onChange={(event) => setPrefs({ maxHeartRateAge: readBpm(event.target.value) })}
            />
          </div>
        ) : null}

        {prefs.maxHeartRateSource === "manual" ? (
          <div className="settings-field">
            <label className="settings-field-label" htmlFor="max-hr-manual">
              Maximum bpm
            </label>
            <input
              id="max-hr-manual"
              className="input"
              type="number"
              min={60}
              max={250}
              value={prefs.maxHeartRateManual ?? ""}
              onChange={(event) =>
                setPrefs({ maxHeartRateManual: readBpm(event.target.value) })
              }
            />
          </div>
        ) : null}

        <div className="settings-field">
          <label className="settings-field-label" htmlFor="resting-hr-source">
            Resting heart rate
          </label>
          <select
            id="resting-hr-source"
            className="input"
            value={prefs.restingHeartRateSource}
            onChange={(event) =>
              setPrefs({ restingHeartRateSource: event.target.value as RestingHrSource })
            }
          >
            <option value="auto">Automatic (the session's minimum)</option>
            <option value="manual">Manual bpm</option>
          </select>
        </div>

        {prefs.restingHeartRateSource === "manual" ? (
          <div className="settings-field">
            <label className="settings-field-label" htmlFor="resting-hr-manual">
              Resting bpm
            </label>
            <input
              id="resting-hr-manual"
              className="input"
              type="number"
              min={25}
              max={150}
              value={prefs.restingHeartRateManual ?? ""}
              onChange={(event) =>
                setPrefs({ restingHeartRateManual: readBpm(event.target.value) })
              }
            />
          </div>
        ) : null}
      </div>

      <p className="settings-field-hint">
        {preview
          ? `Preview: ${hrZoneMethodLabel(reference.method)} with max ${reference.maxHeartRate} bpm (${HR_MAX_SOURCE_LABEL[reference.maxSource]}${reference.maxHeartRateCorrection > 0 ? `, ${reference.maxHeartRateCorrection} bpm posture correction` : ""}) and resting ${reference.restingHeartRate} bpm (${HR_RESTING_SOURCE_LABEL[reference.restingSource]}).`
          : "Enter an age, sync a workout, or choose a manual maximum to preview the bpm bounds."}
      </p>

      <table className="table zone-table">
        <caption className="sr-only">Preview of the heart-rate zone bounds</caption>
        <thead>
          <tr>
            <th scope="col">Zone</th>
            <th scope="col" className="num">Range</th>
          </tr>
        </thead>
        <tbody>
          {zones.map((zone) => (
            <tr key={zone.zone}>
              <td>{zone.label}</td>
              <td className="num">
                {preview ? `${zone.minBpm}–${zone.maxBpm} bpm` : "—"}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </Panel>
  );
}

const HR_ZONE_METHOD_DESCRIPTION: Record<HrZoneMethodChoice, string> = {
  recorded: "Use the method the workout recorded; fall back to maximum heart rate.",
  mhr: "Z1–Z5 start at 50/60/70/80/90 % of the maximum.",
  hrr: "Zones use 59/74/84/88/95 % of the reserve above resting.",
  lthr: "Lactate threshold at 85 % of the reserve; zones at 67/80/89/97/102 % of it.",
};

/** An integer bpm from a number input, or null for an empty or unusable value. */
function readBpm(value: string): number | null {
  if (value.trim() === "") return null;
  const parsed = Number(value);
  return Number.isFinite(parsed) ? Math.round(parsed) : null;
}

/**
 * The remembered watch and its one startup check. The setting defaults on for the first remembered
 * watch and keeps whatever value the user already saved; the check itself is read-only, never pairs
 * and never keeps a link open.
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
    <Panel title="Startup">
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
          A failed check leaves the saved pairing and the cached screens alone.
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
  const models = useQuery({ queryKey: keys.demoModels, queryFn: () => dataSource.demoModels() });
  const [switching, setSwitching] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const enabled = demo.data?.enabled === true;
  const model = prefs.demoModel ?? "watch-fit-4";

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
    <Panel title="Data source" note="Switching reloads every screen.">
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
              {models.isError
                ? errorMessage(models.error)
                : "The Fit 4 and the Honor MagicWatch 2 are verified; the other demo models are experimental."}
            </div>
          </div>
          <Segmented
            label="Demo watch model"
            value={model}
            options={models.data ?? []}
            onChange={(next) => void changeModel(next)}
          />
        </div>

        <div className="settings-field">
          <div>
            <div className="settings-field-label">Use demo data (simulator, no Bluetooth)</div>
            <div className="settings-field-hint" id="demo-toggle-note">
              Nothing is sent to a watch, a phone or a server.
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
