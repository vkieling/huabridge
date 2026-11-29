// @vitest-environment jsdom

/**
 * The alarm confirmation dialog: explicit Save, expected-versus-updated payload and inline error.
 *
 * The data source is mocked so the test proves the command boundary receives the state the screen
 * displayed as `expected`, the edited values as `updated`, and `confirmed: true`.
 */

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { AlarmInfo } from "../../data/types";

const updateAlarm = vi.fn();

vi.mock("../../data", () => ({
  dataSource: { updateAlarm: (...args: unknown[]) => updateAlarm(...args) },
  errorMessage: (error: unknown) => (error instanceof Error ? error.message : String(error)),
}));

import AlarmEditDialog from "./AlarmEditDialog";

const ALARM: AlarmInfo = {
  index: 2,
  enabled: true,
  hour: 6,
  minute: 45,
  repeatDays: [1, 2, 3, 4, 5],
  name: "Weekdays",
};

let container: HTMLDivElement | null = null;
let root: Root | null = null;

function renderDialog(alarm = ALARM as AlarmInfo | null, onSaved = vi.fn<() => void>()) {
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
  act(() => {
    root?.render(
      <AlarmEditDialog
        open
        alarm={alarm}
        onOpenChange={vi.fn<(open: boolean) => void>()}
        onSaved={onSaved}
      />,
    );
  });
  return { onSaved };
}

function button(label: string): HTMLButtonElement {
  const match = Array.from(document.querySelectorAll("button")).find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  expect(match, `${label} button`).toBeDefined();
  return match as HTMLButtonElement;
}

function setTime(value: string) {
  const input = document.querySelector<HTMLInputElement>('input[type="time"]');
  expect(input, "time input").not.toBeNull();
  const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")?.set;
  act(() => {
    setter?.call(input, value);
    input?.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

afterEach(() => {
  act(() => root?.unmount());
  root = null;
  container?.remove();
  container = null;
  updateAlarm.mockReset();
});

describe("AlarmEditDialog", () => {
  it("shows the existing repeat days, the whole-list note and a disabled Save until something changes", () => {
    renderDialog();

    expect(document.querySelector(".dialog-title")?.textContent).toBe("Change this alarm?");
    expect(document.body.textContent).toContain("Weekdays");
    expect(document.body.textContent).toContain("Repeats weekdays");
    expect(document.body.textContent).toContain("whole event-alarm list");
    expect(button("Save to watch").disabled).toBe(true);
  });

  it("sends the displayed state as expected and the edited time as updated after confirmation", async () => {
    const { onSaved } = renderDialog();
    setTime("07:30");
    expect(button("Save to watch").disabled).toBe(false);

    await act(async () => {
      button("Save to watch").click();
      await Promise.resolve();
    });

    expect(updateAlarm).toHaveBeenCalledWith({
      index: 2,
      expected: {
        enabled: true,
        hour: 6,
        minute: 45,
        repeatDays: [1, 2, 3, 4, 5],
      },
      updated: {
        enabled: true,
        hour: 7,
        minute: 30,
        repeatDays: [1, 2, 3, 4, 5],
      },
      confirmed: true,
    });
    expect(onSaved).toHaveBeenCalledTimes(1);
  });

  it("keeps the dialog open and shows a stale or unconfirmed error inline", async () => {
    updateAlarm.mockRejectedValueOnce(
      new Error("The alarm changed on the watch since it was read. Nothing was sent."),
    );
    const { onSaved } = renderDialog();
    setTime("07:30");

    await act(async () => {
      button("Save to watch").click();
      await Promise.resolve();
    });

    expect(onSaved).not.toHaveBeenCalled();
    expect(document.querySelector('[role="alert"]')?.textContent).toContain(
      "The alarm changed on the watch since it was read",
    );
    expect(button("Save to watch").disabled).toBe(false);
  });

  it("does not invent a date for an alarm without repeat days", () => {
    renderDialog({ ...ALARM, repeatDays: [], name: "Once" });
    expect(document.body.textContent).toContain("The watch does not report its date");
  });
});
