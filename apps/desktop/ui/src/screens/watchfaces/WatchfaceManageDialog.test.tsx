// @vitest-environment jsdom

/**
 * The watchface delete confirmation dialog's copy, actions, busy lock and inline error.
 *
 * Activation no longer opens a dialog; the screen tests cover that path. This file mounts the
 * delete dialog alone so the Radix portal is real and the confirm/cancel handlers can be clicked.
 */

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { WatchfaceInfo } from "../../data/types";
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
  face = FACE as WatchfaceInfo | null,
  demoOn = false,
  busy = false,
  error = null as string | null,
  operation = "delete" as const,
  experimental = false,
  modelName = "Huawei Watch Fit 4",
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
        experimental={experimental}
        modelName={modelName}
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
  it("confirms only from the dialog's action and lets Cancel close it without confirming", () => {
    const { onConfirm, onOpenChange } = renderDialog();
    click("Delete face");
    expect(onConfirm).toHaveBeenCalledTimes(1);
    click("Cancel");
    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("disables both actions while the delete is in flight", () => {
    renderDialog({ busy: true });
    expect(button("Working…").disabled).toBe(true);
    expect(button("Cancel").disabled).toBe(true);
  });
});
