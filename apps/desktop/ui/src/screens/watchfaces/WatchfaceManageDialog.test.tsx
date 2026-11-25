// @vitest-environment jsdom

/**
 * The watchface confirmation dialog's copy, actions, busy lock and inline error.
 *
 * The screen tests cover which rows get which button; this file mounts the dialog alone so the
 * Radix portal is real and the confirm/cancel handlers can be clicked.
 */

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { WatchfaceInfo, WatchfaceOperation } from "../../data/types";
import WatchfaceManageDialog from "./WatchfaceManageDialog";

const FACE: WatchfaceInfo = {
  name: "Trial bloom",
  fileName: "face_c",
  current: false,
  active: false,
  version: "2.1.1",
  factory: false,
  editable: false,
  photo: false,
  video: false,
  trial: true,
  kaleidoscope: false,
  kind: "trial",
};

let container: HTMLDivElement | null = null;
let root: Root | null = null;

function renderDialog({
  operation = "activate" as WatchfaceOperation,
  face = FACE as WatchfaceInfo | null,
  demoOn = false,
  busy = false,
  error = null as string | null,
  onOpenChange = vi.fn<(open: boolean) => void>(),
  onConfirm = vi.fn<() => void>(),
} = {}) {
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
  act(() => {
    root?.render(
      <WatchfaceManageDialog
        open
        onOpenChange={onOpenChange}
        face={face}
        operation={operation}
        demoOn={demoOn}
        busy={busy}
        error={error}
        onConfirm={onConfirm}
      />,
    );
  });
  return { onOpenChange, onConfirm };
}

function button(label: string): HTMLButtonElement {
  const match = Array.from(document.querySelectorAll("button")).find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  expect(match, `${label} button`).toBeDefined();
  return match as HTMLButtonElement;
}

function click(label: string) {
  act(() => button(label).click());
}

afterEach(() => {
  act(() => root?.unmount());
  root = null;
  container?.remove();
  container = null;
});

describe("WatchfaceManageDialog", () => {
  it("names the face and says the previous face stays installed when activating", () => {
    renderDialog();
    expect(document.querySelector(".dialog-title")?.textContent).toBe("Change the active face?");
    expect(document.body.textContent).toContain('Set "Trial bloom" as the active face?');
    expect(document.body.textContent).toContain("previous face stays installed");
    expect(document.body.textContent).toContain("face_c · version 2.1.1");
    expect(button("Set as active")).toBeTruthy();
    expect(button("Cancel")).toBeTruthy();
  });

  it("says a delete cannot be undone here and needs Huawei Health to reinstall", () => {
    renderDialog({ operation: "delete" });
    expect(document.querySelector(".dialog-title")?.textContent).toBe(
      "Delete this face from the watch?",
    );
    expect(document.body.textContent).toContain("cannot be undone here");
    expect(document.body.textContent).toContain("Huawei Health");
    expect(button("Delete face").className).toContain("btn-danger");
  });

  it("confirms only from the dialog's action and lets Cancel close it without confirming", () => {
    const { onConfirm, onOpenChange } = renderDialog();
    click("Set as active");
    expect(onConfirm).toHaveBeenCalledTimes(1);
    click("Cancel");
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("disables both actions while the change is in flight", () => {
    renderDialog({ busy: true });
    expect(button("Working…").disabled).toBe(true);
    expect(button("Cancel").disabled).toBe(true);
  });

  it("shows a watch rejection inline beside the selected face", () => {
    renderDialog({
      operation: "delete",
      error: "The watch did not apply the delete operation (7f = 0x0001e079).",
    });
    const alert = document.querySelector('[role="alert"]');
    expect(alert?.textContent).toContain("The watch did not apply the delete operation");
    expect(document.body.textContent).toContain("Trial bloom");
  });
});
