/**
 * Watch settings: the values from the last sync, read-only except one existing event alarm.
 *
 * The alarm editor is the only write on this screen. It is limited to the verified Watch Fit 4 in
 * this version and always asks for confirmation before sending. Every other control is disabled,
 * so each one announces itself as unavailable and the screen needs no visible read-only copy. This
 * screen owns only the watch's reported values; the app's own preferences (theme, data source, map
 * tiles) live on App settings and do not depend on a device read.
 */

import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";

import { dataSource, errorMessage } from "../data";
import {
  addDays,
  formatAlarmTime,
  formatDay,
  formatRepeatDays,
  isoDateOf,
  nextAlarm,
} from "../data/format";
import type { AlarmInfo } from "../data/types";
import { keys } from "../lib/keys";
import { modelSupport } from "../lib/model-support";
import { EmptyState, ErrorBlock, LoadingBlock, PageHeader, Panel, Switch } from "../components/ui";
import AlarmEditDialog from "./alarms/AlarmEditDialog";

export default function Settings() {
  const queryClient = useQueryClient();
  const device = useQuery({ queryKey: keys.device, queryFn: () => dataSource.deviceInfo() });
  const connection = useQuery({
    queryKey: keys.connection,
    queryFn: () => dataSource.connection(),
  });
  const demo = useQuery({ queryKey: keys.demo, queryFn: () => dataSource.demoStatus() });
  const [editing, setEditing] = useState<AlarmInfo | null>(null);

  const model = connection.data?.model ?? null;
  const demoOn = demo.data?.enabled === true;
  const canEditAlarms =
    demoOn && model?.id === "watch-fit-4" && modelSupport(model) === "verified";
  const alarmNotice = !demoOn
    ? "Live alarm editing is disabled until the Watch Fit 4 write path has been verified on real hardware. Demo mode still edits the simulator."
    : canEditAlarms
      ? null
      : "Alarm editing is available on the verified Watch Fit 4 in demo mode only.";

  return (
    <>
      <PageHeader title="Watch settings" subtitle="View the settings from your last sync." />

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
                      <strong>{device.data.watchfaces.find((face) => face.active)?.name ?? "not flagged"}</strong>
                    </p>
                  ) : null}
                  {group.id === "apps" ? (
                    <p className="settings-desc">
                      Installed: {device.data.apps.map((app) => `${app.name} ${app.version}`).join(", ") || "none read"}
                    </p>
                  ) : null}
                  {group.id === "alarms" ? (
                    <p className="settings-desc">
                      {alarmNotice ??
                        "You can change one alarm's time, enabled flag and repeat days. Every other alarm is kept as read."}
                    </p>
                  ) : null}
                </div>

                {group.id === "alarms" ? (
                  <AlarmPanel
                    alarms={device.data.alarms}
                    canEdit={canEditAlarms}
                    notice={alarmNotice}
                    describedBy={describedBy}
                    onEdit={setEditing}
                  />
                ) : (
                  <fieldset className="settings-panel" disabled aria-describedby={describedBy}>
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
                )}
              </section>
            );
          })}
        </div>
      )}

      {editing !== null ? (
        <AlarmEditDialog
          open
          alarm={editing}
          onOpenChange={(open) => {
            if (!open) setEditing(null);
          }}
          onSaved={() => {
            void queryClient.invalidateQueries({ queryKey: keys.device });
            void queryClient.invalidateQueries({ queryKey: keys.connection });
            setEditing(null);
          }}
        />
      ) : null}
    </>
  );
}

function AlarmPanel({
  alarms,
  canEdit,
  notice,
  describedBy,
  onEdit,
}: {
  alarms: AlarmInfo[];
  canEdit: boolean;
  notice: string | null;
  describedBy: string;
  onEdit: (alarm: AlarmInfo) => void;
}) {
  if (alarms.length === 0) {
    return (
      <div className="settings-panel" aria-describedby={describedBy}>
        <div className="settings-field">
          <div>
            <div className="settings-field-label">Event alarms</div>
            <div className="settings-field-hint">None stored on the watch in the last read.</div>
          </div>
        </div>
      </div>
    );
  }
  return (
    <div className="settings-panel" aria-describedby={describedBy}>
      {alarms.map((alarm) => (
        <div className="settings-field" key={alarm.index}>
          <div>
            <div className="settings-field-label">
              {alarm.name || `Alarm ${alarm.index + 1}`}
            </div>
            <div className="settings-field-hint">
              {formatAlarmTime(alarm.hour, alarm.minute)} · {formatRepeatDays(alarm.repeatDays)}
              {alarm.repeatDays.length === 0 ? " · date not reported" : ""}
            </div>
          </div>
          <div className="settings-field-value">
            <span>{alarm.enabled ? "On" : "Off"}</span>
            <Switch
              checked={alarm.enabled}
              onChange={() => {}}
              label={`${alarm.name || `Alarm ${alarm.index + 1}`} enabled`}
              disabled
              describedBy={describedBy}
            />
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onEdit(alarm)}
              disabled={!canEdit}
              title={notice ?? `Edit ${alarm.name || `alarm ${alarm.index + 1}`}`}
            >
              Edit
            </button>
          </div>
        </div>
      ))}
    </div>
  );
}

function NextAlarm({ alarms }: { alarms: AlarmInfo[] }) {
  const now = dataSource.now();
  const next = nextAlarm(alarms, now);
  if (next === null) {
    return <p className="settings-desc">No alarm is enabled, so nothing will ring.</p>;
  }
  if (next.date === null) {
    return (
      <p className="settings-desc">
        Single alarm at <strong>{formatAlarmTime(next.hour, next.minute)}</strong>. It has no repeat
        days, and the watch does not report its date.
      </p>
    );
  }
  const today = isoDateOf(now);
  const when =
    next.date === today
      ? "today"
      : next.date === addDays(today, 1)
        ? "tomorrow"
        : formatDay(next.date);
  return (
    <p className="settings-desc">
      Next alarm: <strong>{formatAlarmTime(next.hour, next.minute)}</strong> {when} (
      {formatDay(next.date)}).
      {next.undatedSingles > 0
        ? ` ${next.undatedSingles} other enabled ${next.undatedSingles === 1 ? "alarm has" : "alarms have"} no repeat days, so ${next.undatedSingles === 1 ? "its" : "their"} date is not reported.`
        : ""}
    </p>
  );
}
