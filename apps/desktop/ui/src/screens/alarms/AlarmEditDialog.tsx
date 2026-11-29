/**
 * The confirmation dialog for one existing event alarm.
 *
 * Time, enabled flag and repeat days are editable; the name is not, and this build never creates
 * or deletes an alarm. The dialog is the explicit confirmation step: pressing Save sends the one
 * full-list write. The backend reads fresh state first, so an alarm that changed on the watch is
 * refused as stale. A timeout or a readback that disagrees is shown as unconfirmed, never success.
 */

import * as Dialog from "@radix-ui/react-dialog";
import { useState } from "react";

import { dataSource, errorMessage } from "../../data";
import { formatAlarmTime, formatRepeatDays } from "../../data/format";
import type { AlarmInfo, AlarmSettings } from "../../data/types";
import { IconClose } from "../../components/icons";

const DAYS = [
  { day: 1, label: "Mon" },
  { day: 2, label: "Tue" },
  { day: 3, label: "Wed" },
  { day: 4, label: "Thu" },
  { day: 5, label: "Fri" },
  { day: 6, label: "Sat" },
  { day: 7, label: "Sun" },
];

function settingsOf(alarm: AlarmInfo): AlarmSettings {
  return {
    enabled: alarm.enabled,
    hour: alarm.hour,
    minute: alarm.minute,
    repeatDays: [...alarm.repeatDays],
  };
}

export default function AlarmEditDialog({
  open,
  alarm,
  onOpenChange,
  onSaved,
}: {
  open: boolean;
  alarm: AlarmInfo | null;
  onOpenChange: (open: boolean) => void;
  onSaved: () => void;
}) {
  const [enabled, setEnabled] = useState(alarm?.enabled ?? false);
  const [time, setTime] = useState(
    alarm === null ? "07:00" : formatAlarmTime(alarm.hour, alarm.minute),
  );
  const [repeatDays, setRepeatDays] = useState<number[]>(
    alarm === null ? [] : [...alarm.repeatDays],
  );
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const label = alarm === null ? "this alarm" : alarm.name || `Alarm ${alarm.index + 1}`;
  const [hour, minute] = time.split(":").map(Number);
  const validTime =
    Number.isInteger(hour) && Number.isInteger(minute) && hour >= 0 && hour <= 23 && minute >= 0 && minute <= 59;
  const updated: AlarmSettings = {
    enabled,
    hour: Number.isFinite(hour) ? hour : (alarm?.hour ?? 0),
    minute: Number.isFinite(minute) ? minute : (alarm?.minute ?? 0),
    repeatDays,
  };
  const changed =
    alarm !== null &&
    (alarm.enabled !== enabled ||
      alarm.hour !== updated.hour ||
      alarm.minute !== updated.minute ||
      alarm.repeatDays.join() !== repeatDays.join());

  function toggleDay(day: number, checked: boolean) {
    setRepeatDays((current) =>
      checked
        ? [...current, day].sort((left, right) => left - right)
        : current.filter((value) => value !== day),
    );
  }

  async function save() {
    if (alarm === null || !validTime || !changed) return;
    setBusy(true);
    setError(null);
    try {
      await dataSource.updateAlarm({
        index: alarm.index,
        expected: settingsOf(alarm),
        updated,
        confirmed: true,
      });
      onSaved();
    } catch (cause) {
      setError(errorMessage(cause));
      setBusy(false);
    }
  }

  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content className="dialog" aria-describedby="alarm-edit-sub">
          <div className="dialog-head">
            <div>
              <Dialog.Title className="dialog-title">Change this alarm?</Dialog.Title>
              <Dialog.Description id="alarm-edit-sub" className="dialog-sub">
                {label} on the watch.
              </Dialog.Description>
            </div>
            <Dialog.Close asChild>
              <button type="button" className="icon-button" aria-label="Close">
                <IconClose />
              </button>
            </Dialog.Close>
          </div>
          <div className="stack">
            <div className="inline" style={{ justifyContent: "space-between", gap: 16 }}>
              <label className="field" style={{ flex: 1 }}>
                <span className="field-label">Time</span>
                <input
                  className="input"
                  type="time"
                  value={time}
                  step={60}
                  onChange={(event) => setTime(event.target.value)}
                  disabled={busy}
                />
              </label>
              <label className="inline" style={{ gap: 8, alignItems: "center" }}>
                <input
                  type="checkbox"
                  checked={enabled}
                  onChange={(event) => setEnabled(event.target.checked)}
                  disabled={busy}
                />
                <span>Enabled</span>
              </label>
            </div>

            <div className="field">
              <span className="field-label">Repeat days</span>
              <div className="inline" style={{ flexWrap: "wrap", gap: 12 }}>
                {DAYS.map(({ day, label: dayLabel }) => (
                  <label key={day} className="inline" style={{ gap: 6, alignItems: "center" }}>
                    <input
                      type="checkbox"
                      checked={repeatDays.includes(day)}
                      onChange={(event) => toggleDay(day, event.target.checked)}
                      disabled={busy}
                    />
                    <span>{dayLabel}</span>
                  </label>
                ))}
              </div>
              <div className="field-hint">
                {repeatDays.length === 0
                  ? "No repeat days: a single alarm. The watch does not report its date."
                  : `Repeats ${formatRepeatDays(repeatDays)}.`}
              </div>
            </div>

            <p className="note-text">
              The watch replaces its whole event-alarm list to apply this change. Every other alarm
              stays exactly as read, and no alarm is created or deleted. The watch must be in range;
              the change is read back before it is reported as applied.
            </p>
            {!changed ? (
              <p className="note-text">Change the time, enabled flag or repeat days to save.</p>
            ) : null}
            {error !== null ? (
              <div className="notice notice-warning" role="alert">
                <div>{error}</div>
              </div>
            ) : null}
            <div className="inline">
              <Dialog.Close asChild>
                <button type="button" className="btn" disabled={busy}>
                  Cancel
                </button>
              </Dialog.Close>
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => void save()}
                disabled={busy || alarm === null || !validTime || !changed}
              >
                {busy ? "Saving…" : "Save to watch"}
              </button>
            </div>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
