// @vitest-environment jsdom

/**
 * The shared export dialog: one format choice, a local save, an explicit cancel and the command's
 * own path back. A failed save stays in the dialog with its message and a retry.
 */

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";

import ExportDialog from "./ExportDialog";

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let root: Root | null = null;
let container: HTMLDivElement | null = null;

function cleanup() {
  if (root !== null) {
    act(() => root?.unmount());
    root = null;
  }
  container?.remove();
  container = null;
  document.body.innerHTML = "";
}

function button(label: string): HTMLButtonElement {
  const match = Array.from(document.querySelectorAll("button")).find(
    (candidate) => candidate.textContent?.trim() === label,
  );
  expect(match, `${label} button`).toBeDefined();
  return match as HTMLButtonElement;
}

function renderDialog({
  onSave = vi.fn(async () => ({
    path: "/private/exports/2025-11-21-running-7.tcx",
    fileName: "2025-11-21-running-7.tcx",
    byteCount: 2_048,
  })),
  onReveal = vi.fn(async () => {}),
  onOpenChange = vi.fn<(open: boolean) => void>(),
  gpsDisabled = true,
  tcxDisabled = false,
  tcxReason = "TCX cannot be written: the workout has no recorded distance.",
} = {}) {
  cleanup();
  container = document.createElement("div");
  document.body.append(container);
  root = createRoot(container);
  act(() => {
    root?.render(
      <ExportDialog
        open
        onOpenChange={onOpenChange}
        title="Export workout"
        description="Running · 21 Nov 2025"
        note="Only recorded fields are written."
        options={[
          {
            value: "gpx",
            label: "GPX",
            description: "GPS track",
            disabled: gpsDisabled,
            disabledReason: "No usable GPS track.",
          },
          {
            value: "tcx",
            label: "TCX",
            description: "Training activity",
            disabled: tcxDisabled,
            disabledReason: tcxReason,
          },
        ]}
        privacy="This file contains personal health data and is written with owner-only permissions."
        onSave={onSave}
        onReveal={onReveal}
      />,
    );
  });
  return { onSave, onReveal, onOpenChange };
}

afterEach(cleanup);

describe("ExportDialog", () => {
  it("skips a disabled GPX choice, saves the enabled format and shows the command's path", async () => {
    const { onSave } = renderDialog();
    const radios = Array.from(document.querySelectorAll<HTMLInputElement>('input[type="radio"]'));
    expect(radios.map((radio) => radio.value)).toEqual(["gpx", "tcx"]);
    expect(radios[0].disabled).toBe(true);
    expect(radios[1].checked).toBe(true);
    expect(document.body.textContent).toContain("No usable GPS track.");
    expect(document.body.textContent).toContain("owner-only");

    await act(async () => {
      button("Save").click();
      await Promise.resolve();
    });

    expect(onSave).toHaveBeenCalledWith("tcx");
    expect(document.body.textContent).toContain("Saved 2025-11-21-running-7.tcx (2 KB).");
    expect(document.body.textContent).toContain("/private/exports/2025-11-21-running-7.tcx");
    expect(button("Done")).toBeTruthy();
  });

  it("cancels without saving", () => {
    const { onSave, onOpenChange } = renderDialog();

    act(() => button("Cancel").click());

    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(onSave).not.toHaveBeenCalled();
  });

  it("keeps a failed save open and offers the same action again", async () => {
    const onSave = vi.fn(async () => {
      throw new Error("The file could not be written to HuaBridge's exports folder.");
    });
    renderDialog({ onSave });

    await act(async () => {
      button("Save").click();
      await Promise.resolve();
    });

    expect(document.querySelector('[role="alert"]')?.textContent).toContain(
      "The file could not be written",
    );
    expect(button("Try again")).toBeTruthy();
  });

  it("disables Save and names the missing TCX measurement when no format is truthful", () => {
    renderDialog({ tcxDisabled: true });

    expect(button("Save").disabled).toBe(true);
    expect(document.body.textContent).toContain(
      "TCX cannot be written: the workout has no recorded distance.",
    );
  });

  it("reveals the export folder after a successful save", async () => {
    const { onReveal } = renderDialog();

    await act(async () => {
      button("Save").click();
      await Promise.resolve();
    });
    await act(async () => {
      button("Reveal in Finder").click();
      await Promise.resolve();
    });

    expect(onReveal).toHaveBeenCalledTimes(1);
  });
});
