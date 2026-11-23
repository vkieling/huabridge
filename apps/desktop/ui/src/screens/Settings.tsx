/**
 * Watch settings: the values from the last sync, read-only.
 *
 * Every watch control is disabled. The screen says so once, at the top, and points at Music for the
 * one supported write; groups and fields carry no repeated read-only markers. This screen owns
 * only the watch's reported values; the app's own preferences (theme, data source, map tiles) live
 * on App settings and do not depend on a device read.
 */

import { useQuery } from "@tanstack/react-query";
import { Link } from "react-router-dom";

import { dataSource, errorMessage } from "../data";
import { addDays, formatAlarmTime, formatDayLong, isoDateOf } from "../data/format";
import type { AlarmInfo } from "../data/types";
import { keys } from "../lib/keys";
import { EmptyState, ErrorBlock, LoadingBlock, PageHeader, Panel, Switch } from "../components/ui";

/** The one screen-level read-only note; groups point at it instead of repeating the marker. */
const READ_ONLY_NOTE = "settings-note";

export default function Settings() {
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });

  return (
    <>
      <PageHeader title="Watch settings" subtitle="View the settings from your last sync." />

      <div className="notice notice-warning" id={READ_ONLY_NOTE} style={{ marginBottom: 20 }}>
        <div>
          <strong>These settings are read-only.</strong> To add an audio file to your watch, open{" "}
          <Link className="link" to="/music">
            Music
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
                    {group.description}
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
                    </p>
                  ) : null}
                </div>

                <fieldset
                  className="settings-panel"
                  disabled
                  aria-describedby={`${describedBy} ${READ_ONLY_NOTE}`}
                >
                  <legend className="sr-only">{group.title}</legend>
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
                              label={row.label}
                              disabled
                              describedBy={describedBy}
                            />
                          ) : null}
                        </div>
                      </div>
                    );
                  })}
                </fieldset>
              </section>
            );
          })}
        </div>
      )}
    </>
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
